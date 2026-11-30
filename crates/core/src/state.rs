//! Small JSON files in the app folder where providers keep state across restarts
//! (`<name>.json`, next to `config.toml`).

use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::config;

fn path(name: &str) -> PathBuf {
    config::app_dir().join(format!("{name}.json"))
}

/// The saved value, or `T::default()` if the file is missing or unreadable.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(path(name))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save<T: Serialize>(name: &str, value: &T) -> std::io::Result<()> {
    let path = path(name);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(value).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}
