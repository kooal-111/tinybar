//! System Audio (WASAPI Loopback) Live Subtitles session controller and incremental translation worker.
//!
//! Important Windows WASAPI Loopback behavior: when desktop playback pauses (e.g. a YouTube video or
//! Zoom speaker stops), WASAPI stops invoking the capture callback altogether. To ensure `tinyasr`'s
//! Silero VAD and End-of-Utterance (EOU) head immediately commit and translate the last spoken sentence,
//! the worker injects up to ~2.5 seconds of 100 ms synthetic silence frames (`1600` samples @ 16 kHz)
//! whenever `recv_timeout(100 ms)` fires right after active audio.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tinyasr::{Event, Models, Options, Session, Word};

use crate::asr::{join_words, resolve_auto_language};
use crate::audio::{AudioCapture, VoiceFrameMetrics};
use crate::memory::{AiRuntime, OwnedJobGuard};
use crate::translator::{base_lang_code, build_ctrl_mask};

const POLL_TIMEOUT_MS: u64 = 100;
const SYNTHETIC_SILENCE_SAMPLES: usize = 1_600; // 100 ms at 16_000 Hz
const MAX_SYNTHETIC_SILENCE_TICKS: usize = 25; // 2.5 s total silence flush after audio pauses
const SUBTITLES_EOU_PAUSE_MS: u32 = 520;
const SUBTITLES_TRANSLATE_BEAM: usize = 2;
const ROLLING_MAX_SENTENCES: usize = 3;
const ROLLING_MAX_CHARS: usize = 260;
const AUTO_LID_SPEECH_SAMPLES: usize = 19_200; // ~1.2 s
const AUTO_LID_CEILING_SAMPLES: usize = 64_000; // 4.0 s
const AUTO_LID_CHECK_STEP_SAMPLES: usize = 5_600; // 350 ms between VAD scans

/// Status payload emitted on `subtitles:state`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitlesStatePayload {
    pub active: bool,
    pub paused: bool,
    pub src_lang: String,
    pub tgt_lang: String,
    pub device_name: Option<String>,
    pub error: Option<String>,
}

/// Live rolling subtitle update emitted on `subtitles:update`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitlesUpdatePayload {
    pub committed_source: String,
    pub partial_source: String,
    pub translated: String,
    pub detected_lang: Option<String>,
    pub audio_level: f32,
    pub elapsed_ms: u64,
}

/// Accumulated full transcript and translation snapshot of a live subtitles session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitlesTranscriptSnapshot {
    pub full_source: String,
    pub full_translated: String,
    pub detected_lang: Option<String>,
}

/// Active desktop audio loopback live-subtitles session.
pub struct ActiveSubtitlesSession {
    pub stop_flag: Arc<AtomicBool>,
    pub paused_flag: Arc<AtomicBool>,
    pub capture: Option<AudioCapture>,
    pub worker: Option<JoinHandle<()>>,
    pub src_lang: String,
    pub tgt_lang: String,
    pub device_name: String,
    pub transcript: Arc<Mutex<SubtitlesTranscriptSnapshot>>,
}

impl ActiveSubtitlesSession {
    /// Starts a complete WASAPI Loopback capture + live ASR + incremental translation session.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        requested_device: Option<&str>,
        src_lang: String,
        tgt_lang: String,
        models: Arc<Models>,
        lid: Option<Arc<tinyasr::lid::Model>>,
        ai: Arc<AiRuntime>,
        cpu_threads: usize,
        context_phrases: Vec<String>,
        job_guard: Option<OwnedJobGuard>,
        on_metrics: impl Fn(VoiceFrameMetrics) + Send + Sync + 'static,
        on_update: impl Fn(SubtitlesUpdatePayload) + Send + Sync + 'static,
        on_error: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let paused_flag = Arc::new(AtomicBool::new(false));
        let latest_level_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let transcript = Arc::new(Mutex::new(SubtitlesTranscriptSnapshot::default()));

        let (chunk_tx, chunk_rx) = mpsc::sync_channel::<Vec<f32>>(256);
        let level_writer = Arc::clone(&latest_level_bits);
        let paused_for_level = Arc::clone(&paused_flag);

        let (capture, resolved_device) = AudioCapture::start_loopback_with_metrics(
            requested_device,
            chunk_tx,
            Arc::clone(&paused_flag),
            move |m| {
                let is_paused = paused_for_level.load(Ordering::Relaxed);
                let effective = if is_paused {
                    VoiceFrameMetrics::default()
                } else {
                    m
                };
                level_writer.store(effective.level.to_bits(), Ordering::Relaxed);
                on_metrics(effective);
            },
        )?;

        let worker = spawn_subtitles_worker(
            chunk_rx,
            capture.stop_sender(),
            job_guard,
            Arc::clone(&stop_flag),
            Arc::clone(&paused_flag),
            latest_level_bits,
            models,
            lid,
            ai,
            cpu_threads,
            src_lang.clone(),
            tgt_lang.clone(),
            context_phrases,
            Arc::clone(&transcript),
            on_update,
            on_error,
        )?;

        Ok(Self {
            stop_flag,
            paused_flag,
            capture: Some(capture),
            worker: Some(worker),
            src_lang,
            tgt_lang,
            device_name: resolved_device,
            transcript,
        })
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused_flag.store(paused, Ordering::Release);
    }

    pub fn is_paused(&self) -> bool {
        self.paused_flag.load(Ordering::Acquire)
    }

    pub fn state_payload(&self) -> SubtitlesStatePayload {
        SubtitlesStatePayload {
            active: !self.stop_flag.load(Ordering::Acquire),
            paused: self.is_paused(),
            src_lang: self.src_lang.clone(),
            tgt_lang: self.tgt_lang.clone(),
            device_name: Some(self.device_name.clone()),
            error: None,
        }
    }

    pub fn snapshot(&self) -> SubtitlesTranscriptSnapshot {
        self.transcript
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Signals the worker and capture stream to stop, joining both cleanly and returning the full transcript.
    pub fn stop(mut self) -> SubtitlesTranscriptSnapshot {
        self.shutdown();
        self.snapshot()
    }

    fn shutdown(&mut self) {
        if let Some(cap) = self.capture.take() {
            cap.stop();
        }
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ActiveSubtitlesSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Spawns the background live-subtitles ASR + `beam: 2` incremental sentence translation worker thread.
#[allow(clippy::too_many_arguments)]
pub fn spawn_subtitles_worker(
    chunk_rx: Receiver<Vec<f32>>,
    capture_stop: Option<mpsc::Sender<()>>,
    job_guard: Option<OwnedJobGuard>,
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    latest_level_bits: Arc<AtomicU32>,
    models: Arc<Models>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    ai: Arc<AiRuntime>,
    cpu_threads: usize,
    src_lang: String,
    tgt_lang: String,
    context_phrases: Vec<String>,
    transcript_store: Arc<Mutex<SubtitlesTranscriptSnapshot>>,
    on_update: impl Fn(SubtitlesUpdatePayload) + Send + 'static,
    on_error: impl Fn(String) + Send + 'static,
) -> Result<JoinHandle<()>, String> {
    thread::Builder::new()
        .name("tinybar-subtitles-worker".to_string())
        .spawn(move || {
            let _job_guard = job_guard;
            if let Err(err) = run_subtitles_loop(
                chunk_rx,
                &stop_flag,
                &paused_flag,
                &latest_level_bits,
                models,
                lid,
                &ai,
                cpu_threads,
                &src_lang,
                &tgt_lang,
                &context_phrases,
                &transcript_store,
                &on_update,
            ) {
                stop_flag.store(true, Ordering::Release);
                if let Some(tx) = capture_stop {
                    let _ = tx.send(());
                }
                on_error(err);
            }
        })
        .map_err(|e| format!("Не удалось запустить фоновый поток живых субтитров: {e}"))
}

#[allow(clippy::too_many_arguments)]
fn run_subtitles_loop(
    chunk_rx: Receiver<Vec<f32>>,
    stop_flag: &AtomicBool,
    paused_flag: &AtomicBool,
    latest_level_bits: &AtomicU32,
    models: Arc<Models>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    ai: &AiRuntime,
    cpu_threads: usize,
    src_lang_req: &str,
    tgt_lang_req: &str,
    context_phrases: &[String],
    transcript_store: &Mutex<SubtitlesTranscriptSnapshot>,
    on_update: &impl Fn(SubtitlesUpdatePayload),
) -> Result<(), String> {
    let started_at = Instant::now();
    let candidates: Vec<&str> = models.langs();
    if candidates.is_empty() {
        return Err("В загруженной ASR-модели нет поддерживаемых языков.".to_string());
    }

    let req_trimmed = src_lang_req.trim();
    let auto_mode = req_trimmed.is_empty() || req_trimmed.eq_ignore_ascii_case("auto");
    let default_fallback = if candidates.iter().any(|c| c.eq_ignore_ascii_case("en")) {
        "en"
    } else if candidates.iter().any(|c| c.eq_ignore_ascii_case("ru")) {
        "ru"
    } else {
        candidates[0]
    };

    let phrase_refs: Vec<&str> = context_phrases
        .iter()
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .collect();

    let make_session = |chosen_lang: &str| -> Result<Session<'_>, String> {
        let clock_origin = started_at;
        let opts = Options {
            clock: Some(Box::new(move || clock_origin.elapsed().as_secs_f64())),
            decode_rtf: 0.1,
            beam: 2,
            low_cpu: false,
            eou_pause_ms: SUBTITLES_EOU_PAUSE_MS,
            auto_period_on_pause: true,
        };
        let mut s = Session::new(&models, chosen_lang, opts)?;
        if !phrase_refs.is_empty() {
            s.set_context_phrases(&phrase_refs, 0.0);
        }
        Ok(s)
    };

    let mut detected_lang = String::new();
    let mut session: Option<Session<'_>> = if auto_mode {
        None
    } else {
        let chosen = pick_candidate_lang(&candidates, req_trimmed, default_fallback);
        let s = make_session(&chosen)?;
        detected_lang = s.lang().to_string();
        Some(s)
    };

    let ctrl_mask = build_ctrl_mask(tgt_lang_req, "neutral", "none", "none", false);
    let tgt_base = base_lang_code(tgt_lang_req).to_ascii_lowercase();
    let cached_translator: Mutex<Option<(String, Arc<tinytranslate::Translator>)>> =
        Mutex::new(None);

    let translate_sentence = |sentence: &str, cur_src_lang: &str| -> String {
        let trimmed = sentence.trim();
        if trimmed.is_empty() || tgt_base.is_empty() {
            return String::new();
        }
        let src_base = base_lang_code(cur_src_lang).to_ascii_lowercase();
        if src_base.is_empty() {
            return String::new();
        }
        if src_base == tgt_base && ctrl_mask == 0 {
            return trimmed.to_string();
        }

        let tr_arc = {
            let mut slot = match cached_translator.lock() {
                Ok(g) => g,
                Err(_) => return String::new(),
            };
            if let Some((ref cached_src, ref tr)) = *slot {
                if cached_src == &src_base {
                    Some(Arc::clone(tr))
                } else {
                    None
                }
            } else {
                None
            }
            .or_else(|| {
                let loaded = ai
                    .get_or_load_translator(&src_base, tgt_lang_req, cpu_threads)
                    .ok()?;
                *slot = Some((src_base.clone(), Arc::clone(&loaded)));
                Some(loaded)
            })
        };

        let Some(tr) = tr_arc else {
            return String::new();
        };
        let opt = tinytranslate::TranslateOptions {
            is_html: false,
            beam: SUBTITLES_TRANSLATE_BEAM,
            length_penalty: tinytranslate::DEFAULT_LENGTH_PENALTY,
            max_tokens_per_chunk: 0,
            ctrl_mask,
        };
        tr.translate_with_options(trimmed, opt).trim().to_string()
    };

    let mut committed_sentences: Vec<String> = Vec::new();
    let mut translated_sentences: Vec<String> = Vec::new();
    let mut partial_words: Vec<Word> = Vec::new();
    let mut lid_buf: Vec<f32> = Vec::new();
    let mut next_lid_check = AUTO_LID_SPEECH_SAMPLES;
    let mut audio_recently_active = false;
    let mut silence_ticks_injected: usize = 0;

    let emit_current = |committed_sents: &[String],
                        translated_sents: &[String],
                        partial: &[Word],
                        lang: &str,
                        level: f32| {
        let rolling_src = build_rolling_display(committed_sents, ROLLING_MAX_SENTENCES, ROLLING_MAX_CHARS);
        let rolling_tr =
            build_rolling_display(translated_sents, ROLLING_MAX_SENTENCES, ROLLING_MAX_CHARS);
        let partial_str = join_words(partial);

        on_update(SubtitlesUpdatePayload {
            committed_source: rolling_src,
            partial_source: partial_str,
            translated: rolling_tr,
            detected_lang: (!lang.is_empty()).then(|| lang.to_string()),
            audio_level: level,
            elapsed_ms: started_at.elapsed().as_millis() as u64,
        });
    };

    let mut process_events = |events: Vec<Event>, lang: &str, level: f32| {
        let mut changed = false;
        for ev in events {
            match ev {
                Event::Commit(ws) => {
                    let seg = join_words(&ws);
                    let clean = seg.trim();
                    if !clean.is_empty() {
                        let tr_seg = translate_sentence(clean, lang);
                        committed_sentences.push(clean.to_string());
                        translated_sentences.push(tr_seg);
                    }
                    partial_words.clear();
                    changed = true;
                }
                Event::Replace(ws) => {
                    let full = join_words(&ws);
                    let rebuilt = split_sentences_for_cache(&full);
                    // Reuse existing translations where sentence text still matches 1:1.
                    let cache: std::collections::HashMap<_, _> = committed_sentences
                        .iter()
                        .zip(&translated_sentences)
                        .collect();
                    let mut new_tr = Vec::with_capacity(rebuilt.len());
                    for s in &rebuilt {
                        if let Some(&existing_tr) = cache.get(s) {
                            new_tr.push(existing_tr.clone());
                            continue;
                        }
                        new_tr.push(translate_sentence(s, lang));
                    }
                    committed_sentences = rebuilt;
                    translated_sentences = new_tr;
                    partial_words.clear();
                    changed = true;
                }
                Event::Partial { open, tail } => {
                    partial_words.clear();
                    partial_words.extend(open);
                    partial_words.extend(tail);
                    changed = true;
                }
                Event::Eou { .. } => {}
            }
        }
        if changed {
            emit_current(
                &committed_sentences,
                &translated_sentences,
                &partial_words,
                lang,
                level,
            );
        }
    };

    let silence_frame = vec![0.0_f32; SYNTHETIC_SILENCE_SAMPLES];

    loop {
        // Capture is stopped first. Drain already accepted audio before finish().
        let stopping = stop_flag.load(Ordering::Acquire);
        let timeout = if stopping {
            Duration::ZERO
        } else {
            Duration::from_millis(POLL_TIMEOUT_MS)
        };
        match chunk_rx.recv_timeout(timeout) {
            Ok(chunk) => {
                if paused_flag.load(Ordering::Acquire) || chunk.is_empty() {
                    continue;
                }

                audio_recently_active = true;
                silence_ticks_injected = 0;
                let cur_level = f32::from_bits(latest_level_bits.load(Ordering::Relaxed));

                if let Some(ref mut sess) = session {
                    let events = sess.push(&chunk);
                    process_events(events, &detected_lang, cur_level);
                } else {
                    lid_buf.extend_from_slice(&chunk);
                    let hit_ceiling = lid_buf.len() >= AUTO_LID_CEILING_SAMPLES;
                    if lid_buf.len() >= next_lid_check || hit_ceiling {
                        next_lid_check = lid_buf.len().saturating_add(AUTO_LID_CHECK_STEP_SAMPLES);
                        let enough_speech = lid.as_deref()
                            .and_then(|m| m.speech_ranges(&lid_buf))
                            .is_some_and(|ranges| {
                                ranges.iter().map(|(start, end)| end - start).sum::<usize>()
                                    >= AUTO_LID_SPEECH_SAMPLES
                            });
                        if enough_speech || hit_ceiling || lid.is_none() {
                            // TinyLID applies VAD internally. Preserve the original timing.
                            let chosen = resolve_auto_language(
                                lid.as_deref(),
                                &lid_buf,
                                &candidates,
                                default_fallback,
                            );
                            let mut sess = make_session(&chosen)?;
                            detected_lang = sess.lang().to_string();
                            let events = sess.push(&lid_buf);
                            lid_buf.clear();
                            process_events(events, &detected_lang, cur_level);
                            session = Some(sess);
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) if stopping => break,
            Err(RecvTimeoutError::Timeout) => {
                if paused_flag.load(Ordering::Acquire) {
                    continue;
                }
                latest_level_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);

                // WASAPI Loopback stops emitting callbacks when desktop audio pauses.
                // Feed up to ~2.5s of quiet frames so VAD/EOU immediately commits the open utterance!
                if audio_recently_active && silence_ticks_injected < MAX_SYNTHETIC_SILENCE_TICKS {
                    silence_ticks_injected += 1;
                    if session.is_none() && !lid_buf.is_empty() && silence_ticks_injected >= 4 {
                        let chosen = resolve_auto_language(
                            lid.as_deref(),
                            &lid_buf,
                            &candidates,
                            default_fallback,
                        );
                        let mut sess = make_session(&chosen)?;
                        detected_lang = sess.lang().to_string();
                        let events = sess.push(&lid_buf);
                        lid_buf.clear();
                        process_events(events, &detected_lang, 0.0);
                        session = Some(sess);
                    }

                    if let Some(ref mut sess) = session {
                        let events = sess.push(&silence_frame);
                        process_events(events, &detected_lang, 0.0);
                    }

                    if silence_ticks_injected >= MAX_SYNTHETIC_SILENCE_TICKS {
                        audio_recently_active = false;
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                break;
            }
        }
    }

    if session.is_none() && !lid_buf.is_empty() {
        let chosen =
            resolve_auto_language(lid.as_deref(), &lid_buf, &candidates, default_fallback);
        let mut sess = make_session(&chosen)?;
        detected_lang = sess.lang().to_string();
        let events = sess.push(&lid_buf);
        lid_buf.clear();
        process_events(events, &detected_lang, 0.0);
        session = Some(sess);
    }

    if let Some(mut sess) = session {
        let events = sess.finish();
        process_events(events, &detected_lang, 0.0);
        if !partial_words.is_empty() {
            partial_words.clear();
            emit_current(
                &committed_sentences,
                &translated_sentences,
                &partial_words,
                &detected_lang,
                0.0,
            );
        }
    }

    // Only stop() consumes this snapshot. Avoid rebuilding the whole transcript
    // for every partial update during long sessions.
    if let Ok(mut snap) = transcript_store.lock() {
        snap.full_source = committed_sentences.join(" ");
        translated_sentences.retain(|s| !s.is_empty());
        snap.full_translated = translated_sentences.join(" ");
        snap.detected_lang = (!detected_lang.is_empty()).then_some(detected_lang);
    }

    Ok(())
}

fn pick_candidate_lang(candidates: &[&str], requested: &str, fallback: &str) -> String {
    let req = requested.trim();
    if let Some(exact) = candidates.iter().find(|c| c.eq_ignore_ascii_case(req)) {
        return (*exact).to_string();
    }
    let req_base = base_lang_code(req);
    if !req_base.is_empty() {
        if let Some(by_base) = candidates
            .iter()
            .find(|c| base_lang_code(c).eq_ignore_ascii_case(req_base))
        {
            return (*by_base).to_string();
        }
    }
    candidates
        .iter()
        .find(|c| c.eq_ignore_ascii_case(fallback))
        .copied()
        .or_else(|| candidates.first().copied())
        .unwrap_or(fallback)
        .to_string()
}

/// Formats the last `max_sentences` committed utterances (bounded to ~`max_chars` characters)
/// so the floating live-subtitle bar stays crisp and readable without overflowing vertically.
pub fn build_rolling_display(
    sentences: &[String],
    max_sentences: usize,
    max_chars: usize,
) -> String {
    if sentences.is_empty() || max_sentences == 0 || max_chars == 0 {
        return String::new();
    }

    let mut picked: Vec<&str> = Vec::with_capacity(max_sentences);
    let mut char_total = 0usize;

    for sent in sentences.iter().rev() {
        let trimmed = sent.trim();
        if trimmed.is_empty() {
            continue;
        }
        let len = trimmed.chars().count();
        let sep_cost = usize::from(!picked.is_empty());
        if !picked.is_empty()
            && (picked.len() >= max_sentences || char_total + sep_cost + len > max_chars)
        {
            break;
        }
        picked.push(trimmed);
        char_total += sep_cost + len;
        if picked.len() >= max_sentences {
            break;
        }
    }

    picked.reverse();
    let joined = picked.join(" ");
    if joined.chars().count() <= max_chars {
        joined
    } else {
        // Single very long sentence: keep its trailing `max_chars` characters on a word boundary.
        tail_chars_word_aligned(&joined, max_chars)
    }
}

fn tail_chars_word_aligned(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_string();
    }
    let slice = &chars[chars.len() - max_chars..];
    let raw: String = slice.iter().collect();
    if let Some(space_idx) = raw.find(' ') {
        let trimmed = raw[space_idx + 1..].trim_start();
        if !trimmed.is_empty() {
            return format!("…{trimmed}");
        }
    }
    format!("…{raw}")
}

fn split_sentences_for_cache(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for token in text.split_whitespace() {
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(token);
        if token.ends_with(['.', '!', '?', '…']) {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_display_keeps_recent_sentences_within_char_budget() {
        let sents = vec![
            "Первое предложение давно прошло.".to_string(),
            "Второе предложение всё ещё видно.".to_string(),
            "Третье предложение только что прозвучало.".to_string(),
            "Четвёртое свежее!".to_string(),
        ];
        let rolling = build_rolling_display(&sents, 3, 260);
        assert!(!rolling.contains("Первое"));
        assert!(rolling.contains("Второе"));
        assert!(rolling.contains("Третье"));
        assert!(rolling.contains("Четвёртое свежее!"));
    }

    #[test]
    fn rolling_display_truncates_extra_long_single_sentence_cleanly() {
        let long = vec![
            "Это очень длинная непрерывная реплика спикера без единой точки которая заведомо превышает лимит символов плавающей панели субтитров".to_string(),
        ];
        let rolling = build_rolling_display(&long, 3, 60);
        assert!(rolling.starts_with('…'), "rolling={rolling}");
        assert!(rolling.chars().count() <= 61);
        assert!(rolling.contains("субтитров"));
    }

    #[test]
    fn split_sentences_for_cache_preserves_punctuation_boundaries() {
        let parts =
            split_sentences_for_cache("Hello world! How are you today? Streaming works");
        assert_eq!(
            parts,
            vec![
                "Hello world!".to_string(),
                "How are you today?".to_string(),
                "Streaming works".to_string(),
            ]
        );
    }

    #[test]
    fn pick_candidate_lang_matches_regional_base_and_fallback() {
        let candidates = ["en", "ru", "uk"];
        assert_eq!(pick_candidate_lang(&candidates, "en-US", "ru"), "en");
        assert_eq!(pick_candidate_lang(&candidates, "RU", "en"), "ru");
        assert_eq!(pick_candidate_lang(&candidates, "ja", "en"), "en");
    }
}
