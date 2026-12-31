// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use soundcard_core::mixer::{self, Applied, Mixer, Snapshot};
use soundcard_core::model::CardInfo;
use tauri::{AppHandle, Emitter, Manager, State};

/// How often the card is checked for changes made by other programs. Polling,
/// because drivers do not announce every change (CA0132: effect levels).
const REFRESH: Duration = Duration::from_secs(1);

#[derive(Default)]
struct App {
    current: Mutex<Option<OpenCard>>,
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
    app.change(|mixer| mixer.set(id, &values))
}

#[tauri::command(async)]
fn apply_equalizer_preset(app: State<App>, name: &str) -> Result<Snapshot, String> {
    app.change(|mixer| mixer.apply_equalizer_preset(name))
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
    let folder = app
        .path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .map_err(|error| error.to_string())?;
    let path = folder.join(format!("open-soundcard-control-report-{}.txt", timestamp()));
    std::fs::write(&path, soundcard_core::platform::report()).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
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
        if !visible {
            continue;
        }
        let state = app.state::<App>();
        let mut current = state.current();
        let Some(open) = current.as_mut() else {
            continue;
        };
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
            save_equalizer_preset,
            delete_equalizer_preset,
            save_profile,
            apply_profile,
            rename_profile,
            delete_profile,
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
