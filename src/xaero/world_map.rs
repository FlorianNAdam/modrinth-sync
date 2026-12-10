use crate::Result;
use crate::common::{checked_path, copy_atomic, minecraft_running};
use crate::config::Instances;
use log::{debug, warn};
use std::fs;
use std::path::Path;
use std::time::SystemTime;

fn copy_file(source: &Path, target: &Path, source_mtime: SystemTime) -> Result<()> {
    copy_atomic(source, target, source_mtime)?;
    Ok(())
}

fn copy_missing_tree(source: &Path, target: &Path, newest_wins: bool) -> Result<(usize, usize)> {
    let mut copied = 0;
    let mut overwritten = 0;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        let meta = fs::symlink_metadata(&source_path)?;
        if meta.file_type().is_symlink() {
            return Err(format!("unexpected Xaero symlink: {}", source_path.display()).into());
        }
        if meta.is_dir() {
            if fs::symlink_metadata(&target_path).is_ok() {
                let target_meta = fs::symlink_metadata(&target_path)?;
                if target_meta.is_symlink() {
                    return Err(
                        format!("unexpected Xaero symlink: {}", target_path.display()).into(),
                    );
                }
                if !target_meta.is_dir() {
                    debug!(
                        "Skipping non-directory Xaero target: {}",
                        target_path.display()
                    );
                    continue;
                }
            } else {
                fs::create_dir(&target_path)?;
            }
            let (c, o) = copy_missing_tree(&source_path, &target_path, newest_wins)?;
            copied += c;
            overwritten += o;
        } else if meta.is_file() {
            if entry.file_name() == ".lock" {
                continue;
            }
            match fs::symlink_metadata(&target_path) {
                Ok(target_meta) => {
                    if target_meta.is_symlink() {
                        return Err(
                            format!("unexpected Xaero symlink: {}", target_path.display()).into(),
                        );
                    }
                    if newest_wins && target_meta.is_file() {
                        let source_mtime = meta.modified()?;
                        let target_mtime = target_meta.modified()?;
                        if source_mtime > target_mtime {
                            copy_file(&source_path, &target_path, source_mtime)?;
                            overwritten += 1;
                            warn!("Xaero map newest-wins overwrite: {}", target_path.display());
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    copy_file(&source_path, &target_path, meta.modified()?)?;
                    copied += 1;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((copied, overwritten))
}

pub fn sync_world_map(
    profiles: &Instances,
    proc: &Path,
    newest_wins: bool,
) -> Result<(usize, usize)> {
    let mut copied = 0;
    let mut overwritten = 0;
    for source_profile in profiles.values() {
        let source = checked_path(source_profile, "xaero/world-map")?;
        if !source.is_dir() {
            continue;
        }
        for target_profile in profiles.values() {
            if target_profile == source_profile {
                continue;
            }
            let target = checked_path(target_profile, "xaero/world-map")?;
            if !target.is_dir() {
                fs::create_dir_all(&target)?;
            }
            if minecraft_running(profiles, proc)? {
                return Err(
                    "Minecraft started during Xaero map sync; retry after it closes".into(),
                );
            }
            let (c, o) = copy_missing_tree(&source, &target, newest_wins)?;
            copied += c;
            overwritten += o;
        }
    }
    Ok((copied, overwritten))
}
