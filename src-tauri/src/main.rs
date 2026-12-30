// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use soundcard_core::mixer::{self, Mixer, Snapshot};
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
        change: impl FnOnce(&Mixer) -> soundcard_core::Result<()>,
    ) -> Result<Snapshot, String> {
        let mut current = self.current();
        let open = current.as_mut().ok_or("no sound card is open")?;
        change(&open.mixer).map_err(|error| error.to_string())?;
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
fn open_card(app: State<App>, id: &str) -> Result<Snapshot, String> {
    let mixer = Mixer::open(id).map_err(|error| error.to_string())?;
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
            apply_equalizer_preset
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(&handle));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start the app window");
}
