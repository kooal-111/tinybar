use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use tracing::{error, info, warn};

/// Target sample rate expected by the offline speech recognition engine (`tinyasr`).
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Metadata describing an audio input device available on the system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// Lists all available audio input devices, placing the system default first.
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok());

    let mut devices = Vec::new();
    let mut marked_default = false;

    match host.input_devices() {
        Ok(iter) => {
            for device in iter {
                let Ok(name) = device.name() else {
                    continue;
                };
                let is_default = if !marked_default {
                    if let Some(ref def) = default_name {
                        if &name == def {
                            marked_default = true;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                devices.push(AudioDeviceInfo { name, is_default });
            }
        }
        Err(err) => {
            warn!("Не удалось перечислить аудиоустройства ввода: {err}");
        }
    }

    devices.sort_by(|a, b| b.is_default.cmp(&a.is_default));
    devices
}

/// Downmixes interleaved multi-channel PCM samples into mono `f32`.
///
/// Trailing incomplete frames are ignored so every output sample averages a full frame.
pub fn downmix_to_mono_f32<T: Copy>(
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
) -> Vec<f32> {
    if data.is_empty() || channels == 0 {
        return Vec::new();
    }

    if channels == 1 {
        return data.iter().copied().map(to_f32).collect();
    }

    let frames = data.len() / channels;
    let inv_channels = 1.0 / channels as f32;
    let mut out = Vec::with_capacity(frames);

    for frame in data.chunks_exact(channels) {
        let mut sum = 0.0_f32;
        for &sample in frame {
            sum += to_f32(sample);
        }
        out.push(sum * inv_channels);
    }

    out
}

/// Smart mic downmix: if stereo has one dead channel (`max < 1e-5`) and one active channel
/// (`max > 1e-3`), uses the active channel instead of halving amplitude by averaging with silence.
pub fn downmix_mic_to_mono_f32<T: Copy>(
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
) -> Vec<f32> {
    if channels == 2 && !data.is_empty() {
        let mut max_l = 0.0_f32;
        let mut max_r = 0.0_f32;
        for frame in data.chunks_exact(2) {
            let l = to_f32(frame[0]).abs();
            let r = to_f32(frame[1]).abs();
            if l.is_finite() && l > max_l {
                max_l = l;
            }
            if r.is_finite() && r > max_r {
                max_r = r;
            }
        }
        if max_l < 1e-5 && max_r > 1e-3 {
            return data.chunks_exact(2).map(|f| to_f32(f[1])).collect();
        }
        if max_r < 1e-5 && max_l > 1e-3 {
            return data.chunks_exact(2).map(|f| to_f32(f[0])).collect();
        }
    }
    downmix_to_mono_f32(data, channels, to_f32)
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// Stateful polyphase Hann-windowed-sinc anti-aliasing resampler.
///
/// Attenuates frequencies above the target Nyquist (8 kHz at 16 kHz output) so
/// 48 kHz / 44.1 kHz mic noise and sibilants do not alias into speech bands.
pub struct SincResampler {
    passthrough: bool,
    up: u64,
    down: u64,
    phases: usize,
    half: usize,
    taps: usize,
    table: Vec<f32>,
    buf: Vec<f32>,
    pos_num: u64,
}

pub type LinearResampler = SincResampler;

impl SincResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        if in_rate == 0 || out_rate == 0 || in_rate == out_rate {
            return Self {
                passthrough: true,
                up: 1,
                down: 1,
                phases: 1,
                half: 0,
                taps: 0,
                table: Vec::new(),
                buf: Vec::new(),
                pos_num: 0,
            };
        }

        let g = gcd_u64(in_rate as u64, out_rate as u64);
        let up = out_rate as u64 / g;
        let down = in_rate as u64 / g;
        let ratio = (out_rate as f64 / in_rate as f64).min(1.0);
        let cutoff = ratio * 0.92;
        let half = (12.0 / cutoff).ceil() as usize;
        let taps = 2 * half;
        let phases = (up as usize).min(512);

        let pi = std::f64::consts::PI;
        let mut table = vec![0.0_f32; phases * taps];
        let mut w = vec![0.0_f64; taps];

        for (ph, row) in table.chunks_exact_mut(taps).enumerate() {
            let frac = ph as f64 / phases as f64;
            let mut norm = 0.0_f64;
            for (j, slot) in w.iter_mut().enumerate() {
                let dist = (j as f64 - half as f64 + 1.0) - frac;
                let x = dist * cutoff;
                let sinc = if x.abs() < 1e-9 {
                    1.0
                } else {
                    (pi * x).sin() / (pi * x)
                };
                let win = 0.5 + 0.5 * (pi * dist / half as f64).cos();
                let val = sinc * win.max(0.0);
                *slot = val;
                norm += val;
            }
            let inv = if norm.abs() > 1e-12 { 1.0 / norm } else { 1.0 };
            for (dst, &val) in row.iter_mut().zip(&w) {
                *dst = (val * inv) as f32;
            }
        }

        Self {
            passthrough: false,
            up,
            down,
            phases,
            half,
            taps,
            table,
            buf: vec![0.0_f32; half],
            pos_num: (half as u64) * up,
        }
    }

    /// Resamples the next contiguous mono chunk with continuous filter state.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.passthrough {
            return input.to_vec();
        }

        self.buf.extend_from_slice(input);
        let est_out = ((input.len() as u64 * self.up) / self.down) as usize + 2;
        let mut out = Vec::with_capacity(est_out);

        loop {
            let c = (self.pos_num / self.up) as usize;
            if c + self.half >= self.buf.len() {
                break;
            }
            let ph = (((self.pos_num % self.up) as usize) * self.phases) / (self.up as usize);
            let row = &self.table[ph * self.taps..(ph + 1) * self.taps];
            let start = c + 1 - self.half;
            let slice = &self.buf[start..start + self.taps];
            let mut acc = 0.0_f32;
            for (&s, &coef) in slice.iter().zip(row.iter()) {
                acc += s * coef;
            }
            out.push(acc);
            self.pos_num += self.down;
        }

        let next_c = (self.pos_num / self.up) as usize;
        let consume = next_c.saturating_add(1).saturating_sub(self.half);
        if consume > 0 && consume <= self.buf.len() {
            self.buf.drain(..consume);
            self.pos_num -= (consume as u64) * self.up;
        }

        out
    }
}

/// First-order high-pass DC blocker (~51 Hz corner at 16 kHz) to remove USB mic DC offset and rumble.
pub struct DcBlocker {
    prev_x: f32,
    prev_y: f32,
    pole: f32,
}

impl DcBlocker {
    pub fn new() -> Self {
        Self {
            prev_x: 0.0,
            prev_y: 0.0,
            pole: 0.98,
        }
    }

    pub fn process_in_place(&mut self, samples: &mut [f32]) {
        let mut px = self.prev_x;
        let mut py = self.prev_y;
        let pole = self.pole;
        for s in samples.iter_mut() {
            let x = if s.is_finite() { *s } else { 0.0 };
            let y = x - px + pole * py;
            px = x;
            py = y;
            *s = y.clamp(-1.0, 1.0);
        }
        self.prev_x = px;
        self.prev_y = py;
    }
}

impl Default for DcBlocker {
    fn default() -> Self {
        Self::new()
    }
}

/// Computes a normalized perceptual RMS level in `0.0..=1.0`.
///
/// Applies a gentle square-root boost so typical speech (~0.03–0.17 linear RMS)
/// maps to ~0.35–0.85 on a level meter.
pub fn compute_rms_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let v = if s.is_finite() { s as f64 } else { 0.0 };
            v * v
        })
        .sum();

    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    if !rms.is_finite() || rms <= 0.0 {
        return 0.0;
    }

    (rms.sqrt() * 2.05).clamp(0.0, 1.0)
}

/// Send-safe wrapper around a `cpal::Stream` hosted on a dedicated control thread.
pub struct AudioCapture {
    stop_tx: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioCapture {
    /// Starts capturing mono 16 kHz `f32` chunks from `device_name` (or the default mic).
    ///
    /// Uses non-blocking `try_send` inside the audio callback so WASAPI never stalls.
    pub fn start(
        device_name: Option<&str>,
        chunk_tx: SyncSender<Vec<f32>>,
        level_cb: impl Fn(f32) + Send + 'static,
    ) -> Result<Self, String> {
        let requested_device = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (ready_tx, ready_rx): (SyncSender<Result<(), String>>, Receiver<Result<(), String>>) =
            mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let thread = thread::Builder::new()
            .name("tinybar-audio-capture".to_string())
            .spawn(move || {
                let res = run_capture_thread(requested_device.as_deref(), chunk_tx, level_cb, &ready_tx, stop_rx);
                if let Err(err) = res {
                    error!("Ошибка потока захвата аудио: {err}");
                    let _ = ready_tx.send(Err(err));
                }
            })
            .map_err(|err| format!("Не удалось запустить поток захвата аудио: {err}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop_tx: Some(stop_tx),
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err("Поток захвата аудио завершился неожиданно.".to_string())
            }
        }
    }

    /// Stops recording and synchronously joins the control thread so the mic is released.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_capture_thread(
    device_name: Option<&str>,
    chunk_tx: SyncSender<Vec<f32>>,
    level_cb: impl Fn(f32) + Send + 'static,
    ready_tx: &SyncSender<Result<(), String>>,
    stop_rx: Receiver<()>,
) -> Result<(), String> {
    let host = cpal::default_host();

    let device = match device_name {
        Some(target) => host
            .input_devices()
            .map_err(|e| format!("Не удалось получить список микрофонов: {e}"))?
            .find(|d| d.name().ok().as_deref() == Some(target))
            .ok_or_else(|| format!("Микрофон «{target}» не найден."))?,
        None => host
            .default_input_device()
            .ok_or_else(|| "Микрофон по умолчанию не найден.".to_string())?,
    };

    let dev_name = device.name().unwrap_or_else(|_| "unknown".to_string());
    let supported_cfg = device
        .default_input_config()
        .map_err(|e| format!("Не удалось получить параметры микрофона «{dev_name}»: {e}"))?;

    let sample_format = supported_cfg.sample_format();
    let channels = supported_cfg.channels() as usize;
    let in_rate = supported_cfg.sample_rate().0;
    let config: cpal::StreamConfig = supported_cfg.into();

    info!(
        device = %dev_name,
        sample_rate = in_rate,
        channels,
        format = ?sample_format,
        "Запуск захвата аудио"
    );

    let err_fn = |err| {
        warn!("Ошибка аудиопотока cpal: {err}");
    };

    let mut emit_every_frames = (TARGET_SAMPLE_RATE / 18) as usize;
    if emit_every_frames == 0 {
        emit_every_frames = 512;
    }
    let mut frames_acc: usize = 0;

    let stream = match sample_format {
        cpal::SampleFormat::F32 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| s,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| s as f32 / (i16::MAX as f32 + 1.0),
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I32 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[i32], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| s as f32 / (i32::MAX as f32 + 1.0),
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| (s as f32 - 32_768.0) / 32_768.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I8 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[i8], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| s as f32 / 128.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U8 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[u8], _| {
                    handle_samples(
                        data,
                        channels,
                        |s| (s as f32 - 128.0) / 128.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                    );
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(format!(
                "Неподдерживаемый формат аудиоустройства: {other:?}"
            ));
        }
    }
    .map_err(|e| format!("Не удалось создать аудиопоток: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Не удалось запустить запись с микрофона: {e}"))?;

    let _ = ready_tx.send(Ok(()));
    let _ = stop_rx.recv();
    drop(stream);
    info!("Захват аудио остановлен");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_samples<T: Copy>(
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
    resampler: &mut SincResampler,
    dc_blocker: &mut DcBlocker,
    chunk_tx: &SyncSender<Vec<f32>>,
    level_cb: &impl Fn(f32),
    frames_acc: &mut usize,
    emit_every_frames: usize,
) {
    if data.is_empty() {
        return;
    }

    let mono = downmix_mic_to_mono_f32(data, channels, to_f32);
    if mono.is_empty() {
        return;
    }

    let mut resampled = resampler.process(&mono);
    if !resampled.is_empty() {
        dc_blocker.process_in_place(&mut resampled);
        *frames_acc = frames_acc.saturating_add(resampled.len());
        if *frames_acc >= emit_every_frames {
            *frames_acc = 0;
            let level = compute_rms_level(&resampled);
            level_cb(level);
        }
        // Non-blocking send so the real-time WASAPI callback never stalls.
        let _ = chunk_tx.try_send(resampled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_stereo_to_mono() {
        let stereo = [0.2_f32, 0.8, -0.5, 0.5, 1.0, 0.0];
        let mono = downmix_to_mono_f32(&stereo, 2, |s| s);
        assert_eq!(mono.len(), 3);
        assert!((mono[0] - 0.5).abs() < 1e-6);
        assert!((mono[1] - 0.0).abs() < 1e-6);
        assert!((mono[2] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn downmix_ignores_empty_and_zero_channels() {
        let data = [1.0_f32, 2.0];
        assert!(downmix_to_mono_f32(&data, 0, |s| s).is_empty());
        assert!(downmix_to_mono_f32(&[] as &[f32], 2, |s| s).is_empty());
    }

    #[test]
    fn resampler_48k_to_16k_length_and_continuity() {
        let total_in = 48_000usize;
        let signal: Vec<f32> = (0..total_in)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin())
            .collect();

        let mut whole = LinearResampler::new(48_000, 16_000);
        let out_whole = whole.process(&signal);

        let mut chunked = LinearResampler::new(48_000, 16_000);
        let mut out_chunked = Vec::new();
        for chunk in signal.chunks(512) {
            out_chunked.extend(chunked.process(chunk));
        }

        assert!(
            (out_whole.len() as isize - 16_000).abs() <= 50,
            "unexpected length: {}",
            out_whole.len()
        );
        assert_eq!(out_chunked.len(), out_whole.len());

        let max_diff = out_whole
            .iter()
            .zip(out_chunked.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            max_diff < 1e-5,
            "chunked resampling diverged from continuous pass: max_diff={max_diff}"
        );
    }

    #[test]
    fn resampler_44100_to_16k_length_and_continuity() {
        let total_in = 44_100usize;
        let signal: Vec<f32> = (0..total_in)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 44_100.0).sin())
            .collect();

        let mut whole = SincResampler::new(44_100, 16_000);
        let out_whole = whole.process(&signal);

        let mut chunked = SincResampler::new(44_100, 16_000);
        let mut out_chunked = Vec::new();
        for chunk in signal.chunks(441) {
            out_chunked.extend(chunked.process(chunk));
        }

        assert!(
            (out_whole.len() as isize - 16_000).abs() <= 50,
            "unexpected length: {}",
            out_whole.len()
        );
        assert_eq!(out_chunked.len(), out_whole.len());

        let max_diff = out_whole
            .iter()
            .zip(out_chunked.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            max_diff < 1e-5,
            "chunked 44.1k->16k resampling diverged: max_diff={max_diff}"
        );
    }

    #[test]
    fn sinc_resampler_rejects_14khz_aliasing() {
        let total_in = 48_000usize;
        let high_tone: Vec<f32> = (0..total_in)
            .map(|i| (2.0 * std::f32::consts::PI * 14_000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = SincResampler::new(48_000, 16_000);
        let out = r.process(&high_tone);
        let steady = &out[500..];
        let rms = (steady.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>()
            / steady.len() as f64)
            .sqrt();
        assert!(rms < 0.02, "14 kHz tone aliased through filter: rms={rms}");
    }

    #[test]
    fn sinc_resampler_preserves_1khz_speech_tone() {
        let total_in = 48_000usize;
        let speech_tone: Vec<f32> = (0..total_in)
            .map(|i| (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = SincResampler::new(48_000, 16_000);
        let out = r.process(&speech_tone);
        let steady = &out[500..];
        let rms = (steady.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>()
            / steady.len() as f64)
            .sqrt();
        assert!(rms > 0.65, "1 kHz speech tone attenuated: rms={rms}");
    }

    #[test]
    fn dc_blocker_removes_dc_and_keeps_speech() {
        let mut dc = DcBlocker::new();
        let mut offset = vec![0.35_f32; 4000];
        dc.process_in_place(&mut offset);
        assert!(offset.last().copied().unwrap_or(1.0).abs() < 0.01);

        let mut dc2 = DcBlocker::new();
        let mut tone: Vec<f32> = (0..4000)
            .map(|i| (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 16_000.0).sin())
            .collect();
        dc2.process_in_place(&mut tone);
        let steady = &tone[500..];
        let rms = (steady.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>()
            / steady.len() as f64)
            .sqrt();
        assert!(rms > 0.65, "1 kHz tone damaged by DC blocker: rms={rms}");
    }

    #[test]
    fn downmix_mic_picks_active_mono_in_stereo_stream() {
        let stereo = [0.0_f32, 0.5, 0.0, -0.5, 0.0, 0.25];
        let mono = downmix_mic_to_mono_f32(&stereo, 2, |s| s);
        assert_eq!(mono, vec![0.5, -0.5, 0.25]);
    }

    #[test]
    fn rms_level_bounds_and_speech_range() {
        assert_eq!(compute_rms_level(&[]), 0.0);
        assert_eq!(compute_rms_level(&[0.0; 128]), 0.0);
        assert_eq!(compute_rms_level(&[10.0; 128]), 1.0);

        let quiet_speech = vec![0.04_f32; 256];
        let loud_speech = vec![0.16_f32; 256];
        let quiet_lvl = compute_rms_level(&quiet_speech);
        let loud_lvl = compute_rms_level(&loud_speech);
        assert!((0.35..=0.85).contains(&quiet_lvl), "quiet_lvl={quiet_lvl}");
        assert!((0.35..=0.85).contains(&loud_lvl), "loud_lvl={loud_lvl}");
        assert!(loud_lvl > quiet_lvl);

        // Non-finite samples must not produce NaN or exceed bounds.
        let bad = [f32::NAN, f32::INFINITY, 0.05];
        let lvl = compute_rms_level(&bad);
        assert!(lvl.is_finite() && (0.0..=1.0).contains(&lvl));
    }
}
