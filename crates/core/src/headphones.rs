//! The user's own headphones: a correction curve each, added to the card's
//! equalizer while that headphone is in use, and the impedance that decides
//! the headphone gain.

use serde::{Deserialize, Serialize};

use crate::store::Named;

/// Highest correction per band, in dB, either way.
pub const MAX_BAND: f64 = 12.0;
/// Highest correction of the preamp, in dB, either way.
pub const MAX_PREAMP: f64 = 12.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Headphone {
    pub name: String,
    /// In ohms, from the headphone's specifications.
    #[serde(default)]
    pub impedance: Option<f64>,
    /// Correction of the preamp in dB; usually negative, so that raised
    /// bands do not clip.
    #[serde(default)]
    pub preamp: f64,
    /// Correction per band in dB, lowest frequency first.
    pub bands: Vec<f64>,
    /// From the specifications, in [`Headphone::unit`]: the loudness at
    /// 1 mW or at 1 V.
    #[serde(default)]
    pub sensitivity: Option<f64>,
    #[serde(default)]
    pub unit: Sensitivity,
    /// The highest peak level allowed, in dB SPL. Applies when the
    /// sensitivity is known.
    #[serde(default = "default_limit")]
    pub limit: f64,
}

/// How a sensitivity is given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    /// dB SPL at 1 mW.
    #[default]
    DbPerMw,
    /// dB SPL at 1 V.
    DbPerV,
}

/// The peak level allowed unless the user chooses another: music then
/// averages some 15–20 dB below, around the usual safe-listening advice.
pub const DEFAULT_LIMIT: f64 = 100.0;
/// The range a limit may be set in, dB SPL.
pub const LIMITS: (f64, f64) = (60.0, 130.0);

fn default_limit() -> f64 {
    DEFAULT_LIMIT
}

impl Default for Headphone {
    fn default() -> Self {
        Self {
            name: String::new(),
            impedance: None,
            preamp: 0.0,
            bands: Vec::new(),
            sensitivity: None,
            unit: Sensitivity::default(),
            limit: DEFAULT_LIMIT,
        }
    }
}

impl Named for Headphone {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Headphone {
    /// Limits the values to what makes sense, rounded to 0.1 dB and 1 ohm.
    pub fn tidy(mut self) -> Self {
        let tenth = |value: f64, max: f64| (value.clamp(-max, max) * 10.0).round() / 10.0;
        self.preamp = tenth(self.preamp, MAX_PREAMP);
        for band in &mut self.bands {
            *band = tenth(*band, MAX_BAND);
        }
        self.impedance = self
            .impedance
            .filter(|ohms| ohms.is_finite() && *ohms > 0.0)
            .map(|ohms| ohms.clamp(1.0, 2000.0).round());
        self.sensitivity = self
            .sensitivity
            .filter(|db| db.is_finite() && *db > 0.0)
            .map(|db| (db.clamp(60.0, 150.0) * 10.0).round() / 10.0);
        self.limit = if self.limit.is_finite() {
            self.limit.clamp(LIMITS.0, LIMITS.1).round()
        } else {
            DEFAULT_LIMIT
        };
        self
    }

    /// The loudness at 1 V, in dB SPL; dB/mW needs the impedance.
    pub fn db_at_one_volt(&self) -> Option<f64> {
        let sensitivity = self.sensitivity?;
        match self.unit {
            Sensitivity::DbPerV => Some(sensitivity),
            // 1 V into Z ohms is 1000 / Z mW.
            Sensitivity::DbPerMw => Some(sensitivity + 10.0 * (1000.0 / self.impedance?).log10()),
        }
    }

    /// The loudest peak at `volts` (RMS at full scale), in dB SPL.
    pub fn peak_at(&self, volts: f64) -> Option<f64> {
        Some(self.db_at_one_volt()? + 20.0 * volts.log10())
    }

    pub fn correction(&self) -> Correction {
        Correction {
            preamp: self.preamp,
            bands: self.bands.clone(),
        }
    }
}

/// The headphone in use on an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InUse {
    /// The output as the card names it, e.g. "Headphones".
    pub output: String,
    pub headphone: String,
}

impl Named for InUse {
    fn name(&self) -> &str {
        &self.output
    }
    fn set_name(&mut self, name: String) {
        self.output = name;
    }
}

/// A correction in dB, as added to the card's preamp and bands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub preamp: f64,
    pub bands: Vec<f64>,
}

impl Correction {
    pub fn is_none(&self) -> bool {
        self.preamp == 0.0 && self.bands.iter().all(|band| *band == 0.0)
    }

    /// The correction of band `index`, or of the preamp for `None`.
    pub fn get(&self, band: Option<usize>) -> f64 {
        match band {
            Some(index) => self.bands.get(index).copied().unwrap_or_default(),
            None => self.preamp,
        }
    }
}

/// The correction that is in the card now, remembered across restarts so
/// that it is never added twice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InCard {
    /// Always [`InCard::NAME`]: the store holds just this one.
    pub name: String,
    pub correction: Correction,
}

impl InCard {
    pub const NAME: &'static str = "in card";
}

impl Named for InCard {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

/// The gain item for an impedance: the number of limits it reaches.
pub fn gain_for(impedance: f64, limits: &[f64]) -> usize {
    limits.iter().filter(|limit| impedance >= **limit).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_limited_and_rounded() {
        let headphone = Headphone {
            name: "HD 600".into(),
            impedance: Some(300.4),
            preamp: -30.0,
            bands: vec![1.26, 40.0, -0.04],
            sensitivity: Some(-3.0),
            unit: Sensitivity::DbPerV,
            limit: 200.0,
        }
        .tidy();
        assert_eq!(headphone.sensitivity, None);
        assert_eq!(headphone.limit, LIMITS.1);
        assert_eq!(headphone.impedance, Some(300.0));
        assert_eq!(headphone.preamp, -MAX_PREAMP);
        assert_eq!(headphone.bands, [1.3, MAX_BAND, 0.0]);
        let unknown = Headphone {
            impedance: Some(-5.0),
            ..headphone
        };
        assert_eq!(unknown.tidy().impedance, None);
    }

    #[test]
    fn sensitivity_gives_the_loudest_peak() {
        // 97 dB/mW at 300 ohms is 102.2 dB/V; 5.41 V adds 14.7 dB.
        let mut headphone = Headphone {
            name: "HD 600".into(),
            impedance: Some(300.0),
            preamp: 0.0,
            bands: vec![],
            sensitivity: Some(97.0),
            unit: Sensitivity::DbPerMw,
            limit: DEFAULT_LIMIT,
        };
        let near = |a: Option<f64>, b: f64| assert!((a.unwrap() - b).abs() < 0.05, "{a:?}");
        near(headphone.db_at_one_volt(), 102.2);
        near(headphone.peak_at(5.41), 116.9);
        headphone.impedance = None;
        assert_eq!(headphone.db_at_one_volt(), None);
        headphone.unit = Sensitivity::DbPerV;
        near(headphone.peak_at(1.0), 97.0);
        // Files from before the limit get the default one.
        let old: Headphone = serde_json::from_str(r#"{"name":"a","bands":[]}"#).unwrap();
        assert_eq!((old.sensitivity, old.limit), (None, DEFAULT_LIMIT));
    }

    #[test]
    fn impedance_chooses_the_gain() {
        // Low 16–31, Normal 32–149, High 150–600 ohms.
        let limits = [32.0, 150.0];
        assert_eq!(gain_for(16.0, &limits), 0);
        assert_eq!(gain_for(32.0, &limits), 1);
        assert_eq!(gain_for(80.0, &limits), 1);
        assert_eq!(gain_for(300.0, &limits), 2);
    }
}
