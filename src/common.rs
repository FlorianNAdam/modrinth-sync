use crate::config::Instances;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn checked_path(root: &Path, relative: &str) -> io::Result<std::path::PathBuf> {
    let mut path = root.to_path_buf();
    for part in Path::new(relative).components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err(io::Error::other("expected a relative data path"));
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_symlink() => {
                return Err(io::Error::other(format!(
                    "unexpected symlink: {}",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(path)
}

pub fn minecraft_running(instances: &Instances, proc: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(proc)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let process = entry.path();
        if fs::read_to_string(process.join("comm")).is_ok_and(|name| name.trim() == "java")
            && fs::read_link(process.join("cwd"))
                .is_ok_and(|cwd| instances.values().any(|path| cwd.starts_with(path)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    atomic_file(path, |file| file.write_all(contents.as_bytes()))
}

pub fn copy_atomic(source: &Path, target: &Path, mtime: SystemTime) -> io::Result<()> {
    atomic_file(target, |file| {
        io::copy(&mut File::open(source)?, file)?;
        file.set_times(fs::FileTimes::new().set_modified(mtime))
    })
}

fn atomic_file(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no parent"))?;
    fs::create_dir_all(parent)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let temp = parent.join(format!(".xaero-sync-{}-{nonce}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        write(&mut file)?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
