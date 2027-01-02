use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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

    devices.sort_by_key(|d| !d.is_default);
    devices
}

/// Lists available desktop/system-audio loopback devices across platforms:
/// - Windows: WASAPI render output endpoints (`cpal` 0.15 automatically sets `AUDCLNT_STREAMFLAGS_LOOPBACK`
///   when opening an input stream on an `eRender` output device).
/// - Linux: input sources matching `"monitor"` or `"loopback"` placed first.
/// - macOS: input devices with virtual loopback drivers (`BlackHole`, `Loopback`, `Soundflower`) placed first.
pub fn list_loopback_devices() -> Vec<AudioDeviceInfo> {
    #[cfg(windows)]
    {
        let host = cpal::default_host();
        let default_name = host.default_output_device().and_then(|d| d.name().ok());
        let mut devices = Vec::new();
        let mut marked_default = false;

        match host.output_devices() {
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
                warn!("Не удалось перечислить устройства вывода звука (WASAPI Loopback): {err}");
            }
        }

        devices.sort_by_key(|d| !d.is_default);
        devices
    }

    #[cfg(not(windows))]
    {
        prioritize_loopback(list_input_devices(), is_system_audio_input)
    }
}

// Keep custom virtual sources available for manual selection, but never silently
// substitute the default microphone when no system audio source is available.
#[cfg(any(not(windows), test))]
fn prioritize_loopback(
    mut inputs: Vec<AudioDeviceInfo>,
    is_loopback: impl Fn(&str) -> bool,
) -> Vec<AudioDeviceInfo> {
    inputs.sort_by_key(|d| (!is_loopback(&d.name), !d.is_default));
    for (index, input) in inputs.iter_mut().enumerate() {
        input.is_default = index == 0 && is_loopback(&input.name);
    }
    inputs
}

#[cfg(target_os = "linux")]
use self::is_linux_loopback_name as is_system_audio_input;
#[cfg(target_os = "macos")]
use self::is_macos_virtual_loopback_name as is_system_audio_input;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn is_system_audio_input(_: &str) -> bool {
    false
}

#[cfg(any(target_os = "linux", test))]
fn is_linux_loopback_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    // A webcam or USB display can expose "Monitor Microphone". Only
    // auto-select a recognizable monitor source. Custom sources remain
    // available in the manual selector.
    lower.ends_with(".monitor")
        || lower == "monitor"
        || lower.starts_with("monitor of ")
        || lower.split_ascii_whitespace().any(|word| word == "loopback")
        || lower.starts_with("hw:loopback,")
        || lower.starts_with("plughw:loopback,")
}

#[cfg(any(target_os = "macos", test))]
fn is_macos_virtual_loopback_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("blackhole") || lower.contains("loopback") || lower.contains("soundflower")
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

    /// Flush the last input frames at EOF. Padding supplies the right half
    /// of the sinc window without extending the duration of the recording.
    pub fn finish(mut self) -> Vec<f32> {
        self.process(&vec![0.0; self.half])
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
        Self::with_sample_rate(TARGET_SAMPLE_RATE)
    }

    /// Creates a DC blocker tuned to ~51 Hz corner frequency at `sample_rate`.
    pub fn with_sample_rate(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let pole = (1.0 - (2.0 * std::f32::consts::PI * 51.0 / sr)).clamp(0.90, 0.997);
        Self {
            prev_x: 0.0,
            prev_y: 0.0,
            pole,
        }
    }

    pub fn process(&mut self, samples: &mut [f32]) {
        self.process_in_place(samples);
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

/// Number of real-time vocal harmonic bands emitted for the 60 FPS voice spectrum visualizer.
pub const VOICE_SPECTRUM_BANDS: usize = 16;
const SPECTRUM_WINDOW_LEN: usize = 512;

/// Log-spaced center frequencies (Hz) spanning male/female F0 pitch, vowel formants, and sibilants.
const VOICE_BAND_CENTERS_HZ: [f32; VOICE_SPECTRUM_BANDS] = [
    125.0, 165.0, 215.0, 280.0, 365.0, 475.0, 615.0, 800.0, 1040.0, 1350.0, 1750.0, 2270.0,
    2940.0, 3750.0, 4650.0, 5650.0,
];

/// Real-time perceptual voice telemetry computed directly on 16 kHz PCM frames with zero heap allocations.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct VoiceFrameMetrics {
    pub level: f32,
    pub peak: f32,
    pub bands: [f32; VOICE_SPECTRUM_BANDS],
}

impl Default for VoiceFrameMetrics {
    fn default() -> Self {
        Self {
            level: 0.0,
            peak: 0.0,
            bands: [0.0; VOICE_SPECTRUM_BANDS],
        }
    }
}

/// Appends new 16 kHz mono samples into a fixed 512-sample stack sliding window.
#[inline]
fn push_spectrum_ring(
    ring: &mut [f32; SPECTRUM_WINDOW_LEN],
    filled: &mut usize,
    incoming: &[f32],
) {
    if incoming.is_empty() {
        return;
    }
    if incoming.len() >= SPECTRUM_WINDOW_LEN {
        let tail = &incoming[incoming.len() - SPECTRUM_WINDOW_LEN..];
        for (dst, &src) in ring.iter_mut().zip(tail.iter()) {
            *dst = if src.is_finite() { src } else { 0.0 };
        }
        *filled = SPECTRUM_WINDOW_LEN;
        return;
    }
    let shift = incoming.len();
    ring.copy_within(shift.., 0);
    for (dst, &src) in ring[SPECTRUM_WINDOW_LEN - shift..]
        .iter_mut()
        .zip(incoming.iter())
    {
        *dst = if src.is_finite() { src } else { 0.0 };
    }
    *filled = (*filled + shift).min(SPECTRUM_WINDOW_LEN);
}

/// Computes normalized RMS level, peak envelope, and 16 Hann-windowed Goertzel vocal spectrum bands (`0.0..=1.0`).
pub fn compute_voice_metrics(samples: &[f32]) -> VoiceFrameMetrics {
    if samples.is_empty() {
        return VoiceFrameMetrics::default();
    }

    let window = if samples.len() > SPECTRUM_WINDOW_LEN {
        &samples[samples.len() - SPECTRUM_WINDOW_LEN..]
    } else {
        samples
    };
    let n = window.len();
    if n < 16 {
        let lvl = compute_rms_level(window);
        return VoiceFrameMetrics {
            level: lvl,
            peak: lvl,
            bands: [lvl * 0.35; VOICE_SPECTRUM_BANDS],
        };
    }

    let mut sum_sq = 0.0_f64;
    let mut peak_raw = 0.0_f32;
    let mut clean = [0.0_f32; SPECTRUM_WINDOW_LEN];
    let two_pi = 2.0 * std::f32::consts::PI;

    for (i, &raw) in window.iter().enumerate() {
        let s = if raw.is_finite() {
            raw.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let abs_s = s.abs();
        if abs_s > peak_raw {
            peak_raw = abs_s;
        }
        sum_sq += (s as f64) * (s as f64);
        clean[i] = s;
    }

    let rms_raw = (sum_sq / (n as f64)).sqrt() as f32;
    if !rms_raw.is_finite() || rms_raw < 0.0008 {
        return VoiceFrameMetrics::default();
    }

    let level = (rms_raw.sqrt() * 2.05).clamp(0.0, 1.0);
    let peak = (peak_raw.sqrt() * 1.45).clamp(level, 1.0);
    let sr = TARGET_SAMPLE_RATE as f32;

    // Constant-Q (Q ≈ 3.8) Hann-windowed Goertzel bank:
    // low pitch bands use up to 512 samples (~31 Hz resolution), while upper formant/sibilant
    // bands use proportionally shorter tails (down to 32 samples = 2 ms) so there are zero
    // frequency blind spots between log-spaced centers and consonant attacks respond instantly.
    let mut bands = [0.0_f32; VOICE_SPECTRUM_BANDS];
    for (b_idx, &freq) in VOICE_BAND_CENTERS_HZ.iter().enumerate() {
        let nb = ((3.8 * sr / freq).round() as usize).clamp(32, n).min(n);
        let slice = &clean[n - nb..n];
        let inv_nb1 = 1.0 / ((nb.saturating_sub(1)).max(1) as f32);
        let omega = two_pi * freq / sr;
        let coeff = 2.0 * omega.cos();
        let mut s1 = 0.0_f32;
        let mut s2 = 0.0_f32;
        for (i, &sample) in slice.iter().enumerate() {
            let hann = 0.5 - 0.5 * (two_pi * (i as f32) * inv_nb1).cos();
            let s0 = (sample * hann) + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let norm = ((nb as f32) * 0.25).max(1.0);
        let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
        let mag = power.sqrt() / norm;
        let vocal_tilt = 1.0 + (freq / 720.0).sqrt() * 0.88;
        let perceptual = ((mag * vocal_tilt * 3.4).max(0.0)).sqrt();
        bands[b_idx] = if perceptual.is_finite() {
            perceptual.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    VoiceFrameMetrics { level, peak, bands }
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
        Self::start_with_metrics(device_name, chunk_tx, move |m| level_cb(m.level))
    }

    /// Starts capturing mono 16 kHz `f32` chunks with 16-band real-time vocal spectrum telemetry (~30 Hz).
    pub fn start_with_metrics(
        device_name: Option<&str>,
        chunk_tx: SyncSender<Vec<f32>>,
        metrics_cb: impl Fn(VoiceFrameMetrics) + Send + 'static,
    ) -> Result<Self, String> {
        let requested_device = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let thread = thread::Builder::new()
            .name("tinybar-audio-capture".to_string())
            .spawn(move || {
                let res = run_capture_thread(
                    requested_device.as_deref(),
                    chunk_tx,
                    metrics_cb,
                    &ready_tx,
                    stop_rx,
                );
                if let Err(err) = res {
                    error!("Ошибка потока захвата аудио: {err}");
                    let _ = ready_tx.send(Err(err));
                }
            })
            .map_err(|err| format!("Не удалось запустить поток захвата аудио: {err}"))?;

        Self::await_start(ready_rx, stop_tx, thread, "микрофон").map(|(capture, ())| capture)
    }

    /// Starts capturing mono 16 kHz `f32` chunks from desktop system audio (WASAPI Loopback on Windows,
    /// monitor/virtual loopback source on Linux/macOS) and returns `(AudioCapture, resolved_device_name)`.
    pub fn start_loopback(
        device_name: Option<&str>,
        tx: SyncSender<Vec<f32>>,
        on_level: impl Fn(f32) + Send + 'static,
    ) -> Result<(Self, String), String> {
        Self::start_loopback_with_metrics(
            device_name,
            tx,
            Arc::new(AtomicBool::new(false)),
            move |m| on_level(m.level),
        )
    }

    /// Starts desktop system audio loopback capture with 16-band real-time vocal spectrum telemetry (~30 Hz).
    pub fn start_loopback_with_metrics(
        device_name: Option<&str>,
        tx: SyncSender<Vec<f32>>,
        paused: Arc<AtomicBool>,
        on_metrics: impl Fn(VoiceFrameMetrics) + Send + 'static,
    ) -> Result<(Self, String), String> {
        let requested_device = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let thread = thread::Builder::new()
            .name("tinybar-loopback-capture".to_string())
            .spawn(move || {
                let res = run_loopback_thread(
                    requested_device.as_deref(),
                    tx,
                    paused,
                    on_metrics,
                    &ready_tx,
                    stop_rx,
                );
                if let Err(err) = res {
                    error!("Ошибка потока захвата системного звука: {err}");
                    let _ = ready_tx.send(Err(err));
                }
            })
            .map_err(|err| format!("Не удалось запустить поток захвата системного звука: {err}"))?;

        Self::await_start(ready_rx, stop_tx, thread, "системный звук")
    }

    fn await_start<T>(
        ready: Receiver<Result<T, String>>,
        stop: Sender<()>,
        thread: JoinHandle<()>,
        source: &str,
    ) -> Result<(Self, T), String> {
        match ready.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(Ok(value)) => Ok((
                Self {
                    stop_tx: Some(stop),
                    thread: Some(thread),
                },
                value,
            )),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(format!("Захват аудио ({source}) неожиданно завершился. Проверьте устройство."))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // A driver or permission prompt can block CPAL. Signal shutdown now;
                // joining here would negate the timeout.
                let _ = stop.send(());
                Err(format!("Устройство не отвечает ({source}). Проверьте подключение и разрешения на запись звука."))
            }
        }
    }

    /// Stops recording and synchronously joins the control thread so the mic is released.
    pub fn stop(mut self) {
        self.shutdown();
    }

    pub(crate) fn stop_sender(&self) -> Option<Sender<()>> {
        self.stop_tx.clone()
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
    level_cb: impl Fn(VoiceFrameMetrics) + Send + 'static,
    ready_tx: &SyncSender<Result<(), String>>,
    stop_rx: Receiver<()>,
) -> Result<(), String> {
    let host = cpal::default_host();

    let device = match device_name {
        Some(target) => host
            .input_devices()
            .map_err(|e| format!("Не удалось получить список микрофонов: {e}"))?
            .find(|d| d.name().ok().as_deref() == Some(target))
            .ok_or_else(|| format!("Микрофон «{target}» не найден. Подключите его или выберите другой в настройках."))?,
        None => host
            .default_input_device()
            .ok_or_else(|| "Микрофон по умолчанию не найден. Подключите устройство и разрешите запись звука в настройках системы.".to_string())?,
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

    let mut emit_every_frames = (TARGET_SAMPLE_RATE / 30) as usize;
    if emit_every_frames == 0 {
        emit_every_frames = 512;
    }
    let mut frames_acc: usize = 0;
    let mut spec_ring = [0.0_f32; SPECTRUM_WINDOW_LEN];
    let mut spec_filled: usize = 0;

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
                        &mut spec_ring,
                        &mut spec_filled,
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
                        &mut spec_ring,
                        &mut spec_filled,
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
                        &mut spec_ring,
                        &mut spec_filled,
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
                        &mut spec_ring,
                        &mut spec_filled,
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
                        &mut spec_ring,
                        &mut spec_filled,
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
                        &mut spec_ring,
                        &mut spec_filled,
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
    .map_err(|e| format!("Не удалось создать аудиопоток. Проверьте доступ к микрофону в настройках системы. {e}"))?;

    // Device setup or a permission dialog can outlive await_start().
    // Never start recording after the caller has abandoned the request.
    if !matches!(stop_rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        return Ok(());
    }
    stream
        .play()
        .map_err(|e| format!("Не удалось запустить запись с микрофона: {e}"))?;

    let _ = ready_tx.send(Ok(()));
    let _ = stop_rx.recv();
    drop(stream);
    info!("Захват аудио остановлен");
    Ok(())
}

fn run_loopback_thread(
    device_name: Option<&str>,
    chunk_tx: SyncSender<Vec<f32>>,
    paused: Arc<AtomicBool>,
    level_cb: impl Fn(VoiceFrameMetrics) + Send + 'static,
    ready_tx: &SyncSender<Result<String, String>>,
    stop_rx: Receiver<()>,
) -> Result<(), String> {
    let host = cpal::default_host();

    #[cfg(windows)]
    let (device, dev_name, supported_cfg) = {
        let dev = match device_name {
            Some(target) => host
                .output_devices()
                .map_err(|e| format!("Не удалось получить список устройств вывода звука: {e}"))?
                .find(|d| d.name().ok().as_deref() == Some(target))
                .ok_or_else(|| format!("Устройство вывода «{target}» не найдено."))?,
            None => host
                .default_output_device()
                .ok_or_else(|| "Устройство вывода звука по умолчанию не найдено. Подключите динамики или наушники.".to_string())?,
        };
        let name = dev.name().unwrap_or_else(|_| "Динамики ПК".to_string());
        let cfg = dev
            .default_output_config()
            .map_err(|e| format!("Не удалось получить параметры устройства вывода «{name}»: {e}"))?;
        (dev, name, cfg)
    };

    #[cfg(not(windows))]
    let (device, dev_name, supported_cfg) = {
        let dev = match device_name {
            Some(target) => host
                .input_devices()
                .map_err(|e| format!("Не удалось получить список аудиоустройств: {e}"))?
                .find(|d| d.name().ok().as_deref() == Some(target))
                .ok_or_else(|| format!("Loopback-устройство «{target}» не найдено."))?,
            None => {
                let preferred = list_loopback_devices()
                    .into_iter()
                    .find(|d| d.is_default)
                    .ok_or_else(|| {
                        #[cfg(target_os = "macos")]
                        let hint = "Настройте BlackHole, Loopback или Soundflower и разрешите доступ к микрофону в настройках конфиденциальности macOS.";
                        #[cfg(target_os = "linux")]
                        let hint = "Настройте источник monitor или loopback для ALSA, PulseAudio или PipeWire.";
                        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                        let hint = "Выберите виртуальное устройство захвата звука.";
                        format!("Не найден источник системного звука. {hint} Можно выбрать источник вручную.")
                    })?;
                host.input_devices()
                    .map_err(|e| format!("Не удалось получить список аудиоустройств: {e}"))?
                    .find(|d| d.name().ok().as_deref() == Some(preferred.name.as_str()))
                    .ok_or_else(|| format!("Источник «{}» отключён. Выберите другой.", preferred.name))?
            }
        };
        let name = dev.name().unwrap_or_else(|_| "Loopback".to_string());
        let cfg = dev.default_input_config().map_err(|e| {
            format!("Не удалось получить параметры loopback-устройства «{name}»: {e}")
        })?;
        (dev, name, cfg)
    };

    let sample_format = supported_cfg.sample_format();
    let channels = supported_cfg.channels() as usize;
    let in_rate = supported_cfg.sample_rate().0;
    let config: cpal::StreamConfig = supported_cfg.into();

    info!(
        device = %dev_name,
        sample_rate = in_rate,
        channels,
        format = ?sample_format,
        "Запуск захвата системного звука (Loopback)"
    );

    let err_fn = |err| {
        warn!("Ошибка loopback-потока cpal: {err}");
    };

    let mut emit_every_frames = (TARGET_SAMPLE_RATE / 30) as usize;
    if emit_every_frames == 0 {
        emit_every_frames = 512;
    }
    let mut frames_acc: usize = 0;
    let mut spec_ring = [0.0_f32; SPECTRUM_WINDOW_LEN];
    let mut spec_filled: usize = 0;

    let stream = match sample_format {
        cpal::SampleFormat::F32 => {
            let mut resampler = SincResampler::new(in_rate, TARGET_SAMPLE_RATE);
            let mut dc = DcBlocker::new();
            device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| s,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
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
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| s as f32 / (i16::MAX as f32 + 1.0),
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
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
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| s as f32 / (i32::MAX as f32 + 1.0),
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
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
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| (s as f32 - 32_768.0) / 32_768.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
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
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| s as f32 / 128.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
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
                    handle_loopback_samples(
                        &paused,
                        data,
                        channels,
                        |s| (s as f32 - 128.0) / 128.0,
                        &mut resampler,
                        &mut dc,
                        &chunk_tx,
                        &level_cb,
                        &mut frames_acc,
                        emit_every_frames,
                        &mut spec_ring,
                        &mut spec_filled,
                    );
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(format!(
                "Неподдерживаемый формат устройства вывода звука: {other:?}"
            ));
        }
    }
    .map_err(|e| format!("Не удалось открыть поток системного звука. Проверьте устройство и разрешения на захват аудио. {e}"))?;

    if !matches!(stop_rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        return Ok(());
    }
    stream
        .play()
        .map_err(|e| format!("Не удалось запустить захват системного звука: {e}"))?;

    let _ = ready_tx.send(Ok(dev_name));
    let _ = stop_rx.recv();
    drop(stream);
    info!("Захват системного звука остановлен");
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
    level_cb: &impl Fn(VoiceFrameMetrics),
    frames_acc: &mut usize,
    emit_every_frames: usize,
    spec_ring: &mut [f32; SPECTRUM_WINDOW_LEN],
    spec_filled: &mut usize,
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
        push_spectrum_ring(spec_ring, spec_filled, &resampled);
        *frames_acc = frames_acc.saturating_add(resampled.len());
        if *frames_acc >= emit_every_frames {
            *frames_acc = 0;
            let win = &spec_ring[SPECTRUM_WINDOW_LEN - (*spec_filled).clamp(16, SPECTRUM_WINDOW_LEN)..];
            level_cb(compute_voice_metrics(win));
        }
        // Non-blocking send so the real-time WASAPI callback never stalls.
        let _ = chunk_tx.try_send(resampled);
    }
}

/// Processes desktop loopback audio using standard stereo/multi-channel average downmixing
/// (`downmix_to_mono_f32`) so hard-panned stereo sources remain balanced without distortion.
#[allow(clippy::too_many_arguments)]
fn handle_loopback_samples<T: Copy>(
    paused: &AtomicBool,
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
    resampler: &mut SincResampler,
    dc_blocker: &mut DcBlocker,
    chunk_tx: &SyncSender<Vec<f32>>,
    level_cb: &impl Fn(VoiceFrameMetrics),
    frames_acc: &mut usize,
    emit_every_frames: usize,
    spec_ring: &mut [f32; SPECTRUM_WINDOW_LEN],
    spec_filled: &mut usize,
) {
    if paused.load(Ordering::Acquire) || data.is_empty() {
        return;
    }

    let mono = downmix_to_mono_f32(data, channels, to_f32);
    if mono.is_empty() {
        return;
    }

    let mut resampled = resampler.process(&mono);
    if !resampled.is_empty() {
        dc_blocker.process_in_place(&mut resampled);
        push_spectrum_ring(spec_ring, spec_filled, &resampled);
        *frames_acc = frames_acc.saturating_add(resampled.len());
        if *frames_acc >= emit_every_frames {
            *frames_acc = 0;
            let win = &spec_ring[SPECTRUM_WINDOW_LEN - (*spec_filled).clamp(16, SPECTRUM_WINDOW_LEN)..];
            level_cb(compute_voice_metrics(win));
        }
        let _ = chunk_tx.try_send(resampled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_flushes_short_recordings_and_final_frames_once() {
        for rate in [8_000, 16_000, 44_100, 48_000] {
            for frames in [0, 1, 16, 43, 1024, rate as usize] {
                let mut filter = SincResampler::new(rate, 16_000);
                let mut pcm = vec![0.0; frames];
                if let Some(last) = pcm.last_mut() {
                    *last = 1.0;
                }
                let mut result = Vec::new();
                for part in pcm.chunks(13) {
                    result.extend(filter.process(part));
                }
                result.extend(filter.finish());
                assert_eq!(result.len(), (frames * 16_000).div_ceil(rate as usize));
                if frames > 0 {
                    assert!(result.iter().any(|s| s.abs() > 0.001));
                }
            }
        }
    }

    #[test]
    fn paused_loopback_neither_buffers_audio_nor_emits_metrics() {
        let (tx, rx) = mpsc::sync_channel(2);
        let mut resampler = SincResampler::new(TARGET_SAMPLE_RATE, TARGET_SAMPLE_RATE);
        let mut dc = DcBlocker::new();
        let mut ring = [0.0; SPECTRUM_WINDOW_LEN];
        let mut filled = 0;
        let mut frames = 0;
        for paused in [true, false] {
            handle_loopback_samples(
                &AtomicBool::new(paused),
                &[0.5_f32; 512],
                1,
                |s| s,
                &mut resampler,
                &mut dc,
                &tx,
                &|_| assert!(!paused),
                &mut frames,
                512,
                &mut ring,
                &mut filled,
            );
            if paused {
                assert!(rx.try_recv().is_err());
                assert_eq!(filled, 0);
            } else {
                assert_eq!(rx.try_recv().unwrap()[0], 0.5);
            }
        }
    }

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

    #[test]
    fn loopback_never_implicitly_selects_a_microphone() {
        let mic = AudioDeviceInfo { name: "USB Microphone".into(), is_default: true };
        let inputs = prioritize_loopback(vec![mic.clone()], is_linux_loopback_name);
        assert!(!inputs[0].is_default);
        let source = AudioDeviceInfo { name: "BlackHole 2ch".into(), is_default: false };
        let inputs = prioritize_loopback(vec![mic, source], is_macos_virtual_loopback_name);
        assert_eq!(inputs[0].name, "BlackHole 2ch");
        assert!(inputs[0].is_default && !inputs[1].is_default);
        assert!(prioritize_loopback(vec![], is_linux_loopback_name).is_empty());
    }

    #[test]
    fn loopback_device_name_classifiers_match_platform_drivers() {
        assert!(is_linux_loopback_name("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor"));
        assert!(is_linux_loopback_name("PulseAudio Loopback Source"));
        assert!(is_linux_loopback_name("Monitor of Built-in Audio Analog Stereo"));
        assert!(is_linux_loopback_name("hw:Loopback,1,0"));
        assert!(!is_linux_loopback_name("USB Monitor Microphone"));
        assert!(!is_linux_loopback_name("Monitor Webcam"));
        assert!(!is_linux_loopback_name("USB Condenser Microphone"));

        assert!(is_macos_virtual_loopback_name("BlackHole 2ch"));
        assert!(is_macos_virtual_loopback_name("Rogue Amoeba Loopback Audio"));
        assert!(is_macos_virtual_loopback_name("Soundflower (2ch)"));
        assert!(!is_macos_virtual_loopback_name("MacBook Pro Microphone"));
    }

    #[test]
    fn dc_blocker_with_sample_rate_and_process_alias_work() {
        let mut dc = DcBlocker::with_sample_rate(48_000);
        let mut samples = vec![0.4_f32; 8_000];
        dc.process(&mut samples);
        assert!(samples.last().copied().unwrap_or(1.0).abs() < 0.02);
    }

    #[test]
    fn voice_metrics_separates_low_vowel_and_high_sibilant_harmonics() {
        let silence = compute_voice_metrics(&[0.0_f32; 512]);
        assert_eq!(silence.level, 0.0);
        assert_eq!(silence.bands, [0.0_f32; VOICE_SPECTRUM_BANDS]);

        // 220 Hz fundamental vowel tone -> excites bands[2] (215 Hz) far above upper sibilant bands
        let low_tone: Vec<f32> = (0..512)
            .map(|i| 0.22 * (2.0 * std::f32::consts::PI * 220.0 * (i as f32) / 16_000.0).sin())
            .collect();
        let low_m = compute_voice_metrics(&low_tone);
        assert!(low_m.level > 0.45, "low_m.level={}", low_m.level);
        assert!(low_m.bands[2] > 0.55, "215 Hz band={}", low_m.bands[2]);
        assert!(
            low_m.bands[2] > low_m.bands[13] * 4.0,
            "low band {} did not dominate high band {}",
            low_m.bands[2],
            low_m.bands[13]
        );

        // 3000 Hz sibilant tone -> excites bands[12] (2940 Hz) far above low fundamental bands
        let high_tone: Vec<f32> = (0..512)
            .map(|i| 0.18 * (2.0 * std::f32::consts::PI * 3_000.0 * (i as f32) / 16_000.0).sin())
            .collect();
        let high_m = compute_voice_metrics(&high_tone);
        assert!(high_m.bands[12] > 0.55, "2940 Hz band={}", high_m.bands[12]);
        assert!(
            high_m.bands[12] > high_m.bands[2] * 4.0,
            "high band {} did not dominate low band {}",
            high_m.bands[12],
            high_m.bands[2]
        );
    }
}
