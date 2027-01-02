//! Prints every raw control of the first card, then each change as it
//! happens. For finding out what a control means: change a setting in the
//! manufacturer's app and see which value moves.
//!
//! `cargo run -p soundcard-core --example watch [seconds]` (default 600).
//! On Windows add `--target i686-pc-windows-msvc`: Creative's driver only
//! works in 32-bit programs.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use soundcard_core::platform;

fn main() -> soundcard_core::Result<()> {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    let info = platform::list_cards()?
        .into_iter()
        .next()
        .ok_or_else(|| soundcard_core::Error::NoSuchCard("(any)".into()))?;
    let card = platform::open_card(&info.id)?;
    println!(
        "watching {} ({}) for {seconds} s",
        info.name, info.components
    );

    let started = Instant::now();
    let mut last: HashMap<String, Vec<i64>> = HashMap::new();
    for control in card.controls()? {
        let scale = control
            .scale
            .as_ref()
            .map(|s| format!(", {}..{} {}", s.low, s.high, s.unit))
            .unwrap_or_default();
        println!(
            "  {} = {:?}  ({}{scale})",
            control.key.name, control.values, control.label
        );
        last.insert(control.key.name, control.values);
    }
    println!("--- changes");
    while started.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(Duration::from_millis(200));
        let Ok(controls) = card.controls() else {
            continue;
        };
        let mut seen = Vec::new();
        for control in controls {
            seen.push(control.key.name.clone());
            let before = last.insert(control.key.name.clone(), control.values.clone());
            if before.as_ref() != Some(&control.values) {
                println!(
                    "{:7.1}s  {}  {:?} -> {:?}  ({})",
                    started.elapsed().as_secs_f64(),
                    control.key.name,
                    before,
                    control.values,
                    control.label
                );
            }
        }
        last.retain(|name, values| {
            let present = seen.contains(name);
            if !present {
                println!("  {name} {values:?} -> (not applicable now)");
            }
            present
        });
    }
    Ok(())
}
