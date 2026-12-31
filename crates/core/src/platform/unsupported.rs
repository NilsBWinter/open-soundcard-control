//! Placeholder until this platform has a backend: the app runs, but finds no cards.

use super::Card;
use crate::model::{CardInfo, Error, Result};

pub fn list_cards() -> Result<Vec<CardInfo>> {
    Ok(Vec::new())
}

pub fn open_card(id: &str) -> Result<Box<dyn Card>> {
    Err(Error::NoSuchCard(id.into()))
}

pub fn report() -> String {
    "This system has no backend yet.\n".into()
}
