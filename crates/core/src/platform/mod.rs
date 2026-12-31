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
use alsa as backend;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as backend;

#[cfg(not(any(target_os = "linux", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "linux", windows)))]
use unsupported as backend;

pub use backend::{list_cards, open_card};

/// A plain-text description of every card and control the system offers, so
/// that support for a card can be added without having it.
pub fn report() -> String {
    format!(
        "Open Soundcard Control {} report\nSystem: {} {}, {}-bit app\n\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        usize::BITS,
        backend::report()
    )
}
