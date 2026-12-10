use crate::{
    Result,
    common::minecraft_running,
    config::{Config, ConflictPolicy, Instances},
    xaero,
};
use log::{info, warn};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

// Reject linked Xaero roots before either engine walks or writes them. Individual
// entries are checked by the engines as well.
fn private_data(path: &Path) -> Result<()> {
    for relative in ["xaero", "xaero/minimap", "xaero/world-map"] {
        let path = path.join(relative);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(
                    format!("expected a private Xaero directory: {}", path.display()).into(),
                );
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub fn run(config: &Config, proc: &Path) -> Result<()> {
    config.validate()?;
    // Resolve only configured members. Missing paths are normal while nixrinth
    // is creating/replacing instances; never recreate a missing instance here.
    let mut groups = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::new();
    for (name, group) in &config.groups {
        let mut instances = Instances::new();
        for id in &group.instances {
            let Some(path) = config.instances.get(id) else {
                warn!("Group {name}: instance {id} has no resolved path; skipping it");
                continue;
            };
            let path = match fs::canonicalize(path) {
                Ok(path) => path,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    info!("Group {name}: instance {id} is not present yet; skipping it");
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            if !path.is_dir() {
                return Err(format!("instance {id} is not a directory").into());
            }
            if paths
                .iter()
                .any(|other| path.starts_with(other) || other.starts_with(&path))
            {
                return Err(format!(
                    "instance {id}: instance paths must not overlap or alias each other"
                )
                .into());
            }
            paths.push(path.clone());
            instances.insert(id.clone(), path);
        }
        groups.push((name, group, instances));
    }
    fs::create_dir_all(&config.state_directory)?;
    let state_directory = fs::canonicalize(&config.state_directory)?;
    if paths
        .iter()
        .any(|path| state_directory.starts_with(path) || path.starts_with(&state_directory))
    {
        return Err("state_directory must be separate from instance directories".into());
    }
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(state_directory.join(".xaero-sync.lock"))?;
    lock.lock()?;
    let mut failures = Vec::new();
    for (name, group, instances) in groups {
        let result = (|| -> Result<()> {
            if instances.is_empty() || (!group.waypoints.enable && !group.world_map.enable) {
                return Ok(());
            }
            if minecraft_running(&instances, proc)? {
                info!("Group {name}: skipped; Minecraft is running");
                return Ok(());
            }
            for path in instances.values() {
                private_data(path)?;
            }
            let state = crate::common::checked_path(&state_directory, name)?;
            fs::create_dir_all(&state)?;
            if group.world_map.enable {
                let (copied, overwritten) = xaero::sync_world_map(
                    &instances,
                    proc,
                    group.world_map.conflict_policy == ConflictPolicy::NewestWins,
                )?;
                info!("Group {name}: map files copied: {copied}, overwritten: {overwritten}");
            }
            if group.waypoints.enable
                && xaero::sync_waypoints(
                    &instances,
                    &state,
                    proc,
                    group.waypoints.conflict_policy == ConflictPolicy::NewestWins,
                )?
            {
                return Err("waypoint conflicts need manual resolution".into());
            }
            Ok(())
        })();
        if let Err(error) = result {
            failures.push(format!("group {name}: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    const RELATIVE: &str = "server/dim%0/waypoints.txt";

    fn waypoint(name: &str, x: i32) -> String {
        format!(
            "#waypoint:name:initials:x:y:z:color:disabled:type:set:rotate_on_tp:tp_yaw:visibility_type:destination\nwaypoint:{name}:A:{x}:64:0:1:false:0:default:false:0:0:false\n"
        )
    }

    fn write_waypoint(path: &Path, text: &str) -> Result<()> {
        let file = path.join("xaero/minimap").join(RELATIVE);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, text)?;
        Ok(())
    }

    fn read_waypoint(path: &Path) -> Result<String> {
        Ok(fs::read_to_string(
            path.join("xaero/minimap").join(RELATIVE),
        )?)
    }

    fn setup(root: &Path) -> Result<(Config, PathBuf)> {
        let proc = root.join("proc");
        fs::create_dir(&proc)?;
        let config = serde_json::from_value(json!({
            "state_directory": root.join("state"),
            "instances": {
                "a": root.join("launcher-one/same-name"),
                "b": root.join("launcher-two/same-name"),
                "c": root.join("other-pack")
            },
            "groups": {
                "main": {"instances": ["a", "b"]},
                "other": {"instances": ["c"]}
            }
        }))?;
        Ok((config, proc))
    }

    #[test]
    fn isolates_groups_and_tracks_stable_ids_with_equal_basenames() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (config, proc) = setup(dir.path())?;
        write_waypoint(&config.instances["a"], &waypoint("first", 1))?;
        write_waypoint(&config.instances["b"], &waypoint("second", 2))?;
        write_waypoint(&config.instances["c"], &waypoint("private", 3))?;
        run(&config, &proc)?;
        for id in ["a", "b"] {
            let text = read_waypoint(&config.instances[id])?;
            assert!(text.contains("waypoint:first:"));
            assert!(text.contains("waypoint:second:"));
            assert!(!text.contains("waypoint:private:"));
            assert!(!config.instances[id].join("saves").exists());
        }
        assert_eq!(
            read_waypoint(&config.instances["c"])?,
            waypoint("private", 3)
        );
        // Removing an entry in one instance propagates the deletion, even though
        // both instance directories have the same basename.
        write_waypoint(&config.instances["b"], &waypoint("first", 1))?;
        run(&config, &proc)?;
        assert_eq!(read_waypoint(&config.instances["a"])?, waypoint("first", 1));
        let state: serde_json::Value = serde_json::from_slice(&fs::read(
            config.state_directory.join("main/xaero-sync-state.json"),
        )?)?;
        assert!(state["seen"].get("a").is_some());
        assert!(state["seen"].get("b").is_some());
        Ok(())
    }

    #[test]
    fn missing_and_replaced_instances_receive_base_without_erasing_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut config, proc) = setup(dir.path())?;
        write_waypoint(&config.instances["a"], &waypoint("first", 1))?;
        run(&config, &proc)?;
        assert!(!config.instances["b"].exists());
        fs::create_dir_all(&config.instances["b"])?;
        run(&config, &proc)?;
        assert_eq!(read_waypoint(&config.instances["b"])?, waypoint("first", 1));
        let old = config.instances.remove("b").unwrap();
        let new = dir.path().join("replacement");
        fs::create_dir(&new)?;
        config.instances.insert("b".into(), new.clone());
        run(&config, &proc)?;
        assert_eq!(read_waypoint(&new)?, waypoint("first", 1));
        assert_eq!(read_waypoint(&old)?, waypoint("first", 1));
        config.instances.remove("b");
        run(&config, &proc)?;
        assert_eq!(read_waypoint(&config.instances["a"])?, waypoint("first", 1));
        Ok(())
    }

    #[test]
    fn skips_busy_groups_across_different_parent_directories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (config, proc) = setup(dir.path())?;
        write_waypoint(&config.instances["a"], &waypoint("first", 1))?;
        write_waypoint(&config.instances["b"], &waypoint("second", 2))?;
        write_waypoint(&config.instances["c"], &waypoint("private", 3))?;
        let process = proc.join("100");
        fs::create_dir(&process)?;
        fs::write(process.join("comm"), "java\n")?;
        symlink(&config.instances["b"], process.join("cwd"))?;
        run(&config, &proc)?;
        assert_eq!(read_waypoint(&config.instances["a"])?, waypoint("first", 1));
        assert!(
            !config
                .state_directory
                .join("main/xaero-sync-state.json")
                .exists()
        );
        assert!(
            config
                .state_directory
                .join("other/xaero-sync-state.json")
                .is_file()
        );
        fs::remove_file(process.join("cwd"))?;
        run(&config, &proc)?;
        assert!(read_waypoint(&config.instances["a"])?.contains("waypoint:second:"));
        Ok(())
    }

    #[test]
    fn conflicts_do_not_block_other_groups_or_advance_conflicted_base() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (config, proc) = setup(dir.path())?;
        write_waypoint(&config.instances["a"], &waypoint("first", 1))?;
        fs::create_dir_all(&config.instances["b"])?;
        run(&config, &proc)?;
        let state_path = config.state_directory.join("main/xaero-sync-state.json");
        let before = fs::read(&state_path)?;
        write_waypoint(&config.instances["a"], &waypoint("first", 2))?;
        write_waypoint(&config.instances["b"], &waypoint("first", 3))?;
        write_waypoint(&config.instances["c"], &waypoint("private", 3))?;
        assert!(run(&config, &proc).is_err());
        assert_eq!(fs::read(&state_path)?, before);
        assert_eq!(read_waypoint(&config.instances["a"])?, waypoint("first", 2));
        assert_eq!(read_waypoint(&config.instances["b"])?, waypoint("first", 3));
        assert!(
            config
                .state_directory
                .join("other/xaero-sync-state.json")
                .is_file()
        );
        Ok(())
    }

    #[test]
    fn rejects_shared_roots_aliases_and_repeated_members() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut config, proc) = setup(dir.path())?;
        let source = dir.path().join("shared-xaero");
        fs::create_dir(&source)?;
        fs::create_dir_all(&config.instances["a"])?;
        symlink(&source, config.instances["a"].join("xaero"))?;
        assert!(run(&config, &proc).is_err());
        assert!(fs::read_dir(&source)?.next().is_none());
        fs::remove_file(config.instances["a"].join("xaero"))?;
        let alias = dir.path().join("alias");
        symlink(&config.instances["a"], &alias)?;
        config.instances.insert("b".into(), alias);
        assert!(run(&config, &proc).is_err());
        config
            .groups
            .get_mut("other")
            .unwrap()
            .instances
            .push("a".into());
        assert!(config.validate().is_err());
        Ok(())
    }
}
