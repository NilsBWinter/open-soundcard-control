//! Saving and applying profiles.

use serde::Serialize;

use super::{Mixer, SectionView};
use crate::catalog::Feature;
use crate::model::{Kind, Result, Scale};
use crate::profiles::Profile;
use crate::store::clean_name;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfilesView {
    pub names: Vec<String>,
    /// The profile the card currently matches.
    pub active: Option<String>,
}

/// What applying a profile left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Applied {
    /// Labels of settings it would have raised, where raising asks first.
    pub held_back: Vec<String>,
    /// Labels of settings the card did not take.
    pub failed: Vec<String>,
}

/// A value as shown: on the control's scale if it has one.
fn shown(kind: &Kind, scale: Option<&Scale>, value: i64) -> f64 {
    match (kind, scale) {
        (Kind::Range { min, max, .. }, Some(s)) if max > min => {
            s.low + (value - min) as f64 / (max - min) as f64 * (s.high - s.low)
        }
        _ => value as f64,
    }
}

/// The inverse of [`shown`], clamped to the range.
fn counted(kind: &Kind, scale: Option<&Scale>, shown: f64) -> i64 {
    match (kind, scale) {
        (Kind::Range { min, max, .. }, Some(s)) if s.high != s.low => {
            let value =
                min + ((shown - s.low) / (s.high - s.low) * (max - min) as f64).round() as i64;
            value.clamp(*min, *max)
        }
        (Kind::Range { min, max, .. }, None) => (shown.round() as i64).clamp(*min, *max),
        _ => shown.round() as i64,
    }
}

/// One value per channel the control has; a single value fills them all.
fn fit(values: Vec<i64>, channels: usize) -> Vec<i64> {
    if values.len() == channels {
        values
    } else {
        vec![values.first().copied().unwrap_or_default(); channels]
    }
}

impl Mixer {
    /// The catalog's features a profile holds, in the catalog's order (which
    /// puts a mode before its level, as the driver needs).
    fn profile_features(&self) -> Vec<&'static Feature> {
        let Some(catalog) = self.catalog else {
            return Vec::new();
        };
        catalog
            .features()
            .filter(|feature| !catalog.outside_profiles.contains(&feature.id))
            .collect()
    }

    /// Saves every setting a profile holds under `name`, replacing the
    /// profile of that name.
    pub fn save_profile(&mut self, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        let mut settings = std::collections::BTreeMap::new();
        for feature in self.profile_features() {
            // What this card or driver version lacks is left out.
            let Ok((_, control)) = self.presented(feature.id) else {
                continue;
            };
            if !control.writable {
                continue;
            }
            let values = control
                .values
                .iter()
                .map(|value| {
                    let shown = shown(&control.kind, control.scale.as_ref(), *value);
                    (shown * 10_000.0).round() / 10_000.0
                })
                .collect();
            settings.insert(feature.id.to_string(), values);
        }
        self.profiles.put(Profile { name, settings })
    }

    /// Applies a profile. Settings that ask before raising are only lowered,
    /// unless `raise` is set; the ones held back are returned.
    pub fn apply_profile(&self, name: &str, raise: bool) -> Result<Applied> {
        let profile = self
            .profiles
            .get(name)
            .ok_or_else(|| crate::Error::NotFound(name.into()))?;
        let mut applied = Applied::default();
        for feature in self.profile_features() {
            let Some(saved) = profile.settings.get(feature.id) else {
                continue;
            };
            let Ok((_, control)) = self.presented(feature.id) else {
                continue;
            };
            if !control.writable {
                continue;
            }
            let target = fit(
                saved
                    .iter()
                    .map(|value| counted(&control.kind, control.scale.as_ref(), *value))
                    .collect(),
                control.values.len(),
            );
            if target == control.values {
                continue;
            }
            let louder = target.iter().zip(&control.values).any(|(t, c)| t > c);
            if feature.confirm_increase && louder && !raise {
                applied.held_back.push(self.long_label(feature));
                continue;
            }
            // One setting the driver refuses right now (it may not apply in
            // the current mode) must not stop the rest.
            if self.set(feature.id, &target).is_err() {
                applied.failed.push(self.long_label(feature));
            }
        }
        Ok(applied)
    }

    /// "Surround: Level", or "Surround" for its switch.
    fn long_label(&self, feature: &Feature) -> String {
        let group = self.catalog.and_then(|catalog| {
            catalog
                .sections
                .iter()
                .flat_map(|section| section.groups)
                .find(|group| group.features.iter().any(|f| f.id == feature.id))
        });
        match group {
            Some(group) if feature.label == "On" => group.label.to_string(),
            Some(group) => format!("{}: {}", group.label, feature.label),
            None => feature.label.to_string(),
        }
    }

    pub fn rename_profile(&mut self, old: &str, new: &str) -> Result<()> {
        self.profiles.rename(old, new)
    }

    /// The profile as the text of a file of its own.
    pub fn export_profile(&self, name: &str) -> Result<String> {
        let profile = self
            .profiles
            .get(name)
            .ok_or_else(|| crate::Error::NotFound(name.into()))?;
        Ok(crate::profiles::export(profile, &self.info.name))
    }

    /// Adds a profile from an exported file, renamed if the name is taken,
    /// and returns the name it got.
    pub fn import_profile(&mut self, text: &str) -> Result<String> {
        let mut profile = crate::profiles::import(text)?;
        profile.name =
            crate::profiles::free_name(&profile.name, |n| self.profiles.get(n).is_some());
        let name = profile.name.clone();
        self.profiles.put(profile)?;
        Ok(name)
    }

    pub fn delete_profile(&mut self, name: &str) -> Result<()> {
        self.profiles.remove(name)
    }

    pub(super) fn profiles_view(&self, sections: &[SectionView]) -> Option<ProfilesView> {
        self.catalog?;
        let current = |id: &str| {
            sections
                .iter()
                .flat_map(|section| &section.groups)
                .flat_map(|group| &group.features)
                .find(|feature| feature.id == id)
        };
        let ids: Vec<_> = self.profile_features().iter().map(|f| f.id).collect();
        let matches = |profile: &Profile| {
            let mut compared = 0;
            for (id, saved) in &profile.settings {
                if !ids.contains(&id.as_str()) {
                    continue;
                }
                let Some(feature) = current(id) else { continue };
                if !feature.writable {
                    continue;
                }
                let target = fit(
                    saved
                        .iter()
                        .map(|v| counted(&feature.kind, feature.scale.as_ref(), *v))
                        .collect(),
                    feature.values.len(),
                );
                // Drivers may report a value outside the range (Wedge Angle).
                let now: Vec<_> = feature
                    .values
                    .iter()
                    .map(|v| match feature.kind {
                        Kind::Range { min, max, .. } => (*v).clamp(min, max),
                        _ => *v,
                    })
                    .collect();
                if target != now {
                    return false;
                }
                compared += 1;
            }
            compared > 0
        };
        let profiles = self.profiles.items();
        Some(ProfilesView {
            names: profiles.iter().map(|p| p.name.clone()).collect(),
            active: profiles.iter().find(|p| matches(p)).map(|p| p.name.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_to_the_scale_and_back() {
        let kind = Kind::Range {
            min: 0,
            max: 1000,
            step: 1,
        };
        let scale = Scale {
            low: 0.0,
            high: 15.0,
            unit: "ms".into(),
        };
        assert_eq!(shown(&kind, Some(&scale), 200), 3.0);
        assert_eq!(counted(&kind, Some(&scale), 3.0), 200);
        assert_eq!(counted(&kind, Some(&scale), 99.0), 1000);
        assert_eq!(counted(&kind, None, -5.0), 0);
        assert_eq!(fit(vec![3], 2), [3, 3]);
    }
}
