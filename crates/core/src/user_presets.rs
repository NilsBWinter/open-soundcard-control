//! Equalizer presets the user saved, kept in a JSON file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Error, Result};

/// The longest name accepted, in characters.
pub const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    /// In dB; `None` when the card has no preamp.
    #[serde(default)]
    pub preamp: Option<f64>,
    /// Gain per band in dB, lowest frequency first.
    pub bands: Vec<f64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    equalizer: Vec<UserPreset>,
}

/// The presets and the file they live in. Without a file nothing is kept.
#[derive(Debug, Default)]
pub struct Store {
    path: Option<PathBuf>,
    presets: Vec<UserPreset>,
}

impl Store {
    /// Reads the file; a missing file is an empty store. A file that cannot
    /// be read is set aside as `*.broken`, so saving never overwrites it.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let presets = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(file) => file.equalizer,
                Err(_) => {
                    let _ = std::fs::rename(&path, path.with_extension("json.broken"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self {
            path: Some(path),
            presets,
        }
    }

    pub fn presets(&self) -> &[UserPreset] {
        &self.presets
    }

    /// Adds the preset, or replaces the one with the same name.
    pub fn put(&mut self, preset: UserPreset) -> Result<()> {
        let mut presets = self.presets.clone();
        match presets.iter_mut().find(|p| p.name == preset.name) {
            Some(old) => *old = preset,
            None => presets.push(preset),
        }
        self.write(presets)
    }

    pub fn remove(&mut self, name: &str) -> Result<()> {
        let mut presets = self.presets.clone();
        let before = presets.len();
        presets.retain(|p| p.name != name);
        if presets.len() == before {
            return Err(Error::NoSuchPreset(name.into()));
        }
        self.write(presets)
    }

    /// Saves first and keeps the change only if that worked.
    fn write(&mut self, presets: Vec<UserPreset>) -> Result<()> {
        if let Some(path) = &self.path {
            save(path, &presets).map_err(|error| Error::Storage(error.to_string()))?;
        }
        self.presets = presets;
        Ok(())
    }
}

/// Writes a temporary file and renames it, so a crash leaves the old file.
fn save(path: &Path, presets: &[UserPreset]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = File {
        version: 1,
        equalizer: presets.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    let temporary = path.with_extension("json.new");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// The name as it is stored: trimmed, not empty, not too long.
pub fn clean_name(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(Error::InvalidName(name));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir()
            .join("open-soundcard-control-tests")
            .join(format!("{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn preset(name: &str, gain: f64) -> UserPreset {
        UserPreset {
            name: name.into(),
            preamp: Some(-2.0),
            bands: vec![gain; 10],
        }
    }

    #[test]
    fn presets_survive_a_restart() {
        let path = folder("restart").join("equalizer-presets.json");
        let mut store = Store::load(&path);
        assert!(store.presets().is_empty());
        store.put(preset("Warm", 1.0)).unwrap();
        store.put(preset("Bright", 2.0)).unwrap();
        store.put(preset("Warm", 3.0)).unwrap();
        store.remove("Bright").unwrap();
        assert!(store.remove("Bright").is_err());

        assert_eq!(Store::load(&path).presets(), [preset("Warm", 3.0)]);
    }

    #[test]
    fn a_broken_file_is_set_aside_not_overwritten() {
        let folder = folder("broken");
        let path = folder.join("equalizer-presets.json");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&path, "{ not json").unwrap();

        let mut store = Store::load(&path);
        assert!(store.presets().is_empty());
        store.put(preset("New", 0.0)).unwrap();
        assert_eq!(
            std::fs::read_to_string(path.with_extension("json.broken")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(clean_name("  My   preset ").unwrap(), "My preset");
        assert!(clean_name("   ").is_err());
        assert!(clean_name(&"x".repeat(MAX_NAME + 1)).is_err());
    }
}
