//! Creative cards with the CA0132 codec ("Sound Core3D"), as exposed by the
//! Linux driver `sound/hda/codecs/ca0132.c`.
//!
//! Only the AE-5 Plus is tested. The AE-5 uses the same driver path.

use super::{Catalog, Equalizer, Feature, Group, Section, Unit};
use crate::model::CardInfo;

/// Codec subsystem ids, from the driver's quirk table.
const CARDS: &[(&str, &str)] = &[
    ("11020191", "Sound BlasterX AE-5 Plus"),
    ("11020051", "Sound BlasterX AE-5"),
];

pub fn find(card: &CardInfo) -> Option<(&'static str, &'static Catalog)> {
    // `HDA:<codec>,<subsystem>,<revision>`, separated by spaces per codec.
    let subsystem = card
        .components
        .split_whitespace()
        .find_map(|component| component.strip_prefix("HDA:11020011,")?.split(',').next())?;
    CARDS
        .iter()
        .find(|(id, _)| *id == subsystem)
        .map(|(_, name)| (*name, &AE5))
}

const fn feature(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    Feature {
        id,
        label,
        control,
        unit: Unit::Auto,
        confirm_increase: false,
    }
}

const fn with_unit(mut feature: Feature, unit: Unit) -> Feature {
    feature.unit = unit;
    feature
}

const fn careful(mut feature: Feature) -> Feature {
    feature.confirm_increase = true;
    feature
}

const fn percent(id: &'static str, label: &'static str, control: &'static str) -> Feature {
    with_unit(feature(id, label, control), Unit::Percent)
}

static AE5: Catalog = Catalog {
    sections: &[
        Section {
            id: "playback",
            label: "Playback",
            groups: &[
                Group {
                    id: "output",
                    label: "Output",
                    help: "Where the sound goes. Auto-detect switches to headphones when they are plugged in.",
                    features: &[
                        feature("output.select", "Output", "Output Select"),
                        feature("output.auto", "Auto-detect headphones", "HP/Speaker Auto Detect Playback Switch"),
                    ],
                },
                Group {
                    id: "master",
                    label: "Master volume",
                    help: "The card's own volume. The desktop's volume slider usually moves it too.",
                    features: &[
                        feature("master.on", "On", "Master Playback Switch"),
                        feature("master.volume", "Volume", "Master Playback Volume"),
                    ],
                },
                Group {
                    id: "headphones",
                    label: "Headphone amplifier",
                    help: "Match this to the impedance of your headphones. Too high a gain can be harmfully loud.",
                    features: &[careful(feature("headphone.gain", "Gain", "AE-5: Headphone Gain"))],
                },
                Group {
                    id: "dac",
                    label: "DAC filter",
                    help: "How the converter rolls off above the audible range. The difference is subtle.",
                    features: &[feature("dac.filter", "Filter", "AE-5: Sound Filter")],
                },
                Group {
                    id: "digital",
                    label: "Digital output",
                    help: "Optical S/PDIF output.",
                    features: &[
                        feature("digital.on", "On", "IEC958 Playback Switch"),
                        feature("digital.mirror", "Also play the main sound here", "IEC958 Default PCM Playback Switch"),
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
                    features: &[feature("fx.on", "On", "Enable OutFX Playback Switch")],
                },
                Group {
                    id: "surround",
                    label: "Surround",
                    help: "Widens the sound stage, including virtual surround on headphones.",
                    features: &[
                        feature("surround.on", "On", "FX: Surround Playback Switch"),
                        percent("surround.level", "Amount", "FX: Surround Playback Volume"),
                    ],
                },
                Group {
                    id: "crystalizer",
                    label: "Crystalizer",
                    help: "Restores dynamics that compression takes away.",
                    features: &[
                        feature("crystalizer.on", "On", "FX: Crystalizer Playback Switch"),
                        percent("crystalizer.level", "Amount", "FX: Crystalizer Playback Volume"),
                    ],
                },
                Group {
                    id: "bass",
                    label: "Bass",
                    help: "Boosts everything below the crossover frequency. Turn it off when using bass redirection.",
                    features: &[
                        feature("bass.on", "On", "FX: X-Bass Playback Switch"),
                        percent("bass.level", "Amount", "FX: X-Bass Playback Volume"),
                        with_unit(
                            feature("bass.crossover", "Crossover", "FX: X-Bass Crossover Playback Volume"),
                            Unit::TenHertz,
                        ),
                    ],
                },
                Group {
                    id: "smart_volume",
                    label: "Smart Volume",
                    help: "Evens out loud and quiet passages. Night mode keeps peaks low.",
                    features: &[
                        feature("smart_volume.on", "On", "FX: Smart Volume Playback Switch"),
                        percent("smart_volume.level", "Amount", "FX: Smart Volume Playback Volume"),
                        feature("smart_volume.mode", "Mode", "FX: Smart Volume Setting"),
                    ],
                },
                Group {
                    id: "dialog",
                    label: "Dialog+",
                    help: "Lifts voices out of music and effects.",
                    features: &[
                        feature("dialog.on", "On", "FX: Dialog Plus Playback Switch"),
                        percent("dialog.level", "Amount", "FX: Dialog Plus Playback Volume"),
                    ],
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
                    help: "Needs the playback effects to be on.",
                    features: &[feature("eq.on", "On", "FX: Equalizer Playback Switch")],
                },
                Group {
                    id: "eq_bands",
                    label: "Bands",
                    help: "",
                    features: &[
                        feature("eq.band0", "31", "EQ Band0 Playback Volume"),
                        feature("eq.band1", "62", "EQ Band1 Playback Volume"),
                        feature("eq.band2", "125", "EQ Band2 Playback Volume"),
                        feature("eq.band3", "250", "EQ Band3 Playback Volume"),
                        feature("eq.band4", "500", "EQ Band4 Playback Volume"),
                        feature("eq.band5", "1k", "EQ Band5 Playback Volume"),
                        feature("eq.band6", "2k", "EQ Band6 Playback Volume"),
                        feature("eq.band7", "4k", "EQ Band7 Playback Volume"),
                        feature("eq.band8", "8k", "EQ Band8 Playback Volume"),
                        feature("eq.band9", "16k", "EQ Band9 Playback Volume"),
                    ],
                },
            ],
        },
        Section {
            id: "speakers",
            label: "Speakers",
            groups: &[
                Group {
                    id: "layout",
                    label: "Speaker setup",
                    help: "Full-range speakers play bass themselves; leave it off for small satellites.",
                    features: &[
                        feature("speakers.layout", "Speakers", "Surround Channel Config"),
                        feature("speakers.front_full", "Full-range front speakers", "Full-Range Front Speakers"),
                        feature("speakers.rear_full", "Full-range rear speakers", "Full-Range Rear Speakers"),
                    ],
                },
                Group {
                    id: "bass_redirection",
                    label: "Bass redirection",
                    help: "Sends bass of speakers that are not full-range to the subwoofer. Needs a setup with a subwoofer.",
                    features: &[
                        feature("redirect.on", "On", "Bass Redirection"),
                        with_unit(
                            feature("redirect.crossover", "Crossover", "Bass Redirection Crossover"),
                            Unit::TenHertz,
                        ),
                    ],
                },
                Group {
                    id: "front",
                    label: "Front",
                    help: "Also feeds the headphone amplifier: muting it silences headphones.",
                    features: &[
                        feature("front.on", "On", "Front Playback Switch"),
                        feature("front.volume", "Level", "Front Playback Volume"),
                    ],
                },
                Group {
                    id: "rear",
                    label: "Rear",
                    help: "",
                    features: &[
                        feature("rear.on", "On", "Surround Playback Switch"),
                        feature("rear.volume", "Level", "Surround Playback Volume"),
                    ],
                },
                Group {
                    id: "center",
                    label: "Center",
                    help: "",
                    features: &[
                        feature("center.on", "On", "Center Playback Switch"),
                        feature("center.volume", "Level", "Center Playback Volume"),
                    ],
                },
                Group {
                    id: "subwoofer",
                    label: "Subwoofer",
                    help: "",
                    features: &[
                        feature("subwoofer.on", "On", "LFE Playback Switch"),
                        feature("subwoofer.volume", "Level", "LFE Playback Volume"),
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
                    label: "Input",
                    help: "",
                    features: &[
                        feature("input.on", "On", "Capture Switch"),
                        feature("input.source", "Source", "Input Source"),
                        feature("input.volume", "Level", "Capture Volume"),
                        feature("input.boost", "Microphone boost", "Mic Boost Capture Switch"),
                    ],
                },
                Group {
                    id: "voice",
                    label: "Microphone effects",
                    help: "Main switch for noise reduction, voice focus and microphone Smart Volume (CrystalVoice).",
                    features: &[feature("voice.on", "On", "Enable InFX Capture Switch")],
                },
                Group {
                    id: "noise",
                    label: "Noise reduction",
                    help: "Removes steady background noise.",
                    features: &[feature("noise.on", "On", "FX: Noise Reduction Capture Switch")],
                },
                Group {
                    id: "focus",
                    label: "Voice focus",
                    help: "Picks up sound from the front only. The angle sets how wide.",
                    features: &[
                        feature("focus.on", "On", "FX: Voice Focus Capture Switch"),
                        with_unit(
                            feature("focus.angle", "Angle", "Wedge Angle Capture Volume"),
                            Unit::Degrees,
                        ),
                    ],
                },
                Group {
                    id: "mic_volume",
                    label: "Microphone Smart Volume",
                    help: "Keeps your voice at an even level.",
                    features: &[
                        feature("mic_volume.on", "On", "FX: Mic SVM Capture Switch"),
                        percent("mic_volume.level", "Amount", "SVM Level Capture Volume"),
                    ],
                },
                Group {
                    id: "voicefx",
                    label: "Voice changer",
                    help: "Neutral turns it off.",
                    features: &[feature("voicefx.preset", "Voice", "VoiceFX Capture Switch")],
                },
                Group {
                    id: "loopback",
                    label: "What U Hear",
                    help: "Lets apps record what the card is playing.",
                    features: &[
                        feature("loopback.on", "On", "What U Hear Capture Switch"),
                        feature("loopback.volume", "Level", "What U Hear Capture Volume"),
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
        driver_preset: Some((PRESET_CONTROL, 0)),
        zero: 24,
        // The driver's presets, rounded to the 1 dB steps of the bands.
        presets: &[
            ("Flat", &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            ("Acoustic", &[0, 1, 2, 0, 0, 0, 0, 2, 2, 2]),
            ("Classical", &[0, 6, 6, 3, 0, 0, 0, 0, 3, 3]),
            ("Country", &[-1, 0, 1, 1, 1, 0, 0, 2, 3, 4]),
            ("Dance", &[-1, 2, 3, 4, -1, -1, 0, 0, 4, 4]),
            ("Jazz", &[0, 0, 1, 4, 4, 4, 0, 1, 3, 3]),
            ("New Age", &[0, 2, 2, 0, 0, 0, 1, 2, 2, 2]),
            ("Pop", &[-2, 0, 2, 2, 0, -1, -1, 0, 3, 6]),
            ("Rock", &[-1, -1, 1, 2, -1, -1, 0, 0, 4, 4]),
            ("Vocal", &[-2, -1, -1, 0, 3, 4, 3, 0, 0, 1]),
        ],
    }),
    requires: &[
        ("surround", "fx.on"),
        ("crystalizer", "fx.on"),
        ("bass", "fx.on"),
        ("smart_volume", "fx.on"),
        ("dialog", "fx.on"),
        ("eq", "fx.on"),
        ("noise", "voice.on"),
        ("focus", "voice.on"),
        ("mic_volume", "voice.on"),
    ],
    // Replaced by our own presets, see `Mixer::write_equalizer`.
    hidden: &[PRESET_CONTROL],
};

const PRESET_CONTROL: &str = "FX: Equalizer Preset Switch";
