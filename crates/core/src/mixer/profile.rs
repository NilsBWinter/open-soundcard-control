//! Saving and applying profiles.

use serde::Serialize;

use super::{Mixer, SectionView};
use crate::catalog::Feature;
use crate::model::{Kind, Result, Scale};
use crate::profiles::{OutputProfile, Profile};
use crate::store::clean_name;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfilesView {
    pub names: Vec<String>,
    /// The profile the card currently matches.
    pub active: Option<String>,
    /// The card's outputs and the profile each one switches to.
    pub outputs: Vec<OutputView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputView {
    pub output: String,
    pub profile: Option<String>,
}

/// What applying a profile left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Applied {
    /// Labels of settings it would have raised, where raising asks first.
    pub held_back: Vec<String>,
    /// Labels of settings the card did not take.
    pub failed: Vec<String>,
    /// How many settings were written.
    #[serde(skip)]
    pub written: usize,
}

/// How long after a switch the output's profile is kept in place. Sound
/// Blaster Command loads its own settings about 0.5 s after a switch.
const KEEP_FOR: std::time::Duration = std::time::Duration::from_secs(5);
/// How often within that time the profile is applied again, at most, so
/// that two programs cannot go on undoing each other.
const REAPPLY: u8 = 3;

/// A profile applied because the output switched, still being kept.
#[derive(Debug)]
pub(super) struct Keeping {
    profile: String,
    until: std::time::Instant,
    left: u8,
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

/// The values to write for `saved` values in the shown unit.
pub(super) fn target(control: &crate::model::RawControl, saved: &[f64]) -> Vec<i64> {
    fit(
        saved
            .iter()
            .map(|value| counted(&control.kind, control.scale.as_ref(), *value))
            .collect(),
        control.values.len(),
    )
}

/// [`target`] for a feature as the snapshot shows it.
pub(super) fn target_of(feature: &super::FeatureView, saved: &[f64]) -> Vec<i64> {
    fit(
        saved
            .iter()
            .map(|value| counted(&feature.kind, feature.scale.as_ref(), *value))
            .collect(),
        feature.values.len(),
    )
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
            // Not writable, or nothing to do in this speaker setup (the
            // driver refuses a side speaker's level with five speakers).
            if !control.writable || !self.applies(feature.id) {
                continue;
            }
            let target = target(&control, saved);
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
            match self.set(feature.id, &target) {
                Ok(()) => applied.written += 1,
                Err(_) => applied.failed.push(self.long_label(feature)),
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
        self.profiles.rename(old, new)?;
        let new = clean_name(new)?;
        for output in self.outputs_using(old) {
            self.outputs.put(OutputProfile {
                output,
                profile: new.clone(),
            })?;
        }
        Ok(())
    }

    fn outputs_using(&self, profile: &str) -> Vec<String> {
        self.outputs
            .items()
            .iter()
            .filter(|o| o.profile == profile)
            .map(|o| o.output.clone())
            .collect()
    }

    /// The card's outputs by name, in the order of the output switch.
    fn output_names(&self) -> Vec<String> {
        let output = self.catalog.and_then(|catalog| catalog.output);
        match output.and_then(|id| self.presented(id).ok()) {
            Some((_, control)) => match control.kind {
                Kind::Choice { items } => items,
                _ => Vec::new(),
            },
            None => Vec::new(),
        }
    }

    /// The output the card plays on now.
    fn current_output(&self) -> Option<String> {
        let id = self.catalog?.output?;
        let (_, control) = self.presented(id).ok()?;
        let index = usize::try_from(*control.values.first()?).ok()?;
        match control.kind {
            Kind::Choice { items } => items.get(index).cloned(),
            _ => None,
        }
    }

    /// Chooses the profile for an output; `None` for none.
    pub fn set_output_profile(&mut self, output: &str, profile: Option<&str>) -> Result<()> {
        if !self.output_names().iter().any(|o| o == output) {
            return Err(crate::Error::NotFound(output.into()));
        }
        match profile {
            Some(profile) => {
                if self.profiles.get(profile).is_none() {
                    return Err(crate::Error::NotFound(profile.into()));
                }
                self.outputs.put(OutputProfile {
                    output: output.into(),
                    profile: profile.into(),
                })
            }
            None if self.outputs.get(output).is_some() => self.outputs.remove(output),
            None => Ok(()),
        }
    }

    /// Call regularly: when the card has switched to another output since
    /// the last call, applies that output's profile (without raising) and
    /// returns its name and what it left out. The first call only looks.
    ///
    /// For a few seconds after that, a profile that another program changed
    /// back is applied again, quietly.
    pub fn follow_output(&mut self) -> Option<(String, Result<Applied>)> {
        // First the headphone correction for the new output, so that the
        // profile's equalizer comes on top of the right one. A failure
        // leaves it for the next call.
        let _ = self.keep_correction();
        let now = self.current_output()?;
        let before = self.last_output.replace(now.clone())?;
        if before == now {
            self.keep_profile();
            return None;
        }
        self.keeping = None;
        let profile = self.outputs.get(&now)?.profile.clone();
        let applied = self.apply_profile(&profile, false);
        self.keeping = Some(Keeping {
            profile: profile.clone(),
            until: std::time::Instant::now() + KEEP_FOR,
            left: REAPPLY,
        });
        Some((profile, applied))
    }

    fn keep_profile(&mut self) {
        let Some(keeping) = &mut self.keeping else {
            return;
        };
        if keeping.left == 0 || std::time::Instant::now() > keeping.until {
            self.keeping = None;
            return;
        }
        let profile = keeping.profile.clone();
        // Only what differs is written, so this does nothing while the
        // profile is in place.
        if self
            .apply_profile(&profile, false)
            .is_ok_and(|applied| applied.written > 0)
        {
            if let Some(keeping) = &mut self.keeping {
                keeping.left -= 1;
            }
        }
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
        self.profiles.remove(name)?;
        for output in self.outputs_using(name) {
            self.outputs.remove(&output)?;
        }
        Ok(())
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
                let target = target_of(feature, saved);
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
            outputs: self
                .output_names()
                .into_iter()
                .map(|output| OutputView {
                    profile: self.outputs.get(&output).map(|o| o.profile.clone()),
                    output,
                })
                .collect(),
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
