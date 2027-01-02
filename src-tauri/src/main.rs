// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use soundcard_core::autoeq;
use soundcard_core::headphones::Headphone;
use soundcard_core::mixer::{self, Applied, Mixer, Snapshot};
use soundcard_core::model::CardInfo;
use tauri::{AppHandle, Emitter, Manager, State};

/// How often the card is checked for changes made by other programs. Polling,
/// because drivers do not announce every change (CA0132: effect levels).
const REFRESH: Duration = Duration::from_secs(1);

#[derive(Default)]
struct App {
    current: Mutex<Option<OpenCard>>,
    /// AutoEQ's list of measurements, once it is loaded.
    autoeq: Mutex<Option<Vec<autoeq::Entry>>>,
}

struct OpenCard {
    mixer: Mixer,
    /// What the UI was last told.
    shown: Snapshot,
}

impl App {
    fn current(&self) -> MutexGuard<'_, Option<OpenCard>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs a change on the open card and returns the resulting state.
    fn change(
        &self,
        change: impl FnOnce(&mut Mixer) -> soundcard_core::Result<()>,
    ) -> Result<Snapshot, String> {
        let mut current = self.current();
        let open = current.as_mut().ok_or("no sound card is open")?;
        change(&mut open.mixer).map_err(|error| error.to_string())?;
        // After a change of the output or the preamp the card's equalizer
        // may need another correction, and a new output its own volume.
        let mixer = &mut open.mixer;
        mixer
            .keep_correction()
            .and_then(|_| mixer.follow_volume())
            .map_err(|error| error.to_string())?;
        open.shown = open.mixer.snapshot().map_err(|error| error.to_string())?;
        Ok(open.shown.clone())
    }
}

// All commands are `async` so that hardware access never blocks the window.

#[tauri::command(async)]
fn list_cards() -> Result<Vec<CardInfo>, String> {
    mixer::list_cards().map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn open_card(handle: AppHandle, app: State<App>, id: &str) -> Result<Snapshot, String> {
    let mut mixer = Mixer::open(id).map_err(|error| error.to_string())?;
    // Without a config folder presets and profiles last until the app closes.
    if let Ok(folder) = handle.path().app_config_dir() {
        mixer = mixer.with_storage(&folder);
    }
    let shown = mixer.snapshot().map_err(|error| error.to_string())?;
    *app.current() = Some(OpenCard {
        mixer,
        shown: shown.clone(),
    });
    Ok(shown)
}

#[tauri::command(async)]
fn set_feature(app: State<App>, id: &str, values: Vec<i64>) -> Result<Snapshot, String> {
    let started = std::time::Instant::now();
    eprintln!("set {id} {values:?}");
    let result = app.change(|mixer| mixer.set(id, &values));
    eprintln!(
        "set {id}: {} after {:?}",
        result.as_ref().map_or_else(|e| e.as_str(), |_| "ok"),
        started.elapsed()
    );
    result
}

#[tauri::command(async)]
fn apply_equalizer_preset(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.apply_equalizer_preset(name))
}

#[tauri::command(async)]
fn apply_group_preset(app: State<App>, group: &str, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.apply_group_preset(group, name))
}

#[tauri::command(async)]
fn save_equalizer_preset(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.save_equalizer_preset(name))
}

#[derive(serde::Serialize)]
struct ProfileApplied {
    snapshot: Snapshot,
    applied: Applied,
}

#[tauri::command(async)]
fn save_profile(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.save_profile(name))
}

/// Applies a profile; with `raise` also the settings that ask before raising.
#[tauri::command(async)]
fn apply_profile(app: State<App>, name: &str, raise: bool) -> Result<ProfileApplied, String> {
    let mut applied = Applied::default();
    let snapshot = app.change(|mixer| {
        applied = mixer.apply_profile(name, raise)?;
        Ok(())
    })?;
    Ok(ProfileApplied { snapshot, applied })
}

#[tauri::command(async)]
fn rename_profile(app: State<App>, name: &str, new_name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.rename_profile(name, new_name))
}

/// A profile applied because the output changed.
#[derive(Clone, serde::Serialize)]
struct ProfileFollowed {
    name: String,
    applied: Applied,
}

/// Chooses the profile an output switches to; no profile for none.
#[tauri::command(async)]
fn set_output_profile(
    app: State<App>,
    output: &str,
    profile: Option<&str>,
) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.set_output_profile(output, profile))
}

/// Adds a headphone, or replaces the one named `original`.
#[tauri::command(async)]
fn save_headphone(
    app: State<App>,
    original: Option<&str>,
    headphone: soundcard_core::headphones::Headphone,
) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.save_headphone(original, headphone))
}

#[tauri::command(async)]
fn delete_headphone(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.delete_headphone(name))
}

/// How long a fetched AutoEQ list is used before it is fetched again.
const AUTOEQ_FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Reads a text file from the web. No user data goes out: only the address.
fn fetch(url: &str) -> Result<String, String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("open-soundcard-control")
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .build();
    ureq::Agent::new_with_config(config)
        .get(url)
        .call()
        .map_err(|error| error.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|error| error.to_string())
}

/// AutoEQ's list: the cached copy while it is fresh, else fetched (and
/// cached); without a connection an older copy, if there is one.
fn load_autoeq(handle: &AppHandle) -> Result<Vec<autoeq::Entry>, String> {
    let cache = handle
        .path()
        .app_cache_dir()
        .ok()
        .map(|folder| folder.join("autoeq-index.md"));
    let cached = || {
        cache
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
    };
    let fresh = cache
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
        .is_some_and(|time| time.elapsed().is_ok_and(|age| age < AUTOEQ_FRESH));
    let text = match (fresh, cached()) {
        (true, Some(text)) => text,
        _ => match fetch(&format!("{}{}", autoeq::RESULTS, autoeq::INDEX)) {
            Ok(text) => {
                if let Some(path) = &cache {
                    let _ = std::fs::create_dir_all(path.parent().unwrap_or(path));
                    let _ = std::fs::write(path, &text);
                }
                text
            }
            Err(error) => cached().ok_or_else(|| {
                format!("AutoEQ's list needs an internet connection the first time ({error})")
            })?,
        },
    };
    let entries = autoeq::parse_index(&text);
    if entries.is_empty() {
        return Err("AutoEQ's list could not be read".into());
    }
    Ok(entries)
}

/// Headphones in AutoEQ's list whose names have every word of `query`.
#[tauri::command(async)]
fn search_autoeq(
    handle: AppHandle,
    app: State<App>,
    query: &str,
) -> Result<Vec<autoeq::Entry>, String> {
    let mut index = app.autoeq.lock().unwrap_or_else(PoisonError::into_inner);
    if index.is_none() {
        *index = Some(load_autoeq(&handle)?);
    }
    let entries = index.as_deref().unwrap_or_default();
    Ok(autoeq::search(entries, query, 15)
        .into_iter()
        .cloned()
        .collect())
}

/// The curve of one of AutoEQ's measurements, as a headphone to review.
#[tauri::command(async)]
fn fetch_autoeq(app: State<App>, path: &str) -> Result<Headphone, String> {
    // Only addresses from the list: the page cannot make the app fetch others.
    let entry = app
        .autoeq
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_deref()
        .and_then(|entries| entries.iter().find(|entry| entry.path == path).cloned())
        .ok_or("not in AutoEQ's list")?;
    let text = fetch(&entry.file_url())?;
    autoeq::headphone(&entry.name, &text).map_err(|error| error.to_string())
}

/// A headphone from a downloaded AutoEQ 10-band file.
#[tauri::command(async)]
fn read_autoeq_file(name: &str, text: &str) -> Result<Headphone, String> {
    autoeq::headphone(name, text).map_err(|error| error.to_string())
}

/// A higher gain the headphone in use needs, after a switch to it.
#[derive(Clone, serde::Serialize)]
struct HeadphoneGain {
    name: String,
    gain: String,
}

#[derive(serde::Serialize)]
struct HeadphoneUsed {
    snapshot: Snapshot,
    /// The higher gain it needs, when that was not set without `raise`.
    raise: Option<String>,
}

/// Puts a headphone in use (none for `None`); with `raise` also a higher gain.
#[tauri::command(async)]
fn use_headphone(
    app: State<App>,
    name: Option<&str>,
    raise: bool,
) -> Result<HeadphoneUsed, String> {
    let mut held = None;
    let snapshot = app.change(|mixer| {
        held = mixer.use_headphone(name, raise)?;
        Ok(())
    })?;
    Ok(HeadphoneUsed {
        snapshot,
        raise: held,
    })
}

/// Writes the profile to the documents folder and returns the file's path.
#[tauri::command(async)]
fn export_profile(handle: AppHandle, app: State<App>, name: &str) -> Result<String, String> {
    let text = {
        let current = app.current();
        let open = current.as_ref().ok_or("no sound card is open")?;
        open.mixer
            .export_profile(name)
            .map_err(|error| error.to_string())?
    };
    let folder = documents(&handle)?;
    // Characters Windows does not allow in file names.
    let base: String = name
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let file = soundcard_core::profiles::free_name(&base, |n| {
        folder.join(format!("{n}.profile.json")).exists()
    });
    let path = folder.join(format!("{file}.profile.json"));
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
}

#[derive(serde::Serialize)]
struct ProfileImported {
    snapshot: Snapshot,
    name: String,
}

/// Adds a profile from the text of an exported file.
#[tauri::command(async)]
fn import_profile(app: State<App>, text: &str) -> Result<ProfileImported, String> {
    let mut name = String::new();
    let snapshot = app.change(|mixer| {
        name = mixer.import_profile(text)?;
        Ok(())
    })?;
    Ok(ProfileImported { snapshot, name })
}

#[tauri::command(async)]
fn delete_profile(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.delete_profile(name))
}

#[tauri::command(async)]
fn delete_equalizer_preset(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.delete_equalizer_preset(name))
}

/// Writes the diagnostic report to the documents folder and returns its path.
#[tauri::command(async)]
fn save_report(app: AppHandle) -> Result<String, String> {
    let folder = documents(&app)?;
    let path = folder.join(format!("open-soundcard-control-report-{}.txt", timestamp()));
    std::fs::write(&path, soundcard_core::platform::report()).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
}

/// The documents folder, else the home folder.
fn documents(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .map_err(|error| error.to_string())
}

/// UTC time as `YYYYMMDD-HHMMSS`.
fn timestamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Tells the UI about changes from outside, and when the card disappears.
fn watch(app: &AppHandle) {
    loop {
        std::thread::sleep(REFRESH);
        let visible = app.get_webview_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
        });
        let state = app.state::<App>();
        let mut current = state.current();
        let Some(open) = current.as_mut() else {
            continue;
        };
        // Also while hidden: the output may be switched from elsewhere.
        if let Some((name, result)) = open.mixer.follow_output() {
            let _ = match result {
                Ok(applied) => app.emit("profile-applied", ProfileFollowed { name, applied }),
                Err(error) => app.emit("profile-failed", format!("{name}: {error}")),
            };
        }
        // Each output has its own volume, also after a switch from elsewhere.
        if let Err(error) = open.mixer.follow_volume() {
            eprintln!("volume per output: {error}");
        }
        // The headphone in use may need a higher gain than the card has.
        if let Some((name, gain)) = open.mixer.follow_gain() {
            let _ = app.emit("headphone-gain", HeadphoneGain { name, gain });
        }
        // The volume may have been raised elsewhere (keys, Windows mixer).
        match open.mixer.keep_limit() {
            Ok(Some(limit)) => {
                eprintln!("volume limited: {limit:?}");
                let _ = app.emit("volume-limited", limit);
            }
            Ok(None) => {}
            Err(error) => eprintln!("volume limit: {error}"),
        }
        if !visible {
            continue;
        }
        // Emitting only fails while the app is closing.
        match open.mixer.snapshot() {
            Ok(now) if now != open.shown => {
                let _ = app.emit("changed", &now);
                open.shown = now;
            }
            Ok(_) => {}
            Err(error) => {
                let _ = app.emit("card-lost", error.to_string());
                *current = None;
            }
        }
    }
}

fn main() {
    tauri::Builder::default()
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![
            list_cards,
            open_card,
            set_feature,
            apply_equalizer_preset,
            apply_group_preset,
            save_equalizer_preset,
            delete_equalizer_preset,
            save_profile,
            apply_profile,
            rename_profile,
            delete_profile,
            export_profile,
            set_output_profile,
            import_profile,
            save_headphone,
            delete_headphone,
            use_headphone,
            search_autoeq,
            fetch_autoeq,
            read_autoeq_file,
            save_report
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(&handle));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start the app window");
}
