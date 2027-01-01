use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
use crate::loopback::{ActiveSubtitlesSession, SubtitlesStatePayload, SubtitlesUpdatePayload};
use crate::media::{self, FileTranscriptionResult, MediaProgressPayload};
use crate::memory::{AiRuntime, OwnedJobGuard, RamStatus};
use crate::models::{DownloadProgress, ModelPackInfo};
use crate::ocr::{self, CapturedScreen, OcrSelectionRect};
use crate::storage::{AppSettings, HistoryEntry, Storage};
use crate::translator::{self, TranslateParams};
use crate::updater::{self, AppUpdateInfo};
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

struct AtomicBusyGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> AtomicBusyGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        if flag.swap(true, Ordering::AcqRel) {
            None
        } else {
            Some(Self { flag })
        }
    }
}

impl Drop for AtomicBusyGuard<'_> {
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
    pub mic_test: Mutex<Option<AudioCapture>>,
    pub subtitles: Mutex<Option<ActiveSubtitlesSession>>,
    pub ocr_snapshot: Mutex<Option<CapturedScreen>>,
    pub media_cancel: Arc<AtomicBool>,
    pub media_busy: AtomicBool,
    pub last_target_hwnd: Mutex<isize>,
    pub explicit_exit: AtomicBool,
    pub download_busy: AtomicBool,
    pub translate_seq: AtomicU64,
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
    #[serde(default)]
    pub record_history: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTranscribeOptions {
    pub path: String,
    pub lang: String,
    pub translate_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrRegionRequest {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub recognized_text: String,
    pub detected_lang: String,
    pub translated_text: Option<String>,
    pub tgt_lang: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitlesOptions {
    pub src_lang: String,
    pub tgt_lang: String,
    pub device_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct AudioLevelPayload {
    level: f32,
    peak: f32,
    bands: [f32; audio::VOICE_SPECTRUM_BANDS],
    source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct DictationStatePayload {
    recording: bool,
    mode: String,
    dictation_mode: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    detected_src_lang: Option<String>,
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

#[derive(Debug, Clone, Serialize)]
struct OcrSnapshotPayload {
    image_data_url: String,
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
    scale_factor: f64,
}

pub fn emit_ram_status(app: &AppHandle, state: &AppState) {
    let status = state.ai.status();
    let _ = app.emit("ram:status", status);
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

pub fn open_main_window_tab(app: &AppHandle, tab: &str) {
    show_main_window(app);
    let _ = app.emit(
        "studio:load_text",
        StudioLoadTextPayload {
            text: String::new(),
            src_lang: None,
            tgt_lang: None,
            tab: tab.to_string(),
        },
    );
}

/// Reconciles scoped ephemeral `Escape` / `Enter` shortcuts against whichever modal window
/// (`ocr` overlay or quick `capsule`) is currently active.
pub fn refresh_active_modal_keys(app: &AppHandle) {
    let state = app.state::<AppState>();

    let ocr_active = state
        .ocr_snapshot
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false);

    if ocr_active {
        if let Ok(mut mgr) = state.hotkeys.lock() {
            mgr.set_ephemeral_modal_keys(app, true, false, |handle, key| {
                if key == "Escape" {
                    hide_ocr_window(handle);
                }
            });
        };
        return;
    }

    let quick_capsule_active = state
        .dictation
        .lock()
        .map(|g| match &*g {
            DictationPhase::Recording(d) => d.mode == "quick",
            DictationPhase::Starting { mode, .. } => mode == "quick",
            DictationPhase::Idle => false,
        })
        .unwrap_or(false);

    if quick_capsule_active {
        let is_hold_mode = state
            .settings
            .lock()
            .map(|s| s.dictation_mode == "hold")
            .unwrap_or(false);
        if let Ok(mut mgr) = state.hotkeys.lock() {
            mgr.set_ephemeral_modal_keys(app, true, !is_hold_mode, |handle, key| {
                let h = handle.clone();
                if key == "Escape" {
                    std::thread::spawn(move || {
                        cancel_dictation_internal(&h);
                    });
                } else if key == "Enter" {
                    std::thread::spawn(move || {
                        let _ = stop_dictation_internal(&h, true);
                    });
                }
            });
        };
        return;
    }

    if let Ok(mut mgr) = state.hotkeys.lock() {
        mgr.clear_ephemeral_modal_keys(app);
    };
}

pub fn show_capsule_window(app: &AppHandle, _is_hold_mode: bool) {
    if let Some(win) = app.get_webview_window("capsule") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let phys_w = (650.0 * scale).round() as i32;
        let phys_h = (90.0 * scale).round() as i32;
        #[cfg(windows)]
        let (x, y) = win32::get_capsule_bottom_center_pos(phys_w, phys_h);
        #[cfg(not(windows))]
        let (x, y) =
            if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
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
        refresh_active_modal_keys(app);
    }
}

pub fn hide_capsule_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("capsule") {
        let _ = win.hide();
    }
    refresh_active_modal_keys(app);
}

pub fn show_popover_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("popover") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let phys_w = (412.0 * scale).round() as i32;
        let phys_h = (320.0 * scale).round() as i32;
        #[cfg(windows)]
        let (x, y) = win32::get_cursor_monitor_clamped_pos(phys_w, phys_h);
        #[cfg(not(windows))]
        let (x, y) =
            if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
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

pub fn show_subtitles_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("subtitles") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let phys_w = (720.0 * scale).round() as i32;
        let phys_h = (128.0 * scale).round() as i32;
        #[cfg(windows)]
        let (x, y) = win32::get_capsule_bottom_center_pos(phys_w, phys_h);
        #[cfg(not(windows))]
        let (x, y) =
            if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
                let pos = mon.position();
                let sz = mon.size();
                let margin = (54.0 * scale).round() as i32;
                (
                    pos.x + ((sz.width as i32 - phys_w) / 2).max(0),
                    pos.y + (sz.height as i32 - phys_h - margin).max(0),
                )
            } else {
                (280, 620)
            };
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.set_ignore_cursor_events(false);
        let _ = win.show();
    }
}

pub fn hide_subtitles_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("subtitles") {
        let _ = win.set_ignore_cursor_events(false);
        let _ = win.hide();
    }
}

pub fn hide_ocr_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("ocr") {
        let _ = win.hide();
    }
    let state = app.state::<AppState>();
    if let Ok(mut snap) = state.ocr_snapshot.lock() {
        *snap = None;
    };
    refresh_active_modal_keys(app);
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

    // Ensure any zero-RAM Settings mic tester releases the audio device before dictation starts.
    stop_mic_test_internal(&state);

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let stop_pending = Arc::new(AtomicBool::new(false));
    let translate_flag = Arc::new(AtomicBool::new(opts.translate_to_en));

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

    let settings_snapshot = state
        .settings
        .lock()
        .ok()
        .map(|s| s.clone())
        .unwrap_or_default();
    let is_hold_mode = settings_snapshot.dictation_mode == "hold";

    let result = (|| -> Result<ActiveDictation, String> {
        let settings = settings_snapshot.clone();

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
        let capture = AudioCapture::start_with_metrics(
            settings.mic_device.as_deref(),
            chunk_tx,
            move |m| {
                let _ = app_level.emit(
                    "audio:level",
                    AudioLevelPayload {
                        level: m.level,
                        peak: m.peak,
                        bands: m.bands,
                        source: "mic",
                    },
                );
            },
        )?;

        let context_phrases = if settings.vocab_enabled {
            settings.custom_vocab.clone()
        } else {
            Vec::new()
        };

        // Dedicated incremental live RU->EN sentence translator channel so ASR decoding is never blocked.
        let (live_tr_tx, live_tr_rx) = mpsc::sync_channel::<(String, Option<String>)>(16);
        let ai_live_tr = state.ai.clone();
        let app_live_tr = app.clone();
        let tr_flag_worker = translate_flag.clone();
        let cancel_live_tr = cancel_flag.clone();
        let mode_live_tr = opts.mode.clone();
        let cpu_threads = settings.cpu_threads;

        std::thread::Builder::new()
            .name("tinybar-dict-live-tr".to_string())
            .spawn(move || {
                let mut last_committed_translated = String::new();
                let mut cached_en = String::new();

                while let Ok((committed, det_lang)) = live_tr_rx.recv() {
                    if cancel_live_tr.load(Ordering::Acquire) {
                        break;
                    }
                    // Coalesce to newest committed snapshot if multiple updates queued
                    let (mut latest_committed, mut latest_lang) = (committed, det_lang);
                    while let Ok((next_c, next_l)) = live_tr_rx.try_recv() {
                        latest_committed = next_c;
                        latest_lang = next_l;
                    }

                    if !tr_flag_worker.load(Ordering::Acquire) {
                        continue;
                    }
                    let trimmed = latest_committed.trim();
                    if trimmed.is_empty() || trimmed == last_committed_translated {
                        continue;
                    }
                    let src_code = latest_lang
                        .as_deref()
                        .map(translator::base_lang_code)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("ru");
                    if src_code.eq_ignore_ascii_case("en") {
                        continue;
                    }

                    // Incremental prefix reuse when new committed sentences append to previous committed prefix
                    let (to_translate, keep_prefix) = if !last_committed_translated.is_empty()
                        && trimmed.starts_with(&last_committed_translated)
                    {
                        let suffix = trimmed[last_committed_translated.len()..].trim();
                        if suffix.is_empty() {
                            continue;
                        }
                        (suffix.to_string(), true)
                    } else {
                        (trimmed.to_string(), false)
                    };

                    if let Ok(tr) = ai_live_tr.get_or_load_translator(src_code, "en", cpu_threads) {
                        let params = TranslateParams {
                            src_lang: src_code.to_string(),
                            tgt_lang: "en".to_string(),
                            text: to_translate.clone(),
                            is_html: false,
                            beam: 2,
                            tone: "neutral".to_string(),
                            speaker_gender: "none".to_string(),
                            addressee_gender: "none".to_string(),
                            plural_you: false,
                        };
                        let piece_en =
                            translator::translate_stream_blocking(&tr, &to_translate, &params, |_| {});
                        if !piece_en.trim().is_empty() && !cancel_live_tr.load(Ordering::Acquire) {
                            if keep_prefix && !cached_en.is_empty() {
                                cached_en = format!("{} {}", cached_en.trim_end(), piece_en.trim());
                            } else {
                                cached_en = piece_en.trim().to_string();
                            }
                            last_committed_translated = trimmed.to_string();
                            let _ = app_live_tr.emit(
                                "dictation:transcript",
                                DictationTranscriptPayload {
                                    mode: mode_live_tr.clone(),
                                    committed: latest_committed,
                                    partial: String::new(),
                                    translated: Some(cached_en.clone()),
                                    detected_lang: latest_lang,
                                },
                            );
                        }
                    }
                }
            })
            .ok();

        let app_worker = app.clone();
        let stop_worker = stop_flag.clone();
        let cancel_worker = cancel_flag.clone();
        let tr_flag_asr = translate_flag.clone();
        let lang_req = opts.lang.clone();
        let mode_worker = opts.mode.clone();
        let pause_ms = settings.pause_ms;
        let auto_period_on_pause = settings.auto_period_on_pause;

        let worker = std::thread::Builder::new()
            .name("tinybar-asr".to_string())
            .spawn(move || {
                let prev_committed = Mutex::new(String::new());
                asr::run_live_asr_worker_with_context(
                    asr_models,
                    lid_model,
                    lang_req,
                    pause_ms,
                    auto_period_on_pause,
                    context_phrases,
                    chunk_rx,
                    stop_worker,
                    move |upd: TranscriptUpdate| {
                        if cancel_worker.load(Ordering::Acquire) {
                            return;
                        }
                        if tr_flag_asr.load(Ordering::Acquire) && !upd.committed.trim().is_empty() {
                            if let Ok(mut prev) = prev_committed.lock() {
                                if *prev != upd.committed {
                                    *prev = upd.committed.clone();
                                    let _ = live_tr_tx
                                        .try_send((upd.committed.clone(), upd.detected_lang.clone()));
                                }
                            }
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
                show_capsule_window(app, is_hold_mode);
            }
            let _ = app.emit(
                "dictation:state",
                DictationStatePayload {
                    recording: true,
                    mode: mode_emit,
                    dictation_mode: settings_snapshot.dictation_mode,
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

    refresh_active_modal_keys(app);

    let Some(mut d) = active else {
        tray::set_tray_recording(app, false);
        return Err("Диктовка сейчас не запущена".to_string());
    };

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
            dictation_mode: settings.dictation_mode.clone(),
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
    let dict_mode = state
        .settings
        .lock()
        .map(|s| s.dictation_mode.clone())
        .unwrap_or_else(|_| "toggle".to_string());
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
                dictation_mode: dict_mode,
                translate_to_en: d.translate_to_en.load(Ordering::Acquire),
                detected_lang: None,
                elapsed_ms: 0,
                target_window_title: None,
            },
        );
    }
    tray::set_tray_recording(app, false);
    refresh_active_modal_keys(app);
}

/// Shared helper presenting recognized/selected text inside the quick-translate Popover and running `tinytranslate`.
pub fn translate_into_popover(app: &AppHandle, source_text: String, history_kind: &'static str) {
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let state = app_clone.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .ok()
            .map(|s| s.clone())
            .unwrap_or_default();

        let detected_src = translator::detect_text_language(
            &source_text,
            &settings.default_src_lang,
            &settings.default_tgt_lang,
        );
        let tgt_lang = if translator::base_lang_code(&detected_src)
            .eq_ignore_ascii_case(translator::base_lang_code(&settings.default_tgt_lang))
        {
            if detected_src == "ru" {
                "en".to_string()
            } else {
                "ru".to_string()
            }
        } else {
            settings.default_tgt_lang.clone()
        };

        let req_id = format!("pop-{}", Uuid::new_v4());
        let _ = app_clone.emit(
            "popover:init",
            PopoverInitPayload {
                request_id: req_id.clone(),
                source_text: source_text.clone(),
                src_lang: detected_src.clone(),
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
                    source_text,
                    src_lang: detected_src,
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
            .get_or_load_translator(&detected_src, &tgt_lang, settings.cpu_threads)
        {
            Ok(tr) => {
                let params = TranslateParams {
                    src_lang: detected_src.clone(),
                    tgt_lang: tgt_lang.clone(),
                    text: source_text.clone(),
                    is_html: false,
                    beam: settings.translate_beam,
                    tone: "neutral".to_string(),
                    speaker_gender: "none".to_string(),
                    addressee_gender: "none".to_string(),
                    plural_you: false,
                };
                let app_stream = app_clone.clone();
                let rid = req_id.clone();
                let det_copy = detected_src.clone();
                let final_txt =
                    translator::translate_stream_blocking(&tr, &source_text, &params, |partial| {
                        let _ = app_stream.emit(
                            "translate:chunk",
                            TranslateChunkPayload {
                                request_id: rid.clone(),
                                text: partial.to_string(),
                                done: false,
                                elapsed_ms: started.elapsed().as_millis() as u64,
                                detected_src_lang: Some(det_copy.clone()),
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
                        detected_src_lang: Some(detected_src.clone()),
                    },
                );
                push_history(
                    &state,
                    history_kind,
                    &detected_src,
                    &tgt_lang,
                    &source_text,
                    &final_txt,
                );
            }
            Err(err) => {
                let _ = app_clone.emit(
                    "popover:init",
                    PopoverInitPayload {
                        request_id: req_id,
                        source_text,
                        src_lang: detected_src,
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
        match win32::copy_selected_text_from_foreground(prev_hwnd) {
            Ok(selected) => {
                translate_into_popover(&app_clone, selected, "translate");
            }
            Err(err) => {
                let req_id = format!("pop-{}", Uuid::new_v4());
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
            }
        }
    });
}

/// Captures a frozen screenshot of the monitor under the cursor and opens the fullscreen OCR selector.
pub fn start_ocr_capture_internal(app: &AppHandle) -> Result<(), String> {
    let prev_hwnd = win32::capture_foreground_window();
    let state = app.state::<AppState>();
    if prev_hwnd != 0 {
        if let Ok(mut last) = state.last_target_hwnd.lock() {
            *last = prev_hwnd;
        }
    }

    let mut snap = ocr::capture_cursor_monitor_snapshot()?;
    if let Some(win) = app.get_webview_window("ocr") {
        // Position and show the window on the target monitor FIRST so Per-Monitor DPI v2
        // reports that monitor's actual scale_factor rather than the previous monitor's.
        let _ = win.set_position(tauri::PhysicalPosition::new(snap.origin_x, snap.origin_y));
        let _ = win.set_size(tauri::PhysicalSize::new(snap.width, snap.height));
        let _ = win.show();
        let _ = win.set_size(tauri::PhysicalSize::new(snap.width, snap.height));
        let _ = win.set_focus();

        let scale = win.scale_factor().unwrap_or(1.0);
        snap.scale_factor = scale;

        let payload = OcrSnapshotPayload {
            image_data_url: snap.png_data_url.clone(),
            origin_x: snap.origin_x,
            origin_y: snap.origin_y,
            width: snap.width,
            height: snap.height,
            scale_factor: scale,
        };

        if let Ok(mut slot) = state.ocr_snapshot.lock() {
            *slot = Some(snap);
        }

        let _ = app.emit("ocr:snapshot", payload);
        refresh_active_modal_keys(app);
        Ok(())
    } else {
        Err("Окно выделения области OCR не найдено.".to_string())
    }
}

/// Toggles System Audio Live Subtitles (`Alt+Shift+S` or tray menu).
pub fn toggle_live_subtitles_internal(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let is_active = state
        .subtitles
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if is_active {
        stop_live_subtitles_internal(app);
        Ok(())
    } else {
        let settings = state
            .settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        start_live_subtitles_internal(
            app,
            SubtitlesOptions {
                src_lang: settings.subtitles_src_lang,
                tgt_lang: settings.subtitles_tgt_lang,
                device_name: settings.loopback_device,
            },
        )
    }
}

pub fn start_live_subtitles_internal(app: &AppHandle, opts: SubtitlesOptions) -> Result<(), String> {
    stop_live_subtitles_internal(app);

    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .map_err(|_| "Не удалось прочитать настройки".to_string())?
        .clone();

    if !state.ai.model_manager().is_starter_ready() {
        show_main_window(app);
        return Err("Стартовые модели не загружены. Скачайте их в главном окне (~95 МБ).".to_string());
    }

    let is_auto_src =
        opts.src_lang.trim().is_empty() || opts.src_lang.eq_ignore_ascii_case("auto");
    let load_asr_lang = if is_auto_src {
        "en"
    } else {
        opts.src_lang.as_str()
    };

    let (asr_models, lid_model) = state
        .ai
        .get_or_load_asr(load_asr_lang, settings.cpu_threads)?;

    // When explicit source language is chosen (not "auto"), validate/preload the pair upfront
    // so missing language packs report immediately; in "auto" mode, loopback worker resolves
    // the translator pair dynamically as soon as TinyLID detects the spoken language.
    if !is_auto_src {
        let src_base = translator::base_lang_code(load_asr_lang);
        let tgt_base = translator::base_lang_code(&opts.tgt_lang);
        let tgt_ctrl = tinytranslate::ctrl_mask_for_locale(&opts.tgt_lang);
        if !tgt_base.is_empty() && (!src_base.eq_ignore_ascii_case(tgt_base) || tgt_ctrl != 0) {
            let _ = state.ai.get_or_load_translator(
                src_base,
                &opts.tgt_lang,
                settings.cpu_threads,
            )?;
        }
    }

    let phrases = if settings.vocab_enabled {
        settings.custom_vocab.clone()
    } else {
        Vec::new()
    };

    let app_lvl = app.clone();
    let app_upd = app.clone();
    let app_err = app.clone();
    let src_for_err = opts.src_lang.clone();
    let tgt_for_err = opts.tgt_lang.clone();

    let session = ActiveSubtitlesSession::start(
        opts.device_name
            .as_deref()
            .or(settings.loopback_device.as_deref()),
        opts.src_lang.clone(),
        opts.tgt_lang.clone(),
        asr_models,
        lid_model,
        Arc::clone(&state.ai),
        settings.cpu_threads,
        phrases,
        Some(state.ai.begin_owned_job()),
        move |m| {
            let _ = app_lvl.emit(
                "audio:level",
                AudioLevelPayload {
                    level: m.level,
                    peak: m.peak,
                    bands: m.bands,
                    source: "loopback",
                },
            );
        },
        move |upd: SubtitlesUpdatePayload| {
            let _ = app_upd.emit("subtitles:update", upd);
        },
        move |err_msg: String| {
            let _ = app_err.emit(
                "subtitles:state",
                SubtitlesStatePayload {
                    active: false,
                    paused: false,
                    src_lang: src_for_err.clone(),
                    tgt_lang: tgt_for_err.clone(),
                    device_name: None,
                    error: Some(err_msg),
                },
            );
        },
    )?;

    let state_payload = session.state_payload();
    {
        let mut slot = state
            .subtitles
            .lock()
            .map_err(|_| "Ошибка блокировки живых субтитров".to_string())?;
        *slot = Some(session);
    }

    show_subtitles_window(app);
    let _ = app.emit("subtitles:state", state_payload);
    emit_ram_status(app, &state);
    Ok(())
}

pub fn stop_live_subtitles_internal(app: &AppHandle) {
    let state = app.state::<AppState>();
    let existing = state.subtitles.lock().ok().and_then(|mut g| g.take());
    if let Some(sess) = existing {
        let src_lang = sess.src_lang.clone();
        let tgt_lang = sess.tgt_lang.clone();
        let snap = sess.stop();
        if !snap.full_source.trim().is_empty() {
            let res = if !snap.full_translated.trim().is_empty() {
                snap.full_translated.as_str()
            } else {
                snap.full_source.as_str()
            };
            push_history(
                &state,
                "subtitles",
                snap.detected_lang.as_deref().unwrap_or(&src_lang),
                &tgt_lang,
                &snap.full_source,
                res,
            );
        }
        let _ = app.emit(
            "subtitles:state",
            SubtitlesStatePayload {
                active: false,
                paused: false,
                src_lang,
                tgt_lang,
                device_name: None,
                error: None,
            },
        );
    }
    hide_subtitles_window(app);
    emit_ram_status(app, &state);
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
        tray::refresh_tray_hotkeys(&app, &settings.hotkeys);
        drop(mgr);
        refresh_active_modal_keys(&app);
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
    let Some(_guard) = AtomicBusyGuard::try_acquire(&state.download_busy) else {
        return Err("Загрузка уже выполняется".to_string());
    };
    let mgr = state.ai.model_manager().clone();
    mgr.reset_cancel();
    let app_cb = app.clone();
    let res = mgr
        .download_starter_packs(move |mut p: DownloadProgress| {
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
    let Some(_guard) = AtomicBusyGuard::try_acquire(&state.download_busy) else {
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
        return Err("Нельзя удалить модель, пока идёт диктовка, расшифровка или перевод".to_string());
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
pub async fn list_loopback_devices() -> Vec<AudioDeviceInfo> {
    tokio::task::spawn_blocking(audio::list_loopback_devices)
        .await
        .unwrap_or_default()
}

pub fn stop_mic_test_internal(state: &AppState) {
    if let Ok(mut guard) = state.mic_test.lock() {
        if let Some(cap) = guard.take() {
            cap.stop();
        }
    }
}

#[tauri::command]
pub async fn start_mic_test(
    app: AppHandle,
    state: State<'_, AppState>,
    device_name: Option<String>,
) -> Result<(), String> {
    let busy = state
        .dictation
        .lock()
        .map(|g| !matches!(*g, DictationPhase::Idle))
        .unwrap_or(false);
    if busy {
        return Err("Нельзя запустить тест микрофона во время активной диктовки.".to_string());
    }

    stop_mic_test_internal(&state);

    let fallback_dev = state
        .settings
        .lock()
        .ok()
        .and_then(|s| s.mic_device.clone());
    let chosen_dev = device_name.or(fallback_dev);
    let app_level = app.clone();

    let capture = tokio::task::spawn_blocking(move || {
        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(16);
        std::thread::Builder::new()
            .name("tinybar-mic-test-drain".to_string())
            .spawn(move || while rx.recv().is_ok() {})
            .ok();
        AudioCapture::start_with_metrics(chosen_dev.as_deref(), tx, move |m| {
            let _ = app_level.emit(
                "audio:level",
                AudioLevelPayload {
                    level: m.level,
                    peak: m.peak,
                    bands: m.bands,
                    source: "mic_test",
                },
            );
        })
    })
    .await
    .map_err(|e| format!("Сбой запуска теста микрофона: {e}"))??;

    if let Ok(mut guard) = state.mic_test.lock() {
        *guard = Some(capture);
    }
    Ok(())
}

#[tauri::command]
pub fn stop_mic_test(app: AppHandle, state: State<'_, AppState>) {
    stop_mic_test_internal(&state);
    let _ = app.emit(
        "audio:level",
        AudioLevelPayload {
            level: 0.0,
            peak: 0.0,
            bands: [0.0; audio::VOICE_SPECTRUM_BANDS],
            source: "mic_test",
        },
    );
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
    let settings = state
        .settings
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let record_history = req.record_history.unwrap_or(true);
    let app_clone = app.clone();

    let result = tokio::task::spawn_blocking(move || {
        let _job = ai.begin_job();
        let started = Instant::now();

        let (resolved_src, was_auto) =
            if req.src_lang.trim().is_empty() || req.src_lang.eq_ignore_ascii_case("auto") {
                (
                    translator::detect_text_language(
                        &req.text,
                        &settings.default_src_lang,
                        &req.tgt_lang,
                    ),
                    true,
                )
            } else {
                (req.src_lang.clone(), false)
            };

        let norm_src = resolved_src.trim().replace('_', "-").to_ascii_lowercase();
        let norm_tgt = req.tgt_lang.trim().replace('_', "-").to_ascii_lowercase();
        let same_exact_locale = norm_src == norm_tgt;
        let same_auto_default_locale = was_auto
            && translator::base_lang_code(&resolved_src)
                .eq_ignore_ascii_case(translator::base_lang_code(&req.tgt_lang))
            && tinytranslate::ctrl_mask_for_locale(&req.tgt_lang) == 0;

        if same_exact_locale || same_auto_default_locale {
            let ms = started.elapsed().as_millis() as u64;
            let _ = app_clone.emit(
                "translate:chunk",
                TranslateChunkPayload {
                    request_id: req.request_id,
                    text: req.text.clone(),
                    done: true,
                    elapsed_ms: ms,
                    detected_src_lang: was_auto.then(|| resolved_src.clone()),
                },
            );
            return Ok::<(String, String, String, String), String>((
                resolved_src,
                req.tgt_lang,
                req.text.clone(),
                req.text,
            ));
        }

        let tr = ai.get_or_load_translator(&resolved_src, &req.tgt_lang, settings.cpu_threads)?;
        let params = TranslateParams {
            src_lang: resolved_src.clone(),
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
        let auto_badge = was_auto.then(|| resolved_src.clone());
        let out = translator::translate_stream_blocking(&tr, &req.text, &params, |partial| {
            let _ = app_s.emit(
                "translate:chunk",
                TranslateChunkPayload {
                    request_id: rid.clone(),
                    text: partial.to_string(),
                    done: false,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    detected_src_lang: auto_badge.clone(),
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
                detected_src_lang: auto_badge,
            },
        );
        Ok::<(String, String, String, String), String>((
            resolved_src,
            req.tgt_lang,
            req.text,
            out,
        ))
    })
    .await
    .map_err(|e| format!("Задача перевода прервана: {e}"))??;

    if record_history && state.translate_seq.load(Ordering::Acquire) == seq {
        let (src_l, tgt_l, src_t, out_t) = result.clone();
        push_history(&state, "translate", &src_l, &tgt_l, &src_t, &out_t);
    }
    emit_ram_status(&app, &state);
    Ok(result.3)
}

#[tauri::command]
pub async fn transcribe_media_file(
    app: AppHandle,
    state: State<'_, AppState>,
    opts: FileTranscribeOptions,
) -> Result<FileTranscriptionResult, String> {
    let Some(_guard) = AtomicBusyGuard::try_acquire(&state.media_busy) else {
        return Err("Расшифровка другого файла уже выполняется.".to_string());
    };

    if !state.ai.model_manager().is_starter_ready() {
        return Err("Стартовые модели не загружены. Скачайте их в главном окне (~95 МБ).".to_string());
    }

    state.media_cancel.store(false, Ordering::SeqCst);
    let cancel_flag = state.media_cancel.clone();
    let ai = state.ai.clone();
    let settings = state
        .settings
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let app_work = app.clone();
    let job_id = Uuid::new_v4().to_string();
    let translate_to_history = opts.translate_to.clone();

    let res = tokio::task::spawn_blocking(move || -> Result<FileTranscriptionResult, String> {
        let _job = ai.begin_job();
        let started = Instant::now();
        let path = PathBuf::from(&opts.path);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio")
            .to_string();

        let load_lang = if opts.lang.trim().is_empty() || opts.lang.eq_ignore_ascii_case("auto") {
            "ru"
        } else {
            opts.lang.as_str()
        };
        let (asr_models, lid_model) = ai.get_or_load_asr(load_lang, settings.cpu_threads)?;

        let app_dec = app_work.clone();
        let jid_dec = job_id.clone();
        let fname_dec = file_name.clone();
        let (samples_16k, decoder_used) =
            media::decode_media_to_16k_mono(&path, &cancel_flag, move |pct| {
                let _ = app_dec.emit(
                    "media:progress",
                    MediaProgressPayload {
                        job_id: jid_dec.clone(),
                        file_name: fname_dec.clone(),
                        stage: "decoding".to_string(),
                        percent: (pct * 0.25).clamp(0.0, 25.0),
                        segments_count: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        error: None,
                    },
                );
            })?;

        let phrases = if settings.vocab_enabled {
            settings.custom_vocab.clone()
        } else {
            Vec::new()
        };

        let app_asr = app_work.clone();
        let jid_asr = job_id.clone();
        let fname_asr = file_name.clone();
        let (full_text, segments, detected_lang, duration_ms) = media::transcribe_samples_16k(
            &asr_models,
            lid_model.as_ref(),
            &samples_16k,
            &opts.lang,
            &phrases,
            &cancel_flag,
            move |pct, seg_cnt| {
                let _ = app_asr.emit(
                    "media:progress",
                    MediaProgressPayload {
                        job_id: jid_asr.clone(),
                        file_name: fname_asr.clone(),
                        stage: "transcribing".to_string(),
                        percent: (25.0 + pct * 0.65).clamp(25.0, 90.0),
                        segments_count: seg_cnt,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        error: None,
                    },
                );
            },
        )?;

        let mut translated_text: Option<String> = None;
        if let Some(ref tgt) = opts
            .translate_to
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
        {
            if !full_text.is_empty()
                && !translator::base_lang_code(&detected_lang)
                    .eq_ignore_ascii_case(translator::base_lang_code(tgt))
            {
                let _ = app_work.emit(
                    "media:progress",
                    MediaProgressPayload {
                        job_id: job_id.clone(),
                        file_name: file_name.clone(),
                        stage: "translating".to_string(),
                        percent: 93.0,
                        segments_count: segments.len(),
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        error: None,
                    },
                );
                let tr = ai.get_or_load_translator(
                    translator::base_lang_code(&detected_lang),
                    tgt,
                    settings.cpu_threads,
                )?;
                let params = TranslateParams {
                    src_lang: detected_lang.clone(),
                    tgt_lang: tgt.clone(),
                    text: full_text.clone(),
                    is_html: false,
                    beam: settings.translate_beam,
                    tone: "neutral".to_string(),
                    speaker_gender: "none".to_string(),
                    addressee_gender: "none".to_string(),
                    plural_you: false,
                };
                let tr_out = translator::translate_stream_blocking(&tr, &full_text, &params, |_| {});
                if !tr_out.trim().is_empty() {
                    translated_text = Some(tr_out);
                }
            }
        }

        let (processing_ms, speedup_x) = media::compute_speedup_x(duration_ms, started);

        let _ = app_work.emit(
            "media:progress",
            MediaProgressPayload {
                job_id,
                file_name: file_name.clone(),
                stage: "done".to_string(),
                percent: 100.0,
                segments_count: segments.len(),
                elapsed_ms: processing_ms,
                error: None,
            },
        );

        Ok(FileTranscriptionResult {
            file_name,
            file_path: opts.path,
            duration_ms,
            processing_ms,
            speedup_x,
            detected_lang,
            full_text,
            translated_text,
            segments,
            decoder_used,
        })
    })
    .await
    .map_err(|e| format!("Сбой задачи расшифровки файла: {e}"))??;

    if !res.full_text.is_empty() {
        let tgt = translate_to_history
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "none")
            .unwrap_or(&res.detected_lang);
        let saved_out = res.translated_text.as_deref().unwrap_or(&res.full_text);
        push_history(
            &state,
            "file",
            &res.detected_lang,
            tgt,
            &format!("[{}] {}", res.file_name, res.full_text),
            saved_out,
        );
    }
    emit_ram_status(&app, &state);
    Ok(res)
}

#[tauri::command]
pub fn cancel_media_transcription(state: State<'_, AppState>) {
    state.media_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn start_ocr_capture(app: AppHandle) -> Result<(), String> {
    tokio::task::spawn_blocking(move || start_ocr_capture_internal(&app))
        .await
        .map_err(|e| format!("Сбой запуска OCR: {e}"))?
}

#[tauri::command]
pub fn cancel_ocr_capture(app: AppHandle) {
    hide_ocr_window(&app);
}

#[tauri::command]
pub async fn submit_ocr_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    rect: OcrRegionRequest,
) -> Result<OcrResult, String> {
    let snapshot = state
        .ocr_snapshot
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .ok_or_else(|| "Снимок экрана для OCR устарел. Повторите выделение.".to_string())?;

    hide_ocr_window(&app);

    let settings = state
        .settings
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();

    let started = Instant::now();
    let sel = OcrSelectionRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
        scale_factor: rect.scale_factor,
    };

    let recognized = tokio::task::spawn_blocking(move || ocr::recognize_region_text(&snapshot, &sel))
        .await
        .map_err(|e| format!("Сбой задачи OCR: {e}"))??;

    let clean = recognized.trim().to_string();
    if clean.is_empty() {
        return Err("На выбранном участке экрана не удалось распознать текст.".to_string());
    }

    let detected_lang = translator::detect_text_language(
        &clean,
        &settings.default_src_lang,
        &settings.default_tgt_lang,
    );
    let tgt_lang = if translator::base_lang_code(&detected_lang)
        .eq_ignore_ascii_case(translator::base_lang_code(&settings.default_tgt_lang))
    {
        if detected_lang == "ru" {
            "en".to_string()
        } else {
            "ru".to_string()
        }
    } else {
        settings.default_tgt_lang.clone()
    };

    // Open the recognized text inside the floating quick-translate Popover right near the cursor!
    translate_into_popover(&app, clean.clone(), "ocr");

    Ok(OcrResult {
        recognized_text: clean,
        detected_lang,
        translated_text: None,
        tgt_lang,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn start_live_subtitles(app: AppHandle, opts: SubtitlesOptions) -> Result<(), String> {
    tokio::task::spawn_blocking(move || start_live_subtitles_internal(&app, opts))
        .await
        .map_err(|e| format!("Сбой запуска субтитров: {e}"))?
}

#[tauri::command]
pub fn pause_live_subtitles(app: AppHandle, state: State<'_, AppState>, paused: bool) {
    if let Ok(guard) = state.subtitles.lock() {
        if let Some(ref sess) = *guard {
            sess.set_paused(paused);
            let _ = app.emit("subtitles:state", sess.state_payload());
        }
    }
}

#[tauri::command]
pub fn stop_live_subtitles(app: AppHandle) {
    stop_live_subtitles_internal(&app);
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<AppUpdateInfo, String> {
    updater::check_for_update(&app).await
}

#[tauri::command]
pub async fn install_app_update(app: AppHandle) -> Result<(), String> {
    updater::download_and_install_update(&app).await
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

#[tauri::command]
pub async fn save_export_file(path: String, content: String) -> Result<(), String> {
    if content.len() > 16 * 1024 * 1024 {
        return Err("Размер экспортируемого текста превышает лимит 16 МБ.".to_string());
    }
    let target = std::path::PathBuf::from(path.trim());
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "txt" && ext != "srt" {
        return Err("Разрешён экспорт только в файлы .txt или .srt.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                return Err("Целевая папка для сохранения не существует.".to_string());
            }
        }
        std::fs::write(&target, content.as_bytes())
            .map_err(|e| format!("Не удалось записать файл {}: {e}", target.display()))
    })
    .await
    .map_err(|e| format!("Сбой задачи сохранения файла: {e}"))?
}
