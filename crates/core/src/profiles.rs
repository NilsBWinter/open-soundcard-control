//! Profiles: the settings of a card under a name.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Error, Result};
use crate::store::{clean_name, Named};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Values per feature id, per channel. In the unit shown (dB, Hz, ms, %)
    /// where the control has a scale, else as the driver counts.
    pub settings: BTreeMap<String, Vec<f64>>,
}

impl Named for Profile {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

/// The profile to use when the card switches to an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputProfile {
    /// The output as the card names it, e.g. "Headphones".
    pub output: String,
    pub profile: String,
}

impl Named for OutputProfile {
    fn name(&self) -> &str {
        &self.output
    }
    fn set_name(&mut self, name: String) {
        self.output = name;
    }
}

/// What tells an exported profile apart from any other JSON file.
const KIND: &str = "open-soundcard-control profile";

/// A profile as a file of its own.
#[derive(Debug, Serialize, Deserialize)]
struct Exported {
    kind: String,
    version: u32,
    /// The card it was saved on, for the reader; importing does not need it.
    #[serde(default)]
    card: String,
    profile: Profile,
}

/// The profile as the text of a file.
pub fn export(profile: &Profile, card: &str) -> String {
    let exported = Exported {
        kind: KIND.into(),
        version: 1,
        card: card.into(),
        profile: profile.clone(),
    };
    // Plain strings and numbers cannot fail to serialize.
    serde_json::to_string_pretty(&exported).unwrap_or_default()
}

/// Reads an exported profile. Settings this app does not know are kept: they
/// may belong to another card, and applying skips them.
pub fn import(text: &str) -> Result<Profile> {
    let invalid = || Error::InvalidFile("this is not a profile exported by this app".into());
    let exported: Exported =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| invalid())?;
    if exported.kind != KIND {
        return Err(invalid());
    }
    if exported.version != 1 {
        return Err(Error::InvalidFile(format!(
            "the profile was saved by a newer version (file version {})",
            exported.version
        )));
    }
    let mut profile = exported.profile;
    profile.name = clean_name(&profile.name)?;
    Ok(profile)
}

/// `name`, or `name (2)`, `name (3)`, … whichever is not `taken`.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.into();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            name: "Games".into(),
            settings: BTreeMap::from([
                ("bass.level".to_string(), vec![50.0]),
                ("eq.band0".to_string(), vec![-2.5]),
            ]),
        }
    }

    #[test]
    fn a_profile_survives_export_and_import() {
        let text = export(&profile(), "Sound BlasterX AE-5 Plus");
        assert!(text.contains("AE-5 Plus"));
        assert_eq!(import(&format!("\u{feff}{text}")).unwrap(), profile());
    }

    #[test]
    fn other_files_are_refused() {
        assert!(import("{}").is_err());
        assert!(import("not json").is_err());
        assert!(import(
            r#"{"kind":"something else","version":1,"profile":{"name":"x","settings":{}}}"#
        )
        .is_err());
        let newer = export(&profile(), "").replace("\"version\": 1", "\"version\": 2");
        assert!(matches!(import(&newer), Err(Error::InvalidFile(m)) if m.contains("newer")));
    }

    #[test]
    fn imported_names_do_not_clash() {
        let taken = ["Games", "Games (2)"];
        assert_eq!(free_name("Games", |n| taken.contains(&n)), "Games (3)");
        assert_eq!(free_name("Music", |n| taken.contains(&n)), "Music");
    }
}
