//! Access to the operating system's sound cards.

use crate::model::{CardInfo, ControlKey, RawControl, Result};

/// An opened sound card.
pub trait Card: Send {
    fn info(&self) -> &CardInfo;
    /// Every control the app can show, with current values.
    fn controls(&self) -> Result<Vec<RawControl>>;
    /// One control with its current values.
    fn control(&self, key: &ControlKey) -> Result<RawControl>;
    /// Writes values that went through [`RawControl::sanitize`].
    fn write(&self, key: &ControlKey, values: &[i64]) -> Result<()>;
}

#[cfg(target_os = "linux")]
mod alsa;
#[cfg(target_os = "linux")]
pub use alsa::{list_cards, open_card};

#[cfg(not(target_os = "linux"))]
mod unsupported;
#[cfg(not(target_os = "linux"))]
pub use unsupported::{list_cards, open_card};
