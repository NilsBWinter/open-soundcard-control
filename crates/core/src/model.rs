use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sound system error in {call}: {message}")]
    System { call: &'static str, message: String },
    #[error("the card has no control named \"{0}\"")]
    NoSuchControl(String),
    #[error("\"{0}\" is read-only")]
    ReadOnly(String),
    #[error("\"{name}\" does not accept the value {value}")]
    InvalidValue { name: String, value: i64 },
    #[error("no equalizer preset named \"{0}\"")]
    NoSuchPreset(String),
    #[error("a name needs 1 to 60 characters, not \"{0}\"")]
    InvalidName(String),
    #[error("\"{0}\" is the name of a built-in preset; choose another one")]
    NameTaken(String),
    #[error("nothing named \"{0}\"")]
    NotFound(String),
    #[error("there is already one named \"{0}\"")]
    Exists(String),
    #[error("cannot import: {0}")]
    InvalidFile(String),
    #[error("could not save: {0}")]
    Storage(String),
    #[error("no sound card \"{0}\"")]
    NoSuchCard(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// What the operating system reports about a card.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardInfo {
    /// Stable for as long as the card is present; used to open it.
    pub id: String,
    pub name: String,
    /// Hardware identification used to pick a catalog. On Linux this is the
    /// ALSA component string, e.g. `HDA:11020011,11020191,00100918`.
    pub components: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Interface {
    Mixer,
    /// Card-level state such as jack detection.
    Card,
}

/// Identifies a raw control. Not the numeric id, which can change between boots.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlKey {
    pub interface: Interface,
    pub name: String,
    pub index: u32,
}

impl ControlKey {
    pub fn mixer(name: &str) -> Self {
        Self {
            interface: Interface::Mixer,
            name: name.into(),
            index: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind {
    Toggle,
    Range { min: i64, max: i64, step: i64 },
    Choice { items: Vec<String> },
}

/// What the values of a range stand for: `min` shows as `low`, `max` as `high`,
/// linear in between.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scale {
    pub low: f64,
    pub high: f64,
    /// "dB", or empty for a plain number.
    pub unit: String,
}

/// A control as the driver exposes it. `values` has one entry per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct RawControl {
    pub key: ControlKey,
    /// The driver's name for it, for display.
    pub label: String,
    pub kind: Kind,
    pub values: Vec<i64>,
    pub writable: bool,
    pub scale: Option<Scale>,
}

impl RawControl {
    /// Checks and completes `values` for a write: clamps ranges, rejects
    /// unknown choices, and repeats a single value for every channel.
    ///
    /// Clamping matters: drivers index lookup tables with these values, and
    /// not all of them check the range themselves.
    pub fn sanitize(&self, values: &[i64]) -> Result<Vec<i64>> {
        if !self.writable {
            return Err(Error::ReadOnly(self.key.name.clone()));
        }
        let channels = self.values.len();
        let invalid = |value| Error::InvalidValue {
            name: self.key.name.clone(),
            value,
        };
        if values.len() != channels && values.len() != 1 {
            return Err(invalid(values.first().copied().unwrap_or_default()));
        }
        (0..channels)
            .map(|channel| {
                let value = values[channel.min(values.len() - 1)];
                match &self.kind {
                    Kind::Toggle => Ok(i64::from(value != 0)),
                    Kind::Range { min, max, .. } => Ok(value.clamp(*min, *max)),
                    Kind::Choice { items } => usize::try_from(value)
                        .ok()
                        .filter(|index| *index < items.len())
                        .map(|_| value)
                        .ok_or_else(|| invalid(value)),
                }
            })
            .collect()
    }
}
