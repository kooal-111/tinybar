pub mod asr;
pub mod audio;
pub mod commands;
pub mod hotkeys;
pub mod memory;
pub mod models;
pub mod storage;
pub mod tray;
pub mod translator;
pub mod win32;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use crate::commands::{
    cancel_dictation_internal, emit_ram_status, show_main_window, start_dictation_internal,
    stop_dictation_internal, sync_autostart, trigger_translate_selection, AppState,
    DictationPhase, StartDictationOpts,
};
use crate::hotkeys::{
    HotkeyManager, HotkeyStatus, ACTION_OPEN_STUDIO, ACTION_QUICK_DICTATE,
    ACTION_QUICK_DICTATE_EN, ACTION_TRANSLATE_SELECTION,
};
use crate::memory::AiRuntime;
use crate::models::ModelManager;
use crate::storage::{HotkeyConfig, Storage};
use crate::win32::{apply_window_vibrancy, capture_foreground_window, VibrancyKind};

fn handle_hotkey_action(app: &AppHandle, action: &str, is_pressed: bool) {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().ok().map(|s| s.clone()).unwrap_or_default();
    let is_hold = settings.dictation_mode == "hold";

    match action {
        ACTION_QUICK_DICTATE | ACTION_QUICK_DICTATE_EN => {
            let translate_to_en = action == ACTION_QUICK_DICTATE_EN;
            let (is_idle, is_recording) = state
                .dictation
                .lock()
                .map(|g| {
                    (
                        matches!(*g, DictationPhase::Idle),
                        matches!(*g, DictationPhase::Recording(_) | DictationPhase::Starting { .. }),
                    )
                })
                .unwrap_or((true, false));

            if is_hold {
                if is_pressed && is_idle {
                    let prev_hwnd = capture_foreground_window();
                    if prev_hwnd != 0 {
                        if let Ok(mut last) = state.last_target_hwnd.lock() {
                            *last = prev_hwnd;
                        }
                    }
                    let app_c = app.clone();
                    let lang = settings.dictation_lang.clone();
                    std::thread::spawn(move || {
                        let _ = start_dictation_internal(
                            &app_c,
                            StartDictationOpts {
                                lang,
                                translate_to_en,
                                mode: "quick".to_string(),
                                preset: None,
                            },
                            prev_hwnd,
                        );
                    });
                } else if !is_pressed && is_recording {
                    let app_c = app.clone();
                    std::thread::spawn(move || {
                        let _ = stop_dictation_internal(&app_c, true);
                    });
                }
            } else if is_pressed {
                if is_recording {
                    let app_c = app.clone();
                    std::thread::spawn(move || {
                        let _ = stop_dictation_internal(&app_c, true);
                    });
                } else if is_idle {
                    let prev_hwnd = capture_foreground_window();
                    if prev_hwnd != 0 {
                        if let Ok(mut last) = state.last_target_hwnd.lock() {
                            *last = prev_hwnd;
                        }
                    }
                    let app_c = app.clone();
                    let lang = settings.dictation_lang.clone();
                    std::thread::spawn(move || {
                        let _ = start_dictation_internal(
                            &app_c,
                            StartDictationOpts {
                                lang,
                                translate_to_en,
                                mode: "quick".to_string(),
                                preset: None,
                            },
                            prev_hwnd,
                        );
                    });
                }
            }
        }
        ACTION_TRANSLATE_SELECTION if is_pressed => {
            trigger_translate_selection(app);
        }
        ACTION_OPEN_STUDIO if is_pressed => {
            show_main_window(app);
        }
        _ => {}
    }
}

pub fn register_app_hotkeys(
    app: &AppHandle,
    mgr: &mut HotkeyManager,
    cfg: &HotkeyConfig,
) -> Vec<HotkeyStatus> {
    mgr.register_all(app, cfg, |handle, action, pressed| {
        handle_hotkey_action(handle, &action, pressed);
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .try_init();

    let storage = Storage::new_default().unwrap_or_else(|e| {
        tracing::error!("storage fallback triggered: {e}");
        Storage::new_at(std::env::temp_dir().join("tinybar_fallback"))
            .expect("temp storage directory must be writable")
    });
    let settings = storage.load_settings();
    let history = storage.load_history();
    let model_mgr = Arc::new(ModelManager::new_default().unwrap_or_else(|e| {
        tracing::error!("model dir fallback triggered: {e}");
        ModelManager::new_at(std::env::temp_dir().join("tinybar_models"))
            .expect("temp models directory must be writable")
    }));
    let ai = Arc::new(AiRuntime::new(model_mgr));

    let started_minimized = std::env::args().any(|a| a == "--minimized");

    let app_state = AppState {
        storage,
        settings: Mutex::new(settings.clone()),
        history: Mutex::new(history),
        ai,
        hotkeys: Mutex::new(HotkeyManager::new()),
        hotkey_statuses: Mutex::new(Vec::new()),
        dictation: Mutex::new(DictationPhase::Idle),
        last_target_hwnd: Mutex::new(0),
        explicit_exit: AtomicBool::new(false),
        download_busy: AtomicBool::new(false),
        translate_seq: AtomicU64::new(0),
    };

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::get_hotkey_statuses,
            commands::get_ram_status,
            commands::unload_models,
            commands::list_models,
            commands::is_starter_ready,
            commands::download_starter_packs,
            commands::download_model,
            commands::cancel_download,
            commands::delete_model,
            commands::list_audio_devices,
            commands::start_dictation,
            commands::set_dictation_translate,
            commands::stop_dictation,
            commands::cancel_dictation,
            commands::paste_result,
            commands::copy_text,
            commands::translate_text,
            commands::list_history,
            commands::toggle_history_pin,
            commands::delete_history_entry,
            commands::clear_unpinned_history,
            commands::window_minimize,
            commands::window_hide_to_tray,
            commands::hide_capsule,
            commands::hide_popover,
            commands::replace_selection,
            commands::open_text_in_studio,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "capsule" {
                    cancel_dictation_internal(window.app_handle());
                }
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();

            // Apply Windows 11 Mica / Acrylic vibrancy
            let is_dark = match settings.theme.as_str() {
                "dark" => Some(true),
                "light" => Some(false),
                _ => None,
            };
            if let Some(main_win) = app.get_webview_window("main") {
                apply_window_vibrancy(&main_win, VibrancyKind::Mica, is_dark);
                if started_minimized {
                    let _ = main_win.hide();
                }
            }
            if let Some(cap_win) = app.get_webview_window("capsule") {
                apply_window_vibrancy(&cap_win, VibrancyKind::Acrylic, is_dark);
            }
            if let Some(pop_win) = app.get_webview_window("popover") {
                apply_window_vibrancy(&pop_win, VibrancyKind::Acrylic, is_dark);
            }

            // Sync autostart registry flag
            sync_autostart(&handle, settings.autostart);

            // Build ShareX-style system tray
            let _ = tray::build_tray(&handle, |tray_app, menu_id| match menu_id {
                tray::MENU_DICTATE => {
                    let prev_hwnd = capture_foreground_window();
                    let st = tray_app.state::<AppState>();
                    if prev_hwnd != 0 {
                        if let Ok(mut last) = st.last_target_hwnd.lock() {
                            *last = prev_hwnd;
                        }
                    }
                    let app_c = tray_app.clone();
                    let lang = st
                        .settings
                        .lock()
                        .map(|s| s.dictation_lang.clone())
                        .unwrap_or_else(|_| "auto".to_string());
                    std::thread::spawn(move || {
                        let _ = start_dictation_internal(
                            &app_c,
                            StartDictationOpts {
                                lang,
                                translate_to_en: false,
                                mode: "quick".to_string(),
                                preset: None,
                            },
                            prev_hwnd,
                        );
                    });
                }
                tray::MENU_DICTATE_EN => {
                    let prev_hwnd = capture_foreground_window();
                    let st = tray_app.state::<AppState>();
                    if prev_hwnd != 0 {
                        if let Ok(mut last) = st.last_target_hwnd.lock() {
                            *last = prev_hwnd;
                        }
                    }
                    let app_c = tray_app.clone();
                    let lang = st
                        .settings
                        .lock()
                        .map(|s| s.dictation_lang.clone())
                        .unwrap_or_else(|_| "auto".to_string());
                    std::thread::spawn(move || {
                        let _ = start_dictation_internal(
                            &app_c,
                            StartDictationOpts {
                                lang,
                                translate_to_en: true,
                                mode: "quick".to_string(),
                                preset: None,
                            },
                            prev_hwnd,
                        );
                    });
                }
                tray::MENU_TRANSLATE => trigger_translate_selection(tray_app),
                tray::MENU_OPEN_STUDIO => show_main_window(tray_app),
                tray::MENU_UNLOAD_RAM => {
                    let st = tray_app.state::<AppState>();
                    let _ = st.ai.unload_all();
                    emit_ram_status(tray_app, &st);
                }
                tray::MENU_QUIT => {
                    let st = tray_app.state::<AppState>();
                    st.explicit_exit.store(true, Ordering::Release);
                    cancel_dictation_internal(tray_app);
                    tray_app.exit(0);
                }
                _ => {}
            })?;

            // Register global shortcuts individually (gracefully reporting conflicts)
            {
                let st = handle.state::<AppState>();
                if let Ok(mut mgr) = st.hotkeys.lock() {
                    let statuses = register_app_hotkeys(&handle, &mut mgr, &settings.hotkeys);
                    if let Ok(mut out) = st.hotkey_statuses.lock() {
                        *out = statuses;
                    }
                };
            }

            // Periodic idle RAM unload & telemetry emitter (every 30 s)
            let idle_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(30));
                loop {
                    interval.tick().await;
                    let st = idle_handle.state::<AppState>();
                    let idle_min = st
                        .settings
                        .lock()
                        .map(|s| s.idle_unload_minutes)
                        .unwrap_or(5);
                    let _ = st.ai.unload_if_idle(idle_min.into());
                    emit_ram_status(&idle_handle, &st);
                }
            });

            Ok(())
        });

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building TinyBar application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let explicit = app_handle
                .state::<AppState>()
                .explicit_exit
                .load(Ordering::Acquire);
            if !explicit {
                api.prevent_exit();
            }
        }
    });
}
