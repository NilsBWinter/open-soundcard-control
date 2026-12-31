//! Profiles: the settings of a card under a name.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::store::Named;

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
