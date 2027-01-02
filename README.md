# Open Soundcard Control

An open control panel for sound cards, for Linux and Windows. It aims to cover what Creative's
"Sound Blaster Command" does, and later cards from other manufacturers too.

| | Linux (ALSA) | Windows |
|---|---|---|
| Sound BlasterX AE-5 Plus | works, tested | works, tested |
| Sound BlasterX AE-5 | should work, untested | basic: all driver settings on the "Advanced" page |
| Other cards | basic: all driver controls on the "Advanced" page | Creative cards: as above |

What works on the AE-5 Plus on Linux: output and headphone gain, DAC filter, Surround,
Crystalizer, Bass, Smart Volume, Dialog+, 10-band equalizer with presets, speaker setup with bass
redirection and levels, and recording with microphone effects.

On Windows, with Creative's driver installed: output switch, volume, DAC filter, Surround,
Crystalizer, Bass, Smart Volume with its modes, Dialog+, Scout Mode, DTS and Dolby Digital Live
encoding, 10-band equalizer with preamp, speaker setup (Stereo to 5.1, full-range speakers, speaker
type), bass redirection, per-speaker level, delay and polarity, headphone gain by impedance,
headphones on the line out, and recording (What U Hear, microphone level and CrystalVoice effects).
The speaker setup is tested against the driver only, not yet with speakers. If Sound Blaster Command is
installed, its equalizer presets are offered too; they are read from its folders, not shipped
with this app. The Windows installer is 32-bit (x86), because Creative's driver can only be used
by 32-bit programs. "Save report" writes every setting the driver offers to a text file, which
helps to support more cards.

On both systems you can save your own equalizer presets, and save all settings as profiles. You
can rename, delete, export and import profiles, and choose one for each output, which the app then
uses whenever the card switches to that output. A profile leaves the output, the volume and the
headphone gain alone, and asks before it raises a level. After an output switch the app keeps the
profile in place for a few seconds, also against Sound Blaster Command, which loads its own settings
then. Tested on Windows; not yet on Linux.

On Windows you can also keep your own headphones, each with a correction curve and its impedance.
While one is in use on the headphones output, its correction plays on top of your equalizer
settings, which the equalizer page keeps showing as they are, and the headphone gain follows its
impedance (raising it asks first). Curves can be entered by hand or found among the measurements of
[AutoEQ](https://github.com/jaakkopasanen/AutoEq): the app fetches AutoEQ's list when you search and
keeps it for a week.

With a headphone's sensitivity (dB/mW or dB/V, from its specifications) the app also limits how
loud it can get: the loudest peak, 100 dB SPL unless you choose another. It works this out from
the card's output voltage at each gain, measured on the AE-5 Plus, and keeps the Windows volume low
enough while that headphone is in use, also when the volume is raised elsewhere. As Windows has one
volume for both outputs, the app remembers the volume of each output and puts it back after a
switch. On the speakers output the AE-5 Plus driver ignores the equalizer preamp, so there the app
shifts all bands by it instead. A speaker's level, delay and polarity are greyed out while the
speaker setup has no such speaker.

## Build

Needs [Rust](https://rustup.rs). There is no Node.js or other frontend tooling.

On Ubuntu, install the libraries first:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libasound2-dev librsvg2-dev
```

Then, on either system:

```sh
cargo run --release
```

To build installers (`.deb` or a Windows setup):

```sh
cargo install tauri-cli --version "^2" --locked
cargo tauri build
```

## Develop

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

Architecture, card and driver knowledge, and the roadmap are in the
[project skill](.claude/skills/open-soundcard-control/SKILL.md).

Not affiliated with Creative Technology. Sound Blaster is a trademark of Creative Technology Ltd.
