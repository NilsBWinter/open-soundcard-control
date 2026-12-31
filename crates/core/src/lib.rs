//! Sound card access without any UI.
//!
//! - [`platform`] talks to the operating system and only knows raw controls.
//! - [`catalog`] knows which raw control means what on which card.
//! - [`mixer`] joins the two into what a UI shows and changes.

pub mod catalog;
pub mod mixer;
pub mod model;
pub mod platform;
pub mod sbcommand;

pub use model::{Error, Result};
