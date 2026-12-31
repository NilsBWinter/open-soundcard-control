//! Prints the same report as the app's "Save report" button, or with
//! `presets <product>` the Sound Blaster Command equalizer presets found.
//!
//! `cargo run -p soundcard-core --example report [presets AE5Plus]`. On Windows
//! add `--target i686-pc-windows-msvc`: Creative's driver only works in 32-bit
//! programs.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let ["presets", product] = args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        for preset in soundcard_core::sbcommand::equalizer_presets(product) {
            println!("{} ({}, order {})", preset.name, preset.id, preset.order);
            for setting in preset.settings {
                println!(
                    "  {}: preamp {:?} bands {:?}",
                    setting.output, setting.preamp, setting.bands
                );
            }
        }
        return;
    }
    print!("{}", soundcard_core::platform::report());
}
