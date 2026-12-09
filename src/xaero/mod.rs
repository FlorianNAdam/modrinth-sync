mod waypoints;
mod world_map;

#[cfg(test)]
pub use waypoints::merge_waypoints;
pub use waypoints::sync_waypoints;
pub use world_map::{prepare_xaero, sync_world_map};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{MetadataExt, symlink};

    const HEADER: &str = "#\n#waypoint:name:initials:x:y:z:color:disabled:type:set:rotate_on_tp:tp_yaw:visibility_type:destination\n#\n";

    fn waypoint(name: &str, x: i32) -> String {
        format!("waypoint:{name}:A:{x}:64:0:1:false:0:default:false:0:0:false\n")
    }

    #[test]
    fn merges_additions_and_deletions() -> crate::Result<()> {
        let a = format!("{HEADER}{}", waypoint("first", 1));
        let b = format!("{HEADER}{}", waypoint("second", 2));
        let merged = merge_waypoints("", &[a.clone(), b.clone()])?;
        assert!(merged.contains(&waypoint("first", 1)));
        assert!(merged.contains(&waypoint("second", 2)));
        assert_eq!(merge_waypoints(&a, &[HEADER.into(), a.clone()])?, HEADER);
        Ok(())
    }

    #[test]
    fn conflicting_edits_leave_base_unchanged() -> crate::Result<()> {
        let original = format!("{HEADER}{}", waypoint("first", 1));
        let a = format!("{HEADER}{}", waypoint("first", 2));
        let b = format!("{HEADER}{}", waypoint("first", 3));
        assert!(merge_waypoints(&original, &[a, b]).is_err());
        assert!(merge_waypoints(&original, &[HEADER.into(), original.clone()])?.contains(HEADER));
        Ok(())
    }

    #[test]
    fn sync_reads_existing_python_state_and_reports_conflict() -> crate::Result<()> {
        let dir = tempfile::tempdir()?;
        let shared = dir.path().join("minecraft-shared");
        fs::create_dir(&shared)?;
        let profiles = [
            dir.path().join("profiles/v2"),
            dir.path().join("profiles/v3"),
        ];
        let relative = "server/dim%0/waypoints.txt";
        let original = format!("{HEADER}{}", waypoint("first", 1));
        let state = serde_json::json!({"version": 1, "files": {(relative): original},
            "seen": {"v2": [relative], "v3": [relative]}});
        fs::write(
            shared.join("xaero-sync-state.json"),
            serde_json::to_string_pretty(&state)?,
        )?;
        for (profile, x) in profiles.iter().zip([2, 3]) {
            let file = profile.join("xaero/minimap").join(relative);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, format!("{HEADER}{}", waypoint("first", x)))?;
        }
        fs::create_dir(dir.path().join("empty-proc"))?;
        assert!(sync_waypoints(
            &profiles,
            &shared,
            &dir.path().join("empty-proc"),
            false
        )?);
        assert!(
            fs::read_to_string(profiles[0].join("xaero/minimap").join(relative))?
                .contains(&waypoint("first", 2))
        );
        assert!(
            fs::read_to_string(profiles[1].join("xaero/minimap").join(relative))?
                .contains(&waypoint("first", 3))
        );
        Ok(())
    }

    #[test]
    fn newest_wins_resolves_waypoint_conflict() -> crate::Result<()> {
        let dir = tempfile::tempdir()?;
        let shared = dir.path().join("minecraft-shared");
        fs::create_dir(&shared)?;
        let profiles = [
            dir.path().join("profiles/v2"),
            dir.path().join("profiles/v3"),
        ];
        let relative = "server/dim%0/waypoints.txt";
        let original = format!("{HEADER}{}", waypoint("first", 1));
        let state = serde_json::json!({"version": 1, "files": {(relative): original}, "seen": {"v2": [relative], "v3": [relative]}});
        fs::write(
            shared.join("xaero-sync-state.json"),
            serde_json::to_string_pretty(&state)?,
        )?;
        for (profile, x) in profiles.iter().zip([2, 3]) {
            let file = profile.join("xaero/minimap").join(relative);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(&file, format!("{HEADER}{}", waypoint("first", x)))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(
            profiles[1].join("xaero/minimap").join(relative),
            format!("{HEADER}{}", waypoint("first", 3)),
        )?;
        fs::create_dir(dir.path().join("empty-proc"))?;
        assert!(!sync_waypoints(
            &profiles,
            &shared,
            &dir.path().join("empty-proc"),
            true
        )?);
        let merged = fs::read_to_string(profiles[0].join("xaero/minimap").join(relative))?;
        assert!(merged.contains(&waypoint("first", 3)));
        Ok(())
    }

    #[test]
    fn merges_world_map_only_for_missing_regions() -> crate::Result<()> {
        let dir = tempfile::tempdir()?;
        let proc = dir.path().join("proc");
        fs::create_dir_all(&proc)?;
        let shared = dir.path().join("shared");
        fs::create_dir_all(&shared)?;
        let a = dir.path().join("ModrinthApp/profiles/a");
        let b = dir.path().join("ModrinthApp/profiles/b");
        fs::create_dir_all(a.join("xaero/world-map/world/null/cache_1"))?;
        fs::create_dir_all(b.join("xaero/world-map/world/null/cache_1"))?;
        fs::write(a.join("xaero/world-map/world/null/.lock"), "lock")?;
        fs::write(a.join("xaero/world-map/world/null/cache_1/0_0.xwmc"), "a")?;
        fs::write(b.join("xaero/world-map/world/null/cache_1/1_0.xwmc"), "b")?;
        fs::write(a.join("xaero/world-map/world/null/cache_1/2_0.xwmc"), "old")?;
        fs::write(b.join("xaero/world-map/world/null/cache_1/2_0.xwmc"), "new")?;
        let (copied, overwritten) = sync_world_map(&[a.clone(), b.clone()], &proc, false)?;
        assert_eq!(copied, 2);
        assert_eq!(overwritten, 0);
        assert_eq!(
            fs::read_to_string(a.join("xaero/world-map/world/null/cache_1/1_0.xwmc"))?,
            "b"
        );
        assert_eq!(
            fs::read_to_string(b.join("xaero/world-map/world/null/cache_1/0_0.xwmc"))?,
            "a"
        );
        assert_eq!(
            fs::read_to_string(a.join("xaero/world-map/world/null/cache_1/2_0.xwmc"))?,
            "old"
        );
        assert_eq!(
            fs::read_to_string(b.join("xaero/world-map/world/null/cache_1/2_0.xwmc"))?,
            "new"
        );
        assert!(!b.join("xaero/world-map/world/null/.lock").exists());
        Ok(())
    }

    #[test]
    fn newest_wins_overwrites_newer_map_region() -> crate::Result<()> {
        let dir = tempfile::tempdir()?;
        let proc = dir.path().join("proc");
        fs::create_dir_all(&proc)?;
        let a = dir.path().join("ModrinthApp/profiles/a");
        let b = dir.path().join("ModrinthApp/profiles/b");
        fs::create_dir_all(a.join("xaero/world-map/world/null/cache_1"))?;
        fs::create_dir_all(b.join("xaero/world-map/world/null/cache_1"))?;
        fs::write(a.join("xaero/world-map/world/null/cache_1/2_0.xwmc"), "old")?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(b.join("xaero/world-map/world/null/cache_1/2_0.xwmc"), "new")?;
        let (_copied, overwritten) = sync_world_map(&[a.clone(), b.clone()], &proc, true)?;
        assert!(overwritten >= 1);
        assert_eq!(
            fs::read_to_string(a.join("xaero/world-map/world/null/cache_1/2_0.xwmc"))?,
            "new"
        );
        Ok(())
    }

    #[test]
    fn separates_map_locks_for_instances() -> crate::Result<()> {
        let dir = tempfile::tempdir()?;
        let shared = dir.path().join("shared");
        let seed = shared.join("xaero");
        fs::create_dir_all(seed.join("world-map/world/null"))?;
        fs::write(seed.join("world-map/world/null/.lock"), "")?;
        let profiles = [
            dir.path().join("profiles/v2"),
            dir.path().join("profiles/v3"),
        ];
        let proc = dir.path().join("proc");
        fs::create_dir(&proc)?;
        for profile in &profiles {
            fs::create_dir_all(profile)?;
            symlink(&seed, profile.join("xaero"))?;
        }
        assert_eq!(prepare_xaero(&profiles, &shared, &proc)?.len(), 2);
        assert!(fs::symlink_metadata(profiles[0].join("xaero"))?.is_dir());
        assert_ne!(
            fs::metadata(profiles[0].join("xaero/world-map/world/null/.lock"))?.ino(),
            fs::metadata(profiles[1].join("xaero/world-map/world/null/.lock"))?.ino()
        );
        Ok(())
    }
}
