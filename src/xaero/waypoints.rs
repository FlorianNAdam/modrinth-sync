use crate::Result;
use crate::common::{minecraft_running, write_atomic};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const STATE_VERSION: u32 = 1;

#[derive(Default, Deserialize, Serialize)]
struct SyncState {
    version: u32,
    files: BTreeMap<String, String>,
    seen: BTreeMap<String, Vec<String>>,
}

type Key = (String, String, String, Vec<String>);

fn parse_waypoints(text: &str) -> Result<(Vec<String>, BTreeMap<Key, String>)> {
    let mut header = Vec::new();
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        if !line.starts_with("waypoint:") {
            header.push(line.to_string());
            continue;
        }
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 10
            || !matches!(fields[7], "true" | "false")
            || fields[8].parse::<u32>().is_err()
        {
            return Err(format!("unrecognized waypoint entry: {line}").into());
        }
        let coords = if matches!(fields[8], "1" | "2") {
            fields[3..6]
                .iter()
                .map(|value| (*value).to_string())
                .collect()
        } else {
            Vec::new()
        };
        let key = (fields[9].into(), fields[1].into(), fields[8].into(), coords);
        if entries.insert(key.clone(), line.to_string()).is_some() {
            return Err(format!("duplicate waypoint identity: {key:?}").into());
        }
    }
    Ok((header, entries))
}

pub fn merge_waypoints(base: &str, copies: &[String]) -> Result<String> {
    let (base_header, base_entries) = parse_waypoints(base)?;
    let parsed = copies
        .iter()
        .map(|text| parse_waypoints(text))
        .collect::<Result<Vec<_>>>()?;
    let headers: Vec<_> = parsed
        .iter()
        .map(|(header, _)| header)
        .filter(|header| !header.is_empty())
        .collect();
    let changes: BTreeSet<_> = headers
        .iter()
        .filter(|header| header.as_slice() != base_header)
        .copied()
        .collect();
    if changes.len() > 1 {
        return Err("conflicting waypoint file headers".into());
    }
    let header = changes.first().copied().unwrap_or_else(|| {
        if base_header.is_empty() {
            headers.first().copied().unwrap_or(&base_header)
        } else {
            &base_header
        }
    });
    let mut keys: BTreeSet<Key> = base_entries.keys().cloned().collect();
    for (_, entries) in &parsed {
        keys.extend(entries.keys().cloned());
    }
    let mut result = header.clone();
    for key in keys {
        let original = base_entries.get(&key);
        let edits: BTreeSet<Option<&String>> = parsed
            .iter()
            .map(|(_, entries)| entries.get(&key))
            .filter(|value| value != &original)
            .collect();
        if edits.len() > 1 {
            return Err(format!("conflicting waypoint edits: {key:?}").into());
        }
        if let Some(value) = edits.first().copied().unwrap_or(original) {
            result.push(value.clone());
        }
    }
    Ok(if result.is_empty() {
        String::new()
    } else {
        format!("{}\n", result.join("\n"))
    })
}

fn waypoint_files(profile: &Path) -> Result<BTreeSet<String>> {
    let folder = profile.join("xaero/minimap");
    let mut result = BTreeSet::new();
    if !folder.is_dir() {
        return Ok(result);
    }
    fn scan(base: &Path, current: &Path, result: &mut BTreeSet<String>) -> Result<()> {
        for entry in fs::read_dir(current)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() {
                return Err(format!("unexpected waypoint symlink: {}", path.display()).into());
            }
            if meta.is_dir() {
                scan(base, &path, result)?;
            } else if meta.is_file()
                && path.extension().is_some_and(|ext| ext == "txt")
                && entry.file_name() != "config.txt"
                && fs::read_to_string(&path)?.contains("#waypoint:")
            {
                result.insert(path.strip_prefix(base)?.to_string_lossy().into_owned());
            }
        }
        Ok(())
    }
    scan(&folder, &folder, &mut result)?;
    Ok(result)
}

pub fn sync_waypoints(
    profiles: &[PathBuf],
    shared: &Path,
    proc: &Path,
    newest_wins: bool,
) -> Result<bool> {
    let state_path = shared.join("xaero-sync-state.json");
    let original_state = match fs::read_to_string(&state_path) {
        Ok(content) => Some(content),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let mut state: SyncState = if let Some(content) = &original_state {
        serde_json::from_str(content)?
    } else {
        SyncState {
            version: STATE_VERSION,
            ..SyncState::default()
        }
    };
    if state.version != STATE_VERSION {
        return Err("unrecognized Xaero sync state version".into());
    }
    let mut names = BTreeMap::new();
    let mut paths: BTreeSet<String> = state.files.keys().cloned().collect();
    for profile in profiles {
        let name = profile.file_name().unwrap().to_string_lossy().into_owned();
        let files = waypoint_files(profile)?;
        paths.extend(files.iter().cloned());
        names.insert(name, files);
    }
    let mut conflicts = Vec::new();
    let mut updated = 0;
    for relative in &paths {
        if !Path::new(relative)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return Err(format!("invalid waypoint path in sync state: {relative}").into());
        }
        let base = state.files.get(relative).cloned().unwrap_or_default();
        let mut copies = Vec::new();
        let mut destinations = Vec::new();
        for profile in profiles {
            let name = profile.file_name().unwrap().to_string_lossy().into_owned();
            let path = profile.join("xaero/minimap").join(relative);
            let present = names[&name].contains(relative);
            let mut text = if present {
                fs::read_to_string(&path)?
            } else {
                String::new()
            };
            if !present
                && !state
                    .seen
                    .get(&name)
                    .is_some_and(|seen| seen.contains(relative))
            {
                text = base.clone();
            }
            copies.push(text);
            destinations.push(path);
        }
        let merged = match merge_waypoints(&base, &copies) {
            Ok(value) => value,
            Err(error) => {
                if newest_wins {
                    let chosen = copies
                        .iter()
                        .zip(profiles.iter())
                        .filter_map(|(text, profile)| {
                            let path = profile.join("xaero/minimap").join(relative);
                            fs::metadata(&path)
                                .and_then(|m| m.modified())
                                .ok()
                                .map(|t| (t, text.clone()))
                        })
                        .max_by_key(|(t, _)| *t)
                        .map(|(_, t)| t)
                        .unwrap_or_else(|| base.clone());
                    warn!("Xaero waypoint conflict (newest-wins): {relative}: {error}");
                    chosen
                } else {
                    conflicts.push(format!("{relative}: {error}"));
                    continue;
                }
            }
        };
        if minecraft_running(profiles[0].parent().unwrap(), proc)? {
            return Err("Minecraft started during synchronization; retry after it closes".into());
        }
        let mut file_updated = false;
        for ((profile, path), current) in profiles.iter().zip(&destinations).zip(&copies) {
            if current != &merged || !path.exists() {
                write_atomic(path, &merged)?;
                updated += 1;
                file_updated = true;
                debug!(
                    "Updated {}: {relative}",
                    profile.file_name().unwrap().to_string_lossy()
                );
            }
        }
        if !file_updated {
            debug!("Unchanged: {relative}");
        }
        state.files.insert(relative.clone(), merged);
        for profile in profiles {
            let name = profile.file_name().unwrap().to_string_lossy().into_owned();
            let seen = state.seen.entry(name).or_default();
            if !seen.contains(relative) {
                seen.push(relative.clone());
                seen.sort();
            }
        }
    }
    let updated_state = format!("{}\n", serde_json::to_string_pretty(&state)?);
    if original_state.as_ref() != Some(&updated_state) {
        write_atomic(&state_path, &updated_state)?;
    }
    for conflict in &conflicts {
        warn!("Xaero conflict (left unchanged): {conflict}");
    }
    info!(
        "Xaero: {} profiles, {} files checked, {} copies updated, {} conflicts",
        profiles.len(),
        paths.len(),
        updated,
        conflicts.len()
    );
    Ok(!conflicts.is_empty())
}
