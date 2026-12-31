//! ALSA control interface. No root and no background service needed: the
//! logged-in user has access to `/dev/snd/controlC*`.
//!
//! Uses `alsa-sys` directly because the safe `alsa` crate exposes neither the
//! value range nor the choice names of a control.

use std::ffi::{c_int, CStr, CString};
use std::ptr;

use alsa_sys as sys;

use super::Card;
use crate::model::{CardInfo, ControlKey, Error, Interface, Kind, RawControl, Result, Scale};

fn check(call: &'static str, code: c_int) -> Result<c_int> {
    if code >= 0 {
        return Ok(code);
    }
    // SAFETY: snd_strerror returns a static string for every code.
    let message = unsafe { CStr::from_ptr(sys::snd_strerror(code)) };
    Err(Error::System {
        call,
        message: message.to_string_lossy().into_owned(),
    })
}

/// SAFETY: `text` must be null or a valid C string.
unsafe fn to_string(text: *const std::ffi::c_char) -> String {
    if text.is_null() {
        String::new()
    } else {
        CStr::from_ptr(text).to_string_lossy().into_owned()
    }
}

/// Owns one of ALSA's heap-allocated structs.
macro_rules! owned {
    ($name:ident, $raw:ident, $malloc:ident, $free:ident) => {
        struct $name(*mut sys::$raw);
        impl $name {
            fn new() -> Result<Self> {
                let mut raw = ptr::null_mut();
                // SAFETY: on success `raw` points to a zeroed struct we own.
                check(stringify!($malloc), unsafe { sys::$malloc(&mut raw) })?;
                Ok(Self(raw))
            }
        }
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: allocated in `new`, freed once.
                unsafe { sys::$free(self.0) }
            }
        }
    };
}

owned!(
    Info,
    snd_ctl_card_info_t,
    snd_ctl_card_info_malloc,
    snd_ctl_card_info_free
);
owned!(
    ElemList,
    snd_ctl_elem_list_t,
    snd_ctl_elem_list_malloc,
    snd_ctl_elem_list_free
);
owned!(
    ElemId,
    snd_ctl_elem_id_t,
    snd_ctl_elem_id_malloc,
    snd_ctl_elem_id_free
);
owned!(
    ElemInfo,
    snd_ctl_elem_info_t,
    snd_ctl_elem_info_malloc,
    snd_ctl_elem_info_free
);
owned!(
    ElemValue,
    snd_ctl_elem_value_t,
    snd_ctl_elem_value_malloc,
    snd_ctl_elem_value_free
);

impl ElemId {
    fn for_key(key: &ControlKey) -> Result<Self> {
        let id = Self::new()?;
        let name =
            CString::new(key.name.as_str()).map_err(|_| Error::NoSuchControl(key.name.clone()))?;
        let interface = match key.interface {
            Interface::Mixer => sys::SND_CTL_ELEM_IFACE_MIXER,
            Interface::Card => sys::SND_CTL_ELEM_IFACE_CARD,
        };
        // SAFETY: `id` is valid and `name` outlives the call, which copies it.
        unsafe {
            sys::snd_ctl_elem_id_set_interface(id.0, interface);
            sys::snd_ctl_elem_id_set_name(id.0, name.as_ptr());
            sys::snd_ctl_elem_id_set_index(id.0, key.index as _);
        }
        Ok(id)
    }

    /// `None` for interfaces the app does not show (e.g. PCM channel maps).
    fn key(&self) -> Option<ControlKey> {
        // SAFETY: `self.0` is a valid id.
        unsafe {
            let interface = match sys::snd_ctl_elem_id_get_interface(self.0) {
                sys::SND_CTL_ELEM_IFACE_MIXER => Interface::Mixer,
                sys::SND_CTL_ELEM_IFACE_CARD => Interface::Card,
                _ => return None,
            };
            Some(ControlKey {
                interface,
                name: to_string(sys::snd_ctl_elem_id_get_name(self.0)),
                index: sys::snd_ctl_elem_id_get_index(self.0) as u32,
            })
        }
    }
}

struct AlsaCard {
    ctl: *mut sys::snd_ctl_t,
    info: CardInfo,
}

// SAFETY: a control handle may be used from any thread, one at a time. The
// type is not Sync, so there are never two at once.
unsafe impl Send for AlsaCard {}

impl Drop for AlsaCard {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once.
        unsafe { sys::snd_ctl_close(self.ctl) };
    }
}

impl AlsaCard {
    fn open(id: &str) -> Result<Self> {
        let device =
            CString::new(format!("hw:{id}")).map_err(|_| Error::NoSuchCard(id.to_owned()))?;
        let mut ctl = ptr::null_mut();
        // SAFETY: `device` is a valid C string and `ctl` receives the handle.
        check("snd_ctl_open", unsafe {
            sys::snd_ctl_open(&mut ctl, device.as_ptr(), 0)
        })?;
        let mut card = Self {
            ctl,
            info: CardInfo {
                id: String::new(),
                name: String::new(),
                components: String::new(),
            },
        };
        let info = Info::new()?;
        // SAFETY: both handles are valid; the strings are copied.
        unsafe {
            check("snd_ctl_card_info", sys::snd_ctl_card_info(ctl, info.0))?;
            card.info = CardInfo {
                id: to_string(sys::snd_ctl_card_info_get_id(info.0)),
                name: to_string(sys::snd_ctl_card_info_get_name(info.0)),
                components: to_string(sys::snd_ctl_card_info_get_components(info.0)),
            };
        }
        Ok(card)
    }

    /// `None` for value types the app cannot show (bytes, IEC958 status, …).
    fn read(&self, key: ControlKey, id: &ElemId) -> Result<Option<RawControl>> {
        let info = ElemInfo::new()?;
        let value = ElemValue::new()?;
        // SAFETY: all handles are valid, and the accessors used match the type
        // and channel count the driver reported.
        unsafe {
            sys::snd_ctl_elem_info_set_id(info.0, id.0);
            check(
                "snd_ctl_elem_info",
                sys::snd_ctl_elem_info(self.ctl, info.0),
            )?;
            if sys::snd_ctl_elem_info_is_readable(info.0) == 0 {
                return Ok(None);
            }
            let kind = match sys::snd_ctl_elem_info_get_type(info.0) {
                sys::SND_CTL_ELEM_TYPE_BOOLEAN => Kind::Toggle,
                sys::SND_CTL_ELEM_TYPE_INTEGER => Kind::Range {
                    min: sys::snd_ctl_elem_info_get_min(info.0) as i64,
                    max: sys::snd_ctl_elem_info_get_max(info.0) as i64,
                    // 0 means "no fixed step".
                    step: (sys::snd_ctl_elem_info_get_step(info.0) as i64).max(1),
                },
                sys::SND_CTL_ELEM_TYPE_ENUMERATED => Kind::Choice {
                    items: self.choices(&info)?,
                },
                _ => return Ok(None),
            };

            sys::snd_ctl_elem_value_set_id(value.0, id.0);
            check(
                "snd_ctl_elem_read",
                sys::snd_ctl_elem_read(self.ctl, value.0),
            )?;
            let values = (0..sys::snd_ctl_elem_info_get_count(info.0))
                .map(|channel| match kind {
                    Kind::Toggle => {
                        i64::from(sys::snd_ctl_elem_value_get_boolean(value.0, channel) != 0)
                    }
                    Kind::Range { .. } => {
                        sys::snd_ctl_elem_value_get_integer(value.0, channel) as i64
                    }
                    Kind::Choice { .. } => {
                        i64::from(sys::snd_ctl_elem_value_get_enumerated(value.0, channel))
                    }
                })
                .collect();

            Ok(Some(RawControl {
                scale: match kind {
                    Kind::Range { .. } => self.db_scale(&info, id),
                    _ => None,
                },
                writable: sys::snd_ctl_elem_info_is_writable(info.0) != 0,
                label: key.name.clone(),
                key,
                kind,
                values,
            }))
        }
    }

    /// SAFETY: `info` must describe an enumerated control of this card.
    unsafe fn choices(&self, info: &ElemInfo) -> Result<Vec<String>> {
        (0..sys::snd_ctl_elem_info_get_items(info.0))
            .map(|item| {
                sys::snd_ctl_elem_info_set_item(info.0, item);
                check(
                    "snd_ctl_elem_info",
                    sys::snd_ctl_elem_info(self.ctl, info.0),
                )?;
                Ok(to_string(sys::snd_ctl_elem_info_get_item_name(info.0)))
            })
            .collect()
    }

    fn db_scale(&self, info: &ElemInfo, id: &ElemId) -> Option<Scale> {
        // SAFETY: all handles are valid.
        unsafe {
            if sys::snd_ctl_elem_info_is_tlv_readable(info.0) == 0 {
                return None;
            }
            let (mut min, mut max) = (0, 0);
            let code = sys::snd_ctl_get_dB_range(self.ctl, id.0, &mut min, &mut max);
            // Reported in 1/100 dB.
            (code >= 0 && max > min).then(|| Scale {
                low: min as f64 / 100.0,
                high: max as f64 / 100.0,
                unit: "dB".into(),
            })
        }
    }
}

impl Card for AlsaCard {
    fn info(&self) -> &CardInfo {
        &self.info
    }

    fn controls(&self) -> Result<Vec<RawControl>> {
        let list = ElemList::new()?;
        let mut controls = Vec::new();
        // SAFETY: the first call reports the count, then space for that many
        // ids is allocated and filled by the second call.
        unsafe {
            check(
                "snd_ctl_elem_list",
                sys::snd_ctl_elem_list(self.ctl, list.0),
            )?;
            let count = sys::snd_ctl_elem_list_get_count(list.0);
            check(
                "snd_ctl_elem_list_alloc_space",
                sys::snd_ctl_elem_list_alloc_space(list.0, count),
            )?;
            let filled = check(
                "snd_ctl_elem_list",
                sys::snd_ctl_elem_list(self.ctl, list.0),
            );
            let used = sys::snd_ctl_elem_list_get_used(list.0);
            let ids = filled.and_then(|_| {
                (0..used)
                    .map(|position| {
                        let id = ElemId::new()?;
                        sys::snd_ctl_elem_list_get_id(list.0, position, id.0);
                        Ok(id)
                    })
                    .collect::<Result<Vec<_>>>()
            });
            sys::snd_ctl_elem_list_free_space(list.0);
            for id in ids? {
                if let Some(key) = id.key() {
                    controls.extend(self.read(key, &id)?);
                }
            }
        }
        Ok(controls)
    }

    fn control(&self, key: &ControlKey) -> Result<RawControl> {
        self.read(key.clone(), &ElemId::for_key(key)?)?
            .ok_or_else(|| Error::NoSuchControl(key.name.clone()))
    }

    fn write(&self, key: &ControlKey, values: &[i64]) -> Result<()> {
        let id = ElemId::for_key(key)?;
        let info = ElemInfo::new()?;
        let value = ElemValue::new()?;
        // SAFETY: all handles are valid, and only channels that exist are set.
        unsafe {
            sys::snd_ctl_elem_info_set_id(info.0, id.0);
            check(
                "snd_ctl_elem_info",
                sys::snd_ctl_elem_info(self.ctl, info.0),
            )?;
            let kind = sys::snd_ctl_elem_info_get_type(info.0);
            let count = sys::snd_ctl_elem_info_get_count(info.0);
            sys::snd_ctl_elem_value_set_id(value.0, id.0);
            for (channel, &v) in (0..count).zip(values) {
                match kind {
                    sys::SND_CTL_ELEM_TYPE_BOOLEAN => {
                        sys::snd_ctl_elem_value_set_boolean(value.0, channel, v as _)
                    }
                    sys::SND_CTL_ELEM_TYPE_INTEGER => {
                        sys::snd_ctl_elem_value_set_integer(value.0, channel, v as _)
                    }
                    sys::SND_CTL_ELEM_TYPE_ENUMERATED => {
                        sys::snd_ctl_elem_value_set_enumerated(value.0, channel, v as _)
                    }
                    _ => return Err(Error::NoSuchControl(key.name.clone())),
                }
            }
            check(
                "snd_ctl_elem_write",
                sys::snd_ctl_elem_write(self.ctl, value.0),
            )?;
        }
        Ok(())
    }
}

pub fn list_cards() -> Result<Vec<CardInfo>> {
    let mut cards = Vec::new();
    let mut index: c_int = -1;
    loop {
        // SAFETY: `index` is a valid in/out argument; -1 starts the iteration.
        check("snd_card_next", unsafe { sys::snd_card_next(&mut index) })?;
        if index < 0 {
            return Ok(cards);
        }
        // A card that cannot be opened must not hide the others.
        if let Ok(card) = AlsaCard::open(&index.to_string()) {
            cards.push(card.info.clone());
        }
    }
}

pub fn open_card(id: &str) -> Result<Box<dyn Card>> {
    Ok(Box::new(AlsaCard::open(id)?))
}

pub fn report() -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let cards = match list_cards() {
        Ok(cards) => cards,
        Err(error) => return format!("Listing the cards failed: {error}\n"),
    };
    for info in cards {
        let _ = writeln!(out, "== {} (hw:{}) {}", info.name, info.id, info.components);
        let controls = AlsaCard::open(&info.id).and_then(|card| card.controls());
        match controls {
            Err(error) => {
                let _ = writeln!(out, "  error: {error}");
            }
            Ok(controls) => {
                for c in controls {
                    let _ = writeln!(
                        out,
                        "  {:?} \"{}\" #{} {:?} = {:?}{}{}",
                        c.key.interface,
                        c.key.name,
                        c.key.index,
                        c.kind,
                        c.values,
                        if c.writable { "" } else { " read-only" },
                        c.scale
                            .map(|s| format!(" scale {}..{} {}", s.low, s.high, s.unit))
                            .unwrap_or_default(),
                    );
                }
            }
        }
        out.push('\n');
    }
    out
}
