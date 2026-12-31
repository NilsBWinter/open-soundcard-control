//! Equalizer presets the user saved.

use serde::{Deserialize, Serialize};

use crate::store::Named;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    /// In dB; `None` when the card has no preamp.
    #[serde(default)]
    pub preamp: Option<f64>,
    /// Gain per band in dB, lowest frequency first.
    pub bands: Vec<f64>,
}

impl Named for UserPreset {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}
