//! A volume per output. Windows has one volume for the card, whichever
//! output plays; after the headphones' volume limit the speakers would come
//! back far too quiet. So the mixer remembers the volume each output had
//! last and puts it back when the card switches to that output.

use serde::{Deserialize, Serialize};

use super::{decibels, position, Mixer};
use crate::model::{ControlKey, Kind, Result};
use crate::store::Named;

/// The volume an output had last, in dB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputVolume {
    /// The output as the card names it, e.g. "Speakers".
    pub output: String,
    pub db: f64,
}

impl Named for OutputVolume {
    fn name(&self) -> &str {
        &self.output
    }
    fn set_name(&mut self, name: String) {
        self.output = name;
    }
}

/// What `follow_volume` saw last: the output item and its volume in dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Seen {
    output: i64,
    db: f64,
}

impl Mixer {
    /// The volume control in dB, if the catalog names one.
    fn level_key(&self) -> Option<ControlKey> {
        let (level, _) = self.catalog?.headphones?.limit?;
        Some(ControlKey::mixer(level))
    }

    /// The current output item and its name.
    fn output_now(&self) -> Option<(i64, String)> {
        let (_, control) = self.presented(self.catalog?.output?).ok()?;
        let item = *control.values.first()?;
        Some((item, self.output_name(item)?))
    }

    /// Call regularly and after every change: remembers the volume of the
    /// output that plays, and after a switch puts back the volume the new
    /// output had last, never above its volume limit. The first call only
    /// looks.
    pub fn follow_volume(&mut self) -> Result<()> {
        let (Some(key), Some((output, name))) = (self.level_key(), self.output_now()) else {
            return Ok(());
        };
        let control = self.card.control(&key)?;
        let Some(value) = control.values.first().copied() else {
            return Ok(());
        };
        let scale = control.scale.as_ref();
        let mut db = decibels(&control.kind, scale, 0, value);
        if let Some(before) = self.seen.filter(|seen| seen.output != output) {
            // The volume before the switch belonged to the old output.
            if let Some(old) = self.output_name(before.output) {
                self.volumes.put(OutputVolume {
                    output: old,
                    db: before.db,
                })?;
            }
            if let Some(saved) = self.volumes.get(&name).map(|volume| volume.db) {
                let wanted = match self.limit(None) {
                    Some(limit) => saved.min(limit.cap),
                    None => saved,
                };
                let mut target = position(&control.kind, scale, 0, wanted);
                if decibels(&control.kind, scale, 0, target) > wanted + 0.005 {
                    target -= 1;
                }
                let target = control.sanitize(&[target])?;
                self.card.write(&key, &target)?;
                db = decibels(&control.kind, scale, 0, target[0]);
            }
        }
        self.seen = Some(Seen { output, db });
        Ok(())
    }

    /// The name of output item `item`.
    fn output_name(&self, item: i64) -> Option<String> {
        let (_, control) = self.presented(self.catalog?.output?).ok()?;
        match control.kind {
            Kind::Choice { items } => items.get(usize::try_from(item).ok()?).cloned(),
            _ => None,
        }
    }
}
