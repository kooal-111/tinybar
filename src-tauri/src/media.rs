//! Offline audio & video file decoding (`symphonia` 0.6 + `symphonia-opus` 0.1 + optional `ffmpeg` fallback)
//! and constant-memory chunked `tinyasr::Transcription` pipeline.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia_opus::OpusDecoder;
use tinyasr::{Models, Transcription, Word};
use tracing::{info, warn};

use crate::asr::{
    join_words, pick_fallback_lang, resolve_auto_language, sanitize_context_phrases,
};
use crate::audio::{downmix_to_mono_f32, DcBlocker, SincResampler, TARGET_SAMPLE_RATE};

const LID_OPENING_SAMPLES: usize = 64_000; // 4.0 s opening window for Auto-LID
const TRANSCRIPTION_PUSH_CHUNK: usize = 32_000; // 2.0 s per push into tinyasr::Transcription
const MAX_MEDIA_SAMPLES_16K: usize = 16_000 * 60 * 180; // 3 hours safety cap at 16 kHz
const TOO_LONG: &str = "Аудиофайл превышает максимальную длительность (3 часа).";
const CANCELLED: &str = "Расшифровка файла отменена.";

/// Timestamped sentence/segment emitted by file transcription.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Complete file transcription & optional translation result returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTranscriptionResult {
    pub file_name: String,
    pub file_path: String,
    pub duration_ms: u64,
    pub processing_ms: u64,
    pub speedup_x: f64,
    pub detected_lang: String,
    pub full_text: String,
    pub translated_text: Option<String>,
    pub segments: Vec<TranscriptSegment>,
    pub decoder_used: String,
}

/// Progress event emitted during media decoding, speech recognition, and optional translation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaProgressPayload {
    pub job_id: String,
    pub file_name: String,
    pub stage: String,
    pub percent: f64,
    pub segments_count: usize,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

/// Decodes an audio or video file into mono `16_000 Hz` `f32` PCM samples using pure-Rust
/// `symphonia` + `symphonia-opus` first, falling back to system `ffmpeg` if installed.
pub fn decode_media_to_16k_mono(
    path: &Path,
    cancel_flag: &AtomicBool,
    on_progress: impl Fn(f64),
) -> Result<(Vec<f32>, String), String> {
    if !path.is_file() {
        return Err(format!("Файл не найден: {}", path.display()));
    }

    if cancel_flag.load(Ordering::Acquire) {
        return Err(CANCELLED.to_string());
    }
    match decode_with_symphonia(path, cancel_flag, &on_progress) {
        Ok((samples, codec_label)) if !samples.is_empty() => Ok((samples, codec_label)),
        Ok(_) => {
            info!(path = %path.display(), "symphonia yielded 0 samples; trying ffmpeg fallback");
            decode_with_ffmpeg(path, cancel_flag, &on_progress)
        }
        Err(sym_err) => {
            if sym_err == CANCELLED || sym_err == TOO_LONG {
                return Err(sym_err);
            }
            info!(path = %path.display(), error = %sym_err, "symphonia decode unsupported; trying ffmpeg fallback");
            match decode_with_ffmpeg(path, cancel_flag, &on_progress) {
                Ok(ok) => Ok(ok),
                Err(ff_err) => {
                    if ff_err == CANCELLED || ff_err == TOO_LONG {
                        return Err(ff_err);
                    }
                    Err(format!(
                        "Не удалось декодировать медиафайл ({sym_err}; резервный декодер ffmpeg: {ff_err})."
                    ))
                }
            }
        }
    }
}

fn decode_with_symphonia(
    path: &Path,
    cancel_flag: &AtomicBool,
    on_progress: &impl Fn(f64),
) -> Result<(Vec<f32>, String), String> {
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);

    let file = File::open(path).map_err(|e| format!("ошибка чтения файла: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("неподдерживаемый контейнер: {e}"))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "в файле не найдена аудиодорожка".to_string())?;

    let track_id = track.id;
    let total_frames_est = track.num_frames;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| "отсутствуют параметры аудиокодека".to_string())?
        .clone();

    let mut decoder = codecs
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|e| format!("кодек не поддерживается встроенным декодером: {e}"))?;

    let mut resampler: Option<(u32, SincResampler)> = None;
    let mut dc_blocker = DcBlocker::new();
    let mut interleaved_buf: Vec<f32> = Vec::new();
    let mut out_16k: Vec<f32> = Vec::new();
    let mut frames_decoded: u64 = 0;
    let mut packets_count: u64 = 0;

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_string());
        }

        let packet = match format.next_packet() {
            Ok(Some(pkt)) => pkt,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref io_err))
                if io_err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(format!("ошибка чтения аудиопотока: {err}")),
        };

        if packet.track_id != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(SymphoniaError::DecodeError(msg)) => {
                warn!("skipping corrupted audio frame: {msg}");
                continue;
            }
            Err(SymphoniaError::IoError(ref io_err))
                if io_err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => return Err(format!("ошибка декодирования аудиопотока: {err}")),
        };

        let frames = decoded.frames();
        let channels = decoded.num_planes();
        let rate = decoded.spec().rate();
        if frames == 0 || channels == 0 || rate == 0 {
            continue;
        }

        frames_decoded = frames_decoded.saturating_add(frames as u64);
        packets_count += 1;

        interleaved_buf.clear();
        decoded.copy_to_vec_interleaved::<f32>(&mut interleaved_buf);
        let mono = downmix_to_mono_f32(&interleaved_buf, channels, |s| {
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });

        let need_new = resampler.as_ref().is_none_or(|(r, _)| *r != rate);
        if need_new {
            if let Some((_, previous)) = resampler.take() {
                let mut tail = previous.finish();
                dc_blocker.process_in_place(&mut tail);
                append_pcm(&mut out_16k, &tail)?;
            }
            resampler = Some((rate, SincResampler::new(rate, TARGET_SAMPLE_RATE)));
        }
        if let Some((_, ref mut rs)) = resampler {
            let mut chunk_16k = rs.process(&mono);
            dc_blocker.process_in_place(&mut chunk_16k);
            append_pcm(&mut out_16k, &chunk_16k)?;
        }

        if packets_count % 64 == 0 {
            if let Some(tot) = total_frames_est.filter(|&t| t > 0) {
                let pct = ((frames_decoded as f64 / tot as f64) * 100.0).clamp(0.0, 99.0);
                on_progress(pct);
            }
        }
    }

    if let Some((_, last)) = resampler {
        let mut tail = last.finish();
        dc_blocker.process_in_place(&mut tail);
        append_pcm(&mut out_16k, &tail)?;
    }
    on_progress(100.0);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let label = if matches!(ext.as_str(), "ogg" | "oga" | "opus" | "webm") {
        "Symphonia + Opus (Rust)".to_string()
    } else {
        "Symphonia (Rust)".to_string()
    };

    Ok((out_16k, label))
}

fn append_pcm(out: &mut Vec<f32>, chunk: &[f32]) -> Result<(), String> {
    if chunk.len() > MAX_MEDIA_SAMPLES_16K.saturating_sub(out.len()) {
        return Err(TOO_LONG.to_string());
    }
    out.extend_from_slice(chunk);
    Ok(())
}

fn decode_with_ffmpeg(
    path: &Path,
    cancel_flag: &AtomicBool,
    on_progress: &impl Fn(f64),
) -> Result<(Vec<f32>, String), String> {
    if cancel_flag.load(Ordering::Acquire) {
        return Err(CANCELLED.to_string());
    }
    // Finder launches usually lack Homebrew's bin directory in PATH.
    #[cfg(target_os = "macos")]
    let ffmpeg = ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .unwrap_or("ffmpeg");
    #[cfg(not(target_os = "macos"))]
    let ffmpeg = "ffmpeg";
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(path)
    .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1"])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                "Установите FFmpeg и добавьте его в PATH или откройте файл WAV.".to_string()
            }
            std::io::ErrorKind::PermissionDenied => {
                "Система запретила запуск FFmpeg. Проверьте права на выполнение.".to_string()
            }
            _ => format!("Не удалось запустить FFmpeg: {err}"),
        })?;

    // A stalled decoder can block read() indefinitely. Keep cancellation and
    // process ownership on this thread, even while the PCM reader is blocked.
    let result = std::thread::scope(|scope| {
        let result = (|| -> Result<Vec<f32>, String> {
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| "не удалось открыть поток stdout ffmpeg".to_string())?;
            let reader = std::thread::Builder::new()
                .name("tinybar-ffmpeg-reader".to_string())
                .spawn_scoped(scope, move || read_pcm(stdout, cancel_flag))
                .map_err(|e| format!("ошибка запуска чтения ffmpeg: {e}"))?;
            let poll = std::time::Duration::from_millis(50);
            while !reader.is_finished() {
                if cancel_flag.load(Ordering::Acquire) {
                    return Err(CANCELLED.to_string());
                }
                std::thread::sleep(poll);
            }
            let samples = reader
                .join()
                .map_err(|_| "сбой чтения ffmpeg".to_string())??;
            loop {
                if cancel_flag.load(Ordering::Acquire) {
                    return Err(CANCELLED.to_string());
                }
                if let Some(status) = child
                    .try_wait()
                    .map_err(|e| format!("ошибка завершения ffmpeg: {e}"))?
                {
                    if !status.success() || samples.is_empty() {
                        return Err("ffmpeg завершился с ошибкой при чтении файла".to_string());
                    }
                    return Ok(samples);
                }
                std::thread::sleep(poll);
            }
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    })?;
    on_progress(100.0);
    Ok((result, "FFmpeg (16 kHz PCM)".to_string()))
}

fn read_pcm(mut stdout: impl Read, cancel_flag: &AtomicBool) -> Result<Vec<f32>, String> {
    let mut out_16k: Vec<f32> = Vec::new();
    let mut raw_buf = vec![0u8; 64 * 1024];
    let mut leftover = [0u8; 4];
    let mut leftover_len = 0usize;
    let mut dc_blocker = DcBlocker::new();

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_string());
        }

        let n = stdout
            .read(&mut raw_buf)
            .map_err(|e| format!("ошибка чтения потока ffmpeg: {e}"))?;
        if n == 0 {
            break;
        }

        let mut combined = Vec::with_capacity(leftover_len + n);
        if leftover_len > 0 {
            combined.extend_from_slice(&leftover[..leftover_len]);
        }
        combined.extend_from_slice(&raw_buf[..n]);

        let usable = (combined.len() / 4) * 4;
        leftover_len = combined.len() - usable;
        if leftover_len > 0 {
            leftover[..leftover_len].copy_from_slice(&combined[usable..]);
        }

        let mut chunk: Vec<f32> = combined[..usable]
            .chunks_exact(4)
            .map(|b| {
                let s = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        dc_blocker.process_in_place(&mut chunk);
        append_pcm(&mut out_16k, &chunk)?;
    }

    if leftover_len != 0 {
        return Err("Неполный отсчёт PCM в потоке ffmpeg.".to_string());
    }
    Ok(out_16k)
}

/// Runs offline chunked `tinyasr::Transcription` over decoded 16 kHz mono samples,
/// supporting `tinylid` auto-detection, `tinypar` paragraphs, and `set_context_phrases`.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_samples_16k(
    models: &Arc<Models>,
    lid: Option<&Arc<tinyasr::lid::Model>>,
    samples_16k: &[f32],
    lang_request: &str,
    context_phrases: &[String],
    cancel_flag: &AtomicBool,
    on_progress: impl Fn(f64, usize),
) -> Result<(String, Vec<TranscriptSegment>, String, u64), String> {
    let candidates: Vec<&str> = models.langs();
    if candidates.is_empty() {
        return Err("В загруженной ASR-модели нет поддерживаемых языков.".to_string());
    }

    let duration_ms = (samples_16k.len() as u64).saturating_mul(1000) / (TARGET_SAMPLE_RATE as u64);
    if samples_16k.is_empty() {
        return Err("Файл не содержит звуковых данных.".to_string());
    }

    let req = lang_request.trim();
    let auto_mode = req.is_empty() || req.eq_ignore_ascii_case("auto");
    let default_fallback = if candidates.iter().any(|c| c.eq_ignore_ascii_case("ru")) {
        "ru"
    } else if candidates.iter().any(|c| c.eq_ignore_ascii_case("en")) {
        "en"
    } else {
        candidates[0]
    };

    let chosen_lang = if auto_mode {
        let probe_end = samples_16k.len().min(LID_OPENING_SAMPLES * 2);
        let probe_slice = &samples_16k[..probe_end];
        // TinyLID already runs Silero VAD on the original samples.
        resolve_auto_language(lid.map(|a| a.as_ref()), probe_slice, &candidates, default_fallback)
    } else {
        pick_fallback_lang(&candidates, req)
    };

    let mut tr = Transcription::new(models, &chosen_lang, tinyasr::DEFAULT_BEAM)?;
    let detected_lang = tr.lang().to_string();

    let clean_phrases = sanitize_context_phrases(context_phrases);
    if !clean_phrases.is_empty() {
        let refs: Vec<&str> = clean_phrases.iter().map(String::as_str).collect();
        tr.set_context_phrases(&refs, 0.0);
    }

    let mut all_words: Vec<Word> = Vec::new();
    let mut segments: Vec<TranscriptSegment> = Vec::new();
    let total_samples = samples_16k.len().max(1);
    let mut pushed = 0usize;

    for chunk in samples_16k.chunks(TRANSCRIPTION_PUSH_CHUNK) {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Расшифровка файла отменена.".to_string());
        }
        tr.push(chunk);
        pushed += chunk.len();

        for piece in tr.by_ref() {
            append_piece(&piece, &mut all_words, &mut segments);
        }

        let pct = ((pushed as f64 / total_samples as f64) * 88.0).clamp(0.0, 88.0);
        on_progress(pct, segments.len());
    }

    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Расшифровка файла отменена.".to_string());
    }

    tr.finish();
    for piece in tr {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Расшифровка файла отменена.".to_string());
        }
        append_piece(&piece, &mut all_words, &mut segments);
        on_progress(96.0, segments.len());
    }

    let full_text = join_words(&all_words).trim().to_string();
    on_progress(100.0, segments.len());
    Ok((full_text, segments, detected_lang, duration_ms))
}

fn append_piece(
    piece: &[Word],
    all_words: &mut Vec<Word>,
    segments: &mut Vec<TranscriptSegment>,
) {
    if piece.is_empty() {
        return;
    }
    all_words.extend_from_slice(piece);

    let seg_text = join_words(piece)
        .replace('\n', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if seg_text.is_empty() {
        return;
    }

    let start_ms = (piece.first().map(|w| w.start).unwrap_or(0.0).max(0.0) * 1000.0).round() as u64;
    let end_ms = (piece
        .last()
        .map(|w| w.end)
        .unwrap_or(0.0)
        .max(0.0)
        * 1000.0)
        .round()
        .max(start_ms as f32 + 120.0) as u64;

    segments.push(TranscriptSegment {
        start_ms,
        end_ms,
        text: seg_text,
    });
}

/// Formats timestamped segments into standard SubRip (`.srt`) subtitle text.
pub fn format_segments_srt(segments: &[TranscriptSegment]) -> String {
    let mut out = String::new();
    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n",
            idx + 1,
            format_srt_timestamp(seg.start_ms),
            format_srt_timestamp(seg.end_ms),
            seg.text.trim()
        ));
    }
    out
}

/// Formats timestamped segments into human-readable `[MM:SS] Text` lines.
pub fn format_segments_txt(segments: &[TranscriptSegment]) -> String {
    segments
        .iter()
        .map(|seg| {
            let total_sec = seg.start_ms / 1000;
            let mins = total_sec / 60;
            let secs = total_sec % 60;
            format!("[{mins:02}:{secs:02}] {}", seg.text.trim())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_srt_timestamp(ms: u64) -> String {
    let hrs = ms / 3_600_000;
    let mins = (ms % 3_600_000) / 60_000;
    let secs = (ms % 60_000) / 1000;
    let millis = ms % 1000;
    format!("{hrs:02}:{mins:02}:{secs:02},{millis:03}")
}

/// Convenience helper measuring wall-clock speedup (`audio_duration / processing_time`).
pub fn compute_speedup_x(duration_ms: u64, started: Instant) -> (u64, f64) {
    let proc_ms = (started.elapsed().as_millis() as u64).max(1);
    let speedup = if duration_ms > 0 {
        ((duration_ms as f64 / proc_ms as f64) * 10.0).round() / 10.0
    } else {
        1.0
    };
    (proc_ms, speedup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;

    fn write_synthetic_wav_48k_stereo(path: &Path, frames: usize) {
        let sample_rate: u32 = 48_000;
        let channels: u16 = 2;
        let bits_per_sample: u16 = 16;
        let byte_rate = sample_rate * (channels as u32) * 2;
        let block_align = channels * 2;
        let data_bytes = (frames * (channels as usize) * 2) as u32;
        let riff_size = 36 + data_bytes;

        let mut f = File::create(path).expect("create wav");
        f.write_all(b"RIFF").unwrap();
        f.write_all(&riff_size.to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&sample_rate.to_le_bytes()).unwrap();
        f.write_all(&byte_rate.to_le_bytes()).unwrap();
        f.write_all(&block_align.to_le_bytes()).unwrap();
        f.write_all(&bits_per_sample.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_bytes.to_le_bytes()).unwrap();

        for i in 0..frames {
            let t = i as f32 / sample_rate as f32;
            let s = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 14_000.0) as i16;
            f.write_all(&s.to_le_bytes()).unwrap();
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }

    #[test]
    fn pcm_stream_rejects_truncation_and_honours_cancellation() {
        let pcm = 0.5f32.to_le_bytes();
        let cancel = AtomicBool::new(false);
        assert_eq!(read_pcm(&pcm[..], &cancel).unwrap(), vec![0.5]);
        assert!(read_pcm(&pcm[..3], &cancel).is_err());
        cancel.store(true, Ordering::Release);
        assert_eq!(read_pcm(&pcm[..], &cancel).unwrap_err(), CANCELLED);
    }

    #[test]
    fn pure_rust_symphonia_decodes_and_resamples_stereo_48k_wav_to_16k_mono() {
        let wav_path =
            std::env::temp_dir().join(format!("tinybar_media_test_{}.wav", Uuid::new_v4()));
        // 1.0 second at 48 kHz stereo -> 16,000 samples mono at 16 kHz
        write_synthetic_wav_48k_stereo(&wav_path, 48_000);

        let cancel = AtomicBool::new(false);
        let (samples, decoder_name) =
            decode_media_to_16k_mono(&wav_path, &cancel, |_| {}).expect("decode wav");

        let _ = std::fs::remove_file(&wav_path);
        assert!(decoder_name.contains("Symphonia"));
        assert_eq!(samples.len(), 16_000);
        let peak = samples.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2, "expected audible sine energy, peak={peak}");
    }

    #[test]
    fn format_segments_srt_and_txt_produce_valid_timestamps() {
        let segs = vec![
            TranscriptSegment {
                start_ms: 420,
                end_ms: 2_850,
                text: "Первая фраза.".to_string(),
            },
            TranscriptSegment {
                start_ms: 63_100,
                end_ms: 65_900,
                text: "Вторая фраза.".to_string(),
            },
        ];
        let srt = format_segments_srt(&segs);
        assert!(srt.contains("1\n00:00:00,420 --> 00:00:02,850\nПервая фраза.\n"));
        assert!(srt.contains("2\n00:01:03,100 --> 00:01:05,900\nВторая фраза.\n"));

        let txt = format_segments_txt(&segs);
        assert_eq!(txt, "[00:00] Первая фраза.\n[01:03] Вторая фраза.");
    }
}
