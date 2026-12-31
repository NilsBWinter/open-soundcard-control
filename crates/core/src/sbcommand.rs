//! Equalizer presets of Creative's Sound Blaster Command, read from its folders
//! when it is installed. They are Creative's data, so the app reads them on the
//! user's computer instead of shipping them.
//!
//! Layout (Sound Blaster Command 3.5, 2026):
//! - `%ProgramData%\Creative\SBCommand\Product\<product>\Presets\EQ\*.json`: factory presets.
//! - `%LOCALAPPDATA%\Creative\<id>\Product\<product>\Presets\EQ\*.json`: the user's copy,
//!   which Sound Blaster Command uses.
//! - `...\Profiles\*.json` next to `Presets` carry localized names for the same ids.
//!
//! A preset has settings per output ("Speaker", "Headphone"): a preamp and
//! 10 bands in dB, which may be fractional.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub order: i64,
    /// Output type ("Speaker", "Headphone") with preamp and band gains in dB.
    pub settings: Vec<Setting>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub output: String,
    pub preamp: Option<f64>,
    pub bands: Vec<f64>,
}

/// The equalizer presets for a product folder name such as `AE5Plus`, sorted
/// as Sound Blaster Command sorts them. Empty if it is not installed.
pub fn equalizer_presets(product: &str) -> Vec<Preset> {
    product_folders(product)
        .iter()
        .map(|folder| read_folder(folder))
        .find(|presets| !presets.is_empty())
        .unwrap_or_default()
}

/// The user's copies first, then the factory folder.
fn product_folders(product: &str) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let creative = Path::new(&local).join("Creative");
        let mut users: Vec<_> = std::fs::read_dir(creative)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("Product").join(product))
            .filter(|path| path.is_dir())
            .collect();
        users.sort();
        folders.extend(users);
    }
    if let Some(data) = std::env::var_os("ProgramData") {
        folders.push(
            Path::new(&data)
                .join("Creative")
                .join("SBCommand")
                .join("Product")
                .join(product),
        );
    }
    folders
}

fn json_files(folder: &Path) -> Vec<Value> {
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter_map(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .collect()
}

fn read_folder(product: &Path) -> Vec<Preset> {
    let names: HashMap<String, String> = json_files(&product.join("Profiles"))
        .iter()
        .filter_map(|profile| Some((text(profile, "Id")?, text(profile, "Name")?)))
        .collect();
    let mut presets: Vec<_> = json_files(&product.join("Presets").join("EQ"))
        .iter()
        .filter_map(|value| parse(value, &names))
        .collect();
    presets.sort_by(|a, b| (a.order, &a.name).cmp(&(b.order, &b.name)));
    presets
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn parse(value: &Value, names: &HashMap<String, String>) -> Option<Preset> {
    let id = text(value, "Id")?;
    let settings: Vec<Setting> = value
        .get("Settings")?
        .as_array()?
        .iter()
        .filter_map(|setting| {
            let bands = setting
                .get("Bands")?
                .as_array()?
                .iter()
                .map(|band| band.get("Value")?.as_f64())
                .collect::<Option<Vec<_>>>()?;
            Some(Setting {
                output: text(setting, "Type")?,
                preamp: setting.get("PreAmp").and_then(Value::as_f64),
                bands,
            })
        })
        .collect();
    if settings.is_empty() {
        return None;
    }
    let name = text(value, "Name")
        .or_else(|| names.get(&id).cloned())
        .unwrap_or_else(|| spaced(&id));
    Some(Preset {
        order: value
            .get("Order")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX),
        id,
        name,
        settings,
    })
}

/// `AdventureAndAction` → `Adventure And Action`, `Battlefield1` → `Battlefield 1`.
fn spaced(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 {
            let (p, next) = (chars[i - 1], chars.get(i + 1));
            // A final capital stays with its word ("RnB"); a capital before a
            // lowercase letter starts one ("VThe" → "V The").
            let word = (c.is_uppercase() && p.is_lowercase() && next.is_some())
                || (c.is_uppercase() && p.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
                || (c.is_ascii_digit() && p.is_alphabetic())
                || (c.is_alphabetic() && p.is_ascii_digit());
            if word {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACOUSTIC: &str = r#"{
      "Version": "1.0.0.0", "Product": "AE5Plus", "Id": "Acoustic", "Name": "", "Type": 0, "Order": 10,
      "Settings": [
        { "Type": "Speaker", "Unit": "dB", "PreAmp": 0.0,
          "Bands": [ {"Frequency": 31, "Value": 0}, {"Frequency": 1000, "Value": 2.5} ] },
        { "Type": "Headphone", "Unit": "dB", "PreAmp": -1.5,
          "Bands": [ {"Frequency": 31, "Value": 1}, {"Frequency": 1000, "Value": 2} ] }
      ]
    }"#;

    #[test]
    fn reads_both_outputs_with_fractional_gains() {
        let value: Value = serde_json::from_str(ACOUSTIC).unwrap();
        let preset = parse(&value, &HashMap::new()).unwrap();
        assert_eq!(
            (preset.id.as_str(), preset.name.as_str(), preset.order),
            ("Acoustic", "Acoustic", 10)
        );
        assert_eq!(preset.settings[0].output, "Speaker");
        assert_eq!(preset.settings[0].bands, [0.0, 2.5]);
        assert_eq!(preset.settings[1].preamp, Some(-1.5));
    }

    #[test]
    fn names_come_from_profiles_or_the_id() {
        let value: Value =
            serde_json::from_str(&ACOUSTIC.replace("Acoustic", "AdventureAndAction")).unwrap();
        let names = HashMap::from([(
            "AdventureAndAction".to_string(),
            "Abenteuer und Action".to_string(),
        )]);
        assert_eq!(parse(&value, &names).unwrap().name, "Abenteuer und Action");
        assert_eq!(
            parse(&value, &HashMap::new()).unwrap().name,
            "Adventure And Action"
        );
        assert_eq!(spaced("Battlefield1"), "Battlefield 1");
        assert_eq!(spaced("FPS"), "FPS");
        assert_eq!(spaced("RnB"), "RnB");
        assert_eq!(spaced("RDR2"), "RDR 2");
        assert_eq!(spaced("SolidVThePhantom"), "Solid V The Phantom");
    }

    #[test]
    fn broken_files_are_skipped() {
        let value: Value = serde_json::from_str(r#"{"Id": "X", "Settings": []}"#).unwrap();
        assert!(parse(&value, &HashMap::new()).is_none());
    }
}
