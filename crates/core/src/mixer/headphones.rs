//! The user's own headphones: their correction is added to the card's
//! equalizer while one is in use on the headphones output.
//!
//! The card has a single equalizer, so the bands and the preamp the card
//! holds are the user's values plus the correction. Everything the mixer
//! shows or saves has the correction taken out again, and everything it
//! writes has it put in. Which correction is in the card is kept in a file,
//! so that a restart never adds it twice.

use serde::Serialize;

use super::{decibels, position, Mixer};
use crate::headphones::{gain_for, Correction, Headphone, InCard, InUse};
use crate::model::{ControlKey, Error, Kind, RawControl, Result};
use crate::store::clean_name;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeadphonesView {
    /// The output they play on, as the card names it.
    pub output: String,
    /// Labels of the equalizer bands, e.g. "31".
    pub bands: Vec<String>,
    pub items: Vec<Headphone>,
    /// The headphone in use on that output.
    pub in_use: Option<String>,
    /// Names of the gain items, and the impedance from which each next one
    /// applies; empty when the card has no headphone gain.
    pub gains: Vec<String>,
    pub gain_limits: Vec<f64>,
    /// The card's voltage at full scale and full volume per gain item; with
    /// a headphone's sensitivity it gives the volume limit. Empty: unknown.
    pub volts: Vec<f64>,
    /// The volume limit of the headphone in use, while it plays.
    pub limit: Option<Limit>,
}

/// The volume limit of the headphone in use, at the current gain.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limit {
    pub headphone: String,
    /// The loudest peak at full volume, in dB SPL.
    pub peak: f64,
    /// The highest peak allowed, in dB SPL.
    pub limit: f64,
    /// The highest volume level allowed, in dB (0 = full volume).
    pub cap: f64,
}

/// Steps of a band control for `db`: on its dB scale, else one per dB.
/// `down` rounds towards quieter, for the preamp.
fn steps(kind: &Kind, scale: Option<&crate::model::Scale>, db: f64, down: bool) -> i64 {
    let per_db = match (kind, scale) {
        (Kind::Range { min, max, .. }, Some(s)) if s.unit == "dB" && s.high > s.low => {
            (max - min) as f64 / (s.high - s.low)
        }
        _ => 1.0,
    };
    let exact = db * per_db;
    (if down { exact.floor() } else { exact.round() }) as i64
}

impl Mixer {
    /// `Some(None)` for the preamp, `Some(Some(band))` for a band.
    pub(super) fn equalizer_slot(&self, id: &str) -> Option<Option<usize>> {
        let equalizer = self.equalizer()?;
        if equalizer.preamp == Some(id) {
            return Some(None);
        }
        equalizer.bands.iter().position(|b| *b == id).map(Some)
    }

    fn in_card(&self) -> Correction {
        self.in_card
            .get(InCard::NAME)
            .map(|in_card| in_card.correction.clone())
            .unwrap_or_default()
    }

    /// How many steps `correction` moves the control of feature `id`;
    /// `control` is the control as the catalog presents it.
    fn offset(&self, id: &str, control: &RawControl, correction: &Correction) -> i64 {
        match self.equalizer_slot(id) {
            Some(slot) => {
                let db = correction.get(slot);
                steps(&control.kind, control.scale.as_ref(), db, slot.is_none())
            }
            None => 0,
        }
    }

    /// The card's values of a presented control, less the correction in the
    /// card: what the user set.
    pub(super) fn take_out_correction(&self, id: &str, control: &mut RawControl) {
        let offset = self.offset(id, control, &self.in_card());
        if offset == 0 {
            return;
        }
        for value in &mut control.values {
            *value -= offset;
            if let Kind::Range { min, max, .. } = control.kind {
                *value = (*value).clamp(min, max);
            }
        }
    }

    /// The values to write for what the user set: plus the correction in the
    /// card. `control` is the presented control; the caller sanitizes.
    pub(super) fn put_in_correction(&self, id: &str, control: &RawControl, values: &mut [i64]) {
        let offset = self.offset(id, control, &self.in_card());
        for value in values {
            *value += offset;
        }
    }

    /// The output item and name of the headphones output, if the card has
    /// one.
    fn headphone_output(&self) -> Option<(i64, String)> {
        let catalog = self.catalog?;
        let item = catalog.headphones?.output;
        let (_, control) = self.presented(catalog.output?).ok()?;
        match control.kind {
            Kind::Choice { items } => Some((item, items.get(usize::try_from(item).ok()?)?.clone())),
            _ => None,
        }
    }

    /// On an output where the driver stores the preamp but ignores it: the
    /// user's preamp as a shift of every band.
    fn preamp_shift(&self) -> Option<Correction> {
        let equalizer = self.equalizer()?;
        let id = equalizer.preamp?;
        let (_, output) = self.presented(self.catalog?.output?).ok()?;
        if !equalizer.preamp_ignored_on.contains(output.values.first()?) {
            return None;
        }
        let (_, control) = self.presented(id).ok()?;
        let value = *control.values.first()?;
        let db = decibels(&control.kind, control.scale.as_ref(), equalizer.zero, value);
        let db = (db * 10.0).round() / 10.0;
        (db != 0.0).then(|| Correction {
            preamp: 0.0,
            bands: vec![db; equalizer.bands.len()],
        })
    }

    /// The correction the card should have now: the one of the headphone in
    /// use while the card plays on the headphones output, or the preamp as
    /// a shift of the bands where the driver ignores the preamp.
    fn wanted_correction(&self) -> Correction {
        self.headphone_correction()
            .or_else(|| self.preamp_shift())
            .unwrap_or_default()
    }

    fn headphone_correction(&self) -> Option<Correction> {
        let output = self.on_headphones()?;
        let name = &self.in_use.get(&output)?.headphone;
        let headphone = self.headphones.get(name)?;
        let bands = self.equalizer()?.bands.len();
        (headphone.bands.len() == bands).then(|| headphone.correction())
    }

    /// Call regularly and after every change to the headphones: puts the
    /// wanted correction into the card in place of the one there. Returns
    /// whether it wrote anything.
    pub fn keep_correction(&mut self) -> Result<bool> {
        let wanted = self.wanted_correction();
        let now = self.in_card();
        if wanted == now || (wanted.is_none() && now.is_none()) {
            return Ok(false);
        }
        let Some(equalizer) = self.equalizer() else {
            return Ok(false);
        };
        // What the user set, read with the old correction taken out.
        let mut bands = Vec::new();
        for id in equalizer.bands {
            let (_, control) = self.presented(id)?;
            let mut values = control.values.clone();
            let change = self.offset(id, &control, &wanted);
            values.iter_mut().for_each(|value| *value += change);
            bands.push(values.first().copied().unwrap_or_default());
        }
        if let Some(id) = equalizer.preamp {
            let (key, control) = self.presented(id)?;
            let mut values = control.values.clone();
            let change = self.offset(id, &control, &wanted);
            values.iter_mut().for_each(|value| *value += change);
            self.card
                .write(&key, &self.card.control(&key)?.sanitize(&values)?)?;
        }
        self.write_equalizer(&equalizer, &bands)?;
        self.in_card.put(InCard {
            name: InCard::NAME.into(),
            correction: wanted,
        })?;
        Ok(true)
    }

    /// Adds a headphone, or replaces the one named `original` (which may
    /// rename it).
    pub fn save_headphone(&mut self, original: Option<&str>, headphone: Headphone) -> Result<()> {
        let mut headphone = headphone.tidy();
        headphone.name = clean_name(&headphone.name)?;
        if let Some(equalizer) = self.equalizer() {
            headphone.bands.resize(equalizer.bands.len(), 0.0);
        }
        let renamed = original.filter(|original| *original != headphone.name);
        if self.headphones.get(&headphone.name).is_some() && original != Some(&headphone.name) {
            return Err(Error::Exists(headphone.name));
        }
        if let Some(old) = renamed {
            if self.headphones.get(old).is_none() {
                return Err(Error::NotFound(old.into()));
            }
            self.headphones.rename(old, &headphone.name)?;
            for in_use in self.using(old) {
                self.in_use.put(InUse {
                    output: in_use,
                    headphone: headphone.name.clone(),
                })?;
            }
        }
        self.headphones.put(headphone)?;
        self.keep_correction()?;
        self.keep_limit().map(|_| ())
    }

    fn using(&self, headphone: &str) -> Vec<String> {
        self.in_use
            .items()
            .iter()
            .filter(|in_use| in_use.headphone == headphone)
            .map(|in_use| in_use.output.clone())
            .collect()
    }

    pub fn delete_headphone(&mut self, name: &str) -> Result<()> {
        self.headphones.remove(name)?;
        for output in self.using(name) {
            self.in_use.remove(&output)?;
        }
        self.keep_correction().map(|_| ())
    }

    /// Puts a headphone in use on the headphones output (`None`: none), and
    /// sets the gain its impedance needs while the card plays on it. A
    /// higher gain is only set with `raise`; otherwise its label is returned.
    pub fn use_headphone(&mut self, name: Option<&str>, raise: bool) -> Result<Option<String>> {
        let (item, output) = self
            .headphone_output()
            .ok_or_else(|| Error::NotFound("headphones output".into()))?;
        match name {
            Some(name) => {
                if self.headphones.get(name).is_none() {
                    return Err(Error::NotFound(name.into()));
                }
                self.in_use.put(InUse {
                    output,
                    headphone: name.into(),
                })?;
            }
            None if self.in_use.get(&output).is_some() => self.in_use.remove(&output)?,
            None => {}
        }
        self.keep_correction()?;
        self.keep_limit()?;
        match name {
            Some(name) => self.fit_gain(item, name, raise),
            None => Ok(None),
        }
    }

    /// Sets the gain the impedance of headphone `name` needs, while the card
    /// plays on the headphones output (`item`): the driver keeps one gain per
    /// output. A higher gain only with `raise`; otherwise its label is
    /// returned.
    fn fit_gain(&self, item: i64, name: &str, raise: bool) -> Result<Option<String>> {
        let gain = || {
            let (id, limits) = self.catalog?.headphones?.gain?;
            let impedance = self.headphones.get(name)?.impedance?;
            let (_, output_control) = self.presented(self.catalog?.output?).ok()?;
            (output_control.values.first() == Some(&item)).then_some(())?;
            let (_, control) = self.presented(id).ok()?;
            Some((id, gain_for(impedance, limits) as i64, control))
        };
        let Some((id, target, control)) = gain() else {
            return Ok(None);
        };
        let current = control.values.first().copied().unwrap_or_default();
        if target == current {
            return Ok(None);
        }
        if target > current && !raise {
            let label = match &control.kind {
                Kind::Choice { items } => usize::try_from(target)
                    .ok()
                    .and_then(|target| items.get(target).cloned()),
                _ => None,
            };
            return Ok(Some(label.unwrap_or_else(|| target.to_string())));
        }
        self.set(id, &[target])?;
        Ok(None)
    }

    /// Call regularly: when the card has switched to the headphones output
    /// since the last call, sets the gain the headphone in use needs. A
    /// lower gain is set; for a higher one the headphone's name and the
    /// gain's label are returned, to ask first. The first call only looks.
    pub fn follow_gain(&mut self) -> Option<(String, String)> {
        let (item, output) = self.headphone_output()?;
        let (_, control) = self.presented(self.catalog?.output?).ok()?;
        let now = *control.values.first()?;
        let before = self.gain_output.replace(now)?;
        if before == now || now != item {
            return None;
        }
        let name = self.in_use.get(&output)?.headphone.clone();
        // A failure leaves the gain as it is; the user can still set it.
        let raise = self.fit_gain(item, &name, false).ok()??;
        Some((name, raise))
    }

    /// Whether the card plays on the headphones output now, and the name of
    /// that output.
    fn on_headphones(&self) -> Option<String> {
        let (item, output) = self.headphone_output()?;
        let (_, control) = self.presented(self.catalog?.output?).ok()?;
        (control.values.first() == Some(&item)).then_some(output)
    }

    /// The volume limit of the headphone in use while it plays, at gain item
    /// `gain` (`None`: the current one).
    pub(super) fn limit(&self, gain: Option<i64>) -> Option<Limit> {
        let support = self.catalog?.headphones?;
        let (_, volts) = support.limit?;
        let output = self.on_headphones()?;
        let name = self.in_use.get(&output)?.headphone.clone();
        let headphone = self.headphones.get(&name)?;
        let gain = match (gain, support.gain) {
            (Some(gain), _) => gain,
            (None, Some((id, _))) => *self.presented(id).ok()?.1.values.first()?,
            (None, None) => 0,
        };
        // A gain nobody measured counts as the loudest one.
        let loudest = volts.iter().copied().fold(0.0, f64::max);
        let volts = usize::try_from(gain)
            .ok()
            .and_then(|gain| volts.get(gain).copied())
            .unwrap_or(loudest);
        let peak = headphone.peak_at(volts)?;
        Some(Limit {
            headphone: name,
            peak: (peak * 10.0).round() / 10.0,
            limit: headphone.limit,
            cap: (headphone.limit - peak).min(0.0),
        })
    }

    /// Call regularly and after every change: lowers the output volume to
    /// the limit of the headphone in use, at gain item `gain` (`None`: the
    /// current one). Returns the limit when it lowered the volume.
    pub(super) fn keep_limit_at(&self, gain: Option<i64>) -> Result<Option<Limit>> {
        let Some(limit) = self.limit(gain) else {
            return Ok(None);
        };
        let Some((level, _)) = self.catalog.and_then(|c| c.headphones?.limit) else {
            return Ok(None);
        };
        let key = ControlKey::mixer(level);
        let control = self.card.control(&key)?;
        let (Kind::Range { min, .. }, Some(value)) = (&control.kind, control.values.first()) else {
            return Ok(None);
        };
        let scale = control.scale.as_ref();
        if decibels(&control.kind, scale, 0, *value) <= limit.cap + 0.005 {
            return Ok(None);
        }
        let mut target = position(&control.kind, scale, 0, limit.cap);
        if decibels(&control.kind, scale, 0, target) > limit.cap {
            target = (target - 1).max(*min);
        }
        self.card.write(&key, &control.sanitize(&[target])?)?;
        Ok(Some(limit))
    }

    /// See [`Mixer::keep_limit_at`], at the current gain.
    pub fn keep_limit(&self) -> Result<Option<Limit>> {
        self.keep_limit_at(None)
    }

    pub(super) fn headphones_view(&self) -> Option<HeadphonesView> {
        let catalog = self.catalog?;
        let support = catalog.headphones?;
        let equalizer = self.equalizer()?;
        let (_, output) = self.headphone_output()?;
        let (gains, gain_limits) = support
            .gain
            .and_then(|(id, limits)| {
                let (_, control) = self.presented(id).ok()?;
                match control.kind {
                    Kind::Choice { items } => Some((items, limits.to_vec())),
                    _ => None,
                }
            })
            .unwrap_or_default();
        Some(HeadphonesView {
            bands: equalizer
                .bands
                .iter()
                .map(|id| catalog.feature(id).map_or(*id, |f| f.label).to_string())
                .collect(),
            items: self.headphones.items().to_vec(),
            in_use: self
                .in_use
                .get(&output)
                .map(|in_use| in_use.headphone.clone()),
            output,
            gains,
            gain_limits,
            volts: support
                .limit
                .map(|(_, volts)| volts.to_vec())
                .unwrap_or_default(),
            limit: self.limit(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections_count_in_the_controls_steps() {
        let kind = Kind::Range {
            min: 0,
            max: 480,
            step: 1,
        };
        let scale = crate::model::Scale {
            low: -24.0,
            high: 24.0,
            unit: "dB".into(),
        };
        assert_eq!(steps(&kind, Some(&scale), 2.3, false), 23);
        // The preamp rounds towards quieter.
        let preamp = Kind::Range {
            min: 0,
            max: 24,
            step: 1,
        };
        let one_db = crate::model::Scale {
            low: -12.0,
            high: 12.0,
            unit: "dB".into(),
        };
        assert_eq!(steps(&preamp, Some(&one_db), -2.3, true), -3);
        assert_eq!(steps(&kind, None, 1.6, false), 2);
    }
}
