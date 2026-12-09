use log::{debug, warn};
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

// Add instance directory names here; Xaero is synchronized separately.
pub const SHARED_FOLDERS: &[&str] = &["saves", "schematics", "screenshots"];

pub fn link_shared_folders(profiles: &[PathBuf], shared: &Path) -> io::Result<usize> {
    for folder in SHARED_FOLDERS {
        fs::create_dir_all(shared.join(folder))?;
    }
    let mut linked = 0;
    for profile in profiles {
        for folder in SHARED_FOLDERS {
            let path = profile.join(folder);
            let source = shared.join(folder);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    if fs::read_link(&path)? != source {
                        let staging = profile.join(format!(".{folder}.modrinth-sync-tmp"));
                        if fs::symlink_metadata(&staging).is_ok() {
                            return Err(io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                format!("existing link staging path: {}", staging.display()),
                            ));
                        }
                        symlink(&source, &staging)?;
                        if let Err(error) = fs::rename(&staging, &path) {
                            let _ = fs::remove_file(&staging);
                            return Err(error);
                        }
                        linked += 1;
                        debug!("Updated link: {} -> {}", path.display(), source.display());
                    }
                }
                Ok(meta) if meta.is_dir() => {
                    if fs::remove_dir(&path).is_err() {
                        warn!("Merge existing contents before sharing: {}", path.display());
                    } else {
                        symlink(&source, &path)?;
                        linked += 1;
                        debug!("Linked: {} -> {}", path.display(), source.display());
                    }
                }
                Ok(_) => warn!("Skipping existing file: {}", path.display()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    symlink(&source, &path)?;
                    linked += 1;
                    debug!("Linked: {} -> {}", path.display(), source.display());
                }
                Err(error) => return Err(error),
            }
        }
    }
    Ok(linked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_populated_directories_and_old_symlink_targets() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let shared = dir.path().join("shared");
        let profile = dir.path().join("profile");
        fs::create_dir(&profile)?;
        fs::create_dir(profile.join("schematics"))?;
        fs::write(profile.join("schematics/existing.litematic"), "keep")?;
        let old = dir.path().join("old-screenshots");
        fs::create_dir(&old)?;
        symlink(&old, profile.join("screenshots"))?;
        assert_eq!(link_shared_folders(&[profile.clone()], &shared)?, 2);
        assert_eq!(link_shared_folders(&[profile.clone()], &shared)?, 0);
        assert_eq!(fs::read_link(profile.join("saves"))?, shared.join("saves"));
        assert_eq!(
            fs::read_link(profile.join("screenshots"))?,
            shared.join("screenshots")
        );
        assert_eq!(
            fs::read_to_string(profile.join("schematics/existing.litematic"))?,
            "keep"
        );
        assert!(old.is_dir());
        Ok(())
    }
}
