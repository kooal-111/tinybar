pub mod asr;
pub mod audio;
pub mod commands;
mod earcons;
pub mod hotkeys;
pub mod loopback;
pub mod media;
pub mod memory;
pub mod models;
pub mod ocr;
#[cfg(windows)]
mod overlays;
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
    show_main_window, queue_dictation, start_ocr_capture_internal,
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
use crate::win32::{apply_window_vibrancy, capture_foreground_window};

fn handle_hotkey_action(
    app: &AppHandle,
    action: &str,
    is_pressed: bool,
    held: &mut Option<(String, std::sync::Weak<AtomicBool>)>,
) {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().ok().map(|s| s.clone()).unwrap_or_default();
    let is_hold = settings.dictation_mode == "hold";

    match action {
        ACTION_QUICK_DICTATE | ACTION_QUICK_DICTATE_EN => {
            let translate_to_en = action == ACTION_QUICK_DICTATE_EN;
            let active_token = |phase: &DictationPhase| match phase {
                DictationPhase::Recording(d) if d.mode == "quick" => {
                    Some(Arc::downgrade(&d.cancel_flag))
                }
                DictationPhase::Starting { mode, cancel_flag, .. } if mode == "quick" => {
                    Some(Arc::downgrade(cancel_flag))
                }
                _ => None,
            };
            let (is_idle, token) = {
                let Ok(phase) = state.dictation.lock() else { return };
                (matches!(*phase, DictationPhase::Idle), active_token(&phase))
            };

            if is_pressed && is_idle {
                let target = capture_foreground_window();
                if let Ok(mut last) = state.last_target_hwnd.lock() {
                    *last = target;
                }
                let started = queue_dictation(
                    app,
                    StartDictationOpts {
                        lang: settings.dictation_lang,
                        translate_to_en,
                        mode: "quick".to_string(),
                        preset: None,
                    },
                    target,
                ).is_ok();
                if started && is_hold {
                    *held = state.dictation.lock().ok()
                        .and_then(|phase| active_token(&phase))
                        .map(|token| (action.to_owned(), token));
                }
            } else if let Some(token) = token {
                // A key-up from the other dictation shortcut (or a cancelled
                // session) must not stop the current push-to-talk session.
                if is_hold {
                    if is_pressed || !held.as_ref().is_some_and(|(key, owner)| {
                        key == action && owner.ptr_eq(&token)
                    }) {
                        return;
                    }
                    *held = None;
                } else if !is_pressed {
                    return;
                }
                let app_c = app.clone();
                std::thread::spawn(move || {
                    let _ = stop_dictation_internal(&app_c, true);
                });
            }
        }
        ACTION_TRANSLATE_SELECTION if is_pressed => {
            trigger_translate_selection(app);
        }
        ACTION_OCR_CAPTURE if is_pressed => {
            let app_c = app.clone();
            std::thread::spawn(move || {
                if let Err(err) = start_ocr_capture_internal(&app_c) {
                    commands::show_popover_error(&app_c, err);
                }
            });
        }
        ACTION_LIVE_SUBTITLES if is_pressed => {
            let app_c = app.clone();
            std::thread::spawn(move || {
                if let Err(err) = toggle_live_subtitles_internal(&app_c) {
                    commands::show_popover_error(&app_c, err);
                }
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
    let mut held = None;
    mgr.register_all(app, cfg, move |handle, action, pressed| {
        handle_hotkey_action(handle, &action, pressed, &mut held);
    })
}

fn open_or_temporary<T>(
    preferred: Result<T, String>,
    open: impl FnOnce(std::path::PathBuf) -> Result<T, String>,
) -> Result<(T, Option<tempfile::TempDir>), String> {
    match preferred {
        Ok(resource) => Ok((resource, None)),
        Err(err) => {
            tracing::warn!("Using a private temporary directory for this session: {err}");
            let mut builder = tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let dir = builder.prefix("tinybar-session-").tempdir().map_err(|e| e.to_string())?;
            Ok((open(dir.path().to_path_buf())?, Some(dir)))
        }
    }
}

fn request_exit(app: &AppHandle) {
    let st = app.state::<AppState>();
    if st.explicit_exit.swap(true, Ordering::AcqRel) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        commands::stop_mic_test_internal(&handle.state::<AppState>());
        cancel_dictation_internal(&handle);
        stop_live_subtitles_internal(&handle);
        hide_ocr_window(&handle);
        handle.exit(0);
    });
}

// Only the isolated Xvfb CI job may grab real global keys in a smoke build.
fn xvfb_shortcut_probe() -> bool {
    cfg!(all(target_os = "linux", feature = "ci-smoke"))
        && std::env::var("TINYBAR_XVFB_TEST").as_deref() == Ok("1")
        && std::env::var("GDK_BACKEND").as_deref() == Ok("x11")
}

// Invoked after React has laid out the studio and received the real settings via IPC.
// The smoke runner uses a fresh working directory and never starts the normal profile.
#[cfg(feature = "ci-smoke")]
#[tauri::command]
fn ci_window_ready(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" || !window.is_visible().map_err(|e| e.to_string())? {
        return Err("The main window must be visible".into());
    }
    if xvfb_shortcut_probe() {
        let state = window.state::<AppState>();
        let statuses = state.hotkey_statuses.lock().map_err(|e| e.to_string())?;
        if statuses.len() != 6 || !statuses.iter().all(|s| s.registered) {
            return Err(format!("X11 registration failed: {statuses:?}"));
        }
        drop(statuses);
        window.hide().map_err(|e| e.to_string())?;
    }
    std::fs::write("react-ready", b"TinyBar").map_err(|e| e.to_string())?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        while !std::path::Path::new("quit").exists() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        request_exit(&app);
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .try_init();

    let profile = if cfg!(feature = "ci-smoke") {
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert!(std::path::Path::new(".tinybar-ci").is_file());
        Storage::new_at("profile".into())
    } else {
        Storage::new_default()
    };
    let (storage, mut temp_storage) = match open_or_temporary(profile, Storage::new_at) {
        Ok(profile) => profile,
        Err(err) => {
            tracing::error!("Cannot create a writable TinyBar profile: {err}");
            return;
        }
    };
    let persistent = temp_storage.is_none() && !cfg!(feature = "ci-smoke");
    let settings = storage.load_settings();
    #[cfg(windows)]
    let low_memory_webview = settings.low_memory_webview
        && !std::env::args_os().any(|arg| arg == "--hardware-acceleration");
    let history = storage.load_history();
    let models = if cfg!(feature = "ci-smoke") {
        ModelManager::new_at("models".into())
    } else {
        ModelManager::new_default()
    };
    let (model_mgr, mut temp_models) = match open_or_temporary(models, ModelManager::new_at) {
        Ok(models) => models,
        Err(err) => {
            tracing::error!("Cannot create a writable TinyBar model directory: {err}");
            return;
        }
    };
    let ai = Arc::new(AiRuntime::new(Arc::new(model_mgr)));

    let started_minimized = std::env::args().any(|a| a == "--minimized");

    let app_state = AppState {
        storage,
        settings: Mutex::new(settings.clone()),
        history: Mutex::new(history),
        ai,
        hotkeys: Mutex::new(HotkeyManager::new()),
        hotkey_statuses: Mutex::new(Vec::new()),
        dictation: Mutex::new(DictationPhase::Idle),
        mic_test: Mutex::default(),
        subtitles: Mutex::new(None),
        subtitle_transition: Mutex::new(()),
        ocr_snapshot: Mutex::new(None),
        media_cancel: Arc::new(AtomicBool::new(false)),
        media_busy: AtomicBool::new(false),
        last_target_hwnd: Mutex::new(0),
        explicit_exit: AtomicBool::new(false),
        download_busy: AtomicBool::new(false),
        translate_seq: AtomicU64::new(0),
        popover_seq: AtomicU64::new(0),
    };

    let builder = tauri::Builder::default();
    let builder = if cfg!(feature = "ci-smoke") {
        builder
    } else {
        builder
            .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
                show_main_window(app);
            }))
            .plugin(tauri_plugin_autostart::init(
                MacosLauncher::LaunchAgent,
                Some(vec!["--minimized"]),
            ))
    };
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .manage(app_state)
        .manage(tray::Language::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            tray::set_tray_language,
            commands::save_settings,
            earcons::play_earcon,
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
                    "main" if window.app_handle().tray_by_id(tray::TRAY_ID).is_none() => {
                        request_exit(window.app_handle());
                        return;
                    }
                    "main" => commands::stop_mic_test_internal(&window.state::<AppState>()),
                    "capsule" => cancel_dictation_internal(window.app_handle()),
                    "ocr" => hide_ocr_window(window.app_handle()),
                    "subtitles" => {
                        let handle = window.app_handle().clone();
                        tauri::async_runtime::spawn_blocking(move || stop_live_subtitles_internal(&handle));
                    }
                    _ => {}
                }
                let _ = window.hide();
                #[cfg(windows)]
                if let Some(view) = window.app_handle().get_webview_window(window.label()) {
                    memory::sync_webview_memory(&view);
                }
            }
        })
        .setup(move |app| {
            #[cfg(all(desktop, not(feature = "ci-smoke")))]
            let _ = app
                .handle()
                .plugin(tauri_plugin_updater::Builder::new().build());

            let handle = app.handle().clone();
            // The plugin uses X11 grabs. Wayland sessions use the XDG portal instead.
            let supported = !cfg!(target_os = "linux")
                || (std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
                    && std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty())
                    && !std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland")));
            if supported && (!cfg!(feature = "ci-smoke") || xvfb_shortcut_probe()) {
                if let Err(err) = handle.plugin(tauri_plugin_global_shortcut::Builder::new().build()) {
                    tracing::warn!("Global shortcuts unavailable: {err}");
                }
            }

            // Apply a backdrop only to the main window
            let is_dark = match settings.theme.as_str() {
                "dark" => Some(true),
                "light" => Some(false),
                _ => None,
            };
            if let Some(main_win) = app.get_webview_window("main") {
                apply_window_vibrancy(&main_win, is_dark);
                if started_minimized {
                    let _ = main_win.hide();
                }
            }
            if persistent {
                sync_autostart(&handle, settings.autostart);
            }

            let tray = tray::build_tray(&handle, &settings.hotkeys, |tray_app, menu_id| match menu_id {
                tray::MENU_DICTATE | tray::MENU_DICTATE_EN => {
                    let target = capture_foreground_window();
                    let st = tray_app.state::<AppState>();
                    if let Ok(mut last) = st.last_target_hwnd.lock() {
                        *last = target;
                    }
                    let lang = st.settings.lock().map(|s| s.dictation_lang.clone())
                        .unwrap_or_else(|_| "auto".to_string());
                    let _ = queue_dictation(
                        tray_app,
                        StartDictationOpts {
                            lang,
                            translate_to_en: menu_id == tray::MENU_DICTATE_EN,
                            mode: "quick".to_string(),
                            preset: None,
                        },
                        target,
                    );
                }
                tray::MENU_TRANSLATE => trigger_translate_selection(tray_app),
                tray::MENU_OCR => {
                    let app_c = tray_app.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = start_ocr_capture_internal(&app_c) {
                            commands::show_popover_error(&app_c, err);
                        }
                    });
                }
                tray::MENU_SUBTITLES => {
                    let app_c = tray_app.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = toggle_live_subtitles_internal(&app_c) {
                            commands::show_popover_error(&app_c, err);
                        }
                    });
                }
                tray::MENU_MEDIA_FILE => open_main_window_tab(tray_app, "media"),
                tray::MENU_OPEN_STUDIO => show_main_window(tray_app),
                tray::MENU_UNLOAD_RAM => {
                    let handle = tray_app.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let st = handle.state::<AppState>();
                        st.ai.unload_all();
                        emit_ram_status(&handle, &st);
                    });
                }
                tray::MENU_QUIT => request_exit(tray_app),
                _ => {}
            });
            if let Err(err) = tray {
                tracing::warn!("System tray unavailable, showing the main window: {err}");
                show_main_window(&handle);
            }

            {
                let st = handle.state::<AppState>();
                if let Ok(mut mgr) = st.hotkeys.lock() {
                    let statuses = register_app_hotkeys(&handle, &mut mgr, &settings.hotkeys);
                    if let Ok(mut out) = st.hotkey_statuses.lock() {
                        *out = statuses;
                    }
                };
            }

            #[cfg(windows)]
            for view in handle.webview_windows().values() {
                memory::sync_webview_memory(view);
            }

            let idle_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(30));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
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

    let context = tauri::generate_context!();
    #[cfg(feature = "ci-smoke")]
    let (builder, context) = {
        let mut context = context;
        let config = context.config_mut();
        config.identifier = "dev.tinybar.cismoke".into();
        for window in &mut config.app.windows {
            window.incognito = true;
            if window.label == "main" {
                window.url = tauri::WebviewUrl::App("index.html?window=main&ciSmoke=1".into());
            }
        }
        // Restrict the isolated binary to the read-only commands used on startup.
        let builder = builder.invoke_handler(tauri::generate_handler![
            commands::get_settings,
            tray::set_tray_language,
            commands::get_hotkey_statuses,
            commands::get_ram_status,
            commands::list_models,
            commands::is_starter_ready,
            ci_window_ready,
        ]);
        (builder, context)
    };
    #[cfg(windows)]
    let context = {
        let mut context = context;
        overlays::configure(&mut context, low_memory_webview);
        context
    };
    let app = builder
        .build(context)
        .expect("error while building TinyBar application");

    app.run(move |app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            #[cfg(any(target_os = "linux", test))]
            if hotkeys::wayland::enabled() {
                if let Ok(mut mgr) = app_handle.state::<AppState>().hotkeys.lock() {
                    mgr.unregister_all(app_handle);
                }
            }
            drop(temp_storage.take());
            drop(temp_models.take());
        }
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
