use serde_json::json;
use std::{fs, path::Path, process::Command};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const WAYPOINT: &str = "#waypoint:name:initials:x:y:z:color:disabled:type:set:rotate_on_tp:tp_yaw:visibility_type:destination\nwaypoint:home:H:1:64:0:1:false:0:default:false:0:0:false\n";
const RELATIVE: &str = "xaero/minimap/server/dim%0/waypoints.txt";

fn write_json(path: &Path, value: serde_json::Value) -> Result<()> {
    fs::write(path, serde_json::to_vec(&value)?)?;
    Ok(())
}

#[test]
fn runtime_registry_replaces_static_paths_and_missing_registry_fails_closed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let a = root.join("runtime-a");
    let b = root.join("runtime-b");
    let stale = root.join("stale-a");
    fs::create_dir_all(a.join(RELATIVE).parent().unwrap())?;
    fs::create_dir(&b)?;
    fs::create_dir(&stale)?;
    fs::write(a.join(RELATIVE), WAYPOINT)?;
    let config = root.join("config.json");
    write_json(
        &config,
        json!({
            "state_directory": root.join("state"),
            "instances": {"a": stale},
            "groups": {"main": {"instances": ["a", "b"], "world_map": {"enable": false}}}
        }),
    )?;
    let registry = root.join("instances.json");
    write_json(&registry, json!({"a": a, "b": b}))?;
    let output = Command::new(env!("CARGO_BIN_EXE_xaero-sync"))
        .arg("--config")
        .arg(&config)
        .arg("--instances")
        .arg(&registry)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(b.join(RELATIVE))?, WAYPOINT);
    assert!(!stale.join("xaero").exists());
    fs::remove_file(&registry)?;
    let output = Command::new(env!("CARGO_BIN_EXE_xaero-sync"))
        .arg("--config")
        .arg(&config)
        .arg("--instances")
        .arg(&registry)
        .output()?;
    assert!(!output.status.success());
    assert!(!stale.join("xaero").exists());
    Ok(())
}

#[test]
fn invalid_configuration_is_rejected_before_creating_state() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config = root.join("config.json");
    for groups in [
        json!({"../escape": {"instances": []}}),
        json!({"main": {"instances": ["a", "a"]}}),
        json!({"main": {"instances": [], "waypoints": {"conflict_policy": "typo"}}}),
        json!({"main": {"instances": [], "world_mapp": {"enable": false}}}),
    ] {
        write_json(
            &config,
            json!({"state_directory": root.join("state"), "groups": groups}),
        )?;
        let output = Command::new(env!("CARGO_BIN_EXE_xaero-sync"))
            .arg("--config")
            .arg(&config)
            .output()?;
        assert!(!output.status.success());
        assert!(!root.join("state").exists());
    }
    Ok(())
}
