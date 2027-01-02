use std::sync::{Arc, Mutex};

use super::*;

/// Behaves like the CA0132 driver where it matters: selecting a driver preset
/// changes what is played but not the bands, and repeated values are ignored.
#[derive(Clone)]
struct FakeCard {
    info: CardInfo,
    controls: Arc<Mutex<Vec<RawControl>>>,
    /// Gain per band the "hardware" plays.
    playing: Arc<Mutex<[i64; 10]>>,
}

const ROCK: [i64; 10] = [23, 23, 25, 26, 23, 23, 24, 24, 28, 28];
const PRESET: &str = "FX: Equalizer Preset Switch";

fn control(name: &str, kind: Kind, values: &[i64]) -> RawControl {
    RawControl {
        key: ControlKey::mixer(name),
        label: name.into(),
        kind,
        values: values.to_vec(),
        writable: true,
        scale: None,
    }
}

fn range(min: i64, max: i64) -> Kind {
    Kind::Range { min, max, step: 1 }
}

fn choice(items: &[&str]) -> Kind {
    Kind::Choice {
        items: items.iter().map(|item| item.to_string()).collect(),
    }
}

impl FakeCard {
    fn ae5() -> Self {
        let mut controls = vec![
            control("Front Playback Volume", range(0, 99), &[89, 89]),
            control("Wedge Angle Capture Volume", range(20, 180), &[10]),
            control(
                "AE-5: Headphone Gain",
                choice(&["Low", "Medium", "High"]),
                &[0],
            ),
            control(PRESET, choice(&["Flat", "Rock"]), &[0]),
            control("Output Select", choice(&["Speakers", "Headphones"]), &[0]),
            control("Something: new", Kind::Toggle, &[0]),
        ];
        controls.extend(
            (0..10).map(|i| control(&format!("EQ Band{i} Playback Volume"), range(0, 48), &[24])),
        );
        let mut jack = control("Headphone Jack", Kind::Toggle, &[1]);
        jack.key.interface = Interface::Card;
        jack.writable = false;
        controls.push(jack);
        Self {
            info: CardInfo {
                id: "Creative".into(),
                name: "HDA Creative".into(),
                components: "HDA:11020011,11020191,00100918".into(),
            },
            controls: Arc::new(Mutex::new(controls)),
            playing: Arc::new(Mutex::new([24; 10])),
        }
    }

    fn mixer(&self) -> Mixer {
        Mixer::new(Box::new(self.clone()))
    }

    fn values(&self, name: &str) -> Vec<i64> {
        self.control(&ControlKey::mixer(name)).unwrap().values
    }
}

impl Card for FakeCard {
    fn info(&self) -> &CardInfo {
        &self.info
    }

    fn controls(&self) -> Result<Vec<RawControl>> {
        Ok(self.controls.lock().unwrap().clone())
    }

    fn control(&self, key: &ControlKey) -> Result<RawControl> {
        self.controls()?
            .into_iter()
            .find(|control| control.key == *key)
            .ok_or_else(|| Error::NoSuchControl(key.name.clone()))
    }

    fn write(&self, key: &ControlKey, values: &[i64]) -> Result<()> {
        let mut controls = self.controls.lock().unwrap();
        // Like the AE-5 Plus: no more speakers than the channel layout has.
        let layout = |c: &RawControl| c.key.name == "16777218.0";
        if key.name == "16777218.1"
            && values != [3]
            && controls.iter().find(|c| layout(c)).map(|c| c.values[0]) == Some(12291)
        {
            return Err(Error::System {
                call: "SetParamValue",
                message: "wrong parameter".into(),
            });
        }
        let control = controls.iter_mut().find(|c| c.key == *key).unwrap();
        if key.name == PRESET {
            *self.playing.lock().unwrap() = if values == [1] { ROCK } else { [24; 10] };
        } else if control.values == values {
            return Ok(());
        } else if let Some(rest) = key.name.strip_prefix("EQ Band") {
            let band: usize = rest[..1].parse().unwrap();
            self.playing.lock().unwrap()[band] = values[0];
        }
        control.values = values.to_vec();
        Ok(())
    }
}

fn section<'a>(snapshot: &'a Snapshot, id: &str) -> &'a SectionView {
    snapshot.sections.iter().find(|s| s.id == id).unwrap()
}

#[test]
fn known_card_gets_its_name_and_sections() {
    let snapshot = FakeCard::ae5().mixer().snapshot().unwrap();
    assert!(snapshot.known);
    assert_eq!(snapshot.card.name, "Sound BlasterX AE-5 Plus");
    let gain = section(&snapshot, "playback")
        .groups
        .iter()
        .flat_map(|group| &group.features)
        .find(|feature| feature.id == "headphone.gain")
        .unwrap();
    assert!(gain.confirm_increase);
}

#[test]
fn undescribed_controls_are_advanced_and_driver_presets_hidden() {
    let snapshot = FakeCard::ae5().mixer().snapshot().unwrap();
    let ids: Vec<_> = section(&snapshot, "advanced")
        .groups
        .iter()
        .flat_map(|group| group.features.iter().map(|feature| feature.id.as_str()))
        .collect();
    assert_eq!(
        ids,
        ["raw:mixer:0:Something: new", "raw:card:0:Headphone Jack"]
    );
}

#[test]
fn unknown_card_still_shows_every_control() {
    let mut card = FakeCard::ae5();
    card.info.components = "HDA:10ec0892,1458a182,00100302".into();
    let snapshot = card.mixer().snapshot().unwrap();
    assert!(!snapshot.known);
    assert!(snapshot.equalizer.is_none());
    let count: usize = snapshot.sections[0]
        .groups
        .iter()
        .map(|g| g.features.len())
        .sum();
    assert_eq!((snapshot.sections.len(), count), (1, 17));
}

#[test]
fn values_are_clamped_checked_and_spread_over_channels() {
    let card = FakeCard::ae5();
    let mixer = card.mixer();
    mixer.set("front.volume", &[500]).unwrap();
    assert_eq!(card.values("Front Playback Volume"), [99, 99]);
    mixer.set("front.volume", &[10, 20]).unwrap();
    assert_eq!(card.values("Front Playback Volume"), [10, 20]);
    // Below the range the driver would read outside of its lookup table.
    mixer.set("focus.angle", &[10]).unwrap();
    assert_eq!(card.values("Wedge Angle Capture Volume"), [20]);

    assert!(matches!(
        mixer.set("headphone.gain", &[3]),
        Err(Error::InvalidValue { .. })
    ));
    assert!(matches!(
        mixer.set("front.volume", &[]),
        Err(Error::InvalidValue { .. })
    ));
    assert!(matches!(
        mixer.set("nonsense", &[1]),
        Err(Error::NoSuchControl(_))
    ));
    assert!(matches!(
        mixer.set("raw:card:0:Headphone Jack", &[0]),
        Err(Error::ReadOnly(_))
    ));
}

/// An AE-5 Plus on Windows, with only the controls the test needs.
fn soundcore() -> FakeCard {
    let mask = range(0, i64::from(u32::MAX));
    let mut crossover = control("268435488.2", range(0, 990), &[70]);
    crossover.scale = Some(Scale {
        low: 10.0,
        high: 1000.0,
        unit: String::new(),
    });
    let controls = vec![
        control("16777218.0", mask.clone(), &[258111]),
        control("16777218.1", mask.clone(), &[63]),
        control("16777218.2", mask, &[8]),
        control("16777217.16", range(0, 4), &[1]),
        control("268435488.0", Kind::Toggle, &[1]),
        crossover,
    ];
    FakeCard {
        info: CardInfo {
            id: "{0.0.0.00000000}.{5069bfaa}".into(),
            name: "Sound BlasterX AE-5 Plus".into(),
            components: "SoundCore:3C0E7BA7-F9C3-460F-BCBE-FC91A06EF3F3".into(),
        },
        controls: Arc::new(Mutex::new(controls)),
        playing: Arc::new(Mutex::new([24; 10])),
    }
}

fn group<'a>(snapshot: &'a Snapshot, id: &str) -> &'a GroupView {
    snapshot
        .sections
        .iter()
        .flat_map(|section| &section.groups)
        .find(|group| group.id == id)
        .unwrap()
}

#[test]
fn speaker_setup_is_chosen_by_name_but_written_as_a_mask() {
    let card = soundcore();
    let mixer = card.mixer();
    let snapshot = mixer.snapshot().unwrap();
    let setup = group(&snapshot, "setup");
    assert_eq!(setup.features[0].values, [4]);
    // The factory value 8 is none of Sound Blaster Command's choices.
    assert_eq!(setup.features[1].values, [-1]);
    mixer.set("speakers.layout", &[1]).unwrap();
    assert_eq!(card.values("16777218.1"), [11]);
    mixer.set("speakers.full_range", &[2]).unwrap();
    assert_eq!(card.values("16777218.2"), [63]);
    assert!(mixer.set("speakers.layout", &[5]).is_err());
    assert!(group(&snapshot, "headphones").features[0].confirm_increase);
    // The driver keeps a speaker setup only for the speakers output.
    assert_eq!(setup.applies_with, Some(("output.select".into(), 1)));
}

#[test]
fn a_speakers_settings_only_apply_in_setups_with_that_speaker() {
    let card = soundcore();
    for id in ["268435712.3", "268435712.7"] {
        card.controls
            .lock()
            .unwrap()
            .push(control(id, range(0, 400), &[200]));
    }
    let mixer = card.mixer();
    let applies = |mixer: &Mixer, id: &str| {
        let snapshot = mixer.snapshot().unwrap();
        let levels = group(&snapshot, "levels");
        levels.features.iter().find(|f| f.id == id).unwrap().applies
    };
    // 5.1 has a center but, like every AE-5 Plus setup, no side speakers.
    assert!(applies(&mixer, "level.center"));
    assert!(!applies(&mixer, "level.side_left"));
    assert!(!mixer.applies("level.side_left"));
    mixer.set("speakers.layout", &[0]).unwrap();
    assert!(!applies(&mixer, "level.center"));
    assert!(mixer.applies("level.front_left"));
}

#[test]
fn stereo_also_sets_the_channel_layout_as_sound_blaster_command_does() {
    let card = soundcore();
    let mixer = card.mixer();
    mixer.set("speakers.layout", &[0]).unwrap();
    assert_eq!(card.values("16777218.0"), [12291]);
    assert_eq!(card.values("16777218.2"), [3]);
    mixer.set("speakers.full_range", &[0]).unwrap();
    // The driver refuses 5.1 speakers in a stereo layout, so the layout
    // has to change first.
    mixer.set("speakers.layout", &[4]).unwrap();
    assert_eq!(card.values("16777218.1"), [63]);
    assert_eq!(card.values("16777218.0"), [258111]);
    // Full-range is left as it is for the other layouts.
    assert_eq!(card.values("16777218.2"), [0]);
    // On the headphones output the layout control means something else.
    card.write(&ControlKey::mixer("16777218.0"), &[0x8000_0000])
        .unwrap();
    mixer.set("speakers.layout", &[0]).unwrap();
    assert_eq!(card.values("16777218.0"), [0x8000_0000]);
}

#[test]
fn speaker_types_set_the_bass_frequency() {
    let card = soundcore();
    let mixer = card.mixer();
    let presets = |mixer: &Mixer| group(&mixer.snapshot().unwrap(), "bass").presets.clone();
    let shown = presets(&mixer).unwrap();
    assert_eq!(shown.label, "Speaker type");
    assert_eq!(shown.names, ["Desktop", "Bookshelf", "Tower"]);
    // 80 Hz is Bookshelf.
    assert_eq!(shown.active.as_deref(), Some("Bookshelf"));
    mixer.apply_group_preset("bass", "Desktop").unwrap();
    assert_eq!(card.values("268435488.2"), [140]);
    assert_eq!(presets(&mixer).unwrap().active.as_deref(), Some("Desktop"));
    assert!(mixer.apply_group_preset("bass", "Nonsense").is_err());
    assert!(mixer.apply_group_preset("setup", "Desktop").is_err());
}

/// `soundcore()` with the output switch, the equalizer and the headphone
/// gain, playing on headphones.
fn soundcore_with_equalizer() -> FakeCard {
    let card = soundcore();
    let db = |low: f64, high: f64| {
        Some(Scale {
            low,
            high,
            unit: String::new(),
        })
    };
    let mut controls = card.controls.lock().unwrap();
    controls.push(control("16777217.15", range(0, i64::from(u32::MAX)), &[0]));
    let mut preamp = control("268435472.1", range(0, 24), &[12]);
    preamp.scale = db(-12.0, 12.0);
    controls.push(preamp);
    for band in 2..12 {
        let mut control = control(&format!("268435472.{band}"), range(0, 480), &[240]);
        control.scale = db(-24.0, 24.0);
        controls.push(control);
    }
    drop(controls);
    card
}

fn shown(mixer: &Mixer, id: &str) -> i64 {
    mixer.presented(id).unwrap().1.values[0]
}

#[test]
fn a_headphones_correction_is_added_but_not_shown() {
    let folder = std::env::temp_dir().join(format!("osc-headphones-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let card = soundcore_with_equalizer();
    let mut mixer = card.mixer().with_storage(&folder);
    let mut bands = vec![0.0; 10];
    (bands[0], bands[9]) = (1.0, -9.3);
    let headphone = crate::headphones::Headphone {
        name: "HD 600".into(),
        impedance: Some(300.0),
        preamp: -2.3,
        bands,
        ..Default::default()
    };
    mixer.save_headphone(None, headphone).unwrap();
    // Not in use yet: nothing changes.
    assert_eq!(card.values("268435472.2"), [240]);

    // In use: the card gets the correction, the user still sees 0 dB. The
    // preamp rounds towards quieter. A higher gain asks first.
    let asked = mixer.use_headphone(Some("HD 600"), false).unwrap();
    assert_eq!(asked.as_deref(), Some("High (150–600 Ω)"));
    assert_eq!(card.values("16777217.16"), [1]);
    assert_eq!(card.values("268435472.2"), [250]);
    assert_eq!(card.values("268435472.11"), [147]);
    assert_eq!(card.values("268435472.1"), [9]);
    assert_eq!(
        (shown(&mixer, "eq.band0"), shown(&mixer, "eq.preamp")),
        (240, 12)
    );
    let view = mixer.snapshot().unwrap().headphones.unwrap();
    assert_eq!(
        (view.output.as_str(), view.in_use.as_deref()),
        ("Headphones", Some("HD 600"))
    );

    // A band the user sets keeps the correction on top.
    mixer.set("eq.band0", &[270]).unwrap();
    assert_eq!(card.values("268435472.2"), [280]);

    // Speakers play without it; back on headphones it returns.
    card.write(&ControlKey::mixer("16777217.15"), &[1]).unwrap();
    assert!(mixer.keep_correction().unwrap());
    assert_eq!(card.values("268435472.2"), [270]);
    assert_eq!(card.values("268435472.1"), [12]);
    card.write(&ControlKey::mixer("16777217.15"), &[0]).unwrap();
    mixer.keep_correction().unwrap();
    assert_eq!(card.values("268435472.2"), [280]);

    // After a restart the correction in the card is known, not added again.
    let mut again = card.mixer().with_storage(&folder);
    assert!(!again.keep_correction().unwrap());
    assert_eq!(shown(&again, "eq.band0"), 270);
    assert_eq!(card.values("268435472.2"), [280]);

    // Raising the gain when the user agrees; none in use removes it all.
    again.use_headphone(Some("HD 600"), true).unwrap();
    assert_eq!(card.values("16777217.16"), [2]);
    again.use_headphone(None, false).unwrap();
    assert_eq!(card.values("268435472.2"), [270]);
    assert_eq!(card.values("268435472.11"), [240]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn switching_to_headphones_sets_the_gain_they_need() {
    let card = soundcore_with_equalizer();
    let output = ControlKey::mixer("16777217.15");
    let gain = "16777217.16";
    let mut mixer = card.mixer();
    let mut headphone = crate::headphones::Headphone {
        name: "IEM".into(),
        impedance: Some(20.0),
        preamp: 0.0,
        bands: vec![0.0; 10],
        ..Default::default()
    };
    mixer.save_headphone(None, headphone.clone()).unwrap();
    card.write(&output, &[1]).unwrap();
    // Chosen while the speakers play: the gain waits for the headphones.
    mixer.use_headphone(Some("IEM"), false).unwrap();
    assert_eq!(card.values(gain), [1]);
    assert_eq!(mixer.follow_gain(), None);
    card.write(&output, &[0]).unwrap();
    // Lower: set right away.
    assert_eq!(mixer.follow_gain(), None);
    assert_eq!(card.values(gain), [0]);

    // Higher: only asked for.
    headphone.impedance = Some(300.0);
    mixer.save_headphone(Some("IEM"), headphone).unwrap();
    card.write(&output, &[1]).unwrap();
    assert_eq!(mixer.follow_gain(), None);
    card.write(&output, &[0]).unwrap();
    assert_eq!(
        mixer.follow_gain(),
        Some(("IEM".into(), "High (150–600 Ω)".into()))
    );
    assert_eq!(card.values(gain), [0]);
    // Nothing more while the output stays.
    assert_eq!(mixer.follow_gain(), None);
}

#[test]
fn renaming_or_deleting_a_headphone_keeps_the_card_right() {
    let card = soundcore_with_equalizer();
    let mut mixer = card.mixer();
    let headphone = crate::headphones::Headphone {
        name: "Old".into(),
        impedance: None,
        preamp: 0.0,
        bands: vec![2.0; 10],
        ..Default::default()
    };
    mixer.save_headphone(None, headphone.clone()).unwrap();
    mixer.use_headphone(Some("Old"), false).unwrap();
    assert_eq!(card.values("268435472.5"), [260]);
    let renamed = crate::headphones::Headphone {
        name: "New".into(),
        bands: vec![3.0; 10],
        ..headphone.clone()
    };
    mixer.save_headphone(Some("Old"), renamed).unwrap();
    let view = mixer.snapshot().unwrap().headphones.unwrap();
    assert_eq!(view.in_use.as_deref(), Some("New"));
    assert_eq!(card.values("268435472.5"), [270]);
    assert!(matches!(
        mixer.save_headphone(
            None,
            crate::headphones::Headphone {
                name: "New".into(),
                ..headphone
            }
        ),
        Err(Error::Exists(_))
    ));
    mixer.delete_headphone("New").unwrap();
    assert_eq!(card.values("268435472.5"), [240]);
}

#[test]
fn the_volume_stays_within_the_limit_of_the_headphone_in_use() {
    let card = soundcore_with_equalizer();
    let key = ControlKey::mixer("render:level");
    let mut level = control("render:level", range(-9000, 0), &[0]);
    level.scale = Some(Scale {
        low: -90.0,
        high: 0.0,
        unit: "dB".into(),
    });
    card.controls.lock().unwrap().push(level);
    let mut mixer = card.mixer();
    // 100 dB/V at Normal gain (3.28 V): a 110.3 dB peak at full volume.
    let headphone = crate::headphones::Headphone {
        name: "Closed".into(),
        impedance: Some(32.0),
        bands: vec![0.0; 10],
        sensitivity: Some(100.0),
        unit: crate::headphones::Sensitivity::DbPerV,
        ..Default::default()
    };
    mixer.save_headphone(None, headphone).unwrap();
    // Not in use: the volume stays.
    assert_eq!(card.values("render:level"), [0]);
    mixer.use_headphone(Some("Closed"), false).unwrap();
    let limit = mixer.snapshot().unwrap().headphones.unwrap().limit.unwrap();
    assert_eq!((limit.peak, limit.limit), (110.3, 100.0));
    assert_eq!(card.values("render:level"), [-1032]);

    // Raised elsewhere: turned back down. Below the limit: left alone.
    card.write(&key, &[-500]).unwrap();
    assert!(mixer.keep_limit().unwrap().is_some());
    assert_eq!(card.values("render:level"), [-1032]);
    card.write(&key, &[-2000]).unwrap();
    assert!(mixer.keep_limit().unwrap().is_none());
    assert_eq!(card.values("render:level"), [-2000]);

    // A higher gain (High, 5.41 V) lowers the volume as well.
    card.write(&key, &[-1032]).unwrap();
    mixer.set("headphone.gain", &[2]).unwrap();
    assert_eq!(card.values("render:level"), [-1467]);

    // The speakers have no limit.
    card.write(&ControlKey::mixer("16777217.15"), &[1]).unwrap();
    card.write(&key, &[0]).unwrap();
    assert!(mixer.keep_limit().unwrap().is_none());
    assert!(mixer
        .snapshot()
        .unwrap()
        .headphones
        .unwrap()
        .limit
        .is_none());
}

#[test]
fn the_preamp_shifts_the_bands_where_the_driver_ignores_it() {
    let card = soundcore_with_equalizer();
    let output = ControlKey::mixer("16777217.15");
    let mut mixer = card.mixer();
    // On the speakers the AE-5 Plus stores the preamp but does not apply it.
    card.write(&output, &[1]).unwrap();
    mixer.set("eq.preamp", &[2]).unwrap();
    assert!(mixer.keep_correction().unwrap());
    assert_eq!(card.values("268435472.1"), [2]);
    assert_eq!(card.values("268435472.2"), [140]);
    // What the user set stays as it was.
    assert_eq!(
        (shown(&mixer, "eq.preamp"), shown(&mixer, "eq.band0")),
        (2, 240)
    );
    // A band set now keeps the shift.
    mixer.set("eq.band0", &[260]).unwrap();
    assert_eq!(card.values("268435472.2"), [160]);
    // On the headphones the driver's preamp works: no shift.
    card.write(&output, &[0]).unwrap();
    assert!(mixer.keep_correction().unwrap());
    assert_eq!(card.values("268435472.2"), [260]);
    assert_eq!(card.values("268435472.3"), [240]);
    assert_eq!(card.values("268435472.1"), [2]);
}

#[test]
fn each_output_gets_its_own_volume_back() {
    let card = soundcore_with_equalizer();
    let level = ControlKey::mixer("render:level");
    let output = ControlKey::mixer("16777217.15");
    let mut control = control("render:level", range(-9000, 0), &[-3000]);
    control.scale = Some(Scale {
        low: -90.0,
        high: 0.0,
        unit: "dB".into(),
    });
    card.controls.lock().unwrap().push(control);
    let mut mixer = card.mixer();
    // On headphones at -30 dB; the first call only looks.
    mixer.follow_volume().unwrap();
    card.write(&output, &[1]).unwrap();
    mixer.follow_volume().unwrap();
    // The speakers have no volume yet: it stays, and the user raises it.
    assert_eq!(card.values("render:level"), [-3000]);
    card.write(&level, &[-500]).unwrap();
    mixer.follow_volume().unwrap();
    // Back on headphones: their -30 dB, and the speakers' -5 dB later.
    card.write(&output, &[0]).unwrap();
    mixer.follow_volume().unwrap();
    assert_eq!(card.values("render:level"), [-3000]);
    card.write(&output, &[1]).unwrap();
    mixer.follow_volume().unwrap();
    assert_eq!(card.values("render:level"), [-500]);

    // Never above the headphone's limit (-10.3 dB at Normal gain), even
    // if the saved volume is higher: raised before one was in use.
    card.write(&output, &[0]).unwrap();
    mixer.follow_volume().unwrap();
    card.write(&level, &[-100]).unwrap();
    mixer.follow_volume().unwrap();
    card.write(&output, &[1]).unwrap();
    mixer.follow_volume().unwrap();
    let headphone = crate::headphones::Headphone {
        name: "Closed".into(),
        bands: vec![0.0; 10],
        sensitivity: Some(100.0),
        unit: crate::headphones::Sensitivity::DbPerV,
        ..Default::default()
    };
    mixer.save_headphone(None, headphone).unwrap();
    mixer.use_headphone(Some("Closed"), false).unwrap();
    card.write(&output, &[0]).unwrap();
    mixer.follow_volume().unwrap();
    assert_eq!(card.values("render:level"), [-1032]);
}

#[test]
fn raw_ids_work_with_colons_in_the_name() {
    let card = FakeCard::ae5();
    card.mixer()
        .set("raw:mixer:0:Something: new", &[1])
        .unwrap();
    assert_eq!(card.values("Something: new"), [1]);
}

#[test]
fn every_preset_is_played_and_recognized() {
    let card = FakeCard::ae5();
    let mixer = card.mixer();
    let equalizer = mixer.equalizer().unwrap();
    for (name, gains) in equalizer.presets {
        mixer.apply_equalizer_preset(name).unwrap();
        let playing: Vec<_> = card
            .playing
            .lock()
            .unwrap()
            .iter()
            .map(|v| v - 24)
            .collect();
        assert_eq!(playing, *gains, "{name}");
        let view = mixer.snapshot().unwrap().equalizer.unwrap();
        assert_eq!(view.active.as_deref(), Some(*name));
    }
    assert!(mixer.apply_equalizer_preset("Nope").is_err());
}

#[test]
fn own_presets_come_first_and_play_what_was_saved() {
    let card = FakeCard::ae5();
    let mut mixer = card.mixer();
    mixer.set("eq.band0", &[30]).unwrap();
    mixer.set("eq.band9", &[20]).unwrap();
    mixer.save_equalizer_preset("  Mine ").unwrap();

    let view = mixer.snapshot().unwrap().equalizer.unwrap();
    assert_eq!(view.presets[0], "Mine");
    assert_eq!(view.own, ["Mine"]);
    assert_eq!(view.active.as_deref(), Some("Mine"));

    mixer.apply_equalizer_preset("Flat").unwrap();
    mixer.apply_equalizer_preset("Mine").unwrap();
    let mut expected = [24; 10];
    (expected[0], expected[9]) = (30, 20);
    assert_eq!(*card.playing.lock().unwrap(), expected);

    // Built-in names stay unambiguous.
    assert!(matches!(
        mixer.save_equalizer_preset("Flat"),
        Err(Error::NameTaken(_))
    ));
    mixer.delete_equalizer_preset("Mine").unwrap();
    let view = mixer.snapshot().unwrap().equalizer.unwrap();
    assert!(view.own.is_empty() && view.presets[0] != "Mine");
}

#[test]
fn profiles_restore_settings_but_ask_before_raising() {
    let card = FakeCard::ae5();
    let mut mixer = card.mixer();
    mixer.save_profile("Games").unwrap();
    let profiles = mixer.snapshot().unwrap().profiles.unwrap();
    assert_eq!(profiles.names, ["Games"]);
    assert_eq!(profiles.active.as_deref(), Some("Games"));

    mixer.set("front.volume", &[10]).unwrap();
    mixer.set("eq.band0", &[30]).unwrap();
    // Not part of a profile: it sets how loud the headphones are.
    mixer.set("headphone.gain", &[2]).unwrap();
    assert_eq!(mixer.snapshot().unwrap().profiles.unwrap().active, None);

    let applied = mixer.apply_profile("Games", false).unwrap();
    assert_eq!(applied.held_back.len(), 1);
    assert!(applied.failed.is_empty());
    assert_eq!(card.values("Front Playback Volume"), [10, 10]);
    assert_eq!(card.values("EQ Band0 Playback Volume"), [24]);

    mixer.apply_profile("Games", true).unwrap();
    assert_eq!(card.values("Front Playback Volume"), [89, 89]);
    assert_eq!(card.values("AE-5: Headphone Gain"), [2]);
    assert_eq!(
        mixer
            .snapshot()
            .unwrap()
            .profiles
            .unwrap()
            .active
            .as_deref(),
        Some("Games")
    );

    let exported = mixer.export_profile("Games").unwrap();
    assert_eq!(mixer.import_profile(&exported).unwrap(), "Games (2)");

    mixer.rename_profile("Games", "Music").unwrap();
    mixer.delete_profile("Music").unwrap();
    assert!(mixer.apply_profile("Music", true).is_err());
}

#[test]
fn profiles_follow_the_output() {
    let card = FakeCard::ae5();
    let mut mixer = card.mixer();
    mixer.set("eq.band0", &[30]).unwrap();
    mixer.save_profile("Phones").unwrap();
    mixer.set("eq.band0", &[24]).unwrap();
    mixer
        .set_output_profile("Headphones", Some("Phones"))
        .unwrap();
    assert!(mixer.set_output_profile("Nowhere", None).is_err());
    assert!(mixer.set_output_profile("Speakers", Some("Nope")).is_err());

    // Opening the card applies nothing.
    assert!(mixer.follow_output().is_none());
    assert!(mixer.follow_output().is_none());
    mixer.set("output.select", &[1]).unwrap();
    let (name, applied) = mixer.follow_output().unwrap();
    let applied = applied.unwrap();
    assert_eq!(name, "Phones");
    assert!(applied.held_back.is_empty() && applied.failed.is_empty());
    assert_eq!(card.values("EQ Band0 Playback Volume"), [30]);
    // A profile switches settings, never the output.
    assert_eq!(card.values("Output Select"), [1]);

    // Another program loads its own settings after the switch: the profile
    // is applied again, but only a few times.
    let band = ControlKey::mixer("EQ Band0 Playback Volume");
    for _ in 0..3 {
        card.write(&band, &[20]).unwrap();
        assert!(mixer.follow_output().is_none());
        assert_eq!(card.values("EQ Band0 Playback Volume"), [30]);
    }
    card.write(&band, &[20]).unwrap();
    mixer.follow_output();
    assert_eq!(card.values("EQ Band0 Playback Volume"), [20]);
    // Without a profile for the speakers nothing changes.
    mixer.set("output.select", &[0]).unwrap();
    assert!(mixer.follow_output().is_none());

    mixer.rename_profile("Phones", "Cans").unwrap();
    let outputs = mixer.snapshot().unwrap().profiles.unwrap().outputs;
    assert_eq!(outputs[1].profile.as_deref(), Some("Cans"));
    mixer.delete_profile("Cans").unwrap();
    let outputs = mixer.snapshot().unwrap().profiles.unwrap().outputs;
    assert_eq!(
        outputs
            .iter()
            .map(|o| o.profile.clone())
            .collect::<Vec<_>>(),
        [None, None]
    );
}

#[test]
fn flat_really_is_flat_after_a_driver_preset() {
    let card = FakeCard::ae5();
    // Another program picks "Rock": the bands still claim 0 dB.
    card.write(&ControlKey::mixer(PRESET), &[1]).unwrap();
    assert_eq!(*card.playing.lock().unwrap(), ROCK);
    card.mixer().apply_equalizer_preset("Flat").unwrap();
    assert_eq!(*card.playing.lock().unwrap(), [24; 10]);
}

#[test]
fn moving_a_band_after_a_driver_preset_plays_what_the_bands_say() {
    let card = FakeCard::ae5();
    let mixer = card.mixer();
    mixer.set("eq.band9", &[30]).unwrap();
    card.write(&ControlKey::mixer(PRESET), &[1]).unwrap();
    mixer.set("eq.band0", &[26]).unwrap();
    let mut expected = [24; 10];
    (expected[0], expected[9]) = (26, 30);
    assert_eq!(*card.playing.lock().unwrap(), expected);
    assert_eq!(card.values(PRESET), [0]);
}

#[test]
fn catalog_ids_and_controls_are_unique() {
    let mixer = FakeCard::ae5().mixer();
    let catalog = mixer.catalog.unwrap();
    for (group, feature) in catalog.requires {
        assert!(catalog.feature(feature).is_some(), "{feature}");
        let mut groups = catalog.sections.iter().flat_map(|s| s.groups);
        assert!(groups.any(|g| g.id == *group), "{group}");
    }
    for id in catalog.outside_profiles {
        assert!(catalog.feature(id).is_some(), "{id}");
    }
    let mut ids: Vec<_> = catalog.features().map(|f| f.id).collect();
    let mut controls: Vec<_> = catalog.features().map(|f| f.control).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    controls.sort_unstable();
    controls.dedup();
    assert_eq!((ids.len(), controls.len()), (count, count));
}

#[test]
fn decibels_follow_the_scale_or_count_from_zero() {
    let kind = range(0, 480);
    let scale = Scale {
        low: -24.0,
        high: 24.0,
        unit: "dB".into(),
    };
    assert_eq!(position(&kind, Some(&scale), 0, 2.5), 265);
    assert!((decibels(&kind, Some(&scale), 0, 265) - 2.5).abs() < 1e-9);
    // Without a dB scale: one step per dB from `zero`, as on the CA0132.
    assert_eq!(position(&range(0, 48), None, 24, -3.0), 21);
    assert_eq!(decibels(&range(0, 48), None, 24, 21), -3.0);
}
