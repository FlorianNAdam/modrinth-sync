use crate::Result;
use crate::common::minecraft_running;
use log::{debug, warn};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn copy_dir(source: &Path, target: &Path) -> Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        let destination = target.join(entry.file_name());
        if meta.file_type().is_symlink() {
            return Err(format!(
                "unexpected symlink in Xaero data: {}",
                entry.path().display()
            )
            .into());
        }
        if meta.is_dir() {
            copy_dir(&entry.path(), &destination)?;
        } else if meta.is_file() {
            fs::copy(entry.path(), destination)?;
        } else {
            return Err(format!("unexpected Xaero entry: {}", entry.path().display()).into());
        }
    }
    Ok(())
}

pub fn prepare_xaero(profiles: &[PathBuf], shared: &Path, proc: &Path) -> Result<Vec<String>> {
    let shared_xaero = shared.join("xaero");
    let mut seed = shared_xaero.clone();
    let mut prepared = Vec::new();
    for profile in profiles {
        let path = profile.join("xaero");
        let meta = fs::symlink_metadata(&path);
        if meta
            .as_ref()
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        {
            seed = path;
            continue;
        }
        if meta
            .as_ref()
            .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            if fs::canonicalize(&path)? != fs::canonicalize(&shared_xaero)? {
                return Err(format!("unknown Xaero symlink: {}", path.display()).into());
            }
        } else if let Err(error) = &meta {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(Box::new(std::io::Error::new(
                    error.kind(),
                    error.to_string(),
                )));
            }
        } else {
            return Err(format!("unexpected Xaero path: {}", path.display()).into());
        }
        let staging = profile.join(".xaero-sync-staging");
        if fs::symlink_metadata(&staging).is_ok() {
            return Err(format!("existing Xaero staging directory: {}", staging.display()).into());
        }
        if seed.is_dir() {
            if let Err(error) = copy_dir(&seed, &staging) {
                let _ = fs::remove_dir_all(&staging);
                return Err(error);
            }
        } else {
            fs::create_dir(&staging)?;
        }
        if minecraft_running(&profile.parent().unwrap().to_path_buf(), proc)? {
            fs::remove_dir_all(&staging)?;
            return Err("Minecraft started while preparing Xaero; retry after it closes".into());
        }
        if meta.is_ok() {
            let original = fs::read_link(&path)?;
            fs::remove_file(&path)?;
            if let Err(error) = fs::rename(&staging, &path) {
                std::os::unix::fs::symlink(&original, &path)?;
                return Err(Box::new(error));
            }
        } else {
            fs::rename(&staging, &path)?;
        }
        seed = path;
        prepared.push(profile.file_name().unwrap().to_string_lossy().into_owned());
    }
    Ok(prepared)
}

fn set_mtime(path: &Path, mtime: SystemTime) {
    let times = fs::FileTimes::new().set_modified(mtime);
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_times(times);
    }
}

fn copy_file(source: &Path, target: &Path, source_mtime: SystemTime) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, target)?;
    set_mtime(target, source_mtime);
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
                if target_meta.file_type().is_symlink() || !target_meta.is_dir() {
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
    profiles: &[PathBuf],
    proc: &Path,
    newest_wins: bool,
) -> Result<(usize, usize)> {
    let mut copied = 0;
    let mut overwritten = 0;
    for source_profile in profiles {
        let source = source_profile.join("xaero/world-map");
        if !source.is_dir() {
            continue;
        }
        for target_profile in profiles {
            if target_profile == source_profile {
                continue;
            }
            let target = target_profile.join("xaero/world-map");
            if !target.is_dir() {
                fs::create_dir_all(&target)?;
            }
            if minecraft_running(&source_profile.parent().unwrap().to_path_buf(), proc)? {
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
