//! A card as the UI sees it: named features in sections instead of raw controls.

use serde::Serialize;

use crate::catalog::{self, Catalog, Equalizer, Unit};
use crate::headphones::{Headphone, InCard, InUse};
use crate::model::{CardInfo, ControlKey, Error, Interface, Kind, RawControl, Result, Scale};
use crate::platform::Card;
use crate::profiles::{OutputProfile, Profile};
use crate::sbcommand;
use crate::store::{self, Store};
use crate::user_presets::UserPreset;

mod headphones;
mod profile;
mod volume;
pub use headphones::{HeadphonesView, Limit};
pub use profile::{Applied, OutputView, ProfilesView};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub card: CardInfo,
    /// Whether the card has a catalog. Without one, everything is "Advanced".
    pub known: bool,
    pub sections: Vec<SectionView>,
    pub equalizer: Option<EqualizerView>,
    pub profiles: Option<ProfilesView>,
    pub headphones: Option<HeadphonesView>,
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
    /// Id of a choice, and the item it needs for this group to apply.
    pub applies_with: Option<(String, i64)>,
    pub features: Vec<FeatureView>,
    /// Ready-made settings for this group.
    pub presets: Option<GroupPresetsView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroupPresetsView {
    /// What the presets choose, e.g. "Speaker type".
    pub label: String,
    pub names: Vec<String>,
    /// The preset the group's values match.
    pub active: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureView {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub values: Vec<i64>,
    pub writable: bool,
    pub unit: Unit,
    pub scale: Option<Scale>,
    pub confirm_increase: bool,
    /// False while it does nothing, such as a speaker's level in a speaker
    /// setup without that speaker.
    pub applies: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EqualizerView {
    pub bands: Vec<String>,
    pub presets: Vec<String>,
    /// The preset the bands currently match.
    pub active: Option<String>,
    /// The user's own presets among `presets`; only these can be deleted.
    pub own: Vec<String>,
}

pub struct Mixer {
    card: Box<dyn Card>,
    info: CardInfo,
    catalog: Option<&'static Catalog>,
    /// Sound Blaster Command's presets, read once when the card is opened.
    imported: Vec<sbcommand::Preset>,
    /// The user's own equalizer presets.
    own: Store<UserPreset>,
    profiles: Store<Profile>,
    /// The profile per output.
    outputs: Store<OutputProfile>,
    /// The output seen by the last `follow_output`.
    last_output: Option<String>,
    /// The profile kept in place after an output switch.
    keeping: Option<profile::Keeping>,
    /// The user's own headphones, the one in use per output, and the
    /// correction the card's equalizer holds now.
    headphones: Store<Headphone>,
    in_use: Store<InUse>,
    in_card: Store<InCard>,
    /// The output item seen by the last `follow_gain`.
    gain_output: Option<i64>,
    /// The volume each output had last, and what `follow_volume` saw.
    volumes: Store<volume::OutputVolume>,
    seen: Option<volume::Seen>,
}

/// An equalizer preset for the current output, in dB.
#[derive(Debug, Clone, PartialEq)]
struct Preset {
    name: String,
    preamp: Option<f64>,
    bands: Vec<f64>,
}

/// Where `db` lies on a band control: by its dB scale, else one step per dB
/// counted from `zero`.
fn position(kind: &Kind, scale: Option<&Scale>, zero: i64, db: f64) -> i64 {
    match (kind, scale) {
        (Kind::Range { min, max, .. }, Some(s)) if s.unit == "dB" && s.high > s.low => {
            min + ((db - s.low) / (s.high - s.low) * (max - min) as f64).round() as i64
        }
        _ => zero + db.round() as i64,
    }
}

/// The inverse of [`position`].
fn decibels(kind: &Kind, scale: Option<&Scale>, zero: i64, value: i64) -> f64 {
    match (kind, scale) {
        (Kind::Range { min, max, .. }, Some(s)) if s.unit == "dB" && max > min => {
            s.low + (value - min) as f64 / (max - min) as f64 * (s.high - s.low)
        }
        _ => (value - zero) as f64,
    }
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
        let imported = catalog
            .and_then(|catalog| catalog.equalizer?.sbcommand)
            .map(|sbcommand| sbcommand::equalizer_presets(sbcommand.product))
            .unwrap_or_default();
        Self {
            card,
            info,
            catalog,
            imported,
            own: Store::default(),
            profiles: Store::default(),
            outputs: Store::default(),
            last_output: None,
            keeping: None,
            headphones: Store::default(),
            in_use: Store::default(),
            in_card: Store::default(),
            gain_output: None,
            volumes: Store::default(),
            seen: None,
        }
    }

    /// The folder for the user's presets and profiles. Without one they
    /// last only as long as the mixer.
    pub fn with_storage(mut self, folder: &std::path::Path) -> Self {
        self.own = Store::load(folder.join("equalizer-presets.json"));
        self.profiles = Store::load(folder.join("profiles.json"));
        self.outputs = Store::load(folder.join("output-profiles.json"));
        self.headphones = Store::load(folder.join("headphones.json"));
        self.in_use = Store::load(folder.join("headphones-in-use.json"));
        self.in_card = Store::load(folder.join("correction-in-card.json"));
        self.volumes = Store::load(folder.join("output-volumes.json"));
        self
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
                        let mut control = feature.present(controls.swap_remove(position));
                        self.take_out_correction(feature.id, &mut control);
                        Some(FeatureView {
                            id: feature.id.into(),
                            label: feature.label.into(),
                            unit: feature.unit,
                            confirm_increase: feature.confirm_increase,
                            scale: control.scale,
                            kind: control.kind,
                            values: control.values,
                            writable: control.writable,
                            applies: true,
                        })
                    })
                    .collect();
                if !features.is_empty() {
                    groups.push(GroupView {
                        id: group.id.into(),
                        label: group.label.into(),
                        help: group.help.into(),
                        requires: catalog::requirement(self.catalog, group.id),
                        applies_with: catalog::applies_with(self.catalog, group.id),
                        presets: self.group_presets(group.id, &features),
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

        self.mark_applies(&mut sections);

        let equalizer = self
            .catalog
            .and_then(|catalog| catalog.equalizer)
            .and_then(|equalizer| self.equalizer_view(&equalizer, &sections));

        let profiles = self.profiles_view(&sections);
        let headphones = self.headphones_view();

        let hidden = self.catalog.map_or(&[][..], |catalog| catalog.hidden);
        controls.retain(|control| !hidden.contains(&control.key.name.as_str()));
        sections.extend(advanced(controls));

        Ok(Snapshot {
            card: self.info.clone(),
            known: self.catalog.is_some(),
            sections,
            equalizer,
            profiles,
            headphones,
        })
    }

    /// Changes one feature. One value applies to all channels. Afterwards
    /// the volume is kept within the limit of the headphone in use.
    pub fn set(&self, id: &str, values: &[i64]) -> Result<()> {
        // A higher headphone gain: the volume goes down first.
        let gain = self
            .catalog
            .and_then(|c| c.headphones?.gain)
            .map(|(g, _)| g);
        if gain == Some(id) {
            self.keep_limit_at(values.first().copied())?;
        }
        self.set_only(id, values)?;
        self.keep_limit().map(|_| ())
    }

    fn set_only(&self, id: &str, values: &[i64]) -> Result<()> {
        if let Some(equalizer) = self.equalizer() {
            if let Some(band) = equalizer.bands.iter().position(|b| *b == id) {
                return self.set_band(&equalizer, band, values);
            }
        }
        // Choices named by the catalog also limit what may be written.
        let (key, control) = self.presented(id)?;
        let values = control.sanitize(values)?;
        let Some(catalog) = self.catalog else {
            return self.card.write(&key, &values);
        };
        let choice = values.first().copied();
        let mut written = match catalog.feature(id) {
            Some(feature) => feature.driver_values(values),
            None => values,
        };
        // The equalizer preamp also holds a headphone's correction.
        if self.equalizer_slot(id).is_some() {
            self.put_in_correction(id, &control, &mut written);
            written = self.card.control(&key)?.sanitize(&written)?;
        }
        match self.card.write(&key, &written) {
            Ok(()) => self.write_linked(catalog, id, choice).map(|_| ()),
            // A driver may refuse a value that does not fit a linked control
            // yet (the AE-5 Plus refuses 5.1 speakers while the channel
            // layout is stereo): then the linked controls go first.
            Err(error) => {
                if !self.write_linked(catalog, id, choice)? {
                    return Err(error);
                }
                self.card.write(&key, &written)
            }
        }
    }

    /// Whether a choice's current item (shown position) lets `items` apply.
    /// An item the catalog does not know counts as applying.
    fn item_applies(item: i64, items: &[i64]) -> bool {
        item < 0 || items.contains(&item)
    }

    /// Marks the features that do nothing with the current choices.
    fn mark_applies(&self, sections: &mut [SectionView]) {
        let Some(catalog) = self.catalog else { return };
        let value = |sections: &[SectionView], id: &str| {
            sections
                .iter()
                .flat_map(|section| &section.groups)
                .flat_map(|group| &group.features)
                .find(|feature| feature.id == id)
                .and_then(|feature| feature.values.first().copied())
        };
        for rule in catalog.feature_applies {
            let Some(item) = value(sections, rule.choice) else {
                continue;
            };
            if Self::item_applies(item, rule.items) {
                continue;
            }
            let features = sections
                .iter_mut()
                .flat_map(|section| &mut section.groups)
                .flat_map(|group| &mut group.features);
            for feature in features.filter(|f| rule.features.contains(&f.id.as_str())) {
                feature.applies = false;
            }
        }
    }

    /// Whether feature `id` does anything with the current choices.
    pub(super) fn applies(&self, id: &str) -> bool {
        let Some(catalog) = self.catalog else {
            return true;
        };
        catalog
            .feature_applies
            .iter()
            .filter(|rule| rule.features.contains(&id))
            .all(|rule| match self.presented(rule.choice) {
                Ok((_, control)) => control
                    .values
                    .first()
                    .is_none_or(|item| Self::item_applies(*item, rule.items)),
                Err(_) => true,
            })
    }

    /// Writes the controls linked to a choice; returns whether any changed.
    fn write_linked(&self, catalog: &Catalog, id: &str, choice: Option<i64>) -> Result<bool> {
        let mut changed = false;
        for linked in catalog.linked.iter().filter(|linked| linked.feature == id) {
            let value = choice
                .and_then(|choice| usize::try_from(choice).ok())
                .and_then(|choice| linked.values.get(choice).copied());
            let Some(value) = value.filter(|value| *value != catalog::Linked::KEEP) else {
                continue;
            };
            let key = ControlKey::mixer(linked.control);
            let control = self.card.control(&key)?;
            if control.values.first() == Some(&value)
                || control.values.first() == linked.unless.as_ref()
            {
                continue;
            }
            self.card.write(&key, &control.sanitize(&[value])?)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Applies one of a group's ready-made settings. What it would raise,
    /// where raising asks first, is left alone.
    pub fn apply_group_preset(&self, group: &str, name: &str) -> Result<()> {
        let settings = self
            .catalog
            .into_iter()
            .flat_map(|catalog| catalog.presets)
            .filter(|presets| presets.group == group)
            .flat_map(|presets| presets.presets)
            .find(|(preset, _)| *preset == name)
            .map(|(_, settings)| *settings)
            .ok_or_else(|| Error::NoSuchPreset(name.into()))?;
        for (id, value) in settings {
            let (_, control) = self.presented(id)?;
            let target = profile::target(&control, &[*value]);
            let louder = target.iter().zip(&control.values).any(|(t, c)| t > c);
            let careful = self
                .catalog
                .and_then(|catalog| catalog.feature(id))
                .is_some_and(|feature| feature.confirm_increase);
            if target != control.values && !(careful && louder) {
                self.set(id, &target)?;
            }
        }
        Ok(())
    }

    /// A group's presets as the UI sees them, with the one the current
    /// values match.
    fn group_presets(&self, group: &str, features: &[FeatureView]) -> Option<GroupPresetsView> {
        let presets = self
            .catalog?
            .presets
            .iter()
            .find(|presets| presets.group == group)?;
        let matches = |settings: &[(&str, f64)]| {
            settings.iter().all(|(id, value)| {
                features.iter().any(|feature| {
                    feature.id == *id && profile::target_of(feature, &[*value]) == feature.values
                })
            })
        };
        Some(GroupPresetsView {
            label: presets.label.into(),
            names: presets
                .presets
                .iter()
                .map(|(name, _)| name.to_string())
                .collect(),
            active: presets
                .presets
                .iter()
                .find(|(_, settings)| matches(settings))
                .map(|(name, _)| name.to_string()),
        })
    }

    /// The control behind a feature, as the catalog presents it.
    fn presented(&self, id: &str) -> Result<(ControlKey, RawControl)> {
        let key = self.key(id)?;
        let mut control = self.card.control(&key)?;
        if let Some(feature) = self.catalog.and_then(|catalog| catalog.feature(id)) {
            control = feature.present(control);
            self.take_out_correction(id, &mut control);
        }
        Ok((key, control))
    }

    pub fn apply_equalizer_preset(&self, name: &str) -> Result<()> {
        let no_preset = || Error::NoSuchPreset(name.into());
        let equalizer = self.equalizer().ok_or_else(no_preset)?;
        let preset = self
            .presets(&equalizer)
            .into_iter()
            .find(|preset| preset.name == name)
            .ok_or_else(no_preset)?;
        let values = equalizer
            .bands
            .iter()
            .zip(&preset.bands)
            .map(|(id, db)| {
                let (_, control) = self.presented(id)?;
                let mut value = [position(
                    &control.kind,
                    control.scale.as_ref(),
                    equalizer.zero,
                    *db,
                )];
                self.put_in_correction(id, &control, &mut value);
                Ok(value[0])
            })
            .collect::<Result<Vec<_>>>()?;
        if let (Some(id), Some(db)) = (equalizer.preamp, preset.preamp) {
            let (key, control) = self.presented(id)?;
            let mut target = [position(
                &control.kind,
                control.scale.as_ref(),
                equalizer.zero,
                db,
            )];
            // Raising it can be loud, so only the user does that, when asked.
            if control
                .values
                .first()
                .is_some_and(|current| target[0] <= *current)
            {
                self.put_in_correction(id, &control, &mut target);
                self.card
                    .write(&key, &self.card.control(&key)?.sanitize(&target)?)?;
            }
        }
        self.write_equalizer(&equalizer, &values)
    }

    fn equalizer(&self) -> Option<Equalizer> {
        self.catalog?.equalizer
    }

    /// Saves the bands and the preamp as they are now under `name`, replacing
    /// the user's own preset of that name.
    pub fn save_equalizer_preset(&mut self, name: &str) -> Result<()> {
        let name = store::clean_name(name)?;
        let equalizer = self
            .equalizer()
            .ok_or_else(|| Error::NoSuchPreset(name.clone()))?;
        if self
            .builtin_presets(&equalizer)
            .iter()
            .any(|preset| preset.name == name)
        {
            return Err(Error::NameTaken(name));
        }
        let gain = |id: &str| -> Result<f64> {
            let (_, control) = self.presented(id)?;
            let value = *control
                .values
                .first()
                .ok_or_else(|| Error::NoSuchControl(id.into()))?;
            let db = decibels(&control.kind, control.scale.as_ref(), equalizer.zero, value);
            // Tenths of a dB are as fine as any card goes.
            Ok((db * 10.0).round() / 10.0)
        };
        let bands = equalizer
            .bands
            .iter()
            .map(|id| gain(id))
            .collect::<Result<Vec<_>>>()?;
        let preamp = equalizer.preamp.map(gain).transpose()?;
        self.own.put(UserPreset {
            name,
            preamp,
            bands,
        })
    }

    pub fn delete_equalizer_preset(&mut self, name: &str) -> Result<()> {
        self.own.remove(name)
    }

    /// The presets on offer: the user's own first, then the built-in ones.
    fn presets(&self, equalizer: &Equalizer) -> Vec<Preset> {
        let mut presets = self.own_presets(equalizer);
        presets.extend(self.builtin_presets(equalizer));
        presets
    }

    /// The user's presets that fit this equalizer.
    fn own_presets(&self, equalizer: &Equalizer) -> Vec<Preset> {
        self.own
            .items()
            .iter()
            .filter(|preset| preset.bands.len() == equalizer.bands.len())
            .map(|preset| Preset {
                name: preset.name.clone(),
                preamp: preset.preamp,
                bands: preset.bands.clone(),
            })
            .collect()
    }

    /// Sound Blaster Command's presets for the current output if it is
    /// installed, else the catalog's.
    fn builtin_presets(&self, equalizer: &Equalizer) -> Vec<Preset> {
        if let Some(sbcommand) = equalizer.sbcommand {
            let output = self
                .presented(sbcommand.output)
                .ok()
                .and_then(|(_, control)| usize::try_from(*control.values.first()?).ok())
                .and_then(|index| sbcommand.settings.get(index).copied());
            let imported: Vec<Preset> = self
                .imported
                .iter()
                .filter_map(|preset| {
                    let setting = output
                        .and_then(|output| preset.settings.iter().find(|s| s.output == output))
                        .or(preset.settings.first())?;
                    (setting.bands.len() == equalizer.bands.len()).then(|| Preset {
                        name: preset.name.clone(),
                        preamp: setting.preamp,
                        bands: setting.bands.clone(),
                    })
                })
                .collect();
            if !imported.is_empty() {
                return imported;
            }
        }
        equalizer
            .presets
            .iter()
            .map(|(name, gains)| Preset {
                name: name.to_string(),
                preamp: None,
                bands: gains.iter().map(|gain| *gain as f64).collect(),
            })
            .collect()
    }

    fn equalizer_view(
        &self,
        equalizer: &Equalizer,
        sections: &[SectionView],
    ) -> Option<EqualizerView> {
        let gains = equalizer
            .bands
            .iter()
            .map(|id| {
                sections
                    .iter()
                    .flat_map(|section| &section.groups)
                    .flat_map(|group| &group.features)
                    .find(|feature| feature.id == *id)
                    .map(|f| decibels(&f.kind, f.scale.as_ref(), equalizer.zero, f.values[0]))
            })
            .collect::<Option<Vec<_>>>()?;
        let presets = self.presets(equalizer);
        // Within half a step of 0.1 dB.
        let matches = |preset: &Preset| {
            preset.bands.len() == gains.len()
                && preset
                    .bands
                    .iter()
                    .zip(&gains)
                    .all(|(a, b)| (a - b).abs() < 0.05)
        };
        Some(EqualizerView {
            bands: equalizer.bands.iter().map(|id| id.to_string()).collect(),
            active: presets.iter().find(|p| matches(p)).map(|p| p.name.clone()),
            own: self
                .own_presets(equalizer)
                .into_iter()
                .map(|preset| preset.name)
                .collect(),
            presets: presets.into_iter().map(|preset| preset.name).collect(),
        })
    }

    fn set_band(&self, equalizer: &Equalizer, band: usize, values: &[i64]) -> Result<()> {
        let id = equalizer.bands[band];
        let (key, shown) = self.presented(id)?;
        // What the user set, then with a headphone's correction.
        let mut target = shown.sanitize(values)?;
        self.put_in_correction(id, &shown, &mut target);
        let target = self.card.control(&key)?.sanitize(&target)?;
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
                // One step quieter (louder only at the bottom of the range),
                // small enough not to be heard.
                let mut detour = control.sanitize(&[target[0] - 1])?;
                if detour == target {
                    detour = control.sanitize(&[target[0] + 1])?;
                }
                self.card.write(&key, &detour)?;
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
            applies_with: None,
            presets: None,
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
            0 => control.label,
            index => format!("{} {}", control.label, index + 1),
        },
        kind: control.kind,
        values: control.values,
        writable: control.writable,
        unit: Unit::Auto,
        scale: control.scale,
        confirm_increase: false,
        applies: true,
    }
}

#[cfg(test)]
mod tests;
