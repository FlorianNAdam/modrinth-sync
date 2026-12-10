use crate::Result;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

pub type Instances = BTreeMap<String, PathBuf>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub state_directory: PathBuf,
    #[serde(default)]
    pub instances: Instances,
    pub groups: BTreeMap<String, Group>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub instances: Vec<String>,
    #[serde(default)]
    pub waypoints: SyncOptions,
    #[serde(default)]
    pub world_map: SyncOptions,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    #[default]
    Preserve,
    NewestWins,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SyncOptions {
    pub enable: bool,
    pub conflict_policy: ConflictPolicy,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            enable: true,
            conflict_policy: ConflictPolicy::Preserve,
        }
    }
}

pub fn identifier(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/')
}

pub fn absolute_path(path: &Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        if !absolute_path(&self.state_directory) {
            return Err(
                "state_directory must be an absolute path without . or .. components".into(),
            );
        }
        for (id, path) in &self.instances {
            if !identifier(id) || !absolute_path(path) {
                return Err(format!(
                    "instance {id:?}: expected a single-component ID and absolute path"
                )
                .into());
            }
        }
        let mut members = BTreeSet::new();
        for (name, group) in &self.groups {
            if !identifier(name) {
                return Err(format!("invalid group name: {name:?}").into());
            }
            for id in &group.instances {
                if !identifier(id) || !members.insert(id) {
                    return Err(format!("group {name}: invalid or repeated instance ID {id:?}; an instance may belong to only one group").into());
                }
            }
        }
        Ok(())
    }
}
