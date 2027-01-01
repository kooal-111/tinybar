use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

use crate::asr::{self, LiveAsrResult, TranscriptUpdate};
use crate::audio::{self, AudioCapture, AudioDeviceInfo};
use crate::hotkeys::{HotkeyManager, HotkeyStatus};
use crate::memory::{AiRuntime, OwnedJobGuard, RamStatus};
use crate::models::{DownloadProgress, ModelPackInfo};
use crate::storage::{AppSettings, HistoryEntry, Storage};
use crate::translator::{self, TranslateParams};
use crate::{tray, win32};

pub struct ActiveDictation {
    pub mode: String, // "studio" | "quick"
    pub translate_to_en: Arc<AtomicBool>,
    pub preset: Option<String>,
    pub target_hwnd: isize,
    pub stop_flag: Arc<AtomicBool>,
    pub cancel_flag: Arc<AtomicBool>,
    pub capture: Option<AudioCapture>,
    pub worker: Option<JoinHandle<Result<LiveAsrResult, String>>>,
    pub started_at: Instant,
    pub _job_guard: Option<OwnedJobGuard>,
}

pub enum DictationPhase {
    Idle,
    Starting {
        mode: String,
        translate_to_en: Arc<AtomicBool>,
        cancel_flag: Arc<AtomicBool>,
        stop_pending: Arc<AtomicBool>,
    },
    Recording(ActiveDictation),
}

struct DownloadBusyGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> DownloadBusyGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        if flag.swap(true, Ordering::AcqRel) {
            None
        } else {
            Some(Self { flag })
        }
    }
}

impl Drop for DownloadBusyGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

pub struct AppState {
    pub storage: Storage,
    pub settings: Mutex<AppSettings>,
    pub history: Mutex<Vec<HistoryEntry>>,
    pub ai: Arc<AiRuntime>,
    pub hotkeys: Mutex<HotkeyManager>,
    pub hotkey_statuses: Mutex<Vec<HotkeyStatus>>,
    pub dictation: Mutex<DictationPhase>,
    pub last_target_hwnd: Mutex<isize>,
    pub explicit_exit: AtomicBool,
    pub download_busy: AtomicBool,
    pub translate_seq: std::sync::atomic::AtomicU64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartDictationOpts {
    pub lang: String,
    pub translate_to_en: bool,
    pub mode: String,
    pub preset: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictationResult {
    pub text: String,
    pub translated_text: Option<String>,
    pub detected_lang: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateRequest {
    pub request_id: String,
    pub src_lang: String,
    pub tgt_lang: String,
    pub text: String,
    pub is_html: bool,
    pub beam: usize,
    pub tone: String,
    pub speaker_gender: String,
    pub addressee_gender: String,
    pub plural_you: bool,
}

#[derive(Debug, Clone, Serialize)]
struct AudioLevelPayload {
    level: f32,
}

#[derive(Debug, Clone, Serialize)]
struct DictationStatePayload {
    recording: bool,
    mode: String,
    translate_to_en: bool,
    detected_lang: Option<String>,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_window_title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DictationTranscriptPayload {
    mode: String,
    committed: String,
    partial: String,
    translated: Option<String>,
    detected_lang: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DictationErrorPayload {
    message: String,
}

#[derive(Debug, Clone, Serialize)]
struct TranslateChunkPayload {
    request_id: String,
    text: String,
    done: bool,
    elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
struct PopoverInitPayload {
    request_id: String,
    source_text: String,
    src_lang: String,
    tgt_lang: String,
    translated_text: String,
    is_html: bool,
    elapsed_ms: u64,
    loading: bool,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct StudioLoadTextPayload {
    text: String,
    src_lang: Option<String>,
    tgt_lang: Option<String>,
    tab: String,
}

pub fn emit_ram_status(app: &AppHandle, state: &AppState) {
    let status = state.ai.status();
    let _ = app.emit("ram:status", status);
}

fn contains_cyrillic(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{0400}'..='\u{04FF}').contains(&c) || ('\u{0500}'..='\u{052F}').contains(&c))
}

fn push_history(
    state: &AppState,
    kind: &str,
    src_lang: &str,
    tgt_lang: &str,
    source_text: &str,
    result_text: &str,
) {
    let trimmed_res = result_text.trim();
    if trimmed_res.is_empty() {
        return;
    }
    let entry = HistoryEntry {
        id: Uuid::new_v4().to_string(),
        kind: kind.to_string(),
        created_at: Utc::now().to_rfc3339(),
        src_lang: src_lang.to_string(),
        tgt_lang: tgt_lang.to_string(),
        source_text: source_text.trim().to_string(),
        result_text: trimmed_res.to_string(),
        pinned: false,
    };
    if let Ok(mut list) = state.history.lock() {
        if let Err(err) = state.storage.add_history_entry(&mut list, entry) {
            tracing::warn!("failed to save history entry: {err}");
        }
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn show_capsule_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("capsule") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let phys_w = (640.0 * scale).round() as i32;
        let phys_h = (84.0 * scale).round() as i32;
        #[cfg(windows)]
        let (x, y) = win32::get_capsule_bottom_center_pos(phys_w, phys_h);
        #[cfg(not(windows))]
        let (x, y) = if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
            let pos = mon.position();
            let sz = mon.size();
            let margin = (48.0 * scale).round() as i32;
            (
                pos.x + ((sz.width as i32 - phys_w) / 2).max(0),
                pos.y + (sz.height as i32 - phys_h - margin).max(0),
            )
        } else {
            win32::get_capsule_bottom_center_pos(phys_w, phys_h)
        };
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.show();
    }
}

pub fn hide_capsule_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("capsule") {
        let _ = win.hide();
    }
}

pub fn show_popover_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("popover") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let phys_w = (404.0 * scale).round() as i32;
        let phys_h = (310.0 * scale).round() as i32;
        #[cfg(windows)]
        let (x, y) = win32::get_cursor_monitor_clamped_pos(phys_w, phys_h);
        #[cfg(not(windows))]
        let (x, y) = if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
            let pos = mon.position();
            let sz = mon.size();
            (
                pos.x + ((sz.width as i32 - phys_w) / 2).max(0),
                pos.y + ((sz.height as i32 - phys_h) / 2).max(0),
            )
        } else {
            win32::get_cursor_monitor_clamped_pos(phys_w, phys_h)
        };
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn hide_popover_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("popover") {
        let _ = win.hide();
    }
}

pub fn sync_autostart(app: &AppHandle, enabled: bool) {
    let mgr = app.autolaunch();
    let res = if enabled {
        mgr.enable()
    } else {
        mgr.disable()
    };
    if let Err(err) = res {
        tracing::warn!("autostart toggle failed ({enabled}): {err}");
    }
}

pub fn reset_dictation_if_starting(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(mut guard) = state.dictation.lock() {
        if matches!(*guard, DictationPhase::Starting { .. }) {
            *guard = DictationPhase::Idle;
        }
    };
}

pub fn start_dictation_internal(
    app: &AppHandle,
    opts: StartDictationOpts,
    target_hwnd: isize,
) -> Result<(), String> {
    let state = app.state::<AppState>();

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let stop_pending = Arc::new(AtomicBool::new(false));
    let translate_flag = Arc::new(AtomicBool::new(opts.translate_to_en));

    // Atomically transition Idle -> Starting to eliminate double-start races.
    {
        let mut guard = state
            .dictation
            .lock()
            .map_err(|_| "Внутренняя ошибка блокировки диктовки".to_string())?;
        if !matches!(*guard, DictationPhase::Idle) {
            return Ok(());
        }
        *guard = DictationPhase::Starting {
            mode: opts.mode.clone(),
            translate_to_en: translate_flag.clone(),
            cancel_flag: cancel_flag.clone(),
            stop_pending: stop_pending.clone(),
        };
    }

    let result = (|| -> Result<ActiveDictation, String> {
        let settings = state
            .settings
            .lock()
            .map_err(|_| "Не удалось прочитать настройки".to_string())?
            .clone();

        if !state.ai.model_manager().is_starter_ready() {
            let msg =
                "Стартовые модели не загружены. Скачайте их в главном окне (~95 МБ).".to_string();
            let _ = app.emit("dictation:error", DictationErrorPayload { message: msg.clone() });
            show_main_window(app);
            return Err(msg);
        }

        let load_lang = if opts.lang.trim().is_empty() || opts.lang.eq_ignore_ascii_case("auto") {
            "ru"
        } else {
            opts.lang.as_str()
        };

        let (asr_models, lid_model) = state.ai.get_or_load_asr(load_lang, settings.cpu_threads)?;
        emit_ram_status(app, &state);

        if cancel_flag.load(Ordering::Acquire) || stop_pending.load(Ordering::Acquire) {
            return Err("cancelled_during_start".to_string());
        }

        let (chunk_tx, chunk_rx) = mpsc::sync_channel::<Vec<f32>>(64);
        let stop_flag = Arc::new(AtomicBool::new(false));

        let app_level = app.clone();
        let capture = AudioCapture::start(settings.mic_device.as_deref(), chunk_tx, move |level| {
            let _ = app_level.emit("audio:level", AudioLevelPayload { level });
        })?;

        let app_worker = app.clone();
        let stop_worker = stop_flag.clone();
        let cancel_worker = cancel_flag.clone();
        let lang_req = opts.lang.clone();
        let mode_worker = opts.mode.clone();
        let pause_ms = settings.pause_ms;
        let auto_period_on_pause = settings.auto_period_on_pause;

        let worker = std::thread::Builder::new()
            .name("tinybar-asr".to_string())
            .spawn(move || {
                asr::run_live_asr_worker(
                    asr_models,
                    lid_model,
                    lang_req,
                    pause_ms,
                    auto_period_on_pause,
                    chunk_rx,
                    stop_worker,
                    move |upd: TranscriptUpdate| {
                        if cancel_worker.load(Ordering::Acquire) {
                            return;
                        }
                        let _ = app_worker.emit(
                            "dictation:transcript",
                            DictationTranscriptPayload {
                                mode: mode_worker.clone(),
                                committed: upd.committed,
                                partial: upd.partial,
                                translated: None,
                                detected_lang: upd.detected_lang,
                            },
                        );
                    },
                )
            })
            .map_err(|e| format!("Не удалось запустить поток распознавания: {e}"))?;

        Ok(ActiveDictation {
            mode: opts.mode.clone(),
            translate_to_en: translate_flag.clone(),
            preset: opts.preset.clone(),
            target_hwnd,
            stop_flag,
            cancel_flag: cancel_flag.clone(),
            capture: Some(capture),
            worker: Some(worker),
            started_at: Instant::now(),
            _job_guard: Some(state.ai.begin_owned_job()),
        })
    })();

    match result {
        Ok(mut active) => {
            if cancel_flag.load(Ordering::Acquire) || stop_pending.load(Ordering::Acquire) {
                reset_dictation_if_starting(app);
                active.cancel_flag.store(true, Ordering::Release);
                active.stop_flag.store(true, Ordering::Release);
                if let Some(cap) = active.capture.take() {
                    cap.stop();
                }
                if let Some(handle) = active.worker.take() {
                    let _ = handle.join();
                }
                tray::set_tray_recording(app, false);
                return Ok(());
            }

            let title = win32::get_window_title(target_hwnd);
            let mode_emit = active.mode.clone();
            let tr_flag = active.translate_to_en.load(Ordering::Acquire);

            {
                let mut guard = state
                    .dictation
                    .lock()
                    .map_err(|_| "Внутренняя ошибка блокировки диктовки".to_string())?;
                *guard = DictationPhase::Recording(active);
            }

            tray::set_tray_recording(app, true);
            if mode_emit == "quick" {
                show_capsule_window(app);
            }
            let _ = app.emit(
                "dictation:state",
                DictationStatePayload {
                    recording: true,
                    mode: mode_emit,
                    translate_to_en: tr_flag,
                    detected_lang: None,
                    elapsed_ms: 0,
                    target_window_title: (!title.is_empty()).then_some(title),
                },
            );
            Ok(())
        }
        Err(err) => {
            reset_dictation_if_starting(app);
            tray::set_tray_recording(app, false);
            if err == "cancelled_during_start" {
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

pub fn stop_dictation_internal(app: &AppHandle, auto_paste: bool) -> Result<DictationResult, String> {
    let state = app.state::<AppState>();
    let active = {
        let mut guard = state
            .dictation
            .lock()
            .map_err(|_| "Ошибка блокировки диктовки".to_string())?;
        match std::mem::replace(&mut *guard, DictationPhase::Idle) {
            DictationPhase::Recording(d) => Some(d),
            DictationPhase::Starting {
                stop_pending,
                mode,
                translate_to_en,
                cancel_flag,
            } => {
                // Keep Starting state so the starter thread cleanly aborts when ready.
                stop_pending.store(true, Ordering::Release);
                *guard = DictationPhase::Starting {
                    mode,
                    translate_to_en,
                    cancel_flag,
                    stop_pending,
                };
                None
            }
            DictationPhase::Idle => None,
        }
    };

    let Some(mut d) = active else {
        tray::set_tray_recording(app, false);
        return Err("Диктовка сейчас не запущена".to_string());
    };

    // Stop microphone capture first so channel closes gracefully.
    if let Some(cap) = d.capture.take() {
        cap.stop();
    }
    d.stop_flag.store(true, Ordering::Release);

    let worker_res = if let Some(handle) = d.worker.take() {
        handle
            .join()
            .map_err(|_| "Поток распознавания завершился аварийно".to_string())?
    } else {
        Ok(LiveAsrResult {
            text: String::new(),
            detected_lang: "ru".to_string(),
            duration_ms: d.started_at.elapsed().as_millis() as u64,
        })
    };

    tray::set_tray_recording(app, false);

    let asr_res = match worker_res {
        Ok(r) => r,
        Err(err) => {
            if d.mode == "quick" {
                hide_capsule_window(app);
            }
            let _ = app.emit("dictation:error", DictationErrorPayload { message: err.clone() });
            return Err(err);
        }
    };

    let settings = state
        .settings
        .lock()
        .map_err(|_| "Ошибка чтения настроек".to_string())?
        .clone();

    let clean_text = asr_res.text.trim().to_string();
    let translate_now = d.translate_to_en.load(Ordering::Acquire);
    let mut translated_text: Option<String> = None;

    if !clean_text.is_empty() && translate_now && !asr_res.detected_lang.starts_with("en") {
        let src = translator::base_lang_code(&asr_res.detected_lang);
        let _job = state.ai.begin_job();
        match state.ai.get_or_load_translator(src, "en", settings.cpu_threads) {
            Ok(tr) => {
                let params = TranslateParams {
                    src_lang: src.to_string(),
                    tgt_lang: "en".to_string(),
                    text: clean_text.clone(),
                    is_html: false,
                    beam: settings.translate_beam,
                    tone: "neutral".to_string(),
                    speaker_gender: "none".to_string(),
                    addressee_gender: "none".to_string(),
                    plural_you: false,
                };
                let tr_out =
                    translator::translate_stream_blocking(&tr, &clean_text, &params, |_| {});
                if !tr_out.trim().is_empty() {
                    translated_text = Some(tr_out);
                }
            }
            Err(err) => {
                tracing::warn!("RU->EN translation after dictation failed: {err}");
            }
        }
    }

    let final_output = if let Some(ref tr) = translated_text {
        asr::format_prompt_preset(tr, d.preset.as_deref())
    } else {
        asr::format_prompt_preset(&clean_text, d.preset.as_deref())
    };

    if !clean_text.is_empty() {
        let kind = if translated_text.is_some() {
            "voice_en"
        } else {
            "voice"
        };
        let tgt = if translated_text.is_some() {
            "en"
        } else {
            asr_res.detected_lang.as_str()
        };
        push_history(
            &state,
            kind,
            &asr_res.detected_lang,
            tgt,
            &clean_text,
            &final_output,
        );
    }

    let _ = app.emit(
        "dictation:state",
        DictationStatePayload {
            recording: false,
            mode: d.mode.clone(),
            translate_to_en: translate_now,
            detected_lang: Some(asr_res.detected_lang.clone()),
            elapsed_ms: asr_res.duration_ms,
            target_window_title: None,
        },
    );

    let _ = app.emit(
        "dictation:transcript",
        DictationTranscriptPayload {
            mode: d.mode.clone(),
            committed: clean_text.clone(),
            partial: String::new(),
            translated: translated_text.clone(),
            detected_lang: Some(asr_res.detected_lang.clone()),
        },
    );

    if d.mode == "quick" {
        hide_capsule_window(app);
        if auto_paste && !final_output.is_empty() && d.target_hwnd != 0 {
            if let Err(err) = win32::paste_text_into_window(
                d.target_hwnd,
                &final_output,
                settings.restore_clipboard,
            ) {
                tracing::warn!("auto-paste failed: {err}");
            }
        }
    }

    emit_ram_status(app, &state);

    Ok(DictationResult {
        text: clean_text,
        translated_text,
        detected_lang: asr_res.detected_lang,
        duration_ms: asr_res.duration_ms,
    })
}

pub fn cancel_dictation_internal(app: &AppHandle) {
    let state = app.state::<AppState>();
    let active = {
        let Ok(mut guard) = state.dictation.lock() else {
            return;
        };
        match std::mem::replace(&mut *guard, DictationPhase::Idle) {
            DictationPhase::Recording(d) => Some(d),
            DictationPhase::Starting {
                cancel_flag,
                mode,
                translate_to_en,
                stop_pending,
            } => {
                cancel_flag.store(true, Ordering::Release);
                *guard = DictationPhase::Starting {
                    mode,
                    translate_to_en,
                    cancel_flag,
                    stop_pending,
                };
                None
            }
            DictationPhase::Idle => None,
        }
    };
    if let Some(mut d) = active {
        d.cancel_flag.store(true, Ordering::Release);
        d.stop_flag.store(true, Ordering::Release);
        if let Some(cap) = d.capture.take() {
            cap.stop();
        }
        if let Some(handle) = d.worker.take() {
            let _ = handle.join();
        }
        if d.mode == "quick" {
            hide_capsule_window(app);
        }
        let _ = app.emit(
            "dictation:state",
            DictationStatePayload {
                recording: false,
                mode: d.mode,
                translate_to_en: d.translate_to_en.load(Ordering::Acquire),
                detected_lang: None,
                elapsed_ms: 0,
                target_window_title: None,
            },
        );
    }
    tray::set_tray_recording(app, false);
}

pub fn trigger_translate_selection(app: &AppHandle) {
    let prev_hwnd = win32::capture_foreground_window();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let state = app_clone.state::<AppState>();
        if prev_hwnd != 0 {
            if let Ok(mut last) = state.last_target_hwnd.lock() {
                *last = prev_hwnd;
            }
        }
        let req_id = format!("pop-{}", Uuid::new_v4());
        let selected = match win32::copy_selected_text_from_foreground(prev_hwnd) {
            Ok(txt) => txt,
            Err(err) => {
                let _ = app_clone.emit(
                    "popover:init",
                    PopoverInitPayload {
                        request_id: req_id,
                        source_text: String::new(),
                        src_lang: "en".to_string(),
                        tgt_lang: "ru".to_string(),
                        translated_text: String::new(),
                        is_html: false,
                        elapsed_ms: 0,
                        loading: false,
                        error: Some(err),
                    },
                );
                show_popover_window(&app_clone);
                return;
            }
        };

        let (src_lang, tgt_lang) = if contains_cyrillic(&selected) {
            ("ru".to_string(), "en".to_string())
        } else {
            ("en".to_string(), "ru".to_string())
        };

        let settings = state
            .settings
            .lock()
            .ok()
            .map(|s| s.clone())
            .unwrap_or_default();

        let _ = app_clone.emit(
            "popover:init",
            PopoverInitPayload {
                request_id: req_id.clone(),
                source_text: selected.clone(),
                src_lang: src_lang.clone(),
                tgt_lang: tgt_lang.clone(),
                translated_text: String::new(),
                is_html: false,
                elapsed_ms: 0,
                loading: true,
                error: None,
            },
        );
        show_popover_window(&app_clone);

        if !state.ai.model_manager().is_starter_ready() {
            let _ = app_clone.emit(
                "popover:init",
                PopoverInitPayload {
                    request_id: req_id,
                    source_text: selected,
                    src_lang,
                    tgt_lang,
                    translated_text: String::new(),
                    is_html: false,
                    elapsed_ms: 0,
                    loading: false,
                    error: Some(
                        "Стартовые модели не загружены. Откройте главное окно и скачайте их (~95 МБ)."
                            .to_string(),
                    ),
                },
            );
            return;
        }

        let started = Instant::now();
        let _job = state.ai.begin_job();
        match state
            .ai
            .get_or_load_translator(&src_lang, &tgt_lang, settings.cpu_threads)
        {
            Ok(tr) => {
                let params = TranslateParams {
                    src_lang: src_lang.clone(),
                    tgt_lang: tgt_lang.clone(),
                    text: selected.clone(),
                    is_html: false,
                    beam: settings.translate_beam,
                    tone: "neutral".to_string(),
                    speaker_gender: "none".to_string(),
                    addressee_gender: "none".to_string(),
                    plural_you: false,
                };
                let app_stream = app_clone.clone();
                let rid = req_id.clone();
                let final_txt =
                    translator::translate_stream_blocking(&tr, &selected, &params, |partial| {
                        let _ = app_stream.emit(
                            "translate:chunk",
                            TranslateChunkPayload {
                                request_id: rid.clone(),
                                text: partial.to_string(),
                                done: false,
                                elapsed_ms: started.elapsed().as_millis() as u64,
                            },
                        );
                    });
                let ms = started.elapsed().as_millis() as u64;
                let _ = app_clone.emit(
                    "translate:chunk",
                    TranslateChunkPayload {
                        request_id: req_id,
                        text: final_txt.clone(),
                        done: true,
                        elapsed_ms: ms,
                    },
                );
                push_history(&state, "translate", &src_lang, &tgt_lang, &selected, &final_txt);
            }
            Err(err) => {
                let _ = app_clone.emit(
                    "popover:init",
                    PopoverInitPayload {
                        request_id: req_id,
                        source_text: selected,
                        src_lang,
                        tgt_lang,
                        translated_text: String::new(),
                        is_html: false,
                        elapsed_ms: 0,
                        loading: false,
                        error: Some(err),
                    },
                );
            }
        }
        emit_ram_status(&app_clone, &state);
    });
}

// === Tauri Commands ===

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<Vec<HotkeyStatus>, String> {
    let old_hotkeys = state
        .settings
        .lock()
        .map(|s| s.hotkeys.clone())
        .unwrap_or_default();

    state.storage.save_settings(&settings)?;
    {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "Ошибка сохранения настроек в памяти".to_string())?;
        *guard = settings.clone();
    }

    sync_autostart(&app, settings.autostart);

    let statuses = if old_hotkeys != settings.hotkeys {
        let mut mgr = state
            .hotkeys
            .lock()
            .map_err(|_| "Ошибка доступа к менеджеру хоткеев".to_string())?;
        let new_statuses = crate::register_app_hotkeys(&app, &mut mgr, &settings.hotkeys);
        if let Ok(mut st_guard) = state.hotkey_statuses.lock() {
            *st_guard = new_statuses.clone();
        }
        new_statuses
    } else {
        state
            .hotkey_statuses
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    };

    let _ = app.emit("settings:changed", settings);
    Ok(statuses)
}

#[tauri::command]
pub fn get_hotkey_statuses(state: State<'_, AppState>) -> Vec<HotkeyStatus> {
    state
        .hotkey_statuses
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn get_ram_status(state: State<'_, AppState>) -> RamStatus {
    state.ai.status()
}

#[tauri::command]
pub fn unload_models(app: AppHandle, state: State<'_, AppState>) -> RamStatus {
    let _ = state.ai.unload_all();
    let st = state.ai.status();
    let _ = app.emit("ram:status", st.clone());
    st
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> Vec<ModelPackInfo> {
    state.ai.model_manager().list_packs()
}

#[tauri::command]
pub fn is_starter_ready(state: State<'_, AppState>) -> bool {
    state.ai.model_manager().is_starter_ready()
}

#[tauri::command]
pub async fn download_starter_packs(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let Some(_guard) = DownloadBusyGuard::try_acquire(&state.download_busy) else {
        return Err("Загрузка уже выполняется".to_string());
    };
    let mgr = state.ai.model_manager().clone();
    mgr.reset_cancel();
    let app_cb = app.clone();
    let res = mgr
        .download_starter_packs(move |mut p: DownloadProgress| {
            // Suppress intermediate per-pack "ready" so UI stays in progress until ALL starter packs finish.
            if p.stage == "ready" && p.pack_id != "starter" {
                p.stage = "downloading".to_string();
                p.percent = p.percent.min(99.0);
            }
            let _ = app_cb.emit("download:progress", p);
        })
        .await;
    if res.is_ok() {
        let _ = app.emit(
            "download:progress",
            DownloadProgress {
                pack_id: "starter".to_string(),
                downloaded_bytes: 0,
                total_bytes: 0,
                percent: 100.0,
                stage: "ready".to_string(),
                error: None,
            },
        );
    }
    res
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    pack_id: String,
) -> Result<(), String> {
    let Some(_guard) = DownloadBusyGuard::try_acquire(&state.download_busy) else {
        return Err("Загрузка уже выполняется".to_string());
    };
    let mgr = state.ai.model_manager().clone();
    mgr.reset_cancel();
    let app_cb = app.clone();
    mgr.download_pack(&pack_id, move |p: DownloadProgress| {
        let _ = app_cb.emit("download:progress", p);
    })
    .await
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>) {
    state.ai.model_manager().cancel_download();
}

#[tauri::command]
pub fn delete_model(
    app: AppHandle,
    state: State<'_, AppState>,
    pack_id: String,
) -> Result<(), String> {
    if state.download_busy.load(Ordering::Acquire) {
        return Err("Нельзя удалить модель во время загрузки".to_string());
    }
    if !state.ai.unload_all() {
        return Err("Нельзя удалить модель, пока идёт диктовка или перевод".to_string());
    }
    state.ai.model_manager().delete_pack(&pack_id)?;
    emit_ram_status(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn list_audio_devices() -> Vec<AudioDeviceInfo> {
    tokio::task::spawn_blocking(audio::list_input_devices)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn start_dictation(
    app: AppHandle,
    state: State<'_, AppState>,
    opts: StartDictationOpts,
) -> Result<(), String> {
    let target = state.last_target_hwnd.lock().map(|h| *h).unwrap_or(0);
    tokio::task::spawn_blocking(move || start_dictation_internal(&app, opts, target))
        .await
        .map_err(|e| format!("Сбой запуска диктовки: {e}"))?
}

#[tauri::command]
pub fn set_dictation_translate(state: State<'_, AppState>, enabled: bool) {
    if let Ok(guard) = state.dictation.lock() {
        match &*guard {
            DictationPhase::Starting {
                translate_to_en, ..
            } => translate_to_en.store(enabled, Ordering::Release),
            DictationPhase::Recording(d) => d.translate_to_en.store(enabled, Ordering::Release),
            DictationPhase::Idle => {}
        }
    }
}

#[tauri::command]
pub async fn stop_dictation(app: AppHandle) -> Result<DictationResult, String> {
    tokio::task::spawn_blocking(move || stop_dictation_internal(&app, false))
        .await
        .map_err(|e| format!("Сбой остановки диктовки: {e}"))?
}

#[tauri::command]
pub fn cancel_dictation(app: AppHandle) {
    cancel_dictation_internal(&app);
}

#[tauri::command]
pub async fn paste_result(state: State<'_, AppState>, text: String) -> Result<(), String> {
    let hwnd = state.last_target_hwnd.lock().map(|h| *h).unwrap_or(0);
    let restore = state
        .settings
        .lock()
        .map(|s| s.restore_clipboard)
        .unwrap_or(true);
    tokio::task::spawn_blocking(move || win32::paste_text_into_window(hwnd, &text, restore))
        .await
        .map_err(|e| format!("Сбой вставки текста: {e}"))?
}

#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Буфер обмена недоступен: {e}"))?;
    cb.set_text(text)
        .map_err(|e| format!("Не удалось скопировать: {e}"))
}

#[tauri::command]
pub async fn translate_text(
    app: AppHandle,
    state: State<'_, AppState>,
    req: TranslateRequest,
) -> Result<String, String> {
    let seq = state.translate_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let ai = state.ai.clone();
    let threads = state
        .settings
        .lock()
        .map(|s| s.cpu_threads)
        .unwrap_or(8);
    let app_clone = app.clone();

    let result = tokio::task::spawn_blocking(move || {
        let _job = ai.begin_job();
        let started = Instant::now();
        let tr = ai.get_or_load_translator(&req.src_lang, &req.tgt_lang, threads)?;
        let params = TranslateParams {
            src_lang: req.src_lang.clone(),
            tgt_lang: req.tgt_lang.clone(),
            text: req.text.clone(),
            is_html: req.is_html,
            beam: req.beam,
            tone: req.tone,
            speaker_gender: req.speaker_gender,
            addressee_gender: req.addressee_gender,
            plural_you: req.plural_you,
        };
        let rid = req.request_id.clone();
        let app_s = app_clone.clone();
        let out = translator::translate_stream_blocking(&tr, &req.text, &params, |partial| {
            let _ = app_s.emit(
                "translate:chunk",
                TranslateChunkPayload {
                    request_id: rid.clone(),
                    text: partial.to_string(),
                    done: false,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                },
            );
        });
        let ms = started.elapsed().as_millis() as u64;
        let _ = app_clone.emit(
            "translate:chunk",
            TranslateChunkPayload {
                request_id: req.request_id,
                text: out.clone(),
                done: true,
                elapsed_ms: ms,
            },
        );
        Ok::<(String, String, String, String), String>((
            req.src_lang,
            req.tgt_lang,
            req.text,
            out,
        ))
    })
    .await
    .map_err(|e| format!("Задача перевода прервана: {e}"))??;

    // Only persist the most recent translation request if several fired back-to-back.
    if state.translate_seq.load(Ordering::Acquire) == seq {
        let (src_l, tgt_l, src_t, out_t) = result.clone();
        push_history(&state, "translate", &src_l, &tgt_l, &src_t, &out_t);
    }
    emit_ram_status(&app, &state);
    Ok(result.3)
}

#[tauri::command]
pub fn list_history(state: State<'_, AppState>, query: Option<String>) -> Vec<HistoryEntry> {
    state
        .history
        .lock()
        .map(|list| Storage::filter_history(&list, query.as_deref()))
        .unwrap_or_default()
}

#[tauri::command]
pub fn toggle_history_pin(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<HistoryEntry>, String> {
    let mut list = state
        .history
        .lock()
        .map_err(|_| "Ошибка доступа к истории".to_string())?;
    Storage::toggle_pin(&mut list, &id);
    state.storage.save_history(&list)?;
    Ok(list.clone())
}

#[tauri::command]
pub fn delete_history_entry(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<HistoryEntry>, String> {
    let mut list = state
        .history
        .lock()
        .map_err(|_| "Ошибка доступа к истории".to_string())?;
    Storage::delete_entry(&mut list, &id);
    state.storage.save_history(&list)?;
    Ok(list.clone())
}

#[tauri::command]
pub fn clear_unpinned_history(state: State<'_, AppState>) -> Result<Vec<HistoryEntry>, String> {
    let mut list = state
        .history
        .lock()
        .map_err(|_| "Ошибка доступа к истории".to_string())?;
    Storage::clear_unpinned(&mut list);
    state.storage.save_history(&list)?;
    Ok(list.clone())
}

#[tauri::command]
pub fn window_minimize(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
}

#[tauri::command]
pub fn window_hide_to_tray(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
pub fn hide_capsule(app: AppHandle) {
    hide_capsule_window(&app);
}

#[tauri::command]
pub fn hide_popover(app: AppHandle) {
    hide_popover_window(&app);
}

#[tauri::command]
pub async fn replace_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), String> {
    hide_popover_window(&app);
    let hwnd = state.last_target_hwnd.lock().map(|h| *h).unwrap_or(0);
    let restore = state
        .settings
        .lock()
        .map(|s| s.restore_clipboard)
        .unwrap_or(true);
    tokio::task::spawn_blocking(move || win32::paste_text_into_window(hwnd, &text, restore))
        .await
        .map_err(|e| format!("Сбой замены выделенного текста: {e}"))?
}

#[tauri::command]
pub fn open_text_in_studio(
    app: AppHandle,
    text: String,
    src_lang: Option<String>,
    tgt_lang: Option<String>,
) {
    hide_popover_window(&app);
    show_main_window(&app);
    let tab = if src_lang.is_some() || tgt_lang.is_some() {
        "translate"
    } else {
        "studio"
    };
    let _ = app.emit(
        "studio:load_text",
        StudioLoadTextPayload {
            text,
            src_lang,
            tgt_lang,
            tab: tab.to_string(),
        },
    );
}
