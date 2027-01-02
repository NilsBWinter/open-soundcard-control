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

| Feature | Linux | Windows | Notes |
|---|---|---|---|
| Output switch, headphone gain, DAC filter | done | done | Windows "headphone gain" = endpoint volume |
| SBX effects, 10-band equalizer, factory presets | done | done | Windows: SB Command's presets if installed |
| Speaker setup, bass redirection, levels | done | done (4a-1: configuration, full-range, speaker types as X-Bass presets) | |
| Recording, CrystalVoice effects, voice changer, What U Hear | done | done | Windows voice changer: parameters, no presets yet |
| Own equalizer presets | done | done | step 3a; beyond SB Command: one list for both outputs |
| Profiles: save, switch, rename, delete | done (untested) | done | step 3b; Linux not tried on the card yet |
| Profiles: import, export | done (untested) | done | step 3b2 |
| Profiles per output | done (untested) | done | step 3c; Windows: kept against SB Command since v0.4.1 |
| Scout Mode, hotkeys | open | Scout Mode done | Linux: nothing in the driver for Scout Mode |
| Dolby Digital Live / DTS encoding | open | done | Linux: not in the driver; possibly the ALSA a52 plugin |
| Speaker calibration (distance) | open | done (level, delay, polarity) | Linux: not exposed by the driver |
| Direct mode | open | open | needs research on both |
| RGB lighting | open | open | see below |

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
- **Second report (2026-12-31, v0.2.1):** connect 14 ms, list 105 controls 15 ms, refresh 15 ms. Features and
  ids are in `catalog/soundcore.rs`. Attribute `0x1` = not a setting (lists, actions, internal state), `0x3` =
  live status: both read-only. SoundCore has no volumes: master and recording level need the Windows endpoint
  volume (done, see Volumes). Choice names sit in type-5 `Enum*` blobs we cannot read yet; they are mapped by
  changing them in Sound Blaster Command and running `examples/watch.rs` (output, DAC filter, Smart Volume mode
  done, and since 4a-1 speaker setup and headphones). Still under "Advanced": `SpeakerConfig` (the driver's channel layout), equalizer "Active Preset".
- **Watched while using Sound Blaster Command (2026-12-31):** `SelectOutput` (16777217.15) 0 = headphones,
  1 = speakers. On every output switch SB Command loads a stored profile per output (SpeakerConfig, effect
  levels, effect switches, DTS, HPLoadSelect, HPOutputSelect). SpeakerConfig: headphones `0x80000000` (or
  `0x90000000`), the user's 5.1 speakers `258111` with PhysicalSpeakerConfig `63`. X-Bass exists only with
  headphones, Bass Management only with speakers. Scout Mode on: SB Command turns all effects and the EQ off
  (and back). `THXMasterControl LastState` = bitmask of the effects that are on (1 surround, 2 Dialog+,
  4 Smart Volume, 8 Crystalizer, 16 X-Bass). SB Command does not re-read DTS/DDL from the driver; our writes
  do reach it. `HPJackMuteSpeaker` is not offered in SB Command. Our EQ writes show up in SB Command's bands,
  but its preset names differ from the Linux ones.
- **Sound Blaster Command files** (3.5.10): factory data in `%ProgramData%\Creative\SBCommand\Product\<product>\`
  (`Presets\EQ`, `Profiles`, `PresetConfig.json` with voice changer presets, `SpeakerEqConfigs` with 33
  headphone models), the user's copy in `%LOCALAPPDATA%\Creative\<id>\Product\<product>\`. All JSON, settings per
  output ("Speaker"/"Headphone", or Type 0/1 in profiles), levels 0..1 as in the driver. Profile names are
  localized; EQ presets have an empty Name and borrow the profile's. `sbcommand.rs` reads the EQ presets at runtime
  (user's copy first); **never copy Creative's data into the repo** (user decision). Profiles: step 3.
  Tested 2026-12-31: applying them from our app works, and SB Command follows.
- The driver keeps any float (a band read +10.1 dB; Creative's presets use 2.5); its step is only Creative's
  slider step. So Windows gains (ranges around 0) get 0.1 steps, and presets are applied in dB via the scale.
- **Volumes** are Windows' endpoint volumes (`IAudioEndpointVolume`), owned by the card's COM thread:
  raw controls `render:volume|on` for the card's output and `capture:<endpoint name>:volume|on` for each active
  input of the same adapter (`What U Hear`, `Microphone` when plugged in), 0..100 % like Windows. SB Command's
  "headphone gain" slider is this volume (no SoundCore value moved, 2026-12-31); the driver keeps one per output.
  `HPLoadSelect` (0..4) changes with the output, meaning still open.
- **Speaker and headphone parameters, read 2027-01-01 (step 4 scoping):** Device Control (16777217) also has
  `HPJackOptimizeHP` (bool), `RetainHPLoadSetting` (bool, true), `HPOutputSelect` (0..1) and `JackStatus` (live).
  Processing Control (16777218): `SpeakerConfig` (.0), `PhysicalSpeakerConfig` (.1), `SizeSpeakerConfig` (.2),
  `EnumSpeakerConfig` (type-5 list). Feature 268435584 **Speaker Enhancement**: `Enable`,
  `BypassAttenuation` (-12..0 dB), preset lists `EnumPreset`/`EnumPreset v2` (656/660 bytes, not decoded) and
  `Active Preset` (type 5). Speaker Calibrator also has `Center EQ Enable`. SB Command's `SpeakerEqConfigs\*.cfg` (33) hold
  only a model name and an order (`model audio-technica ATH-M50`, `order 50`; `HPNONE` = `Default`), so the headphone
  curves are probably the driver's Speaker Enhancement presets.
- **Speaker setup, watched in SB Command (2027-01-01):** channel bits as in Windows (FL 1, FR 2, FC 4, LFE 8,
  RL 16, RR 32). SB Command's "Configuration" writes `PhysicalSpeakerConfig`: Stereo 3, 2.1 11, 4.0 51, 4.1 59,
  5.1 63 (no 7.1 on the AE-5 Plus). `SpeakerConfig` = channel layout of the stream, `(mask << 12) | mask`:
  stereo `12291`, otherwise 5.1 `258111`; headphones `0x80000000`. Without LFE bit X-Bass replaces Bass Management.
  `SizeSpeakerConfig` = SB Command's "Full-Range Speakers", mirrored in Bass Management's "Small …" switches:
  none 0, "Front left and right" 3, plus "Surround Speakers" (only offered with front) 63. Stereo forces 3. A value
  of 8 was seen once before any change. SB Command's "Speaker Type" is only its own preset for one frequency
  (confirmed with a screen recording next to the watch log): with a subwoofer Desktop, Bookshelf and Tower set the
  bass redirection crossover to 80 Hz and Custom shows a slider; without one (Stereo, 4.0) they set the X-Bass
  frequency: Desktop 150 Hz, Bookshelf 80 Hz, Tower 50 Hz.
- **Headphones configuration, watched in SB Command (2027-01-01, recording + log):** "Headphone Gain" =
  `HPLoadSelect` (16777217.16): 0 Low (16–31 Ω), 1 Normal (32–149 Ω), 2 High (150–600 Ω); range 0..4, SB Command
  offers 0..2. Higher = louder, so raising it must ask first. "Save Headphone Gain Settings" =
  `RetainHPLoadSetting` (.17; off = gain reverts to Normal). "Apply Headphone Virtualization to Line Out" =
  `HPOutputSelect` (.19, 1 = on; SB Command: headphones on the headphone jack are then muted). "Selection" (the
  headphone model): Default -> a model set Speaker Enhancement `Enable` 0 -> 1; switching between models moved
  nothing readable, so the model is only in the type-5 `Active Preset`. Unchecking the Line Out box also set
  `Enable` to 0, and checking it again did not restore it (seen once, not understood).
- The watch tool prints float parameters as slider positions, not in their unit: position = (value - min) / step,
  so crossover position 70 = 80 Hz (range 10..1000). Read a log with that in mind.
- Screen recordings from the user can be read without extra software: Windows' `MediaComposition.GetThumbnailAsync`
  from PowerShell saves frames (script kept in the session scratchpad; a dozen lines of WinRT calls).
- `DACFilterTypeSelect` (16777217.21, range 0..10): the AE-5 Plus offers 0 = Fast roll-off, 1 = Slow roll-off,
  2 = Minimum phase, SB Command's order (user's mapping, 2026-12-31; a first guess from the watch log was wrong:
  a click on the selected item moves nothing, so the log alone is ambiguous). SB Command shows changes of it
  live. Creative's own type list in
  `SndCrUSB.DLL` (None, FastRolloff, SlowRolloff, MinimumPhase, …) is for all devices and not the AE-5 Plus order.
- **Output switch from our app (2026-12-31):** the driver itself switches SpeakerConfig, the endpoint volume
  (stored per output: speakers 52 %, headphones 81 % then 29 %) and X-Bass ↔ Bass Management. Effect switches,
  levels and EQ bands change only while SB Command runs (it applies its per-output settings ~0.7 s later);
  with SB Command closed they stay. So per-output settings are ours to do (step 3 profiles).
- Smart Volume `Mode` (268435460.2): 0 = Normal, 1 = Loud, 2 = Night. SB Command shows mode and strength as one
  slider (below 0 Night, 0..100 Normal with strength, above 100 Loud); the strength is "not applicable" in
  Loud and Night (2026-12-31).
- Windows catalog is matched by class `CtHdaMgr` + adapter name, because the class is shared by Creative's HDA
  cards. Control names are `<feature>.<param>`. Windows-only features get their own ids (`level.*`, `delay.*`,
  `invert.*`, `encoder.*`, `scout.on`, `echo.*`).
- The user tests on the same PC via dual boot. Since 2026-12-31 Claude also works in the Windows boot, so
  Windows builds and tests can run locally: `rustup target add i686-pc-windows-msvc`, then
  `cargo build --target i686-pc-windows-msvc -p open-soundcard-control` (MSVC toolchain present; this
  worked). On Linux, still collect everything for one reboot.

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
| 2 | Windows backend through ISoundCore | done for the AE-5 Plus (2a, 2b) |
| 2a | Raw SoundCore parameters on "Advanced" + "Save report" (both systems) | v0.2.1, tested on Windows |
| 2b | Windows catalog: AE-5 Plus pages from the report | v0.3.0 released, tested on the card |
| 3 | Profiles and user-defined equalizer presets | v0.4.0 released (3a, 3b, 3b2, 3c); v0.4.1 keeps profiles against SB Command |
| 3a | Own equalizer presets: save, replace, delete (`user_presets.rs`) | tested on Windows (`feature/user-presets`) |
| 3b | Profiles: all settings at once; save, switch, rename, delete (`profiles.rs`, `mixer/profile.rs`) | tested on Windows (`feature/user-presets`) |
| 3b2 | Profiles: import and export as files | tested on Windows (`feature/user-presets`) |
| 3c | Switch profiles automatically with the output (`follow_output`, `examples/follow.rs`) | v0.4.0; with SB Command running since v0.4.1, tested |
| 4 | User-defined speaker and headphone parameters | scope agreed (4a, 4b, 4c); 4a in progress (`feature/speaker-headphone`) |
| 4a | Parity: speaker setup, headphone model, headphone load (`HPLoadSelect`) | 4a-1 built, user test pending; 4a-2 (choosing Creative's headphone model, type-5 `Active Preset`) parked |
| 4b | Own headphones: correction curve (separate from the EQ), settings from the specifications | 4b-1 (by hand, gain from impedance) tested on Windows; 4b-2 AutoEQ import with online search tested on Windows |
| 4c | Own speaker setups: distances -> delays, levels, polarity; named, usable in profiles | open |
| 4d | Volume limit per headphone from sensitivity and the measured output voltage; volume per output; preamp shift where the driver ignores it | tested on Windows (`feature/volume-limit`) |
| 4e | External amplifiers: headphone amp on the line out (gain in dB; limit assumes its knob fully up), power amp for passive speakers (gain/power, speaker dB at 1 W/1 m, distance from 4c -> SPL at the seat, clipping warning); needs the line-out voltage measured | open, after 4c |
| 5 | Remaining parity: tray and hotkeys, RGB, direct mode; Linux: Scout Mode, encoder, calibration | open (Windows has Scout Mode, encoders and speaker calibration since v0.3.0) |
| 6 | More Creative cards, then other manufacturers | open |

## Decision log

- 2026-12-31: Rust + Tauri, Ubuntu + Windows, feature branches, semantic versioning, project skill (user).
- 2026-12-31: Tauri 2, because 3 is still alpha. Plain HTML/CSS/JS, so no Node toolchain.
- 2026-12-31: `alsa-sys` instead of `alsa`: the safe crate exposes neither value ranges nor choice names.
- 2026-12-31: Raising the headphone gain asks first; linking left and right takes the quieter side.
- 2026-12-31: v0.1.0 released. Windows starts with a report-first step, because each test costs a reboot.
- 2026-12-31: Controls carry a `label` and a general `Scale` (dB on ALSA, float ranges on Windows).
- 2026-12-31: Windows app is 32-bit, because Creative's SoundCore class is registered for 32-bit only.
- 2026-12-31: Development continues inside Windows too, so Windows builds are checked locally, not only in CI.
- 2026-12-31: Unknown choice names are mapped, not guessed; until then the control stays under "Advanced".
  A catalog feature can name the choices of an integer control (`choice(...)`); they also limit writes.
- 2026-12-31: `confirm_increase` on a slider asks when one change raises it by more than a tenth of its range
  (a click on the track); dragging does not ask. Before, only choices asked.
- 2026-12-31: Sound Blaster Command's presets are read at runtime from its folders, not shipped (user). Applying
  a preset may lower the preamp but never raises it.
- 2026-12-31: Step 3 split into 3a own EQ presets, 3b profiles, 3c per-output switching. Own presets are kept in
  `<app config dir>/equalizer-presets.json` (`{version, equalizer: [{name, preamp, bands}]}`, dB, one list for
  every output), listed before the built-in ones, matched to a card by band count. Built-in names are refused;
  an unreadable file is set aside as `*.json.broken` instead of being overwritten. Tested 2026-12-31 (user).
- 2026-12-31: A profile holds every catalog feature except `Catalog.outside_profiles` (output switch, master
  volume and mute, headphone gain), in the shown unit where there is a scale. Applying one goes in catalog order,
  only lowers `confirm_increase` features and asks before raising them, and goes on past features the driver
  refuses. Matching clamps the current value (Wedge Angle reads below its range). Linux channel levels became
  `careful`. Presets and profiles share `store.rs`. Tested on Windows 2026-12-31 (user).
- 2027-01-01: Exported profiles are `<name>.profile.json` in Documents (never overwritten), wrapped as
  `{kind: "open-soundcard-control profile", version: 1, card, profile}`. Import reads the file in the page
  (`<input type=file>`, no dialog plugin), refuses other kinds and newer versions, keeps unknown feature ids
  (applying skips them) and renames on a clash ("Name (2)"). It adds, it does not apply. Tested 2027-01-01 (user).
- 2027-01-01: Profiles per output: `Catalog.output` names the switch, `output-profiles.json` maps output name to
  profile. The watcher calls `Mixer::follow_output` every second, also while the window is hidden; the first
  call only looks, so opening the app applies nothing. Held-back raises are asked for in the page. Tested
  2027-01-01: works with Sound Blaster Command closed. While SB Command runs (also minimized to the tray:
  process `Creative.SBCommand`), it loads its own per-output settings ~0.5 s after ours and wins.
- 2027-01-01: After an output switch the profile is kept for 5 s: `follow_output` applies it again when it
  differs (only what differs is written), at most 3 times, so two programs cannot undo each other forever. Tested
  with SB Command running: the profile stays, and SB Command adopts our equalizer. A change by the user within
  those 5 s is reset too.
- 2027-01-01: CI actions moved to Node 24 versions (checkout v7, upload-artifact v7, download-artifact v8); no
  version bump for a pipeline-only change (user agreed). Merged branches deleted on GitHub.
- 2027-01-01: Step 4 scope (user): 4a parity first (speaker setup, headphone model, HPLoadSelect, via the watch
  tool), then 4b own headphones, then 4c own speaker setups (distances in metres -> delays, named setups usable in
  profiles). The headphone correction curve is a separate setting, not added into the 10-band equalizer. A volume
  limit per headphone is an expert setting only; the default should come from the headphone's specifications.
- 2027-01-01: The Windows backend cannot read type-5 values (`ParamValue` holds 4 bytes), so `Active Preset` of
  Speaker Enhancement is invisible to the watch tool; reading it needs more of `ISoundCore` than we use.
- 2027-01-02: 4a-1 (user agreed): catalog choices can carry their own driver values (`mapped`, for bit masks),
  and a catalog can give groups ready-made settings (`GroupPresets`, shown as buttons; raising a careful feature
  is skipped). Windows gets `speakers.layout`, `speakers.full_range`, a Headphones group with the same
  `headphone.gain` id as Linux, and SB Command's speaker types as X-Bass presets. Connected hardware and the gain
  stay outside profiles. Only `PhysicalSpeakerConfig` and `SizeSpeakerConfig` are written; whether the driver
  then adjusts `SpeakerConfig` and the Small switches by itself, as with SB Command, is the open test. 4a-2 parked.
- 2027-01-02: Tested from our app: the driver switches X-Bass <-> Bass Management by itself, but leaves
  `SpeakerConfig` at 5.1 on Stereo. So a catalog can name controls to write along with a choice (`Linked`):
  Stereo also writes `SpeakerConfig` 12291 (not while it is `0x80000000`, the headphones output) and full-range
  front; the other layouts write 258111. The user has only headphones for now: speaker sound is untested.
- 2027-01-02: The driver refuses `PhysicalSpeakerConfig` 63 while `SpeakerConfig` is stereo (error from
  SetParamValue, nothing changes). So when a choice is refused, `Mixer::set` writes the linked controls first and
  tries once more (Stereo -> 5.1 needs layout first, 5.1 -> Stereo configuration first).
- 2027-01-02: The driver keeps one speaker setup per output and throws away changes made while the headphones
  play. A catalog can say a group only applies with one item of a choice (`applies_with`); the page greys it
  out with a note otherwise. Windows: speaker setup with Output = Speakers. Switching to full-range is reset by
  the driver when the channel layout changes.
- 2027-01-02: 4b decisions (user): correction curves by hand or from AutoEQ; impedance sets the headphone gain
  (raising still asks); no volume limit yet (the card's output voltage per gain is unknown). The card has one
  equalizer, so the correction is added to the user's bands and preamp when writing and subtracted when reading;
  the correction in the card is remembered in a file so it is never added twice. 4b-1: own headphones by hand;
  4b-2: AutoEQ import with a search field filled from the AutoEQ project while online (user's wish).
- **AutoEQ** (github.com/jaakkopasanen/AutoEq, MIT, checked 2027-01-02): `results/INDEX.md` (~850 kB, ~8,800
  lines `- [Name](./<source>/<rig>/<Name>) by <source> [on <rig>]`) lists every measurement; the 10-band file is
  `results/<path>/<Name> FixedBandEQ.txt` (`Preamp: -2.3 dB`, then `Filter n: ON PK Fc 31 Hz Gain -0.0 dB Q 1.41`
  for 31 Hz to 16 kHz, the card's bands). Fetch from raw.githubusercontent.com at runtime; do not copy into the repo.
- 2027-01-02: 4b-1 built (`headphones.rs`, `mixer/headphones.rs`): `Catalog.headphones` names the output item and
  the gain limits (Windows: item 0, `[32, 150]` ohms; Linux left off until the driver's item order is known).
  `presented` and the snapshot take the correction in the card out, writes put it in; the preamp's correction
  rounds towards quieter (its steps are 1 dB). `keep_correction` runs first in `follow_output` (every second) and
  after each headphone change; `correction-in-card.json` remembers what the card holds. Gain from the impedance
  is only set while the headphones play (the driver keeps one per output); raising asks. Known gap: when SB
  Command loads its own equalizer on an output switch, the remembered correction is no longer in the card.
- 2027-01-02: 4b-1 tested by the user (steps 1–6 fine). Choosing a headphone while the speakers played set no
  gain and asked nothing, which surprised the user: now `follow_gain` (watcher, every second) sets the gain on each
  switch to the headphones output, lowering at once and asking before raising (event `headphone-gain`). Questions
  from events wait for each other (`askInTurn` in the page), since they share one dialog.
- 2027-01-02: 4b-2 built: `autoeq.rs` (core) parses the list and 10-band files; the app fetches with `ureq`
  (`native-tls`: Schannel on Windows, OpenSSL on Linux, so CI installs `libssl-dev`; ureq's default aws-lc needs
  extra build tools for 32-bit). The list is cached in the app cache dir (`autoeq-index.md`) and fetched again after
  7 days; offline the older copy is used. `fetch_autoeq` only fetches paths that are in the list. A curve opens in
  the headphone editor for review (AutoEQ has no impedance); a headphone of the same name gets the new curve.
  Also: import of a downloaded `FixedBandEQ.txt`.
- 2027-01-02: Volume limit per headphone: the user may measure the card's output voltage per gain later with a
  multimeter (AC range, 60 Hz sine at -10/-20 dBFS, effects off, volume 100 %, no headphones, tip to sleeve;
  optionally under a resistor load). Then max SPL = sensitivity (dB/V) + 20 log10(Vrms) gives the default limit.
- 2027-01-02: Measured (AE-5 Plus, Windows, headphone jack unloaded, 100 % volume, effects off, RTO 3800G on the
  2 V AC range, 60 Hz): full scale (0 dBFS) ≈ Low 2.0 V, Normal 3.2 V (0.315 V at -20, 1.037 V at -10 dBFS:
  linear), High 5.4 V RMS. Steps Low→Normal +4 dB, Normal→High +4.5 dB. The meter's 200 mV AC range read far too
  low (80 mV): use 2 V or above. Windows volume on High at -20 dBFS: 100 % 0.541 V, 50 % 0.149 V (-11.2 dB),
  25 % 0.034 V (-24 dB, near the meter's resolution). A volume limit should use the endpoint's dB value
  (IAudioEndpointVolume::GetMasterVolumeLevel) and can be checked against these readings.
- 2027-01-02: Windows reports the output volume as -90..0 dB: 50 % = -10.5 dB, 25 % = -20.95 dB, i.e. 0.7 and
  3 dB above the measured attenuation, so a limit on Windows' dB errs towards quieter. Exposed as raw control
  `render:level` (hundredths of a dB, scale dB, writable; hidden in the AE-5 Plus catalog).
- 2027-01-02: Volume limit (user, `feature/volume-limit`): per headphone a sensitivity (dB/mW, converted with the
  impedance, or dB/V) and a peak limit in dB SPL, default 100 (music averages 15–20 dB below). Peak at full
  volume = dB/V + 20 log10(V of the current gain), V from `Headphones::limit` in the catalog (AE-5 Plus:
  2.04/3.28/5.41 V, measured). While the headphone is in use on the headphones output the app keeps
  `render:level` at or below limit − peak: after every `set`, before a higher gain is written, on use/save of a
  headphone, and each second in the watcher (event `volume-limited`, shown as a notice). A raise above the cap
  springs back; raises elsewhere last up to a second. No limit without a sensitivity or on Linux.
- 2027-01-02: Volume per output (user, part of 4d): Windows has one volume for both outputs, so after the
  headphone limit the speakers came back at ~24 %. `Mixer::follow_volume` (watcher each second, and after every
  `set_feature`) remembers the dB volume per output (`output-volumes.json`) and puts it back after a switch,
  capped by the headphone limit. This raise needs no question: it returns to a level the user set.
- 2027-01-02: Test profiles from step 3 ("Speaker": bands +15..+22 dB, Smart Volume mode 1; "Headphones": bands
  -14..-16 dB) made the speakers very quiet; the user re-saves them. A "speakers quiet" report: check the
  profile per output first.
- 2027-01-02: AE-5 Plus driver quirk (heard by the user): on the speakers output the GraphicEQ preamp
  (268435472.1) is stored but not applied, with this app and with Sound Blaster Command's own slider; on the
  headphones it works. Bands and volume work on both. `Equalizer::preamp_ignored_on` lists such outputs; there
  `wanted_correction` shifts every band by the user's preamp (same InCard mechanism as a headphone correction, so
  the page shows the user's values). `App::change` runs `keep_correction` and `follow_volume` after every
  command. Band + shift is clamped at ±24 dB.
- 2027-01-02: The driver refuses the side speakers' levels (`level.side_*`, 0x80004005) with Stereo or 5.1.
  `Catalog::feature_applies` (features, choice, items) marks a speaker's level, delay, polarity and "small"
  switch as applying only with the configurations that have that speaker (center 5.1; subwoofer 2.1/4.1/5.1;
  rear 4.0/4.1/5.1; sides never on the AE-5 Plus). `FeatureView::applies` greys the row out (inert) in the UI;
  profiles skip such features. An unknown item (-1) counts as applying.
- 2027-01-02: 4d tested by the user: limit (DT 770 PRO 32 Ω, 96 dB/mW, limit 100 dB -> cap -21.3 dB at Normal),
  volume per output, preamp shift on speakers. The user's speakers are passive: on the line out they stay quiet,
  so speaker tests wait for a power amplifier (never the headphone jack: made for >= 16 Ω).
- 2027-01-02: Step 4e (user): external amplifiers, after 4c. An amp's own volume knob is invisible to the app, so
  a limit through a headphone amp must assume the knob fully up.
