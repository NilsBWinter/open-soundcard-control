//! Headphone corrections from AutoEQ (github.com/jaakkopasanen/AutoEq, MIT):
//! its list of measurements and its 10-band files. Fetching is the app's
//! job; this only reads what was fetched. Nothing of AutoEQ's data is kept
//! in this repository.

use serde::Serialize;

use crate::model::{Error, Result};

/// Where AutoEQ's results are served from.
pub const RESULTS: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/";
/// The list of all measurements, relative to [`RESULTS`].
pub const INDEX: &str = "INDEX.md";
/// The centre frequencies of AutoEQ's 10-band files, which are the bands of
/// the cards' equalizers.
pub const BANDS: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// One measurement of a headphone.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub name: String,
    /// Who measured it, e.g. "oratory1990", and on what, if given.
    pub source: String,
    /// Folder below [`RESULTS`], URL-encoded as in the list.
    pub path: String,
}

impl Entry {
    /// The address of its 10-band file.
    pub fn file_url(&self) -> String {
        let folder = self.path.rsplit('/').next().unwrap_or_default();
        format!("{RESULTS}{}/{folder}%20FixedBandEQ.txt", self.path)
    }
}

/// Reads AutoEQ's list: lines like
/// `- [Name](./source/rig/Name%20encoded) by source on rig`.
pub fn parse_index(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("- [")?;
            let (name, rest) = rest.split_once("](./")?;
            // Names and folders may contain parentheses, so the link ends
            // at the last ")" before " by ".
            let (path, source) = match rest.rfind(") by ") {
                Some(end) => (&rest[..end], rest[end + 5..].trim()),
                None => (rest.strip_suffix(')')?, ""),
            };
            (!name.is_empty() && !path.is_empty() && !path.contains("..")).then(|| Entry {
                name: name.to_string(),
                source: source.to_string(),
                path: path.to_string(),
            })
        })
        .collect()
}

/// The entries whose name has every word of `query`, best first: names
/// that start with it, then shorter ones.
pub fn search<'a>(entries: &'a [Entry], query: &str, limit: usize) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(bool, usize, &Entry)> = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.name.to_lowercase();
            words
                .iter()
                .all(|word| name.contains(word))
                .then(|| (!name.starts_with(&query), name.len(), entry))
        })
        .collect();
    found.sort_by_key(|(later, length, _)| (*later, *length));
    found.into_iter().take(limit).map(|(_, _, e)| e).collect()
}

/// Reads a 10-band file: `Preamp: -2.3 dB`, then
/// `Filter 1: ON PK Fc 31 Hz Gain -0.0 dB Q 1.41` for each band. Returns the
/// preamp and the gain per band in dB.
pub fn parse_fixed_band(text: &str) -> Result<(f64, Vec<f64>)> {
    let invalid = || Error::InvalidFile("not an AutoEQ 10-band file (FixedBandEQ)".into());
    let number_after = |words: &[&str], key: &str| -> Option<f64> {
        let at = words.iter().position(|word| *word == key)?;
        words.get(at + 1)?.parse().ok()
    };
    let mut preamp = 0.0;
    let mut filters = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.first() {
            Some(&"Preamp:") => {
                preamp = words
                    .get(1)
                    .and_then(|w| w.parse().ok())
                    .ok_or_else(invalid)?
            }
            Some(&"Filter") if words.contains(&"ON") => {
                let frequency = number_after(&words, "Fc").ok_or_else(invalid)?;
                let gain = number_after(&words, "Gain").ok_or_else(invalid)?;
                filters.push((frequency, gain));
            }
            _ => {}
        }
    }
    if filters.len() != BANDS.len() {
        return Err(invalid());
    }
    let mut bands = Vec::new();
    for ((frequency, gain), band) in filters.into_iter().zip(BANDS) {
        // Within 5 %: 31 Hz is also written 31.25 Hz.
        if (frequency / band - 1.0).abs() > 0.05 {
            return Err(invalid());
        }
        bands.push(gain);
    }
    Ok((preamp, bands))
}

/// A headphone from a 10-band file, without an impedance (AutoEQ has none).
pub fn headphone(name: &str, text: &str) -> Result<crate::headphones::Headphone> {
    let (preamp, bands) = parse_fixed_band(text)?;
    Ok(crate::headphones::Headphone {
        name: name.trim().to_string(),
        impedance: None,
        preamp,
        bands,
        ..Default::default()
    }
    .tidy())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX_TEXT: &str = "# Index\nThis is a list of all equalization profiles.\n\n\
        - [Audio-Technica ATH-M50x](./oratory1990/over-ear/Audio-Technica%20ATH-M50x) by oratory1990\n\
        - [1MORE Aero (ANC Off)](./HypetheSonics/GRAS%20RA0045%20in-ear/1MORE%20Aero%20(ANC%20Off)) by HypetheSonics on GRAS RA0045\n\
        - [Sennheiser HD 600](./oratory1990/over-ear/Sennheiser%20HD%20600) by oratory1990\n\
        - [Evil](./../../elsewhere) by nobody\n";

    #[test]
    fn the_list_is_read_with_parentheses_and_without_escapes() {
        let entries = parse_index(INDEX_TEXT);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[1].name, "1MORE Aero (ANC Off)");
        assert_eq!(
            entries[1].path,
            "HypetheSonics/GRAS%20RA0045%20in-ear/1MORE%20Aero%20(ANC%20Off)"
        );
        assert_eq!(entries[1].source, "HypetheSonics on GRAS RA0045");
        assert_eq!(
            entries[0].file_url(),
            "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/oratory1990/over-ear/Audio-Technica%20ATH-M50x/Audio-Technica%20ATH-M50x%20FixedBandEQ.txt"
        );
    }

    #[test]
    fn search_finds_every_word_and_puts_the_best_first() {
        let entries = parse_index(INDEX_TEXT);
        let names = |query| {
            search(&entries, query, 10)
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("hd 600"), ["Sennheiser HD 600"]);
        assert_eq!(names("sennheiser"), ["Sennheiser HD 600"]);
        // Names that start with the query come first.
        assert_eq!(
            names("a"),
            ["Audio-Technica ATH-M50x", "1MORE Aero (ANC Off)"]
        );
        assert!(names("  ").is_empty());
    }

    #[test]
    fn ten_band_files_are_read() {
        let text = "Preamp: -2.3 dB\n\
            Filter 1: ON PK Fc 31 Hz Gain -0.0 dB Q 1.41\n\
            Filter 2: ON PK Fc 62 Hz Gain 0.4 dB Q 1.41\n\
            Filter 3: ON PK Fc 125 Hz Gain -5.3 dB Q 1.41\n\
            Filter 4: ON PK Fc 250 Hz Gain 0.7 dB Q 1.41\n\
            Filter 5: ON PK Fc 500 Hz Gain 1.9 dB Q 1.41\n\
            Filter 6: ON PK Fc 1000 Hz Gain -1.0 dB Q 1.41\n\
            Filter 7: ON PK Fc 2000 Hz Gain 0.6 dB Q 1.41\n\
            Filter 8: ON PK Fc 4000 Hz Gain 0.4 dB Q 1.41\n\
            Filter 9: ON PK Fc 8000 Hz Gain 2.8 dB Q 1.41\n\
            Filter 10: ON PK Fc 16000 Hz Gain -9.3 dB Q 1.41\n";
        let (preamp, bands) = parse_fixed_band(text).unwrap();
        assert_eq!(preamp, -2.3);
        assert_eq!(bands[2], -5.3);
        assert_eq!(bands[9], -9.3);
        // A parametric file has other frequencies.
        let parametric = text.replace("Fc 62 Hz", "Fc 105 Hz");
        assert!(parse_fixed_band(&parametric).is_err());
        assert!(parse_fixed_band("hello").is_err());
    }
}
