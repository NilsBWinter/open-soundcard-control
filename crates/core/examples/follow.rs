//! Follows the output like the app does, and prints what happens: the output,
//! the profile the card matches, and each profile applied on a switch. Uses
//! the app's saved profiles. Close the app first, or both will follow.
//!
//! `cargo run -p soundcard-core --example follow --target i686-pc-windows-msvc [seconds] [apply]`
//! Without `apply` it only watches, so it can run next to the app.

use std::time::{Duration, Instant};

use soundcard_core::mixer::{self, Mixer};

fn main() -> soundcard_core::Result<()> {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(120);
    let apply = std::env::args().any(|a| a == "apply");
    let folder = std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
        .join("io.github.nilsbwinter.open-soundcard-control");
    let card = mixer::list_cards()?
        .into_iter()
        .next()
        .ok_or_else(|| soundcard_core::Error::NoSuchCard("(any)".into()))?;
    let mut mixer = Mixer::open(&card.id)?.with_storage(&folder);
    println!(
        "following {} for {seconds} s, profiles from {}",
        card.name,
        folder.display()
    );

    let started = Instant::now();
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(seconds) {
        let t = started.elapsed().as_secs_f64();
        let followed = if apply { mixer.follow_output() } else { None };
        if let Some((name, result)) = followed {
            println!("{t:6.1}s  applied {name}: {result:?}");
        }
        let snapshot = mixer.snapshot()?;
        let output = snapshot
            .sections
            .iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.features)
            .find(|f| f.id == "output.select")
            .map(|f| format!("{:?} {:?}", f.values, f.kind));
        let profiles = snapshot.profiles.as_ref();
        let line = format!(
            "output {output:?}, matches {:?}, per output {:?}",
            profiles.and_then(|p| p.active.clone()),
            profiles.map(|p| &p.outputs)
        );
        if line != last {
            println!("{t:6.1}s  {line}");
            last = line;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}
