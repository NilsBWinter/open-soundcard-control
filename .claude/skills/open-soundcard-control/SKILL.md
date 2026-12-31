---
name: open-soundcard-control
description: Project knowledge for Open Soundcard Control, a Rust/Tauri control panel for sound cards on Linux and Windows (first card - Creative Sound BlasterX AE-5 Plus). Use for any work in this repository - adding features or cards, debugging the ALSA/Windows/UI layers, releasing, or planning the next step. Also update this skill whenever a new conclusion about the project is reached.
---

# Open Soundcard Control

## Purpose & constraints

- A control panel for sound cards, usable on **Ubuntu and Windows**. **Rust + Tauri, no Python** (user decision).
- Goals in order: (1) control the user's **Sound BlasterX AE-5 Plus**, (2) cover at least every feature of
  Creative's "Sound Blaster Command", (3) go beyond it: user-defined equalizer presets, user-defined
  speaker and headphone parameters, (4) all Creative cards, (5) cards from other manufacturers.
- The app runs as the normal user. Anything that needs root must be a separate, optional part.

## How we work

- **Small steps.** One roadmap step at a time, explain choices, then stop so the user can try it and
  decide what is next. Do not build later steps unasked.
- **Keep this skill current.** New conclusion (hardware quirk, decision, roadmap change): update the
  section in the same turn, add a dated line to the decision log, remove what turned out wrong.

## Git workflow & versioning

Same as the user's project `open-xr-camera-controller`.

- Work on `feature/<name>` or `fix/<name>`, branched from `main`. Never commit or push to `main`.
- Semantic versioning, `version` in the root `Cargo.toml` (`[workspace.package]`; Tauri reads it from
  there too). Before 1.0: feature = MINOR, fix = PATCH. 1.0.0 = goal 2 reached on Linux and Windows.
- The version bump is the last commit of the branch. Then push the branch and open a PR to `main`.
  The user tests and merges; never merge yourself.
- After the merge: `git switch main && git pull`, signed annotated tag `vX.Y.Z` on the merge commit, push
  only the tag, delete the local branch. The tag makes `release.yml` publish the installers.
- Commits and tags are SSH-signed through the repo-local git config. Never use `--no-gpg-sign`.
- `Cargo.lock` is committed.

## Architecture

```
ui/                     plain HTML/CSS/JS, no build step, no Node
src-tauri/              window, commands, change watcher
crates/core/            no UI, testable without hardware
  platform/             raw controls of the OS: alsa.rs, windows.rs (Creative SoundCore), unsupported.rs
  catalog/              what the controls of a card mean: ca0132.rs
  mixer.rs              joins both into a Snapshot (sections > groups > features), writes, equalizer
```

- The UI draws whatever the snapshot contains; it knows no card. **Do not put card-specific code in `ui/`.**
- Feature ids (`bass.level`) are platform-independent. A Windows backend must use the same ids.
- Every write goes through `RawControl::sanitize` (clamps). Never bypass it, see "Wedge Angle" below.
- Controls missing in the driver are left out; controls missing in the catalog appear under "Advanced".
  So an unknown ALSA card already works in a basic way.
- Commands are `#[tauri::command(async)]`: hardware access must not block the window.
- A thread compares the card with the last snapshot once per second and emits `changed`. Polling instead of
  ALSA events, because the CA0132 driver sends no event for effect levels.

**Adding a card:** find its id (`components` in `CardInfo`, from `/proc/asound/card*/codec*`), dump the controls
with `amixer -c N contents`, add a table in `catalog/`, extend `catalog::find`, test on the hardware.

## AE-5 Plus on Linux

- PCI `1102:0012`, codec CA0132 `11020011`, subsystem `11020191` (AE-5: `11020051`). Kernel source:
  `sound/hda/codecs/ca0132.c`. It is GPL: learn from it, do not copy it into this MIT project.
- **Equalizer presets of the driver are a trap.** `FX: Equalizer Preset Switch` changes the sound but not the
  `EQ Band*` values, and the driver ignores writing a band's old value again. The app hides this control,
  applies presets through the bands, and writes each band via a detour (`Mixer::write_equalizer`).
- Bands: 0..48 = -24..+24 dB, 1 dB steps; 31 Hz to 16 kHz in octaves.
- Crossovers count in 10 Hz (1..100 = 10..1000 Hz).
- `Wedge Angle` starts at 10 although its range is 20..180, and the driver uses `value - 20` as a table index.
  Never write a value below 20.
- `Front` also feeds the headphone amplifier: muting it silences headphones (reported by
  Kamegohan/soundblaster-ae5-linux, not tested here).
- `X-Bass` must be off when using bass redirection (comment in the driver).
- `Enable OutFX` gates playback effects and equalizer, `Enable InFX` the microphone effects.
- `amixer` prints "TLV read error" for controls without a dB scale. Harmless.
- Reported by others, not seen here: the DSP can hang after static discharge until the card is reset.

## Sound Blaster Command parity

| Feature | Linux | Notes |
|---|---|---|
| Output switch, headphone gain, DAC filter | done | |
| SBX effects, 10-band equalizer, factory presets | done | |
| Speaker setup, bass redirection, levels | done | |
| Recording, CrystalVoice effects, voice changer, What U Hear | done | |
| Profiles (save, switch, import, export) | open | step 3 |
| Scout Mode, hotkeys | open | nothing in the driver for Scout Mode; maybe an equalizer/surround profile |
| Dolby Digital Live / DTS encoding | open | not in the driver; on Linux possibly the ALSA a52 plugin |
| Speaker calibration (distance) | open | not exposed by the driver; needs research |
| Direct mode | open | not exposed by the driver; needs research |
| RGB lighting | open | see below |

**RGB:** 5 APA102 LEDs on the card via a GPIO register in PCI BAR2 (offset `0x320`), which needs root; the
external strip needs a patched driver. Details: OpenRGB merge request !3658, closed without merging.

## Windows

- Creative has no public API. `windows.rs` uses the COM interface `ISoundCore` of Creative's driver
  (`CtSndCr.dll`), with the layout from `mdonoughe/sbz-switch` (MIT/Apache-2.0, credited in the file).
- The class id is in a property of the audio endpoint: `{d8570091-af3f-4615-9faa-a24845d10936},0` (AE-5
  family) or `{c949c6aa-132b-4511-bb1b-35261a2a6333},0` (Z family). The card id in the app is the endpoint id.
- Model: context > feature > parameter. A parameter has a type (0 float, 1 bool, 2 u32, 3 i32, 5 variable
  size), min, max, step, default and attributes. `E_ACCESSDENIED` on reading = does not apply right now.
- One thread per open card owns the COM objects (STA, like sbz-switch); every call goes through it.
- Parameters are listed once per open card; the 1 s refresh only reads values.
- Float parameters become integer steps (by their step size, else 1000) with a `Scale` for display.
- Until a Windows catalog exists, a Creative card shows everything under "Advanced", labelled
  "feature: parameter". Writes are allowed; we do not know yet which attribute marks read-only.
- **First Windows test (2026-12-31, v0.2.0 report):** the AE-5 Plus endpoint "Speakers" names class
  `{3C0E7BA7-F9C3-460f-BCBE-FC91A06EF3F3}` ("CtHdaMgr Class") under the AE-5 key; its S/PDIF endpoint names none.
  The class is registered **only for 32-bit**: `C:\Windows\SysWow64\CtxHdC32.dll`, ThreadingModel Both, no
  LocalServer32. A 64-bit process gets `0x80040154` (class not registered). So **the Windows app is built
  32-bit** (`i686-pc-windows-msvc`), like sbz-switch. A 32-bit helper process would be the alternative if a
  64-bit app is ever needed.
- **Still open** (next report): which features and parameters exist, how long listing and refreshing take,
  and what the attributes mean.
- The user tests on the same PC via dual boot: each test costs a reboot, so collect everything at once.

## Build & test

- `cargo test`, `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo run`.
- Check the Windows code on Linux: `cargo clippy --target i686-pc-windows-gnu` (the shipped bitness; no linker
  needed for checks). Real Windows builds use MSVC in CI, 32-bit.
- Core tests use a fake card that imitates the driver's equalizer behavior.
- When testing on the real card: save `amixer -c N contents` first, compare afterwards, and never raise volume or
  headphone gain. Someone may be wearing the headphones.
- WebKitGTK and WebView2 differ. Vertical sliders are rotated ones for that reason.
- `bundle.category` in `tauri.conf.json` takes Tauri's names (`Music`, `Utility`), not freedesktop names: `AudioVideo` fails the
  installer build only. Check bundling locally with `cargo tauri build --bundles deb` (only CI can build the Windows installer).

## Roadmap

| # | Step | Status |
|---|------|--------|
| 1 | Linux: all AE-5 Plus driver controls in a Tauri app | v0.1.0, user test pending |
| 2 | Windows backend through ISoundCore | in progress (`feature/windows`) |
| 2a | Raw SoundCore parameters on "Advanced" + "Save report" (both systems) | v0.2.0, Windows test pending |
| 2b | Windows catalog: AE-5 Plus pages from the report | open |
| 3 | Profiles and user-defined equalizer presets | open |
| 4 | User-defined speaker and headphone parameters | open, scope to be discussed |
| 5 | Remaining parity: tray and hotkeys, Scout Mode, RGB, encoder, direct mode, calibration | open |
| 6 | More Creative cards, then other manufacturers | open |

## Decision log

- 2026-12-31: Rust + Tauri, Ubuntu + Windows, feature branches, semantic versioning, project skill (user).
- 2026-12-31: Tauri 2, because 3 is still alpha. Plain HTML/CSS/JS, so no Node toolchain.
- 2026-12-31: `alsa-sys` instead of `alsa`: the safe crate exposes neither value ranges nor choice names.
- 2026-12-31: Raising the headphone gain asks first; linking left and right takes the quieter side.
- 2026-12-31: v0.1.0 released. Windows starts with a report-first step, because each test costs a reboot.
- 2026-12-31: Controls carry a `label` and a general `Scale` (dB on ALSA, float ranges on Windows).
- 2026-12-31: Windows app is 32-bit, because Creative's SoundCore class is registered for 32-bit only.
