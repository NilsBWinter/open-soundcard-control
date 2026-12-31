# Open Soundcard Control

An open control panel for sound cards, for Linux and Windows. It aims to cover what Creative's
"Sound Blaster Command" does, and later cards from other manufacturers too.

| | Linux (ALSA) | Windows |
|---|---|---|
| Sound BlasterX AE-5 Plus | works, tested | first test version |
| Sound BlasterX AE-5 | should work, untested | planned |
| Other cards | basic: all driver controls on the "Advanced" page | planned |

On Windows the app is a first test version: with Creative's driver installed it lists every
setting the driver offers on the "Advanced" page. "Save report" writes all of them to a text file,
which helps to build proper pages for each card. The Windows installer is 32-bit (x86), because
Creative's driver can only be used by 32-bit programs.

What works on the AE-5 Plus: output and headphone gain, DAC filter, Surround, Crystalizer, Bass,
Smart Volume, Dialog+, 10-band equalizer with presets, speaker setup with bass redirection and
levels, and recording with microphone effects.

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
