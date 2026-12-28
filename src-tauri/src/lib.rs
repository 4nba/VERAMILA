//! Mila — Windows client in the spirit of Vela Mirel (MVP-1).
//!
//! Modules:
//! - `orchestrator`: single state machine for DPI / WARP AWG / Hybrid modes
//! - `mihomo`: config generation + process control for WARP AWG
//! - `dpi`: zapret strategy presets + elevated `mila-dpi.exe` helper launcher
//! - `sysproxy`: Windows system proxy backup/restore
//! - `canary`: end-to-end probes (Gemini, OpenAI, YouTube, Discord, GitHub, egress)
//! - `profile` / `settings` / `paths`: data & configuration

pub mod ai_exit;
pub mod autostart;
pub mod canary;
pub mod dpi;
pub mod engines;
pub mod mihomo;
pub mod orchestrator;
pub mod paths;
pub mod profile;
pub mod settings;
pub mod sysproxy;
pub mod tgproxy;
pub mod tun;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use orchestrator::{Orchestrator, RuntimeState};
use settings::Settings;
use tauri::Manager;

pub struct AppState(pub Mutex<Orchestrator>);

#[tauri::command]
async fn get_state(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    // spawn_blocking: long operations (DPI autopilot, engine update) hold the state
    // mutex; polling must never block the Tauri main/event-loop thread.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("state task failed: {e}"))?
}

#[tauri::command]
async fn connect(app: tauri::AppHandle, mode: String) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.connect(&mode)?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("connect task failed: {e}"))?
}

#[tauri::command]
async fn disconnect(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.disconnect();
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("disconnect task failed: {e}"))?
}

#[tauri::command]
async fn run_canaries(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.run_canaries()?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("canary task failed: {e}"))?
}

#[tauri::command]
async fn save_settings(app: tauri::AppHandle, settings: Settings) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.save_settings(settings)?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("save settings task failed: {e}"))?
}

#[tauri::command]
async fn set_tg(app: tauri::AppHandle, enabled: bool) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.set_tg(enabled)?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("tg task failed: {e}"))?
}

#[tauri::command]
async fn autopick_dpi(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.autopick_dpi()?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("autopick task failed: {e}"))?
}

#[tauri::command]
async fn check_updates(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.check_engine_updates()?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("update check task failed: {e}"))?
}

#[tauri::command]
async fn update_engines(app: tauri::AppHandle) -> Result<RuntimeState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut o = state.0.lock().map_err(|_| "state lock poisoned".to_string())?;
        o.update_engines_to_latest()?;
        Ok(o.snapshot())
    })
    .await
    .map_err(|e| format!("update engines task failed: {e}"))?
}

/// True once the tray icon has been created — only then the close button hides to tray.
static TRAY_READY: AtomicBool = AtomicBool::new(false);

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn run() {
    let data_dir = paths::data_dir();
    let runtime_dir = paths::runtime_dir();
    let orch = Orchestrator::new(data_dir, runtime_dir);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // Second launch: bring the existing window to front instead of fighting over ports/files.
            show_main(app);
        }))
        .manage(AppState(Mutex::new(orch)))
        .invoke_handler(tauri::generate_handler![
            get_state,
            connect,
            disconnect,
            run_canaries,
            save_settings,
            set_tg,
            autopick_dpi,
            check_updates,
            update_engines
        ])
        .setup(|app| {
            // --- system tray: "Открыть Mila" / "Выход"; close button hides to tray ---
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
            let show_i = MenuItem::with_id(app, "show", "Открыть Mila", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
            let mut tray = TrayIconBuilder::with_id("mila-tray")
                .menu(&menu)
                .tooltip("Mila — DPI · WARP AWG · MASQUE")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            match tray.build(app) {
                Ok(_) => TRAY_READY.store(true, Ordering::Release),
                Err(e) => eprintln!("tray init failed: {e}"),
            }

            // --- background engine update check (at most once per 24h, off the UI thread) ---
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(4));
                if let Some(state) = handle.try_state::<AppState>()
                    && let Ok(mut o) = state.0.lock()
                {
                    o.auto_check_updates_if_due();
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Close button hides the window to tray (when the tray exists) instead of quitting.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
                && TRAY_READY.load(Ordering::Acquire)
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Mila")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(state) = app_handle.try_state::<AppState>()
                && let Ok(mut o) = state.0.lock()
            {
                o.shutdown();
            }
        });
}
