//! Live streaming ASR, personal vocabulary context biasing, language identification,
//! and prompt preset formatting built on `tinyasr`.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tinyasr::{Event, Models, Options, Session, Word};

const SAMPLE_RATE_U64: u64 = tinyasr::SAMPLE_RATE as u64;
const AUTO_LID_MIN_SPEECH_SAMPLES: usize = 19_200; // ~1.2 s of VAD-confirmed speech at 16 kHz
const AUTO_LID_MAX_BUFFER_SAMPLES: usize = 80_000; // 5.0 s ceiling before forcing fallback
const AUTO_LID_CHECK_STEP_SAMPLES: usize = 5_600; // check VAD ~every 0.35 s
const AUTO_LID_MIN_CONFIDENCE: f32 = 0.75; // require high confidence before leaving fallback language
const RECV_POLL_MS: u64 = 50;
const MAX_CONTEXT_PHRASES: usize = 256;

/// Incremental transcript snapshot emitted during live recording.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptUpdate {
    pub committed: String,
    pub partial: String,
    pub detected_lang: Option<String>,
}

/// Final output returned when a live ASR worker finishes.
#[derive(Debug, Clone)]
pub struct LiveAsrResult {
    pub text: String,
    pub detected_lang: String,
    pub duration_ms: u64,
}

/// Sanitizes user-provided vocabulary terms (trims whitespace, deduplicates case-insensitively, caps at 256).
pub fn sanitize_context_phrases(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_lower = Vec::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 80 {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if seen_lower.contains(&lower) {
            continue;
        }
        seen_lower.push(lower);
        out.push(trimmed.to_string());
        if out.len() >= MAX_CONTEXT_PHRASES {
            break;
        }
    }
    out
}

/// Joins recognized words into text while respecting `Word::join` and `\n` line/paragraph breaks.
pub fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        if w.text.chars().all(|c| c == '\n') {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push_str(&w.text);
            continue;
        }
        let leading_newlines: String = w.text.chars().take_while(|&c| c == '\n').collect();
        let rest = w.text[leading_newlines.len()..].trim();
        if !leading_newlines.is_empty() {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push_str(&leading_newlines);
        }
        if rest.is_empty() {
            continue;
        }
        if !out.is_empty() && !w.join && !out.ends_with(char::is_whitespace) {
            out.push(' ');
        }
        out.push_str(rest);
    }
    out
}

/// Applies a prompt formatting preset (`"raw"` / `None`, `"agent"`, or `"short"`),
/// matching `src/lib/promptPresets.ts` 1-to-1.
pub fn format_prompt_preset(text: &str, preset: Option<&str>) -> String {
    let mode = preset.unwrap_or("raw").trim().to_ascii_lowercase();
    match mode.as_str() {
        "" | "raw" => text.trim().to_string(),
        "agent" => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            if is_predominantly_latin(trimmed) {
                format!(
                    "Task:\n{trimmed}\n\nConstraints:\n- Keep changes minimal and accurate.\n- Verify the result before finishing."
                )
            } else {
                format!(
                    "Задача:\n{trimmed}\n\nОграничения:\n- Вноси минимальные и точные изменения.\n- Проверь результат перед завершением."
                )
            }
        }
        "short" => condense_short(text),
        _ => text.trim().to_string(),
    }
}

pub fn is_predominantly_latin(text: &str) -> bool {
    let mut latin = 0usize;
    let mut cyrillic = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_alphabetic() {
            latin += 1;
        } else if ('\u{0400}'..='\u{052F}').contains(&ch) {
            cyrillic += 1;
        }
    }
    latin > cyrillic
}

fn condense_short(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let mut out_words: Vec<String> = Vec::new();
    let mut stripped_leading = false;
    let mut i = 0;

    while i < tokens.len() {
        let cur_bare = strip_edge_punct(tokens[i]).to_lowercase();

        // Check 3-word filler ("на самом деле")
        if i + 2 < tokens.len() {
            let n1 = strip_edge_punct(tokens[i + 1]).to_lowercase();
            let n2 = strip_edge_punct(tokens[i + 2]).to_lowercase();
            if cur_bare == "на" && n1 == "самом" && n2 == "деле" {
                preserve_trailing_sentence_punct(tokens[i + 2], &mut out_words);
                if out_words.is_empty() {
                    stripped_leading = true;
                }
                i += 3;
                continue;
            }
        }

        // Check 2-word filler phrases
        if i + 1 < tokens.len() {
            let next_bare = strip_edge_punct(tokens[i + 1]).to_lowercase();
            let bigram = format!("{cur_bare} {next_bare}");
            if matches!(
                bigram.as_str(),
                "как бы"
                    | "в общем"
                    | "в принципе"
                    | "так сказать"
                    | "то есть"
                    | "you know"
                    | "i mean"
                    | "kind of"
                    | "sort of"
            ) {
                preserve_trailing_sentence_punct(tokens[i + 1], &mut out_words);
                if out_words.is_empty() {
                    stripped_leading = true;
                }
                i += 2;
                continue;
            }
        }

        // Single-word fillers (RU / EN)
        if matches!(
            cur_bare.as_str(),
            "ну"
                | "короче"
                | "типа"
                | "значит"
                | "собственно"
                | "слушай"
                | "слушайте"
                | "вот"
                | "эм"
                | "ээ"
                | "эээ"
                | "э"
                | "э-э"
                | "мм"
                | "хм"
                | "аа"
                | "ааа"
                | "uh"
                | "um"
                | "erm"
                | "er"
                | "hmm"
                | "basically"
                | "literally"
        ) {
            preserve_trailing_sentence_punct(tokens[i], &mut out_words);
            if out_words.is_empty() {
                stripped_leading = true;
            }
            i += 1;
            continue;
        }

        let cleaned = tokens[i]
            .trim_start_matches(|c: char| matches!(c, ',' | ';'))
            .to_string();
        if !cleaned.is_empty() {
            out_words.push(cleaned);
        }
        i += 1;
    }

    let mut joined = out_words
        .join(" ")
        .trim_matches(|c: char| matches!(c, ',' | ';' | ' '))
        .to_string();

    // If original text started with uppercase or we stripped a leading capitalized filler, capitalize first char
    let orig_started_upper = trimmed
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase);

    if (stripped_leading && orig_started_upper) && !joined.is_empty() {
        let mut chars = joined.chars();
        if let Some(first) = chars.next() {
            if first.is_lowercase() {
                let upper: String = first.to_uppercase().collect();
                joined = format!("{upper}{}", chars.as_str());
            }
        }
    }

    joined
}

fn preserve_trailing_sentence_punct(token: &str, out_words: &mut [String]) {
    let trail: String = token
        .chars()
        .rev()
        .take_while(|c| matches!(c, '.' | '!' | '?' | '…'))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if !trail.is_empty() {
        if let Some(last) = out_words.last_mut() {
            while last.ends_with(',') || last.ends_with(';') {
                last.pop();
            }
            if !last.ends_with(['.', '!', '?', '…']) {
                last.push_str(&trail);
            }
        }
    }
}

fn strip_edge_punct(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric() && c != '-')
}

/// Loads a `tinyasr` recognizer pack, Silero VAD, and optional `tinypar` formatter.
pub fn load_asr_models(
    asr_path: &Path,
    vad_path: &Path,
    para_path: Option<&Path>,
    threads: usize,
) -> Result<Models, String> {
    let mut models = Models::load_file(asr_path, vad_path)
        .map_err(|e| format!("Не удалось загрузить ASR-модель {}: {e}", asr_path.display()))?;

    if let Some(p) = para_path {
        if p.is_file() {
            models
                .set_para_file(Some(p))
                .map_err(|e| format!("Не удалось загрузить tinypar {}: {e}", p.display()))?;
        }
    }

    models.set_threads(threads.max(1));
    Ok(models)
}

/// Loads `tinylid` spoken language identifier and attaches Silero VAD bytes.
pub fn load_lid_model(
    lid_path: &Path,
    vad_path: &Path,
    threads: usize,
) -> Result<tinyasr::lid::Model, String> {
    let mut lid = tinyasr::lid::Model::from_file(lid_path)
        .map_err(|e| format!("Не удалось загрузить tinylid {}: {e}", lid_path.display()))?;

    let vad_bytes = fs::read(vad_path)
        .map_err(|e| format!("Не удалось прочитать VAD {}: {e}", vad_path.display()))?;
    lid.set_vad(&vad_bytes)
        .map_err(|e| format!("Не удалось подключить VAD к tinylid: {e}"))?;

    lid.set_threads(threads.max(1));
    Ok(lid)
}

/// Selects a detected language only if it matches fallback or clears `min_confidence`.
pub fn choose_by_confidence(
    detected: Option<(String, f32)>,
    safe_fallback: &str,
    min_confidence: f32,
) -> String {
    match detected {
        Some((lang, prob)) if lang.eq_ignore_ascii_case(safe_fallback) || prob >= min_confidence => {
            lang
        }
        _ => safe_fallback.to_string(),
    }
}

/// Detects the spoken language among `candidates` using `lid`, requiring high confidence
/// before switching away from `fallback`.
pub fn resolve_auto_language(
    lid: Option<&tinyasr::lid::Model>,
    buf_16k: &[f32],
    candidates: &[&str],
    fallback: &str,
) -> String {
    let safe_fallback = pick_fallback_lang(candidates, fallback);
    if candidates.is_empty() || buf_16k.is_empty() {
        return safe_fallback;
    }

    if let Some(model) = lid {
        return choose_by_confidence(
            model.detect(buf_16k, candidates),
            &safe_fallback,
            AUTO_LID_MIN_CONFIDENCE,
        );
    }

    safe_fallback
}

pub fn pick_fallback_lang(candidates: &[&str], fallback: &str) -> String {
    let fb = fallback.trim();
    if let Some(exact) = candidates.iter().find(|c| c.eq_ignore_ascii_case(fb)) {
        return (*exact).to_string();
    }
    let fb_base = fb.split(['-', '_']).next().unwrap_or(fb);
    if !fb_base.is_empty() {
        if let Some(by_base) = candidates.iter().find(|c| {
            c.split(['-', '_'])
                .next()
                .is_some_and(|b| b.eq_ignore_ascii_case(fb_base))
        }) {
            return (*by_base).to_string();
        }
    }
    candidates
        .first()
        .map(|s| (*s).to_string())
        .unwrap_or_else(|| fb.to_string())
}

fn apply_events(
    events: Vec<Event>,
    committed: &mut Vec<Word>,
    partial: &mut Vec<Word>,
) -> bool {
    let mut changed = false;
    for ev in events {
        match ev {
            Event::Commit(ws) => {
                committed.extend(ws);
                partial.clear();
                changed = true;
            }
            Event::Replace(ws) => {
                *committed = ws;
                partial.clear();
                changed = true;
            }
            Event::Partial { open, tail } => {
                partial.clear();
                partial.extend(open);
                partial.extend(tail);
                changed = true;
            }
            Event::Eou { .. } => {}
        }
    }
    changed
}

/// Backward-compatible wrapper calling [`run_live_asr_worker_with_context`] without custom phrases.
pub fn run_live_asr_worker(
    models: Arc<Models>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    lang_request: String,
    pause_ms: u32,
    auto_period_on_pause: bool,
    audio_rx: Receiver<Vec<f32>>,
    stop_flag: Arc<AtomicBool>,
    on_update: impl Fn(TranscriptUpdate) + Send + 'static,
) -> Result<LiveAsrResult, String> {
    run_live_asr_worker_with_context(
        models,
        lid,
        lang_request,
        pause_ms,
        auto_period_on_pause,
        Vec::new(),
        audio_rx,
        stop_flag,
        on_update,
    )
}

/// Runs a blocking live ASR recognition loop with optional context-biasing phrases (`Session::set_context_phrases`).
#[allow(clippy::too_many_arguments)]
pub fn run_live_asr_worker_with_context(
    models: Arc<Models>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    lang_request: String,
    pause_ms: u32,
    auto_period_on_pause: bool,
    context_phrases: Vec<String>,
    audio_rx: Receiver<Vec<f32>>,
    stop_flag: Arc<AtomicBool>,
    on_update: impl Fn(TranscriptUpdate) + Send + 'static,
) -> Result<LiveAsrResult, String> {
    let start = Instant::now();
    let candidates: Vec<&str> = models.langs();
    if candidates.is_empty() {
        return Err("В загруженной ASR-модели нет поддерживаемых языков.".to_string());
    }

    let clean_phrases = sanitize_context_phrases(&context_phrases);
    let phrase_refs: Vec<&str> = clean_phrases.iter().map(String::as_str).collect();

    let req_trimmed = lang_request.trim();
    let auto_mode = req_trimmed.is_empty() || req_trimmed.eq_ignore_ascii_case("auto");
    let default_fallback = if candidates.iter().any(|c| c.eq_ignore_ascii_case("ru")) {
        "ru"
    } else if candidates.iter().any(|c| c.eq_ignore_ascii_case("en")) {
        "en"
    } else {
        candidates[0]
    };

    let make_options = || {
        let clock_origin = start;
        Options {
            clock: Some(Box::new(move || clock_origin.elapsed().as_secs_f64())),
            decode_rtf: 0.1,
            beam: tinyasr::DEFAULT_BEAM,
            low_cpu: false,
            eou_pause_ms: pause_ms,
            auto_period_on_pause,
        }
    };

    let build_session = |lang_code: &str| -> Result<Session<'_>, String> {
        let mut s = Session::new(&models, lang_code, make_options())?;
        if !phrase_refs.is_empty() {
            s.set_context_phrases(&phrase_refs, 0.0);
        }
        Ok(s)
    };

    let mut total_samples: u64 = 0;
    let mut committed_words: Vec<Word> = Vec::new();
    let mut partial_words: Vec<Word> = Vec::new();
    let mut lid_buf: Vec<f32> = Vec::new();
    let mut next_lid_check: usize = AUTO_LID_MIN_SPEECH_SAMPLES;

    let mut detected_lang = String::new();
    let mut session: Option<Session<'_>> = if auto_mode {
        None
    } else {
        let chosen = pick_fallback_lang(&candidates, req_trimmed);
        let s = build_session(&chosen)?;
        detected_lang = s.lang().to_string();
        Some(s)
    };

    let emit = |committed: &[Word], partial: &[Word], lang: &str| {
        on_update(TranscriptUpdate {
            committed: join_words(committed),
            partial: join_words(partial),
            detected_lang: (!lang.is_empty()).then(|| lang.to_string()),
        });
    };

    let mut channel_closed = false;
    loop {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }

        match audio_rx.recv_timeout(Duration::from_millis(RECV_POLL_MS)) {
            Ok(chunk) => {
                if chunk.is_empty() {
                    continue;
                }
                total_samples = total_samples.saturating_add(chunk.len() as u64);

                if let Some(ref mut sess) = session {
                    let events = sess.push(&chunk);
                    if apply_events(events, &mut committed_words, &mut partial_words) {
                        emit(&committed_words, &partial_words, &detected_lang);
                    }
                } else {
                    lid_buf.extend_from_slice(&chunk);
                    let hit_ceiling = lid_buf.len() >= AUTO_LID_MAX_BUFFER_SAMPLES;
                    let should_check = lid_buf.len() >= next_lid_check || hit_ceiling;
                    if should_check {
                        let voiced_opt = lid.as_deref().and_then(|m| m.speech(&lid_buf));
                        let ready_speech = voiced_opt
                            .as_ref()
                            .is_some_and(|v| v.len() >= AUTO_LID_MIN_SPEECH_SAMPLES);
                        if ready_speech || hit_ceiling || lid.is_none() {
                            let detect_slice: &[f32] = voiced_opt
                                .as_deref()
                                .filter(|v| !v.is_empty())
                                .unwrap_or(&lid_buf);
                            let chosen = resolve_auto_language(
                                lid.as_deref(),
                                detect_slice,
                                &candidates,
                                default_fallback,
                            );
                            let mut sess = build_session(&chosen)?;
                            detected_lang = sess.lang().to_string();
                            let events = sess.push(&lid_buf);
                            lid_buf.clear();
                            let changed =
                                apply_events(events, &mut committed_words, &mut partial_words);
                            if changed {
                                emit(&committed_words, &partial_words, &detected_lang);
                            } else {
                                on_update(TranscriptUpdate {
                                    committed: String::new(),
                                    partial: String::new(),
                                    detected_lang: Some(detected_lang.clone()),
                                });
                            }
                            session = Some(sess);
                        } else {
                            next_lid_check = lid_buf.len().saturating_add(AUTO_LID_CHECK_STEP_SAMPLES);
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                channel_closed = true;
                break;
            }
        }
    }

    // Drain any chunks queued just before stop_flag fired.
    if !channel_closed {
        while let Ok(chunk) = audio_rx.try_recv() {
            if chunk.is_empty() {
                continue;
            }
            total_samples = total_samples.saturating_add(chunk.len() as u64);
            if let Some(ref mut sess) = session {
                let events = sess.push(&chunk);
                if apply_events(events, &mut committed_words, &mut partial_words) {
                    emit(&committed_words, &partial_words, &detected_lang);
                }
            } else {
                lid_buf.extend_from_slice(&chunk);
            }
        }
    }

    // Short utterance in auto mode: resolve language on whatever audio we received.
    if session.is_none() && !lid_buf.is_empty() {
        let chosen = resolve_auto_language(
            lid.as_deref(),
            &lid_buf,
            &candidates,
            default_fallback,
        );
        let mut sess = build_session(&chosen)?;
        detected_lang = sess.lang().to_string();
        let events = sess.push(&lid_buf);
        lid_buf.clear();
        apply_events(events, &mut committed_words, &mut partial_words);
        session = Some(sess);
    }

    if let Some(mut sess) = session {
        let events = sess.finish();
        apply_events(events, &mut committed_words, &mut partial_words);
        partial_words.clear();
    } else {
        detected_lang = pick_fallback_lang(&candidates, default_fallback);
    }

    let final_text = join_words(&committed_words);
    on_update(TranscriptUpdate {
        committed: final_text.clone(),
        partial: String::new(),
        detected_lang: Some(detected_lang.clone()),
    });

    let duration_ms = total_samples.saturating_mul(1000) / SAMPLE_RATE_U64;
    Ok(LiveAsrResult {
        text: final_text,
        detected_lang,
        duration_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, join: bool) -> Word {
        Word {
            text: text.to_string(),
            start: 0.0,
            end: 0.2,
            join,
        }
    }

    #[test]
    fn join_words_respects_join_flag_and_paragraphs() {
        let words = vec![
            word("Привет,", false),
            word("мир", false),
            word("!", true),
            word("\n\nНовая", false),
            word("строка.", false),
        ];
        assert_eq!(join_words(&words), "Привет, мир!\n\nНовая строка.");

        let cjk = vec![word("你", false), word("好", true), word("世界", true)];
        assert_eq!(join_words(&cjk), "你好世界");

        assert_eq!(join_words(&[]), "");
    }

    #[test]
    fn sanitize_context_phrases_deduplicates_and_trims() {
        let raw = vec![
            "  Tauri  ".to_string(),
            "tauri".to_string(),
            "".to_string(),
            "Playwright".to_string(),
        ];
        assert_eq!(
            sanitize_context_phrases(&raw),
            vec!["Tauri".to_string(), "Playwright".to_string()]
        );
    }

    #[test]
    fn format_prompt_preset_handles_all_modes_and_capitalization() {
        let src = "исправь баг с фокусом окна";
        assert_eq!(format_prompt_preset(src, None), src);
        assert_eq!(format_prompt_preset(src, Some("raw")), src);

        let ru_agent = format_prompt_preset(src, Some("agent"));
        assert!(ru_agent.contains("Задача:"));
        assert!(ru_agent.contains(src));

        let en_agent = format_prompt_preset("fix the window focus bug", Some("agent"));
        assert!(en_agent.contains("Task:"));
        assert!(en_agent.contains("fix the window focus bug"));

        let noisy_ru = "Ну,  короче,  исправь  типа  баг как бы быстро, пожалуйста.";
        assert_eq!(
            format_prompt_preset(noisy_ru, Some("short")),
            "Исправь баг быстро, пожалуйста."
        );

        let trailing_filler = "Сделай сборку, ну.";
        assert_eq!(
            format_prompt_preset(trailing_filler, Some("short")),
            "Сделай сборку."
        );

        let noisy_en = "um  uh  fix  you know  the  build  please";
        assert_eq!(format_prompt_preset(noisy_en, Some("short")), "fix the build please");
    }

    #[test]
    fn resolve_auto_language_falls_back_safely() {
        let candidates = ["en", "ru", "uk"];
        assert_eq!(resolve_auto_language(None, &[], &candidates, "ru"), "ru");
        assert_eq!(
            choose_by_confidence(Some(("en".to_string(), 0.52)), "ru", AUTO_LID_MIN_CONFIDENCE),
            "ru"
        );
        assert_eq!(
            choose_by_confidence(Some(("en".to_string(), 0.89)), "ru", AUTO_LID_MIN_CONFIDENCE),
            "en"
        );
        assert_eq!(
            choose_by_confidence(Some(("ru".to_string(), 0.30)), "ru", AUTO_LID_MIN_CONFIDENCE),
            "ru"
        );
        assert_eq!(resolve_auto_language(None, &[0.0; 160], &candidates, "de"), "en");
        assert_eq!(resolve_auto_language(None, &[0.0; 160], &candidates, "uk-UA"), "uk");
    }
}
