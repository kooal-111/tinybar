pub mod asr;
pub mod audio;
pub mod commands;
pub mod hotkeys;
pub mod loopback;
pub mod media;
pub mod memory;
pub mod models;
pub mod ocr;
pub mod storage;
pub mod translator;
pub mod tray;
pub mod updater;
pub mod win32;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use crate::commands::{
    cancel_dictation_internal, emit_ram_status, hide_ocr_window, open_main_window_tab,
    show_main_window, start_dictation_internal, start_ocr_capture_internal,
    stop_dictation_internal, stop_live_subtitles_internal, sync_autostart,
    toggle_live_subtitles_internal, trigger_translate_selection, AppState, DictationPhase,
    StartDictationOpts,
};
use crate::hotkeys::{
    HotkeyManager, HotkeyStatus, ACTION_LIVE_SUBTITLES, ACTION_OCR_CAPTURE, ACTION_OPEN_STUDIO,
    ACTION_QUICK_DICTATE, ACTION_QUICK_DICTATE_EN, ACTION_TRANSLATE_SELECTION,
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
                        matches!(
                            *g,
                            DictationPhase::Recording(_) | DictationPhase::Starting { .. }
                        ),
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
        ACTION_OCR_CAPTURE if is_pressed => {
            let app_c = app.clone();
            std::thread::spawn(move || {
                let _ = start_ocr_capture_internal(&app_c);
            });
        }
        ACTION_LIVE_SUBTITLES if is_pressed => {
            let app_c = app.clone();
            std::thread::spawn(move || {
                let _ = toggle_live_subtitles_internal(&app_c);
            });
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
        mic_test: Mutex::new(None),
        subtitles: Mutex::new(None),
        ocr_snapshot: Mutex::new(None),
        media_cancel: Arc::new(AtomicBool::new(false)),
        media_busy: AtomicBool::new(false),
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
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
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
            commands::list_loopback_devices,
            commands::start_mic_test,
            commands::stop_mic_test,
            commands::start_dictation,
            commands::set_dictation_translate,
            commands::stop_dictation,
            commands::cancel_dictation,
            commands::paste_result,
            commands::copy_text,
            commands::translate_text,
            commands::transcribe_media_file,
            commands::cancel_media_transcription,
            commands::start_ocr_capture,
            commands::cancel_ocr_capture,
            commands::submit_ocr_selection,
            commands::start_live_subtitles,
            commands::pause_live_subtitles,
            commands::stop_live_subtitles,
            commands::check_app_update,
            commands::install_app_update,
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
            commands::save_export_file,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                match window.label() {
                    "capsule" => cancel_dictation_internal(window.app_handle()),
                    "ocr" => hide_ocr_window(window.app_handle()),
                    "subtitles" => stop_live_subtitles_internal(window.app_handle()),
                    _ => {}
                }
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            #[cfg(desktop)]
            let _ = app
                .handle()
                .plugin(tauri_plugin_updater::Builder::new().build());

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
            if let Some(sub_win) = app.get_webview_window("subtitles") {
                apply_window_vibrancy(&sub_win, VibrancyKind::Acrylic, is_dark);
            }

            sync_autostart(&handle, settings.autostart);

            let _ = tray::build_tray(&handle, &settings.hotkeys, |tray_app, menu_id| match menu_id {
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
                tray::MENU_OCR => {
                    let app_c = tray_app.clone();
                    std::thread::spawn(move || {
                        let _ = start_ocr_capture_internal(&app_c);
                    });
                }
                tray::MENU_SUBTITLES => {
                    let app_c = tray_app.clone();
                    std::thread::spawn(move || {
                        let _ = toggle_live_subtitles_internal(&app_c);
                    });
                }
                tray::MENU_MEDIA_FILE => open_main_window_tab(tray_app, "media"),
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
                    stop_live_subtitles_internal(tray_app);
                    hide_ocr_window(tray_app);
                    tray_app.exit(0);
                }
                _ => {}
            })?;

            {
                let st = handle.state::<AppState>();
                if let Ok(mut mgr) = st.hotkeys.lock() {
                    let statuses = register_app_hotkeys(&handle, &mut mgr, &settings.hotkeys);
                    if let Ok(mut out) = st.hotkey_statuses.lock() {
                        *out = statuses;
                    }
                };
            }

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
