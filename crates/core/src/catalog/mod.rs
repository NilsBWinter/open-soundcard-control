//! What the raw controls of a card mean. Supporting another card with an ALSA
//! driver is mostly a new table here; unknown cards still get every control in
//! the "Advanced" section.

mod ca0132;

use crate::model::CardInfo;

/// How a value is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Plain number, or dB when the driver reports a scale.
    Auto,
    Percent,
    /// The control counts in steps of 10 Hz.
    TenHertz,
    Degrees,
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
    /// Control that selects a preset inside the driver, and its neutral item.
    pub driver_preset: Option<(&'static str, i64)>,
    /// Value of a band at 0 dB, with one step per dB.
    pub zero: i64,
    /// Name and gain in dB per band.
    pub presets: &'static [(&'static str, &'static [i64])],
}

#[derive(Debug, Clone, Copy)]
pub struct Catalog {
    pub sections: &'static [Section],
    pub equalizer: Option<Equalizer>,
    /// Group id and the toggle feature it depends on.
    pub requires: &'static [(&'static str, &'static str)],
    /// Controls that are neither shown nor listed under "Advanced".
    pub hidden: &'static [&'static str],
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
    ca0132::find(card)
}

pub(crate) fn requirement(catalog: Option<&Catalog>, group: &str) -> Option<String> {
    catalog?
        .requires
        .iter()
        .find(|(id, _)| *id == group)
        .map(|(_, feature)| feature.to_string())
}
