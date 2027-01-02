//! Creative cards on Windows, through the SoundCore interface of Creative's
//! driver. A control is named `<feature>.<parameter>` by its SoundCore ids.
//!
//! Only the AE-5 Plus is tested (driver 1.0.01.06, Sound Blaster Command 3.5.10).
//! Choice names are in variable-size parameters that the app cannot read yet,
//! so they were mapped by switching them in Sound Blaster Command. Values
//! whose meaning is still unknown stay under "Advanced".

use super::{
    careful, choice, feature, mapped, percent, with_unit, Applies, Catalog, Equalizer, Feature,
    Group, GroupPresets, Headphones, Linked, SbCommandPresets, Section, Unit,
};
use crate::model::CardInfo;

/// SoundCore class "CtHdaMgr", which Creative's HDA cards share.
const HDA_MANAGER: &str = "SoundCore:3C0E7BA7-F9C3-460F-BCBE-FC91A06EF3F3";

pub fn find(card: &CardInfo) -> Option<(&'static str, &'static Catalog)> {
    // The class does not tell the cards apart; the adapter name does.
    (card.components == HDA_MANAGER && card.name.contains("AE-5 Plus"))
        .then_some(("Sound BlasterX AE-5 Plus", &AE5_PLUS))
}

const fn decibel(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    with_unit(feature(id, label, control), Unit::Decibel)
}

const fn hertz(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    with_unit(feature(id, label, control), Unit::Hertz)
}

// Feature ids:
//   16777217 Device Control          16777218 Processing Control
//   268435584 Speaker Enhancement    268435457 CMSS3D Surround
//   268435458 Dialog Plus             268435460 Smart Volume
//   268435464 Crystalizer             268435472 GraphicEQ
//   268435488 X-Bass                  268435520 Bass Management
//   268435712 Speaker Calibrator      536870913 VIP VoiceFx
//   536870916 VIP Noise Reduction     536870920 VIP AEC
//   536870928 VIP Mic Smart Volume    1342177282 DTSInteractive Encoder
//   1342177283 DDLive Encoder         1610612737 EfxMasterControl
static AE5_PLUS: Catalog = Catalog {
    sections: &[
        Section {
            id: "playback",
            label: "Playback",
            groups: &[
                Group {
                    id: "output",
                    label: "Output",
                    help: "The volume and the speaker setup change with the output: the card keeps one of each per output. Effects and equalizer stay as they are, unless Sound Blaster Command is running and loads its own.",
                    features: &[
                        // Seen when switching in Sound Blaster Command, 2026-12-31.
                        choice("output.select", "Output", "16777217.15", &["Headphones", "Speakers"]),
                        // Not offered by Sound Blaster Command; effect not tested.
                        feature(
                            "output.auto",
                            "Mute speakers while headphones are plugged in",
                            "16777217.6",
                        ),
                    ],
                },
                Group {
                    id: "headphones",
                    label: "Headphones",
                    help: "Match the gain to the impedance of your headphones: too high a gain can be harmfully loud. Without “Keep the gain” it goes back to Normal. “Headphones on line out” sends the headphone sound, with its virtual surround, to the line out for an external amplifier, and mutes the headphone jack. The model correction uses the headphone model chosen in Sound Blaster Command.",
                    // Mapped from a screen recording of Sound Blaster Command
                    // next to the watch log, 2027-01-01.
                    features: &[
                        careful(choice(
                            "headphone.gain",
                            "Gain",
                            "16777217.16",
                            &["Low (16–31 Ω)", "Normal (32–149 Ω)", "High (150–600 Ω)"],
                        )),
                        feature("headphone.keep_gain", "Keep the gain", "16777217.17"),
                        feature("headphone.line_out", "Headphones on line out", "16777217.19"),
                        feature("headphone.model", "Model correction", "268435584.0"),
                    ],
                },
                Group {
                    id: "dac",
                    label: "DAC filter",
                    help: "How the converter rolls off above the audible range. The difference is subtle.",
                    // Mapped by clicking through Sound Blaster Command, 2026-12-31.
                    features: &[choice(
                        "dac.filter",
                        "Filter",
                        "16777217.21",
                        &["Fast roll-off", "Slow roll-off", "Minimum phase"],
                    )],
                },
                Group {
                    id: "master",
                    label: "Volume",
                    help: "Windows' volume of the card. The driver keeps one per output, so it changes when the output does.",
                    features: &[
                        feature("master.on", "On", "render:on"),
                        careful(percent("master.volume", "Volume", "render:volume")),
                    ],
                },
                Group {
                    id: "encoder",
                    label: "Surround encoding",
                    help: "Encodes multichannel sound for an AV receiver on the optical output. Use one at a time.",
                    features: &[
                        feature("encoder.dts", "DTS Interactive", "1342177282.0"),
                        feature("encoder.dolby", "Dolby Digital Live", "1342177283.0"),
                    ],
                },
            ],
        },
        Section {
            id: "effects",
            label: "Effects",
            groups: &[
                Group {
                    id: "fx",
                    label: "Playback effects",
                    help: "Main switch for all effects and the equalizer. Off plays the sound unprocessed.",
                    features: &[feature("fx.on", "On", "1610612737.2")],
                },
                Group {
                    id: "surround",
                    label: "Surround",
                    help: "Widens the sound stage, including virtual surround on headphones.",
                    features: &[
                        feature("surround.on", "On", "268435457.0"),
                        percent("surround.level", "Amount", "268435457.1"),
                    ],
                },
                Group {
                    id: "crystalizer",
                    label: "Crystalizer",
                    help: "Restores dynamics that compression takes away.",
                    features: &[
                        feature("crystalizer.on", "On", "268435464.0"),
                        percent("crystalizer.level", "Amount", "268435464.1"),
                    ],
                },
                Group {
                    id: "bass",
                    label: "Bass",
                    help: "Boosts everything below the crossover frequency. Turn it off when using bass redirection.",
                    features: &[
                        feature("bass.on", "On", "268435488.0"),
                        percent("bass.level", "Amount", "268435488.1"),
                        hertz("bass.crossover", "Crossover", "268435488.2"),
                    ],
                },
                Group {
                    id: "smart_volume",
                    label: "Smart Volume",
                    help: "Evens out loud and quiet passages. Night keeps peaks low, Loud lifts quiet parts; the amount only applies to Normal.",
                    features: &[
                        feature("smart_volume.on", "On", "268435460.0"),
                        // Sound Blaster Command shows these as one slider: below
                        // 0 Night, 0..100 Normal with the amount, above 100 Loud.
                        choice("smart_volume.mode", "Mode", "268435460.2", &["Normal", "Loud", "Night"]),
                        percent("smart_volume.level", "Amount", "268435460.1"),
                    ],
                },
                Group {
                    id: "dialog",
                    label: "Dialog+",
                    help: "Lifts voices out of music and effects.",
                    features: &[
                        feature("dialog.on", "On", "268435458.0"),
                        percent("dialog.level", "Amount", "268435458.1"),
                    ],
                },
                Group {
                    id: "scout",
                    label: "Scout Mode",
                    help: "For hearing footsteps and other quiet sounds in games. Sound Blaster Command turns the other effects off while it is on.",
                    features: &[feature("scout.on", "On", "1610612737.6")],
                },
            ],
        },
        Section {
            id: "equalizer",
            label: "Equalizer",
            groups: &[
                Group {
                    id: "eq",
                    label: "Equalizer",
                    help: "Needs the playback effects to be on. Lower the preamp when raising bands, so loud passages do not clip.",
                    features: &[
                        feature("eq.on", "On", "268435472.0"),
                        careful(decibel("eq.preamp", "Preamp", "268435472.1")),
                    ],
                },
                Group {
                    id: "eq_bands",
                    label: "Bands",
                    help: "",
                    features: &[
                        decibel("eq.band0", "31", "268435472.2"),
                        decibel("eq.band1", "62", "268435472.3"),
                        decibel("eq.band2", "125", "268435472.4"),
                        decibel("eq.band3", "250", "268435472.5"),
                        decibel("eq.band4", "500", "268435472.6"),
                        decibel("eq.band5", "1k", "268435472.7"),
                        decibel("eq.band6", "2k", "268435472.8"),
                        decibel("eq.band7", "4k", "268435472.9"),
                        decibel("eq.band8", "8k", "268435472.10"),
                        decibel("eq.band9", "16k", "268435472.11"),
                    ],
                },
            ],
        },
        Section {
            id: "speakers",
            label: "Speakers",
            groups: &[
                Group {
                    id: "setup",
                    label: "Speaker setup",
                    help: "Which speakers are connected. Full-range speakers play deep bass themselves; with bass redirection on, the others hand it to the subwoofer.",
                    // Bit per speaker as in Windows: FL 1, FR 2, FC 4, LFE 8,
                    // RL 16, RR 32. Watched in Sound Blaster Command, 2027-01-01.
                    features: &[
                        mapped(
                            choice(
                                "speakers.layout",
                                "Configuration",
                                "16777218.1",
                                &["Stereo", "2.1", "4.0", "4.1", "5.1"],
                            ),
                            &[3, 11, 51, 59, 63],
                        ),
                        mapped(
                            choice(
                                "speakers.full_range",
                                "Full-range speakers",
                                "16777218.2",
                                &["None", "Front", "Front and surround"],
                            ),
                            &[0, 3, 63],
                        ),
                    ],
                },
                Group {
                    id: "bass_redirection",
                    label: "Bass redirection",
                    help: "Sends bass of small speakers to the subwoofer. Only available with a speaker setup that has one.",
                    features: &[
                        feature("redirect.on", "On", "268435520.0"),
                        hertz("redirect.crossover", "Crossover", "268435520.1"),
                        feature("speakers.front_small", "Small front speakers", "268435520.2"),
                        feature("speakers.center_small", "Small center speaker", "268435520.3"),
                        feature("speakers.rear_small", "Small rear speakers", "268435520.4"),
                        feature("speakers.side_small", "Small side speakers", "268435520.5"),
                        feature("subwoofer.boost", "Subwoofer boost", "268435520.6"),
                    ],
                },
                Group {
                    id: "levels",
                    label: "Speaker levels",
                    help: "Evens out speakers that play at different loudness. Raising a level can be loud.",
                    features: &[
                        careful(decibel("level.front_left", "Front left", "268435712.1")),
                        careful(decibel("level.front_right", "Front right", "268435712.2")),
                        careful(decibel("level.center", "Center", "268435712.3")),
                        careful(decibel("level.subwoofer", "Subwoofer", "268435712.4")),
                        careful(decibel("level.rear_left", "Rear left", "268435712.5")),
                        careful(decibel("level.rear_right", "Rear right", "268435712.6")),
                        careful(decibel("level.side_left", "Side left", "268435712.7")),
                        careful(decibel("level.side_right", "Side right", "268435712.8")),
                    ],
                },
                Group {
                    id: "delays",
                    label: "Speaker delays",
                    help: "Delays closer speakers so that all sound arrives together: about 3 ms per meter of difference.",
                    features: &[
                        with_unit(feature("delay.front_left", "Front left", "268435712.17"), Unit::Seconds),
                        with_unit(feature("delay.front_right", "Front right", "268435712.18"), Unit::Seconds),
                        with_unit(feature("delay.center", "Center", "268435712.19"), Unit::Seconds),
                        with_unit(feature("delay.subwoofer", "Subwoofer", "268435712.20"), Unit::Seconds),
                        with_unit(feature("delay.rear_left", "Rear left", "268435712.21"), Unit::Seconds),
                        with_unit(feature("delay.rear_right", "Rear right", "268435712.22"), Unit::Seconds),
                        with_unit(feature("delay.side_left", "Side left", "268435712.23"), Unit::Seconds),
                        with_unit(feature("delay.side_right", "Side right", "268435712.24"), Unit::Seconds),
                    ],
                },
                Group {
                    id: "polarity",
                    label: "Inverted polarity",
                    help: "For a speaker that is wired the wrong way round.",
                    features: &[
                        feature("invert.front_left", "Front left", "268435712.9"),
                        feature("invert.front_right", "Front right", "268435712.10"),
                        feature("invert.center", "Center", "268435712.11"),
                        feature("invert.subwoofer", "Subwoofer", "268435712.12"),
                        feature("invert.rear_left", "Rear left", "268435712.13"),
                        feature("invert.rear_right", "Rear right", "268435712.14"),
                        feature("invert.side_left", "Side left", "268435712.15"),
                        feature("invert.side_right", "Side right", "268435712.16"),
                    ],
                },
            ],
        },
        Section {
            id: "recording",
            label: "Recording",
            groups: &[
                Group {
                    id: "input",
                    label: "Microphone",
                    help: "Windows' recording level. Shown while a microphone is plugged in.",
                    features: &[
                        feature("input.on", "On", "capture:Microphone:on"),
                        percent("input.volume", "Level", "capture:Microphone:volume"),
                    ],
                },
                Group {
                    id: "loopback",
                    label: "What U Hear",
                    help: "Lets apps record what the card is playing.",
                    features: &[
                        feature("loopback.on", "On", "capture:What U Hear:on"),
                        percent("loopback.volume", "Level", "capture:What U Hear:volume"),
                    ],
                },
                Group {
                    id: "voice",
                    label: "Microphone effects",
                    help: "Main switch for noise reduction, echo cancellation, microphone Smart Volume and the voice changer (CrystalVoice).",
                    features: &[feature("voice.on", "On", "1610612737.5")],
                },
                Group {
                    id: "noise",
                    label: "Noise reduction",
                    help: "Removes steady background noise.",
                    features: &[
                        feature("noise.on", "On", "536870916.0"),
                        percent("noise.level", "Amount", "536870916.1"),
                    ],
                },
                Group {
                    id: "echo",
                    label: "Echo cancellation",
                    help: "Keeps the microphone from picking up what the speakers play.",
                    features: &[
                        feature("echo.on", "On", "536870920.0"),
                        feature("echo.auto_delay", "Find the delay automatically", "536870920.2"),
                        with_unit(feature("echo.delay", "Delay", "536870920.1"), Unit::Milliseconds),
                    ],
                },
                Group {
                    id: "mic_volume",
                    label: "Microphone Smart Volume",
                    help: "Keeps your voice at an even level.",
                    features: &[
                        feature("mic_volume.on", "On", "536870928.0"),
                        percent("mic_volume.level", "Amount", "536870928.1"),
                    ],
                },
                Group {
                    id: "voicefx",
                    label: "Voice changer",
                    help: "Changes your voice with these settings.",
                    features: &[
                        feature("voicefx.on", "On", "536870913.0"),
                        feature("voicefx.pitch", "Pitch", "536870913.4"),
                        feature("voicefx.envelope", "Envelope", "536870913.5"),
                        feature("voicefx.pitch_variability", "Pitch variability", "536870913.6"),
                        feature("voicefx.quiver", "Quiver", "536870913.7"),
                        feature("voicefx.contour", "Contour", "536870913.8"),
                        hertz("voicefx.formant1", "Formant 1", "536870913.1"),
                        hertz("voicefx.formant2", "Formant 2", "536870913.2"),
                        hertz("voicefx.formant3", "Formant 3", "536870913.3"),
                    ],
                },
            ],
        },
    ],
    equalizer: Some(Equalizer {
        bands: &[
            "eq.band0", "eq.band1", "eq.band2", "eq.band3", "eq.band4", "eq.band5", "eq.band6",
            "eq.band7", "eq.band8", "eq.band9",
        ],
        preamp: Some("eq.preamp"),
        // Heard 2027-01-02: on the speakers output neither this app nor Sound
        // Blaster Command changes the loudness with the preamp; on the
        // headphones it works.
        preamp_ignored_on: &[1],
        // "Active Preset" (268435472.258) exists, but what its numbers mean
        // and whether it overrides the bands is not known yet.
        driver_preset: None,
        // Unused: the bands have a dB scale.
        zero: 0,
        presets: super::CREATIVE_EQ_PRESETS,
        sbcommand: Some(SbCommandPresets {
            product: "AE5Plus",
            output: "output.select",
            settings: &["Headphone", "Speaker"],
        }),
    }),
    requires: &[
        ("surround", "fx.on"),
        ("crystalizer", "fx.on"),
        ("bass", "fx.on"),
        ("smart_volume", "fx.on"),
        ("dialog", "fx.on"),
        ("scout", "fx.on"),
        ("eq", "fx.on"),
        ("noise", "voice.on"),
        ("echo", "voice.on"),
        ("mic_volume", "voice.on"),
        ("voicefx", "voice.on"),
    ],
    // The volume in dB is the volume slider again, for the volume limit.
    hidden: &["render:level"],
    // The speakers and headphones that are connected are no matter of taste,
    // and the headphone gain sets the loudness.
    outside_profiles: &[
        "output.select",
        "output.auto",
        "master.on",
        "master.volume",
        "headphone.gain",
        "headphone.keep_gain",
        "headphone.line_out",
        "speakers.layout",
        "speakers.full_range",
    ],
    output: Some("output.select"),
    // Sound Blaster Command's speaker types. With a subwoofer they all set
    // the bass redirection crossover to 80 Hz, so only X-Bass gets them.
    presets: &[GroupPresets {
        group: "bass",
        label: "Speaker type",
        presets: &[
            ("Desktop", &[("bass.crossover", 150.0)]),
            ("Bookshelf", &[("bass.crossover", 80.0)]),
            ("Tower", &[("bass.crossover", 50.0)]),
        ],
    }],
    // The driver keeps one speaker setup per output and throws away changes
    // made while the headphones play (2027-01-02).
    applies_with: &[("setup", "output.select", 1)],
    // A speaker's settings only with the configurations that have it
    // (Stereo, 2.1, 4.0, 4.1, 5.1). None has side speakers: the driver
    // refuses their levels (seen 2027-01-02).
    feature_applies: &[
        Applies {
            features: &["level.center", "delay.center", "invert.center", "speakers.center_small"],
            choice: "speakers.layout",
            items: &[4],
        },
        Applies {
            features: &["level.subwoofer", "delay.subwoofer", "invert.subwoofer", "subwoofer.boost"],
            choice: "speakers.layout",
            items: &[1, 3, 4],
        },
        Applies {
            features: &[
                "level.rear_left",
                "level.rear_right",
                "delay.rear_left",
                "delay.rear_right",
                "invert.rear_left",
                "invert.rear_right",
                "speakers.rear_small",
            ],
            choice: "speakers.layout",
            items: &[2, 3, 4],
        },
        Applies {
            features: &[
                "level.side_left",
                "level.side_right",
                "delay.side_left",
                "delay.side_right",
                "invert.side_left",
                "invert.side_right",
                "speakers.side_small",
            ],
            choice: "speakers.layout",
            items: &[],
        },
    ],
    // Low 16–31, Normal 32–149, High 150–600 ohms.
    headphones: Some(Headphones {
        output: 0,
        gain: Some(("headphone.gain", &[32.0, 150.0])),
        // Measured 2027-01-02 on the headphone jack with a 60 Hz sine, no
        // load: Low 2.04 V, Normal 3.15–3.28 V, High 5.41 V. Windows' dB
        // level was 0.7–3 dB above the measured one at 50 % and 25 %, so a
        // limit on it errs towards quieter.
        limit: Some(("render:level", &[2.04, 3.28, 5.41])),
    }),
    // What Sound Blaster Command writes along with the configuration
    // (watched 2027-01-01); the driver does not do it by itself (2027-01-02).
    linked: &[
        // The channel layout, (mask << 12) | mask: stereo or 5.1. On the
        // headphones output it holds 0x80000000 instead.
        Linked {
            feature: "speakers.layout",
            control: "16777218.0",
            values: &[12291, 258111, 258111, 258111, 258111],
            unless: Some(0x8000_0000),
        },
        // Stereo speakers are full-range at the front.
        Linked {
            feature: "speakers.layout",
            control: "16777218.2",
            values: &[3, Linked::KEEP, Linked::KEEP, Linked::KEEP, Linked::KEEP],
            unless: None,
        },
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, components: &str) -> CardInfo {
        CardInfo {
            id: "{0.0.0.00000000}.{5069bfaa}".into(),
            name: name.into(),
            components: components.into(),
        }
    }

    #[test]
    fn finds_the_ae5_plus_by_class_and_name() {
        assert!(find(&card("Sound BlasterX AE-5 Plus", HDA_MANAGER)).is_some());
        assert!(find(&card("Sound Blaster Z", HDA_MANAGER)).is_none());
        assert!(find(&card("Sound BlasterX AE-5 Plus", "HDA:11020011,11020191")).is_none());
    }

    #[test]
    fn named_choices_limit_what_is_written() {
        use crate::model::{ControlKey, Kind, RawControl};
        let output = AE5_PLUS.feature("output.select").unwrap();
        let raw = RawControl {
            key: ControlKey::mixer(output.control),
            label: "Device Control: SelectOutput".into(),
            kind: Kind::Range {
                min: 0,
                max: i64::from(u32::MAX),
                step: 1,
            },
            values: vec![0],
            writable: true,
            scale: None,
        };
        let shown = output.present(raw);
        assert!(matches!(&shown.kind, Kind::Choice { items } if items.len() == 2));
        assert_eq!(shown.sanitize(&[1]).unwrap(), [1]);
        assert!(shown.sanitize(&[2]).is_err());
    }

    #[test]
    fn controls_are_soundcore_ids_or_windows_volumes() {
        for feature in AE5_PLUS.features() {
            if feature.control.starts_with("render:") || feature.control.starts_with("capture:") {
                continue;
            }
            let (feature_id, param) = feature.control.split_once('.').unwrap();
            assert!(feature_id.parse::<u32>().is_ok() && param.parse::<u32>().is_ok());
        }
    }

    #[test]
    fn mapped_choices_and_presets_fit_the_catalog() {
        for feature in AE5_PLUS.features() {
            assert!(
                feature.values.is_empty() || feature.values.len() == feature.choices.len(),
                "{}",
                feature.id
            );
        }
        for (group, id, item) in AE5_PLUS.applies_with {
            let choices = AE5_PLUS.feature(id).unwrap().choices;
            assert!(
                usize::try_from(*item).is_ok_and(|item| item < choices.len()),
                "{group}"
            );
        }
        for applies in AE5_PLUS.feature_applies {
            let choices = AE5_PLUS.feature(applies.choice).unwrap().choices;
            for item in applies.items {
                assert!(usize::try_from(*item).is_ok_and(|item| item < choices.len()));
            }
            for id in applies.features {
                assert!(AE5_PLUS.feature(id).is_some(), "{id}");
            }
        }
        for linked in AE5_PLUS.linked {
            let feature = AE5_PLUS.feature(linked.feature).unwrap();
            assert_eq!(
                linked.values.len(),
                feature.choices.len(),
                "{}",
                linked.feature
            );
        }
        for presets in AE5_PLUS.presets {
            let group = AE5_PLUS
                .sections
                .iter()
                .flat_map(|section| section.groups)
                .find(|group| group.id == presets.group)
                .unwrap();
            for (_, settings) in presets.presets {
                for (id, _) in *settings {
                    assert!(group.features.iter().any(|f| f.id == *id), "{id}");
                }
            }
        }
    }

    #[test]
    fn speaker_layouts_are_shown_by_name_and_written_as_masks() {
        use crate::model::{ControlKey, Kind, RawControl};
        let layout = AE5_PLUS.feature("speakers.layout").unwrap();
        let raw = |value| RawControl {
            key: ControlKey::mixer(layout.control),
            label: "Processing Control: PhysicalSpeakerConfig".into(),
            kind: Kind::Range {
                min: 0,
                max: i64::from(u32::MAX),
                step: 1,
            },
            values: vec![value],
            writable: true,
            scale: None,
        };
        assert_eq!(layout.present(raw(51)).values, [2]);
        // A mask none of the choices has is shown as no choice.
        assert_eq!(layout.present(raw(7)).values, [-1]);
        let shown = layout.present(raw(63));
        assert_eq!(layout.driver_values(shown.sanitize(&[1]).unwrap()), [11]);
        assert!(shown.sanitize(&[5]).is_err());
    }
}
