//! Named things the user saved (equalizer presets, profiles), kept in a JSON
//! file each.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::model::{Error, Result};

/// The longest name accepted, in characters.
pub const MAX_NAME: usize = 60;

pub trait Named {
    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
}

#[derive(Serialize, Deserialize)]
struct File<T> {
    version: u32,
    // `equalizer`: the first file version of the presets, never released.
    #[serde(alias = "equalizer")]
    items: Vec<T>,
}

/// The items and the file they live in. Without a file nothing is kept.
#[derive(Debug)]
pub struct Store<T> {
    path: Option<PathBuf>,
    items: Vec<T>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            path: None,
            items: Vec::new(),
        }
    }
}

impl<T: Named + Clone + Serialize + DeserializeOwned> Store<T> {
    /// Reads the file; a missing file is an empty store. A file that cannot
    /// be read is set aside as `*.broken`, so saving never overwrites it.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let items = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<File<T>>(&text) {
                Ok(file) => file.items,
                Err(_) => {
                    let _ = std::fs::rename(&path, path.with_extension("json.broken"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self {
            path: Some(path),
            items,
        }
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }

    pub fn get(&self, name: &str) -> Option<&T> {
        self.items.iter().find(|item| item.name() == name)
    }

    /// Adds the item, or replaces the one with the same name.
    pub fn put(&mut self, item: T) -> Result<()> {
        let mut items = self.items.clone();
        match items.iter_mut().find(|i| i.name() == item.name()) {
            Some(old) => *old = item,
            None => items.push(item),
        }
        self.write(items)
    }

    pub fn remove(&mut self, name: &str) -> Result<()> {
        let mut items = self.items.clone();
        let before = items.len();
        items.retain(|i| i.name() != name);
        if items.len() == before {
            return Err(Error::NotFound(name.into()));
        }
        self.write(items)
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<()> {
        let new = clean_name(new)?;
        if new != old && self.get(&new).is_some() {
            return Err(Error::Exists(new));
        }
        let mut items = self.items.clone();
        items
            .iter_mut()
            .find(|i| i.name() == old)
            .ok_or_else(|| Error::NotFound(old.into()))?
            .set_name(new);
        self.write(items)
    }

    /// Saves first and keeps the change only if that worked.
    fn write(&mut self, items: Vec<T>) -> Result<()> {
        if let Some(path) = &self.path {
            save(path, &items).map_err(|error| Error::Storage(error.to_string()))?;
        }
        self.items = items;
        Ok(())
    }
}

/// Writes a temporary file and renames it, so a crash leaves the old file.
fn save<T: Serialize + Clone>(path: &Path, items: &[T]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = File {
        version: 1,
        items: items.to_vec(),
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

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Item {
        name: String,
        value: i64,
    }

    impl Named for Item {
        fn name(&self) -> &str {
            &self.name
        }
        fn set_name(&mut self, name: String) {
            self.name = name;
        }
    }

    fn folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir()
            .join("open-soundcard-control-tests")
            .join(format!("{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn item(name: &str, value: i64) -> Item {
        Item {
            name: name.into(),
            value,
        }
    }

    #[test]
    fn items_survive_a_restart() {
        let path = folder("restart").join("items.json");
        let mut store = Store::load(&path);
        assert!(store.items().is_empty());
        store.put(item("Warm", 1)).unwrap();
        store.put(item("Bright", 2)).unwrap();
        store.put(item("Warm", 3)).unwrap();
        store.remove("Bright").unwrap();
        assert!(store.remove("Bright").is_err());

        assert_eq!(Store::<Item>::load(&path).items(), [item("Warm", 3)]);
    }

    #[test]
    fn renaming_keeps_names_unique() {
        let mut store = Store::default();
        store.put(item("A", 1)).unwrap();
        store.put(item("B", 2)).unwrap();
        assert!(matches!(store.rename("A", "B"), Err(Error::Exists(_))));
        assert!(matches!(store.rename("C", "D"), Err(Error::NotFound(_))));
        store.rename("A", " C ").unwrap();
        assert_eq!(store.items(), [item("C", 1), item("B", 2)]);
    }

    #[test]
    fn the_first_preset_file_still_reads() {
        let folder = folder("first");
        let path = folder.join("items.json");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            &path,
            r#"{ "version": 1, "equalizer": [{ "name": "X", "value": 4 }] }"#,
        )
        .unwrap();
        assert_eq!(Store::<Item>::load(&path).items(), [item("X", 4)]);
    }

    #[test]
    fn a_broken_file_is_set_aside_not_overwritten() {
        let folder = folder("broken");
        let path = folder.join("items.json");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&path, "{ not json").unwrap();

        let mut store = Store::load(&path);
        assert!(store.items().is_empty());
        store.put(item("New", 0)).unwrap();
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
