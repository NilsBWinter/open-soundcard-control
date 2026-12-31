//! A card as the UI sees it: named features in sections instead of raw controls.

use serde::Serialize;

use crate::catalog::{self, Catalog, Equalizer, Unit};
use crate::model::{CardInfo, ControlKey, Error, Interface, Kind, RawControl, Result};
use crate::platform::Card;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub card: CardInfo,
    /// Whether the card has a catalog. Without one, everything is "Advanced".
    pub known: bool,
    pub sections: Vec<SectionView>,
    pub equalizer: Option<EqualizerView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SectionView {
    pub id: String,
    pub label: String,
    pub groups: Vec<GroupView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroupView {
    pub id: String,
    pub label: String,
    pub help: String,
    /// Id of the toggle that has to be on for this group to do anything.
    pub requires: Option<String>,
    pub features: Vec<FeatureView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureView {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub values: Vec<i64>,
    pub writable: bool,
    pub unit: Unit,
    pub db_range: Option<(f64, f64)>,
    pub confirm_increase: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EqualizerView {
    pub bands: Vec<String>,
    pub presets: Vec<String>,
    /// The preset the bands currently match.
    pub active: Option<String>,
}

pub struct Mixer {
    card: Box<dyn Card>,
    info: CardInfo,
    catalog: Option<&'static Catalog>,
}

/// Lists the cards, using proper names for known ones.
pub fn list_cards() -> Result<Vec<CardInfo>> {
    let mut cards = crate::platform::list_cards()?;
    // Known cards first, so the UI starts with one of those.
    cards.sort_by_key(|card| catalog::find(card).is_none());
    Ok(cards.into_iter().map(with_proper_name).collect())
}

fn with_proper_name(mut info: CardInfo) -> CardInfo {
    if let Some((name, _)) = catalog::find(&info) {
        info.name = name.into();
    }
    info
}

impl Mixer {
    pub fn open(id: &str) -> Result<Self> {
        Ok(Self::new(crate::platform::open_card(id)?))
    }

    pub fn new(card: Box<dyn Card>) -> Self {
        let catalog = catalog::find(card.info()).map(|(_, catalog)| catalog);
        let info = with_proper_name(card.info().clone());
        Self {
            card,
            info,
            catalog,
        }
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let mut controls = self.card.controls()?;
        let mut sections = Vec::new();

        for section in self.catalog.iter().flat_map(|catalog| catalog.sections) {
            let mut groups = Vec::new();
            for group in section.groups {
                let features: Vec<_> = group
                    .features
                    .iter()
                    .filter_map(|feature| {
                        // Drivers differ between versions and card variants:
                        // show what is there instead of failing.
                        let key = ControlKey::mixer(feature.control);
                        let position = controls.iter().position(|c| c.key == key)?;
                        let control = controls.swap_remove(position);
                        Some(FeatureView {
                            id: feature.id.into(),
                            label: feature.label.into(),
                            unit: feature.unit,
                            confirm_increase: feature.confirm_increase,
                            db_range: control.db_range.filter(|_| feature.unit == Unit::Auto),
                            kind: control.kind,
                            values: control.values,
                            writable: control.writable,
                        })
                    })
                    .collect();
                if !features.is_empty() {
                    groups.push(GroupView {
                        id: group.id.into(),
                        label: group.label.into(),
                        help: group.help.into(),
                        requires: catalog::requirement(self.catalog, group.id),
                        features,
                    });
                }
            }
            if !groups.is_empty() {
                sections.push(SectionView {
                    id: section.id.into(),
                    label: section.label.into(),
                    groups,
                });
            }
        }

        let equalizer = self
            .catalog
            .and_then(|catalog| catalog.equalizer)
            .and_then(|equalizer| equalizer_view(&equalizer, &sections));

        let hidden = self.catalog.map_or(&[][..], |catalog| catalog.hidden);
        controls.retain(|control| !hidden.contains(&control.key.name.as_str()));
        sections.extend(advanced(controls));

        Ok(Snapshot {
            card: self.info.clone(),
            known: self.catalog.is_some(),
            sections,
            equalizer,
        })
    }

    /// Changes one feature. One value applies to all channels.
    pub fn set(&self, id: &str, values: &[i64]) -> Result<()> {
        if let Some(equalizer) = self.equalizer() {
            if let Some(band) = equalizer.bands.iter().position(|b| *b == id) {
                return self.set_band(&equalizer, band, values);
            }
        }
        let key = self.key(id)?;
        let values = self.card.control(&key)?.sanitize(values)?;
        self.card.write(&key, &values)
    }

    pub fn apply_equalizer_preset(&self, name: &str) -> Result<()> {
        let no_preset = || Error::NoSuchPreset(name.into());
        let equalizer = self.equalizer().ok_or_else(no_preset)?;
        let (_, gains) = equalizer
            .presets
            .iter()
            .find(|(preset, _)| *preset == name)
            .ok_or_else(no_preset)?;
        let values: Vec<i64> = gains.iter().map(|gain| equalizer.zero + gain).collect();
        self.write_equalizer(&equalizer, &values)
    }

    fn equalizer(&self) -> Option<Equalizer> {
        self.catalog?.equalizer
    }

    fn set_band(&self, equalizer: &Equalizer, band: usize, values: &[i64]) -> Result<()> {
        let key = self.key(equalizer.bands[band])?;
        let target = self.card.control(&key)?.sanitize(values)?;
        let driver_preset_active = match equalizer.driver_preset {
            Some((control, neutral)) => {
                self.card.control(&ControlKey::mixer(control))?.values != [neutral]
            }
            None => false,
        };
        if !driver_preset_active {
            return self.card.write(&key, &target);
        }
        // Another program chose a driver preset, so the card is not playing
        // what the bands say. Make all of them true, including the new one.
        let mut all = equalizer
            .bands
            .iter()
            .map(|id| Ok(self.card.control(&self.key(id)?)?.values[0]))
            .collect::<Result<Vec<_>>>()?;
        all[band] = target[0];
        self.write_equalizer(equalizer, &all)
    }

    /// Writes all bands so that the card really plays them.
    ///
    /// The CA0132 driver's own presets change the sound but not the band
    /// controls, and the driver ignores a write that repeats a band's last
    /// value. So: set the driver preset to neutral, then move every band away
    /// from its target and back.
    fn write_equalizer(&self, equalizer: &Equalizer, values: &[i64]) -> Result<()> {
        if let Some((control, neutral)) = equalizer.driver_preset {
            let key = ControlKey::mixer(control);
            if self.card.control(&key)?.values != [neutral] {
                self.card.write(&key, &[neutral])?;
            }
        }
        for (id, value) in equalizer.bands.iter().zip(values) {
            let key = self.key(id)?;
            let control = self.card.control(&key)?;
            let target = control.sanitize(&[*value])?;
            if control.values == target {
                // One step off, small enough not to be heard.
                let detour = if target[0] < equalizer.zero {
                    target[0] + 1
                } else {
                    target[0] - 1
                };
                self.card.write(&key, &control.sanitize(&[detour])?)?;
            }
            self.card.write(&key, &target)?;
        }
        Ok(())
    }

    fn key(&self, id: &str) -> Result<ControlKey> {
        if let Some(feature) = self.catalog.and_then(|catalog| catalog.feature(id)) {
            return Ok(ControlKey::mixer(feature.control));
        }
        parse_raw_id(id).ok_or_else(|| Error::NoSuchControl(id.into()))
    }
}

fn equalizer_view(equalizer: &Equalizer, sections: &[SectionView]) -> Option<EqualizerView> {
    let gains = equalizer
        .bands
        .iter()
        .map(|id| {
            sections
                .iter()
                .flat_map(|section| &section.groups)
                .flat_map(|group| &group.features)
                .find(|feature| feature.id == *id)
                .map(|feature| feature.values[0] - equalizer.zero)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(EqualizerView {
        bands: equalizer.bands.iter().map(|id| id.to_string()).collect(),
        presets: equalizer
            .presets
            .iter()
            .map(|(n, _)| n.to_string())
            .collect(),
        active: equalizer
            .presets
            .iter()
            .find(|(_, preset)| **preset == gains[..])
            .map(|(name, _)| name.to_string()),
    })
}

fn raw_id(key: &ControlKey) -> String {
    let interface = match key.interface {
        Interface::Mixer => "mixer",
        Interface::Card => "card",
    };
    format!("raw:{interface}:{}:{}", key.index, key.name)
}

fn parse_raw_id(id: &str) -> Option<ControlKey> {
    // The name comes last because it may contain colons.
    let mut parts = id.strip_prefix("raw:")?.splitn(3, ':');
    Some(ControlKey {
        interface: match parts.next()? {
            "mixer" => Interface::Mixer,
            "card" => Interface::Card,
            _ => return None,
        },
        index: parts.next()?.parse().ok()?,
        name: parts.next()?.into(),
    })
}

/// Everything the catalog does not describe, so no control is out of reach.
fn advanced(controls: Vec<RawControl>) -> Option<SectionView> {
    let (jacks, others): (Vec<_>, Vec<_>) = controls
        .into_iter()
        .partition(|control| control.key.interface == Interface::Card);
    let groups: Vec<_> = [
        ("other", "Other controls", "Controls without a page of their own, as named by the driver.", others),
        ("jacks", "Connections", "What the card detects. \"Phantom\" jacks cannot be detected and always read as connected.", jacks),
    ]
    .into_iter()
    .filter(|(.., controls)| !controls.is_empty())
    .map(|(id, label, help, mut controls)| {
        controls.sort_by(|a, b| (&a.key.name, a.key.index).cmp(&(&b.key.name, b.key.index)));
        GroupView {
            id: id.into(),
            label: label.into(),
            help: help.into(),
            requires: None,
            features: controls.into_iter().map(raw_feature).collect(),
        }
    })
    .collect();
    (!groups.is_empty()).then(|| SectionView {
        id: "advanced".into(),
        label: "Advanced".into(),
        groups,
    })
}

fn raw_feature(control: RawControl) -> FeatureView {
    FeatureView {
        id: raw_id(&control.key),
        label: match control.key.index {
            0 => control.key.name,
            index => format!("{} {}", control.key.name, index + 1),
        },
        kind: control.kind,
        values: control.values,
        writable: control.writable,
        unit: Unit::Auto,
        db_range: control.db_range,
        confirm_increase: false,
    }
}

#[cfg(test)]
mod tests;
