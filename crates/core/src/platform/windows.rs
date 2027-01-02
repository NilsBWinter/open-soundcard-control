//! Creative cards on Windows, through the "SoundCore" COM interface that
//! Creative's driver installs (CtSndCr.dll).
//!
//! Creative does not document this interface. Its layout is taken from
//! mdonoughe/sbz-switch (MIT/Apache-2.0), which uses it on the Sound Blaster Z
//! and the AE-5.
//!
//! COM objects of single-threaded classes may only be used on the thread
//! that created them, and the app calls the card from several threads. So
//! each open card has one thread that owns its COM objects and runs every call.

// COM method names keep the spelling of the interface.
#![allow(non_snake_case)]

use std::fmt::Write as _;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, PROPERTYKEY, REGDB_E_CLASSNOTREG};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eRender, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE,
    DEVICE_STATEMASK_ALL, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSIDFromString, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_CLASSES_ROOT, REG_ROUTINE_FLAGS, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
    RRF_SUBKEY_WOW6464KEY,
};
use windows::Win32::System::Variant::VT_EMPTY;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows_core::{interface, IUnknown, GUID, HRESULT, HSTRING, PCWSTR};

use super::Card;
use crate::model::{
    CardInfo, ControlKey, Error, Interface as Iface, Kind, RawControl, Result, Scale,
};

// ------------------------------------------------------------- the interface

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Param {
    pub param: u32,
    pub feature: u32,
    pub context: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ParamValue {
    pub kind: u32,
    pub value: u32,
}

#[repr(C)]
pub struct HardwareInfo {
    pub info_type: u32,
    pub info: [u16; 260],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ContextInfo {
    pub context_id: u32,
    pub description: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FeatureInfo {
    pub feature_id: u32,
    pub description: [u8; 32],
    pub version: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParamInfo {
    pub param: Param,
    pub param_type: u32,
    pub data_size: u32,
    pub min_value: ParamValue,
    pub max_value: ParamValue,
    pub step_size: ParamValue,
    pub default_value: ParamValue,
    pub param_attributes: u32,
    pub description: [u8; 32],
}

// Methods after SetParamValue exist but are not used, so they are left out.
#[interface("6111e7c4-3ea4-47ed-b074-c638875282c4")]
pub unsafe trait ISoundCore: IUnknown {
    fn BindHardware(&self, info: *const HardwareInfo) -> HRESULT;
    fn EnumContexts(&self, index: u32, info: *mut ContextInfo) -> HRESULT;
    fn GetContextInfo(&self, context: u32, info: *mut ContextInfo) -> HRESULT;
    fn GetContext(&self, context: *mut u32) -> HRESULT;
    fn SetContext(&self, context: u32, restore_state: u32) -> HRESULT;
    fn EnumFeatures(&self, context: u32, index: u32, info: *mut FeatureInfo) -> HRESULT;
    fn GetFeatureInfo(&self, context: u32, feature: u32, info: *mut FeatureInfo) -> HRESULT;
    fn EnumParams(&self, context: u32, index: u32, feature: u32, info: *mut ParamInfo) -> HRESULT;
    fn GetParamInfo(&self, param: Param, info: *mut ParamInfo) -> HRESULT;
    fn GetParamValue(&self, param: Param, value: *mut ParamValue) -> HRESULT;
    fn SetParamValue(&self, param: Param, value: ParamValue) -> HRESULT;
}

/// Value types of a parameter.
const FLOAT: u32 = 0;
const BOOL: u32 = 1;
const U32: u32 = 2;
const I32: u32 = 3;

/// Attribute bit of parameters that are not settings: lists, actions,
/// internal state and live status (AE-5 Plus report, 2026-12-31). Status
/// values also carry 0x2. Such parameters are treated as read-only.
const NOT_A_SETTING: u32 = 0x1;

/// The endpoint property that names the SoundCore class, per card family.
const CLASS_KEYS: &[(&str, PROPERTYKEY)] = &[
    (
        "AE-5",
        PROPERTYKEY {
            fmtid: GUID::from_u128(0xd8570091_af3f_4615_9faa_a24845d10936),
            pid: 0,
        },
    ),
    (
        "Z",
        PROPERTYKEY {
            fmtid: GUID::from_u128(0xc949c6aa_132b_4511_bb1b_35261a2a6333),
            pid: 0,
        },
    ),
];

/// Enumerations stop here even if the driver keeps answering.
const MAX_ITEMS: u32 = 1000;

fn error(call: &'static str, error: windows_core::Error) -> Error {
    Error::System {
        call,
        message: describe(&error),
    }
}

fn describe(error: &windows_core::Error) -> String {
    format!("{:#010x} {}", error.code().0, error.message())
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

// ------------------------------------------------------------------ threads

/// Initializes COM for the current thread, for as long as it lives.
struct Com;

impl Com {
    fn start() -> Result<Self> {
        // SAFETY: balanced by CoUninitialize in Drop.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| error("CoInitializeEx", e))?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: COM was initialized on this thread in `start`.
        unsafe { CoUninitialize() }
    }
}

/// Runs `job` on a new thread with COM, and waits for it.
fn with_com<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    thread::spawn(move || {
        let _com = Com::start()?;
        job()
    })
    .join()
    .unwrap_or_else(|_| {
        Err(Error::System {
            call: "COM thread",
            message: "stopped unexpectedly".into(),
        })
    })
}

// ---------------------------------------------------------------- endpoints

struct Endpoint {
    device: IMMDevice,
    id: String,
    name: String,
    /// The endpoint's own name without the card's, e.g. "What U Hear".
    description: String,
    /// The sound card the endpoint belongs to.
    adapter: String,
    state: u32,
    /// Card family and SoundCore class id, from the endpoint's properties.
    classes: Vec<(&'static str, String)>,
}

fn endpoints(flow: EDataFlow, states: DEVICE_STATE) -> Result<Vec<Endpoint>> {
    // SAFETY: COM is initialized on this thread; strings are copied and freed.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| error("MMDeviceEnumerator", e))?;
        let devices = enumerator
            .EnumAudioEndpoints(flow, states)
            .map_err(|e| error("EnumAudioEndpoints", e))?;
        let count = devices.GetCount().map_err(|e| error("GetCount", e))?;
        let mut endpoints = Vec::new();
        for index in 0..count {
            let Ok(device) = devices.Item(index) else {
                continue;
            };
            let Ok(raw_id) = device.GetId() else {
                continue;
            };
            let id = raw_id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw_id.0 as _));
            let store = device.OpenPropertyStore(STGM_READ).ok();
            let property = |key: &PROPERTYKEY| store.as_ref().and_then(|s| property(s, key));
            endpoints.push(Endpoint {
                id,
                name: property(&PKEY_Device_FriendlyName).unwrap_or_default(),
                description: property(&PKEY_Device_DeviceDesc).unwrap_or_default(),
                adapter: property(&PKEY_DeviceInterface_FriendlyName).unwrap_or_default(),
                state: device.GetState().map(|s| s.0).unwrap_or_default(),
                classes: CLASS_KEYS
                    .iter()
                    .filter_map(|(family, key)| Some((*family, property(key)?)))
                    .collect(),
                device,
            });
        }
        Ok(endpoints)
    }
}

/// SAFETY: COM must be initialized on this thread.
unsafe fn property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let mut value = store.GetValue(key).ok()?;
    let result = if value.Anonymous.Anonymous.vt == VT_EMPTY {
        None
    } else {
        PropVariantToStringAlloc(&value).ok().map(|text| {
            let string = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as _));
            string
        })
    };
    let _ = PropVariantClear(&mut value);
    result.filter(|text| !text.is_empty())
}

fn class_id(text: &str) -> Result<GUID> {
    // SAFETY: the string outlives the call.
    unsafe { CLSIDFromString(&HSTRING::from(text)) }.map_err(|e| error("CLSIDFromString", e))
}

/// SAFETY: COM must be initialized on this thread.
unsafe fn connect(class: &GUID, endpoint_id: &str) -> Result<ISoundCore> {
    let core: ISoundCore = CoCreateInstance(class, None, CLSCTX_ALL).map_err(|e| {
        // Creative registers the class for 32-bit programs only (AE-5 Plus driver, 2026).
        if e.code() == REGDB_E_CLASSNOTREG && usize::BITS == 64 {
            Error::System {
                call: "CoCreateInstance",
                message: "Creative's driver can only be used by 32-bit programs. \
                          Install the 32-bit (x86) version of this app."
                    .into(),
            }
        } else {
            error("CoCreateInstance", e)
        }
    })?;
    let mut info = HardwareInfo {
        info_type: 0,
        info: [0; 260],
    };
    // Leave room for the terminating zero.
    for (slot, unit) in info.info[..259].iter_mut().zip(endpoint_id.encode_utf16()) {
        *slot = unit;
    }
    core.BindHardware(&info)
        .ok()
        .map_err(|e| error("BindHardware", e))?;
    Ok(core)
}

// --------------------------------------------------------------- parameters

struct Session {
    core: ISoundCore,
    context: u32,
    /// Listed once: the driver's list does not change while the card is open.
    params: Option<Vec<(FeatureInfo, ParamInfo)>>,
    /// Windows' volume of the card's output.
    render: Option<IAudioEndpointVolume>,
    /// The card's name, to find its inputs.
    adapter: String,
}

// ------------------------------------------------------------------- volume
//
// SoundCore has no volumes: those are Windows' own, per endpoint. Each
// endpoint of the card becomes two controls, `<prefix>:volume` (0..100 %, as
// in Windows) and `<prefix>:on` (not muted). The prefix is `render` for the
// card's output and `capture:<endpoint name>` for each input, e.g.
// `capture:What U Hear`.

const RENDER: &str = "render";
const CAPTURE: &str = "capture:";

fn is_volume(key: &ControlKey) -> bool {
    key.name.starts_with("render:") || key.name.starts_with(CAPTURE)
}

fn volume_key(prefix: &str, what: &str) -> ControlKey {
    ControlKey {
        interface: Iface::Mixer,
        name: format!("{prefix}:{what}"),
        index: 0,
    }
}

/// SAFETY: COM must be initialized on this thread.
unsafe fn activate(device: &IMMDevice) -> Option<IAudioEndpointVolume> {
    device.Activate(CLSCTX_ALL, None).ok()
}

impl Session {
    /// Prefix, name and volume of each endpoint of the card.
    fn volumes(&self) -> Vec<(String, String, IAudioEndpointVolume)> {
        let mut list = Vec::new();
        if let Some(render) = &self.render {
            list.push((RENDER.to_owned(), "Output".to_owned(), render.clone()));
        }
        // Inputs come and go with plugged-in microphones, so look each time.
        for endpoint in endpoints(eCapture, DEVICE_STATE_ACTIVE).unwrap_or_default() {
            if endpoint.adapter != self.adapter || endpoint.description.is_empty() {
                continue;
            }
            // SAFETY: the session lives on its card's COM thread.
            if let Some(volume) = unsafe { activate(&endpoint.device) } {
                let prefix = format!("{CAPTURE}{}", endpoint.description);
                list.push((prefix, endpoint.description, volume));
            }
        }
        list
    }

    fn volume_controls(&self) -> Vec<RawControl> {
        let mut controls = Vec::new();
        for (prefix, name, volume) in self.volumes() {
            // SAFETY: the session lives on its card's COM thread.
            let (Ok(level), Ok(mute)) = (unsafe { volume.GetMasterVolumeLevelScalar() }, unsafe {
                volume.GetMute()
            }) else {
                continue;
            };
            controls.push(RawControl {
                key: volume_key(&prefix, "volume"),
                label: format!("Windows volume: {name}"),
                kind: Kind::Range {
                    min: 0,
                    max: 100,
                    step: 1,
                },
                values: vec![(f64::from(level) * 100.0).round() as i64],
                writable: true,
                scale: None,
            });
            // The same volume in dB, as the driver reports it: the volume
            // limit works in dB, because the percent scale is not linear.
            let mut range = (0.0f32, 0.0f32, 0.0f32);
            // SAFETY: as above.
            let level = unsafe {
                volume
                    .GetVolumeRange(&mut range.0, &mut range.1, &mut range.2)
                    .and_then(|()| volume.GetMasterVolumeLevel())
            };
            if let (Ok(db), true) = (level, range.1 > range.0) {
                let hundredths = |db: f32| (f64::from(db) * 100.0).round() as i64;
                controls.push(RawControl {
                    key: volume_key(&prefix, "level"),
                    label: format!("Windows volume: {name} level"),
                    kind: Kind::Range {
                        min: hundredths(range.0),
                        max: hundredths(range.1),
                        step: 1,
                    },
                    values: vec![hundredths(db)],
                    writable: true,
                    scale: Some(Scale {
                        low: f64::from(range.0),
                        high: f64::from(range.1),
                        unit: "dB".into(),
                    }),
                });
            }
            controls.push(RawControl {
                key: volume_key(&prefix, "on"),
                label: format!("Windows volume: {name} on"),
                kind: Kind::Toggle,
                values: vec![i64::from(!mute.as_bool())],
                writable: true,
                scale: None,
            });
        }
        controls
    }

    fn write_volume(&self, key: &ControlKey, value: i64) -> Result<()> {
        let (prefix, what) = key.name.rsplit_once(':').ok_or_else(|| missing(key))?;
        let (.., volume) = self
            .volumes()
            .into_iter()
            .find(|(p, ..)| p == prefix)
            .ok_or_else(|| missing(key))?;
        // SAFETY: the session lives on its card's COM thread. A null event
        // context marks the change as ours.
        unsafe {
            match what {
                "volume" => volume.SetMasterVolumeLevelScalar(
                    value.clamp(0, 100) as f32 / 100.0,
                    std::ptr::null(),
                ),
                "level" => volume.SetMasterVolumeLevel(value as f32 / 100.0, std::ptr::null()),
                "on" => volume.SetMute(value == 0, std::ptr::null()),
                _ => return Err(missing(key)),
            }
        }
        .map_err(|e| error("IAudioEndpointVolume", e))
    }
}

/// SAFETY for the helpers below: `core` must belong to this thread.
unsafe fn features(core: &ISoundCore, context: u32) -> Vec<FeatureInfo> {
    let mut list = Vec::new();
    for index in 0..MAX_ITEMS {
        let mut info: FeatureInfo = std::mem::zeroed();
        if core.EnumFeatures(context, index, &mut info).is_err() || info.feature_id == 0 {
            break;
        }
        list.push(info);
    }
    list
}

unsafe fn params(core: &ISoundCore, context: u32, feature: u32) -> Vec<ParamInfo> {
    let mut list = Vec::new();
    for index in 0..MAX_ITEMS {
        let mut info: ParamInfo = std::mem::zeroed();
        if core.EnumParams(context, index, feature, &mut info).is_err() || info.param.feature == 0 {
            break;
        }
        list.push(info);
    }
    list
}

unsafe fn contexts(core: &ISoundCore) -> Vec<ContextInfo> {
    let mut list = Vec::new();
    for index in 0..MAX_ITEMS {
        let mut info: ContextInfo = std::mem::zeroed();
        if core.EnumContexts(index, &mut info).is_err() {
            break;
        }
        list.push(info);
    }
    list
}

/// `None` while the parameter does not apply (the driver denies access).
unsafe fn read(core: &ISoundCore, param: Param) -> windows_core::Result<Option<ParamValue>> {
    let mut value = ParamValue::default();
    match core.GetParamValue(param, &mut value).ok() {
        Ok(()) => Ok(Some(value)),
        Err(e) if e.code() == E_ACCESSDENIED => Ok(None),
        Err(e) => Err(e),
    }
}

fn float(value: ParamValue) -> f32 {
    f32::from_bits(value.value)
}

/// How a float parameter is shown as integer steps: lowest, highest, steps.
fn float_steps(info: &ParamInfo) -> Option<(f64, f64, i64)> {
    let (low, high) = (
        f64::from(float(info.min_value)),
        f64::from(float(info.max_value)),
    );
    // Also false for NaN.
    let valid = high > low && low.is_finite() && high.is_finite();
    if !valid {
        return None;
    }
    let mut step = f64::from(float(info.step_size));
    // The driver keeps any value; its step is only the step of Creative's
    // sliders, and Creative's equalizer presets use half dB. So gains (ranges
    // around 0) get tenths.
    if low < 0.0 && high > 0.0 && step >= 1.0 {
        step /= 10.0;
    }
    let steps = if step > 0.0 {
        ((high - low) / step).round()
    } else {
        0.0
    };
    let steps = if (1.0..=10_000.0).contains(&steps) {
        steps as i64
    } else {
        1000
    };
    Some((low, high, steps))
}

fn key(param: &Param) -> ControlKey {
    ControlKey {
        interface: Iface::Mixer,
        name: format!("{}.{}", param.feature, param.param),
        index: 0,
    }
}

fn parse_key(key: &ControlKey, context: u32) -> Option<Param> {
    let (feature, param) = key.name.split_once('.')?;
    Some(Param {
        feature: feature.parse().ok()?,
        param: param.parse().ok()?,
        context,
    })
}

/// A parameter as a raw control, or `None` if the app cannot show it.
fn control(feature: &FeatureInfo, info: &ParamInfo, value: ParamValue) -> Option<RawControl> {
    let as_int = |v: ParamValue| match info.param_type {
        I32 => i64::from(v.value as i32),
        _ => i64::from(v.value),
    };
    let (kind, current, scale) = match info.param_type {
        BOOL => (Kind::Toggle, i64::from(value.value != 0), None),
        U32 | I32 => {
            let (min, max) = (as_int(info.min_value), as_int(info.max_value));
            if max <= min {
                return None;
            }
            let step = as_int(info.step_size).max(1);
            (Kind::Range { min, max, step }, as_int(value), None)
        }
        FLOAT => {
            let (low, high, steps) = float_steps(info)?;
            let position = (f64::from(float(value)) - low) / (high - low) * steps as f64;
            (
                Kind::Range {
                    min: 0,
                    max: steps,
                    step: 1,
                },
                (position.round() as i64).clamp(0, steps),
                Some(Scale {
                    low,
                    high,
                    unit: String::new(),
                }),
            )
        }
        _ => return None,
    };
    Some(RawControl {
        key: key(&info.param),
        label: format!(
            "{}: {}",
            text(&feature.description),
            text(&info.description)
        ),
        kind,
        values: vec![current],
        writable: info.param_attributes & NOT_A_SETTING == 0,
        scale,
    })
}

impl Session {
    fn controls(&mut self) -> Result<Vec<RawControl>> {
        // SAFETY: the session lives on its card's COM thread.
        unsafe {
            if self.params.is_none() {
                let list = features(&self.core, self.context)
                    .into_iter()
                    .flat_map(|feature| {
                        params(&self.core, self.context, feature.feature_id)
                            .into_iter()
                            .map(move |param| (feature, param))
                    })
                    .collect();
                self.params = Some(list);
            }
            let mut controls = Vec::new();
            for (feature, info) in self.params.iter().flatten() {
                // A parameter that fails must not hide the others.
                if let Ok(Some(value)) = read(&self.core, info.param) {
                    controls.extend(control(feature, info, value));
                }
            }
            controls.extend(self.volume_controls());
            Ok(controls)
        }
    }

    fn info(&self, key: &ControlKey) -> Result<(FeatureInfo, ParamInfo)> {
        let param = parse_key(key, self.context).ok_or_else(|| missing(key))?;
        self.params
            .iter()
            .flatten()
            .find(|(_, info)| {
                info.param.feature == param.feature && info.param.param == param.param
            })
            .copied()
            .ok_or_else(|| missing(key))
    }

    fn control(&mut self, key: &ControlKey) -> Result<RawControl> {
        if is_volume(key) {
            return self
                .volume_controls()
                .into_iter()
                .find(|control| control.key == *key)
                .ok_or_else(|| missing(key));
        }
        if self.params.is_none() {
            self.controls()?;
        }
        let (feature, info) = self.info(key)?;
        // SAFETY: the session lives on its card's COM thread.
        let value = unsafe { read(&self.core, info.param) }
            .map_err(|e| error("GetParamValue", e))?
            .ok_or_else(|| missing(key))?;
        control(&feature, &info, value).ok_or_else(|| missing(key))
    }

    fn write(&mut self, key: &ControlKey, values: &[i64]) -> Result<()> {
        let value = *values.first().ok_or_else(|| missing(key))?;
        if is_volume(key) {
            return self.write_volume(key, value);
        }
        if self.params.is_none() {
            self.controls()?;
        }
        let (_, info) = self.info(key)?;
        let raw = match info.param_type {
            BOOL if value != 0 => 0xffff_ffff,
            BOOL => 0,
            U32 => value as u32,
            I32 => value as i32 as u32,
            FLOAT => {
                let (low, high, steps) = float_steps(&info).ok_or_else(|| missing(key))?;
                ((low + (high - low) * value as f64 / steps as f64) as f32).to_bits()
            }
            _ => return Err(missing(key)),
        };
        let value = ParamValue {
            kind: info.param_type,
            value: raw,
        };
        // SAFETY: the session lives on its card's COM thread.
        unsafe { self.core.SetParamValue(info.param, value) }
            .ok()
            .map_err(|e| error("SetParamValue", e))
    }
}

fn missing(key: &ControlKey) -> Error {
    Error::NoSuchControl(key.name.clone())
}

// --------------------------------------------------------------------- card

type Job = Box<dyn FnOnce(&mut Session) + Send>;

struct WindowsCard {
    info: CardInfo,
    jobs: mpsc::Sender<Job>,
}

fn gone() -> Error {
    Error::System {
        call: "SoundCore",
        message: "the card's connection has ended".into(),
    }
}

impl WindowsCard {
    fn open(id: &str) -> Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (opened, result) = mpsc::sync_channel(1);
        let id = id.to_owned();
        thread::spawn(move || {
            let start = || -> Result<(Com, Session, CardInfo)> {
                let com = Com::start()?;
                let endpoint = endpoints(eRender, DEVICE_STATE_ACTIVE)?
                    .into_iter()
                    .find(|endpoint| endpoint.id == id)
                    .ok_or_else(|| Error::NoSuchCard(id.clone()))?;
                let (_, class) = endpoint
                    .classes
                    .first()
                    .ok_or_else(|| Error::NoSuchCard(id.clone()))?;
                let class = class_id(class)?;
                // SAFETY: COM is initialized on this thread.
                let core = unsafe { connect(&class, &endpoint.id)? };
                let mut context = 0;
                // SAFETY: as above. Without an answer, context 0 is the default.
                if unsafe { core.GetContext(&mut context) }.is_err() {
                    context = 0;
                }
                let info = card_info(&endpoint, &class);
                let session = Session {
                    core,
                    context,
                    params: None,
                    // SAFETY: as above.
                    render: unsafe { activate(&endpoint.device) },
                    adapter: endpoint.adapter.clone(),
                };
                Ok((com, session, info))
            };
            match start() {
                Ok((_com, mut session, info)) => {
                    let _ = opened.send(Ok(info));
                    // Ends when the card is closed and the sender dropped.
                    for job in inbox {
                        job(&mut session);
                    }
                    // `session` is dropped before `_com`, as COM requires.
                    drop(session);
                }
                Err(e) => {
                    let _ = opened.send(Err(e));
                }
            }
        });
        let info = result.recv().map_err(|_| gone())??;
        Ok(Self { info, jobs })
    }

    fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.jobs
            .send(Box::new(move |session| {
                let _ = reply.send(job(session));
            }))
            .map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

fn card_info(endpoint: &Endpoint, class: &GUID) -> CardInfo {
    CardInfo {
        id: endpoint.id.clone(),
        name: if endpoint.adapter.is_empty() {
            endpoint.name.clone()
        } else {
            endpoint.adapter.clone()
        },
        components: format!("SoundCore:{class:?}"),
    }
}

impl Card for WindowsCard {
    fn info(&self) -> &CardInfo {
        &self.info
    }

    fn controls(&self) -> Result<Vec<RawControl>> {
        self.run(|session| session.controls())
    }

    fn control(&self, key: &ControlKey) -> Result<RawControl> {
        let key = key.clone();
        self.run(move |session| session.control(&key))
    }

    fn write(&self, key: &ControlKey, values: &[i64]) -> Result<()> {
        let (key, values) = (key.clone(), values.to_vec());
        self.run(move |session| session.write(&key, &values))
    }
}

/// One card per sound card with a SoundCore class, not one per output.
pub fn list_cards() -> Result<Vec<CardInfo>> {
    with_com(|| {
        let mut cards: Vec<CardInfo> = Vec::new();
        for endpoint in endpoints(eRender, DEVICE_STATE_ACTIVE)? {
            let Some((_, class)) = endpoint.classes.first() else {
                continue;
            };
            let Ok(class) = class_id(class) else {
                continue;
            };
            let card = card_info(&endpoint, &class);
            if !cards
                .iter()
                .any(|c| c.name == card.name && c.components == card.components)
            {
                cards.push(card);
            }
        }
        Ok(cards)
    })
}

pub fn open_card(id: &str) -> Result<Box<dyn Card>> {
    Ok(Box::new(WindowsCard::open(id)?))
}

// ------------------------------------------------------------------- report

fn registry(path: &str, value: Option<&str>, view: REG_ROUTINE_FLAGS) -> String {
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let value = value.map(HSTRING::from);
    let value = value
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    // SAFETY: the buffer and its size match; the strings outlive the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            &HSTRING::from(path),
            value,
            RRF_RT_REG_SZ | view,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return format!("(none: {})", status.0);
    }
    let length = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn param_value(kind: u32, value: ParamValue) -> String {
    match value.kind {
        FLOAT => format!("{}", float(value)),
        BOOL => format!("{}", value.value != 0),
        U32 => format!("{}", value.value),
        I32 => format!("{}", value.value as i32),
        other => format!("(type {other}, raw {:#x}, param type {kind})", value.value),
    }
}

/// Everything the driver shows, for adding support for a card.
pub fn report() -> String {
    with_com(|| Ok(report_on_com_thread())).unwrap_or_else(|e| format!("Report failed: {e}\n"))
}

fn report_on_com_thread() -> String {
    let mut out = String::new();
    let mut targets: Vec<(String, String, String)> = Vec::new();

    for (flow_name, flow) in [("Playback", eRender), ("Recording", eCapture)] {
        let _ = writeln!(out, "== {flow_name} endpoints (all states)");
        match endpoints(flow, DEVICE_STATE(DEVICE_STATEMASK_ALL)) {
            Err(e) => {
                let _ = writeln!(out, "  error: {e}");
            }
            Ok(list) => {
                for endpoint in list {
                    let _ = writeln!(
                        out,
                        "- {} | card: {} | state: {} | id: {}",
                        endpoint.name, endpoint.adapter, endpoint.state, endpoint.id
                    );
                    for (family, class) in &endpoint.classes {
                        let _ = writeln!(out, "    SoundCore class ({family} key): {class}");
                        let target = (class.clone(), endpoint.adapter.clone(), endpoint.id.clone());
                        if endpoint.state == DEVICE_STATE_ACTIVE.0
                            && !targets.iter().any(|t| t.0 == target.0 && t.1 == target.1)
                        {
                            targets.push(target);
                        }
                    }
                }
            }
        }
        out.push('\n');
    }

    if targets.is_empty() {
        let _ = writeln!(out, "No active endpoint names a SoundCore class.");
    }
    for (class, adapter, endpoint) in targets {
        report_class(&mut out, &class, &adapter, &endpoint);
    }
    out
}

fn report_class(out: &mut String, class: &str, adapter: &str, endpoint: &str) {
    let _ = writeln!(out, "== SoundCore {class} for {adapter}");
    let path = format!("CLSID\\{class}");
    for (view_name, view) in [
        ("64-bit", RRF_SUBKEY_WOW6464KEY),
        ("32-bit", RRF_SUBKEY_WOW6432KEY),
    ] {
        let _ = writeln!(
            out,
            "  registry {view_name}: name {} | InprocServer32 {} | ThreadingModel {} | LocalServer32 {}",
            registry(&path, None, view),
            registry(&format!("{path}\\InprocServer32"), None, view),
            registry(&format!("{path}\\InprocServer32"), Some("ThreadingModel"), view),
            registry(&format!("{path}\\LocalServer32"), None, view),
        );
    }
    let class_guid = match class_id(class) {
        Ok(guid) => guid,
        Err(e) => {
            let _ = writeln!(out, "  class id unreadable: {e}\n");
            return;
        }
    };
    let started = Instant::now();
    // SAFETY: COM is initialized on this thread, and `core` stays on it.
    let core = match unsafe { connect(&class_guid, endpoint) } {
        Ok(core) => core,
        Err(e) => {
            let _ = writeln!(out, "  connect failed: {e}\n");
            return;
        }
    };
    let _ = writeln!(out, "  connected in {:?}", started.elapsed());
    unsafe {
        let mut current = 0;
        let answer = core.GetContext(&mut current);
        let _ = writeln!(out, "  current context: {current} ({answer:?})");
        let contexts = contexts(&core);
        for context in &contexts {
            let _ = writeln!(
                out,
                "  context {}: {}",
                context.context_id,
                text(&context.description)
            );
        }
        let mut ids: Vec<u32> = contexts.iter().map(|c| c.context_id).collect();
        if !ids.contains(&current) {
            ids.insert(0, current);
        }
        for context in ids {
            let started = Instant::now();
            let mut values = 0;
            let _ = writeln!(out, "\n  -- context {context}");
            for feature in features(&core, context) {
                let _ = writeln!(
                    out,
                    "  feature {} \"{}\" version \"{}\"",
                    feature.feature_id,
                    text(&feature.description),
                    text(&feature.version)
                );
                for info in params(&core, context, feature.feature_id) {
                    let kind = info.param_type;
                    let value = match read(&core, info.param) {
                        Ok(Some(value)) => {
                            values += 1;
                            param_value(kind, value)
                        }
                        Ok(None) => "(not applicable now)".into(),
                        Err(e) => format!("(error {})", describe(&e)),
                    };
                    let _ = writeln!(
                        out,
                        "    param {} \"{}\" type {kind} size {} attributes {:#x} min {} max {} step {} default {} = {value}",
                        info.param.param,
                        text(&info.description),
                        info.data_size,
                        info.param_attributes,
                        param_value(kind, info.min_value),
                        param_value(kind, info.max_value),
                        param_value(kind, info.step_size),
                        param_value(kind, info.default_value),
                    );
                }
            }
            let _ = writeln!(out, "  ({values} values read in {:?})", started.elapsed());
        }
        // Timing of what the app repeats every second while the window is open.
        let session_start = Instant::now();
        let mut session = Session {
            core: core.clone(),
            context: current,
            params: None,
            render: None,
            adapter: adapter.to_owned(),
        };
        let first = session.controls().map(|c| c.len());
        let first_time = session_start.elapsed();
        let refresh_start = Instant::now();
        let refresh = session.controls().map(|c| c.len());
        let _ = writeln!(
            out,
            "\n  app view: {first:?} controls, listed in {first_time:?}; refresh {refresh:?} in {:?}\n",
            refresh_start.elapsed()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: u32, min: u32, max: u32, step: u32) -> ParamInfo {
        let mut description = [0; 32];
        description[..5].copy_from_slice(b"Level");
        ParamInfo {
            param: Param {
                param: 3,
                feature: 12,
                context: 0,
            },
            param_type: kind,
            data_size: 4,
            min_value: ParamValue { kind, value: min },
            max_value: ParamValue { kind, value: max },
            step_size: ParamValue { kind, value: step },
            default_value: ParamValue { kind, value: min },
            param_attributes: 0,
            description,
        }
    }

    fn feature() -> FeatureInfo {
        let mut description = [0; 32];
        description[..4].copy_from_slice(b"Bass");
        FeatureInfo {
            feature_id: 12,
            description,
            version: [0; 16],
        }
    }

    fn value(kind: u32, value: u32) -> ParamValue {
        ParamValue { kind, value }
    }

    #[test]
    fn floats_become_steps_with_a_scale() {
        let bits = |v: f32| v.to_bits();
        let level = info(FLOAT, bits(-12.0), bits(12.0), bits(0.5));
        let shown = control(&feature(), &level, value(FLOAT, bits(3.0))).unwrap();
        assert_eq!(shown.label, "Bass: Level");
        assert_eq!(shown.key.name, "12.3");
        assert_eq!(
            shown.kind,
            Kind::Range {
                min: 0,
                max: 48,
                step: 1
            }
        );
        assert_eq!(shown.values, [30]);
        assert_eq!(shown.scale.unwrap().low, -12.0);

        // Gains get tenths of the driver's step.
        let gain = info(FLOAT, bits(-24.0), bits(24.0), bits(1.0));
        assert_eq!(float_steps(&gain), Some((-24.0, 24.0, 480)));
        let frequency = info(FLOAT, bits(10.0), bits(1000.0), bits(1.0));
        assert_eq!(float_steps(&frequency), Some((10.0, 1000.0, 990)));

        // Without a usable step the range is cut into 1000 steps.
        let level = info(FLOAT, bits(0.0), bits(1.0), bits(0.0));
        assert_eq!(float_steps(&level), Some((0.0, 1.0, 1000)));
        // Out of range values are clamped instead of leaving the slider.
        let shown = control(&feature(), &level, value(FLOAT, bits(7.0))).unwrap();
        assert_eq!(shown.values, [1000]);
        // Empty and broken ranges are not shown.
        assert!(float_steps(&info(FLOAT, bits(1.0), bits(1.0), 0)).is_none());
        assert!(float_steps(&info(FLOAT, bits(f32::NAN), bits(1.0), 0)).is_none());
    }

    #[test]
    fn integers_and_toggles() {
        let signed = info(I32, (-5i32) as u32, 5, 1);
        let shown = control(&feature(), &signed, value(I32, (-2i32) as u32)).unwrap();
        assert_eq!(
            shown.kind,
            Kind::Range {
                min: -5,
                max: 5,
                step: 1
            }
        );
        assert_eq!(shown.values, [-2]);

        let toggle = info(BOOL, 0, 1, 1);
        let shown = control(&feature(), &toggle, value(BOOL, 0xffff_ffff)).unwrap();
        assert_eq!((shown.kind, shown.values), (Kind::Toggle, vec![1]));
        assert!(shown.writable);

        let mut status = info(U32, 0, u32::MAX, 1);
        status.param_attributes = 0x3;
        assert!(
            !control(&feature(), &status, value(U32, 7))
                .unwrap()
                .writable
        );

        assert!(control_is_hidden(info(5, 0, 0, 0)));
        assert!(control_is_hidden(info(U32, 4, 4, 1)));
    }

    fn control_is_hidden(info: ParamInfo) -> bool {
        control(&feature(), &info, value(info.param_type, 0)).is_none()
    }

    #[test]
    fn keys_round_trip() {
        let param = Param {
            param: 7,
            feature: 1001,
            context: 2,
        };
        let parsed = parse_key(&key(&param), 2).unwrap();
        assert_eq!((parsed.feature, parsed.param, parsed.context), (1001, 7, 2));
        assert!(parse_key(&ControlKey::mixer("Master Playback Volume"), 0).is_none());
    }

    #[test]
    fn strings_end_at_the_first_zero() {
        assert_eq!(text(b"SBX Surround\0junk"), "SBX Surround");
        assert_eq!(text(b"no end"), "no end");
    }
}
