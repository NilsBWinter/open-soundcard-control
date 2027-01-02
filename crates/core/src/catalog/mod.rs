//! What the raw controls of a card mean. Supporting another card with an ALSA
//! driver is mostly a new table here; unknown cards still get every control in
//! the "Advanced" section.

mod ca0132;
mod soundcore;

use crate::model::{CardInfo, Scale};

/// How a value is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Plain number, or dB when the driver reports a scale.
    Auto,
    /// A 0..100 control, or a 0..1 scale shown as 0..100 %.
    Percent,
    /// The control counts in steps of 10 Hz.
    TenHertz,
    Degrees,
    /// The scale's numbers are dB.
    Decibel,
    /// The scale's numbers are Hz.
    Hertz,
    /// The scale's numbers are ms.
    Milliseconds,
    /// The scale's numbers are seconds; shown in ms.
    Seconds,
}

impl Unit {
    /// The scale to show for a control with this unit.
    pub fn scale(self, scale: Option<Scale>) -> Option<Scale> {
        let named = |scale: Scale, factor: f64, unit: &str| Scale {
            low: scale.low * factor,
            high: scale.high * factor,
            unit: unit.into(),
        };
        let scale = scale?;
        match self {
            Unit::Auto => Some(scale),
            // A dB scale of a percent control is not what the user sets.
            Unit::Percent if scale.unit.is_empty() => Some(named(scale, 100.0, "%")),
            Unit::Percent | Unit::TenHertz | Unit::Degrees => None,
            Unit::Decibel => Some(named(scale, 1.0, "dB")),
            Unit::Hertz => Some(named(scale, 1.0, "Hz")),
            Unit::Milliseconds => Some(named(scale, 1.0, "ms")),
            Unit::Seconds => Some(named(scale, 1000.0, "ms")),
        }
    }
}

/// One control with its meaning.
#[derive(Debug, Clone, Copy)]
pub struct Feature {
    /// Platform-independent id. A Windows backend uses the same ids.
    pub id: &'static str,
    pub label: &'static str,
    /// Name of the driver's mixer control.
    pub control: &'static str,
    pub unit: Unit,
    /// Ask before raising this (it can make headphones suddenly loud).
    pub confirm_increase: bool,
    /// Names for the values 0, 1, … of an integer control whose driver gives
    /// none. Empty: use the driver's kind.
    pub choices: &'static [&'static str],
    /// The driver's values of `choices`, where they are not 0, 1, … (such as
    /// bit masks). Empty: the position is the value.
    pub values: &'static [i64],
}

impl Feature {
    /// The control as this feature presents it. A driver value that none of
    /// the choices has is shown as -1.
    pub fn present(&self, mut control: crate::model::RawControl) -> crate::model::RawControl {
        if !self.choices.is_empty() {
            control.kind = crate::model::Kind::Choice {
                items: self.choices.iter().map(|c| c.to_string()).collect(),
            };
            control.scale = None;
            if !self.values.is_empty() {
                for value in &mut control.values {
                    *value = self
                        .values
                        .iter()
                        .position(|v| v == value)
                        .map_or(-1, |position| position as i64);
                }
            }
        }
        control.scale = self.unit.scale(control.scale);
        control
    }

    /// The driver's values for presented (already sanitized) values.
    pub fn driver_values(&self, values: Vec<i64>) -> Vec<i64> {
        if self.values.is_empty() {
            return values;
        }
        values
            .into_iter()
            .map(|value| {
                usize::try_from(value)
                    .ok()
                    .and_then(|position| self.values.get(position))
                    .copied()
                    .unwrap_or(value)
            })
            .collect()
    }
}

const fn feature(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    Feature {
        id,
        label,
        control,
        unit: Unit::Auto,
        confirm_increase: false,
        choices: &[],
        values: &[],
    }
}

const fn choice(
    id: &'static str,
    label: &'static str,
    control: &'static str,
    choices: &'static [&'static str],
) -> Feature {
    let mut feature = feature(id, label, control);
    feature.choices = choices;
    feature
}

/// A choice whose items the driver counts with its own values.
const fn mapped(mut feature: Feature, values: &'static [i64]) -> Feature {
    feature.values = values;
    feature
}

const fn with_unit(mut feature: Feature, unit: Unit) -> Feature {
    feature.unit = unit;
    feature
}

const fn careful(mut feature: Feature) -> Feature {
    feature.confirm_increase = true;
    feature
}

const fn percent(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    with_unit(feature(id, label, control), Unit::Percent)
}

#[derive(Debug, Clone, Copy)]
pub struct Group {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub features: &'static [Feature],
}

#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub id: &'static str,
    pub label: &'static str,
    pub groups: &'static [Group],
}

/// The equalizer of a card. All of its bands share one range.
#[derive(Debug, Clone, Copy)]
pub struct Equalizer {
    /// Feature ids of the bands, lowest frequency first.
    pub bands: &'static [&'static str],
    /// Feature id of the preamp, which presets may lower but never raise.
    pub preamp: Option<&'static str>,
    /// Items of the output switch ([`Catalog::output`]) on which the driver
    /// stores the preamp but does not apply it: there the mixer shifts all
    /// bands by it instead.
    pub preamp_ignored_on: &'static [i64],
    /// Control that selects a preset inside the driver, and its neutral item.
    pub driver_preset: Option<(&'static str, i64)>,
    /// Value of a band at 0 dB, with one step per dB. Only used for bands
    /// without a dB scale.
    pub zero: i64,
    /// Name and gain in dB per band.
    pub presets: &'static [(&'static str, &'static [i64])],
    /// Offer Sound Blaster Command's presets instead, if it is installed.
    pub sbcommand: Option<SbCommandPresets>,
}

/// Where Sound Blaster Command keeps a card's equalizer presets, and which
/// of their per-output settings applies.
#[derive(Debug, Clone, Copy)]
pub struct SbCommandPresets {
    /// Product folder name, e.g. `AE5Plus`.
    pub product: &'static str,
    /// Feature id of the output switch.
    pub output: &'static str,
    /// Setting type per value of the output switch, e.g. `["Headphone", "Speaker"]`.
    pub settings: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct Catalog {
    pub sections: &'static [Section],
    pub equalizer: Option<Equalizer>,
    /// Group id and the toggle feature it depends on.
    pub requires: &'static [(&'static str, &'static str)],
    /// Group id, and the choice feature and item it only applies with (such
    /// as the speaker setup with the speakers output).
    pub applies_with: &'static [(&'static str, &'static str, i64)],
    /// Features that only apply with some items of a choice, such as a
    /// speaker's level with the speaker setups that have that speaker.
    pub feature_applies: &'static [Applies],
    /// Controls that are neither shown nor listed under "Advanced".
    pub hidden: &'static [&'static str],
    /// Feature ids a profile leaves alone: the output it is meant for, and
    /// what sets the loudness (so that switching a profile never gets louder).
    pub outside_profiles: &'static [&'static str],
    /// Feature id of the output switch; profiles can follow it.
    pub output: Option<&'static str>,
    /// Ready-made settings for some groups.
    pub presets: &'static [GroupPresets],
    /// Controls to write along with a choice, as the manufacturer's app does.
    pub linked: &'static [Linked],
    /// The user's own headphones, if the card has an output for them.
    pub headphones: Option<Headphones>,
}

/// What the card offers for the user's own headphones.
#[derive(Debug, Clone, Copy)]
pub struct Headphones {
    /// Item of the output switch ([`Catalog::output`]) that plays on them.
    pub output: i64,
    /// Feature id of the headphone gain, and the impedance in ohms from
    /// which each next item applies (e.g. `[32.0, 150.0]`).
    pub gain: Option<(&'static str, &'static [f64])>,
    /// For the volume limit: the raw control of the output's volume in dB,
    /// and the voltage (RMS) at full scale and full volume per gain item,
    /// measured without load. `None` where nobody has measured the card.
    pub limit: Option<(&'static str, &'static [f64])>,
}

/// Features that only apply while a choice has one of some items.
#[derive(Debug, Clone, Copy)]
pub struct Applies {
    pub features: &'static [&'static str],
    /// Feature id of the choice.
    pub choice: &'static str,
    /// Its items (as shown, not driver values) with which they apply.
    pub items: &'static [i64],
}

/// A control written after a choice feature, with a value per choice.
#[derive(Debug, Clone, Copy)]
pub struct Linked {
    pub feature: &'static str,
    /// The driver's control to write as well.
    pub control: &'static str,
    /// Value per choice; [`Linked::KEEP`] leaves the control alone.
    pub values: &'static [i64],
    /// Skip while the control has this value (it means something else then).
    pub unless: Option<i64>,
}

impl Linked {
    pub const KEEP: i64 = i64::MIN;
}

/// Ready-made settings for the features of one group, such as the crossover
/// that suits a kind of speaker.
#[derive(Debug, Clone, Copy)]
pub struct GroupPresets {
    pub group: &'static str,
    /// What the presets choose, e.g. "Speaker type".
    pub label: &'static str,
    /// Name, and value per feature id in the shown unit.
    pub presets: &'static [(&'static str, &'static [(&'static str, f64)])],
}

impl Catalog {
    pub fn features(&self) -> impl Iterator<Item = &'static Feature> {
        self.sections
            .iter()
            .flat_map(|section| section.groups)
            .flat_map(|group| group.features)
    }

    pub fn feature(&self, id: &str) -> Option<&'static Feature> {
        self.features().find(|feature| feature.id == id)
    }
}

/// The catalog for a card and the card's proper name, if it is a known one.
pub fn find(card: &CardInfo) -> Option<(&'static str, &'static Catalog)> {
    ca0132::find(card).or_else(|| soundcore::find(card))
}

/// Equalizer presets of Creative's drivers, in dB per band from 31 Hz to 16 kHz.
/// Taken from the Linux driver, rounded to 1 dB steps.
pub(crate) const CREATIVE_EQ_PRESETS: &[(&str, &[i64])] = &[
    ("Flat", &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("Acoustic", &[0, 1, 2, 0, 0, 0, 0, 2, 2, 2]),
    ("Classical", &[0, 6, 6, 3, 0, 0, 0, 0, 3, 3]),
    ("Country", &[-1, 0, 1, 1, 1, 0, 0, 2, 3, 4]),
    ("Dance", &[-1, 2, 3, 4, -1, -1, 0, 0, 4, 4]),
    ("Jazz", &[0, 0, 1, 4, 4, 4, 0, 1, 3, 3]),
    ("New Age", &[0, 2, 2, 0, 0, 0, 1, 2, 2, 2]),
    ("Pop", &[-2, 0, 2, 2, 0, -1, -1, 0, 3, 6]),
    ("Rock", &[-1, -1, 1, 2, -1, -1, 0, 0, 4, 4]),
    ("Vocal", &[-2, -1, -1, 0, 3, 4, 3, 0, 0, 1]),
];

#[cfg(test)]
#[test]
fn units_name_the_scale() {
    let scale = |low, high, unit: &str| {
        Some(Scale {
            low,
            high,
            unit: unit.into(),
        })
    };
    assert_eq!(
        Unit::Percent.scale(scale(0.0, 1.0, "")),
        scale(0.0, 100.0, "%")
    );
    // ALSA percent controls keep showing their raw 0..100.
    assert_eq!(Unit::Percent.scale(scale(-30.0, 0.0, "dB")), None);
    assert_eq!(
        Unit::Seconds.scale(scale(0.0, 0.015, "")),
        scale(0.0, 15.0, "ms")
    );
    assert_eq!(
        Unit::Hertz.scale(scale(10.0, 1000.0, "")),
        scale(10.0, 1000.0, "Hz")
    );
    assert_eq!(
        Unit::Auto.scale(scale(-24.0, 24.0, "dB")),
        scale(-24.0, 24.0, "dB")
    );
    assert_eq!(Unit::Decibel.scale(None), None);
}

pub(crate) fn requirement(catalog: Option<&Catalog>, group: &str) -> Option<String> {
    catalog?
        .requires
        .iter()
        .find(|(id, _)| *id == group)
        .map(|(_, feature)| feature.to_string())
}

/// The choice feature and item a group only applies with.
pub(crate) fn applies_with(catalog: Option<&Catalog>, group: &str) -> Option<(String, i64)> {
    catalog?
        .applies_with
        .iter()
        .find(|(id, _, _)| *id == group)
        .map(|(_, feature, item)| (feature.to_string(), *item))
}
