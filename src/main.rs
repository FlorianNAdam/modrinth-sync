mod common;
mod config;
mod sync;
mod xaero;

use config::{Config, Instances};
use log::error;
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut config_path = None;
    let mut instances_path = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--config") => {
                config_path = Some(PathBuf::from(
                    args.next().ok_or("--config requires a path")?,
                ))
            }
            Some("--instances") => {
                instances_path = Some(PathBuf::from(
                    args.next().ok_or("--instances requires a path")?,
                ))
            }
            Some("-h" | "--help") => {
                println!(
                    "Usage: xaero-sync --config PATH [--instances PATH]\n\
                    --instances replaces configured instance paths with a JSON ID-to-path registry.\n\
                    Use RUST_LOG=debug for per-file messages (default: info)."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {}", arg.to_string_lossy()).into()),
        }
    }
    let path = config_path.ok_or("--config is required (see --help)")?;
    let mut config: Config = serde_json::from_slice(&fs::read(path)?)?;
    if let Some(path) = instances_path {
        config.instances = serde_json::from_slice::<Instances>(&fs::read(path)?)?;
    }
    sync::run(&config, Path::new("/proc"))
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if let Err(error) = run() {
        error!("{error}");
        std::process::exit(1);
    }
}
