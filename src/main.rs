mod common;
mod sharing;
mod xaero;

use log::{debug, error, info};
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Default)]
struct Options {
    no_shared_folders: bool,
    xaero_waypoints_newest_wins: bool,
    xaero_world_map_newest_wins: bool,
}

fn run_with(data_home: &Path, options: &Options, proc: &Path) -> Result<()> {
    let root = data_home.join("ModrinthApp");
    let shared = data_home.join("minecraft-shared");
    let profiles_dir = root.join("profiles");
    if !profiles_dir.is_dir() {
        info!("No Modrinth profiles directory yet");
        return Ok(());
    }
    let mut profiles = fs::read_dir(&profiles_dir)?
        .map(|entry| -> Result<_> {
            let entry = entry?;
            Ok((entry.path(), entry.file_type()?))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(path, kind)| (kind.is_dir() && !kind.is_symlink()).then_some(path))
        .collect::<Vec<_>>();
    profiles.sort();
    if profiles.is_empty() {
        info!("No Modrinth profiles found");
        return Ok(());
    }
    fs::create_dir_all(&shared)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .open(shared.join(".modrinth-sync.lock"))?;
    lock.lock()?;
    if !options.no_shared_folders {
        let linked = sharing::link_shared_folders(&profiles, &shared)?;
        info!("Shared folders: {linked} links created or updated");
    }
    if common::minecraft_running(&profiles_dir, proc)? {
        info!("Xaero: skipped; a Modrinth Minecraft instance is running");
        return Ok(());
    }
    for name in xaero::prepare_xaero(&profiles, &shared, proc)? {
        info!("Prepared private Xaero data: {name}");
    }
    let (copied, overwritten) =
        xaero::sync_world_map(&profiles, proc, options.xaero_world_map_newest_wins)?;
    if copied > 0 || overwritten > 0 {
        info!(
            "Xaero world map: {copied} new region files copied, {overwritten} overwritten (newest-wins)"
        );
    } else {
        debug!("Xaero world map: no new region files");
    }
    if xaero::sync_waypoints(
        &profiles,
        &shared,
        proc,
        options.xaero_waypoints_newest_wins,
    )? {
        return Err("Xaero waypoint conflicts need manual resolution".into());
    }
    debug!("Synchronization complete");
    Ok(())
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut data_home: Option<PathBuf> = None;
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data-home") => {
                data_home = Some(PathBuf::from(
                    args.next().ok_or("--data-home requires a path")?,
                ))
            }
            Some("--xaero-waypoints-newest-wins") => options.xaero_waypoints_newest_wins = true,
            Some("--no-shared-folders") => options.no_shared_folders = true,
            Some("--xaero-world-map-newest-wins") => options.xaero_world_map_newest_wins = true,
            Some("--xaero-newest-wins") => {
                options.xaero_waypoints_newest_wins = true;
                options.xaero_world_map_newest_wins = true;
            }
            Some("-h" | "--help") => {
                println!(
                    "Usage: modrinth-sync [--data-home PATH] [--no-shared-folders] [--xaero-waypoints-newest-wins] [--xaero-world-map-newest-wins] [--xaero-newest-wins]\n\
                         Use RUST_LOG=debug for per-file messages (default: info)."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {}", arg.to_string_lossy()).into()),
        }
    }
    let data_home =
        if let Some(path) = data_home.or_else(|| env::var_os("XDG_DATA_HOME").map(PathBuf::from)) {
            path
        } else {
            PathBuf::from(env::var_os("HOME").ok_or("HOME and XDG_DATA_HOME are unset")?)
                .join(".local/share")
        };
    run_with(&data_home, &options, Path::new("/proc"))
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if let Err(error) = run() {
        error!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn disabling_shared_folders_preserves_links_and_still_synchronizes_xaero() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = dir.path().join("ModrinthApp/profiles/v2");
        fs::create_dir_all(&profile)?;
        let custom = dir.path().join("nixrinth/shared/vanilla/saves");
        fs::create_dir_all(&custom)?;
        fs::write(custom.join("world"), "keep")?;
        symlink(&custom, profile.join("saves"))?;
        fs::create_dir(profile.join("schematics"))?;
        let proc = dir.path().join("empty-proc");
        fs::create_dir(&proc)?;
        let options = Options {
            no_shared_folders: true,
            ..Options::default()
        };
        for _ in 0..2 {
            run_with(dir.path(), &options, &proc)?;
            assert_eq!(fs::read_link(profile.join("saves"))?, custom);
            assert_eq!(fs::read_to_string(custom.join("world"))?, "keep");
            assert!(fs::symlink_metadata(profile.join("schematics"))?.is_dir());
            assert!(fs::symlink_metadata(profile.join("screenshots")).is_err());
            for folder in sharing::SHARED_FOLDERS {
                assert!(!dir.path().join("minecraft-shared").join(folder).exists());
            }
            assert!(profile.join("xaero").is_dir());
            assert!(
                dir.path()
                    .join("minecraft-shared/xaero-sync-state.json")
                    .is_file()
            );
        }
        Ok(())
    }

    #[test]
    fn links_folders_but_skips_xaero_while_minecraft_runs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = dir.path().join("ModrinthApp/profiles/v2");
        fs::create_dir_all(&profile)?;
        let proc = dir.path().join("proc/100");
        fs::create_dir_all(&proc)?;
        fs::write(proc.join("comm"), "java\n")?;
        symlink(&profile, proc.join("cwd"))?;
        run_with(dir.path(), &Options::default(), proc.parent().unwrap())?;
        assert_eq!(
            fs::read_link(profile.join("saves"))?,
            dir.path().join("minecraft-shared/saves")
        );
        assert!(!profile.join("xaero").exists());
        assert!(
            !dir.path()
                .join("minecraft-shared/xaero-sync-state.json")
                .exists()
        );
        fs::remove_file(proc.join("cwd"))?;
        run_with(dir.path(), &Options::default(), proc.parent().unwrap())?;
        assert!(profile.join("xaero").is_dir());
        assert!(
            dir.path()
                .join("minecraft-shared/xaero-sync-state.json")
                .exists()
        );
        Ok(())
    }
}
