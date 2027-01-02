//! Short local cues without starting the WebView2 audio service.

#[tauri::command]
pub async fn play_earcon(kind: String) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

        let Some(notes) = synth::cue(&kind) else {
            return false;
        };
        tauri::async_runtime::spawn_blocking(move || {
            let wave = synth::wave(notes);
            // SAFETY: SND_MEMORY takes a complete RIFF buffer, not a string.
            // SND_SYNC keeps playback within the lifetime of this owned buffer.
            unsafe {
                PlaySoundW(
                    PCWSTR(wave.as_ptr().cast()),
                    HMODULE::default(),
                    SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                )
                .as_bool()
            }
        })
        .await
        .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = kind;
        false
    }
}

#[cfg(any(windows, test))]
mod synth {
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;
    const MS: u32 = RATE / 1_000;
    const ATTACK: u32 = 8 * MS;
    const TAIL: u32 = 10 * MS;
    const FLOOR: f32 = 0.0001;

    // Same frequency, offset (ms), length (ms), gain and octave mix as earcons.ts.
    pub(super) struct Note(f32, u32, u32, f32, f32);

    pub(super) fn cue(kind: &str) -> Option<[Note; 2]> {
        Some(match kind {
            "start" | "test" => [
                Note(523.25, 0, 110, 0.055, 0.16),
                Note(659.25, 52, 150, 0.062, 0.14),
            ],
            "stop" => [
                Note(587.33, 0, 100, 0.05, 0.12),
                Note(783.99, 58, 160, 0.058, 0.12),
            ],
            "cancel" => [
                Note(392.0, 0, 85, 0.042, 0.06),
                Note(311.13, 45, 110, 0.036, 0.05),
            ],
            _ => return None,
        })
    }

    pub(super) fn wave(notes: [Note; 2]) -> Vec<u8> {
        let frames = notes.iter().map(|n| n.1 + n.2).max().unwrap_or(0) * MS + TAIL;
        let bytes = frames * 2;
        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&RATE.to_le_bytes());
        wav.extend_from_slice(&(RATE * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());

        for frame in 0..frames {
            let mut sample = 0.0;
            for &Note(hz, offset, duration, peak, octave) in &notes {
                let Some(i) = frame.checked_sub(offset * MS) else {
                    continue;
                };
                let end = duration * MS;
                if i >= end + TAIL {
                    continue;
                }
                let gain = if i < ATTACK {
                    FLOOR + (peak - FLOOR) * i as f32 / ATTACK as f32
                } else if i < end {
                    peak * (FLOOR / peak).powf((i - ATTACK) as f32 / (end - ATTACK) as f32)
                } else {
                    FLOOR
                };
                let phase = i as f32 * hz / RATE as f32;
                let triangle = 1.0 - 4.0 * ((phase * 2.0 + 0.25).fract() - 0.5).abs();
                sample += gain * ((phase * TAU).sin() + octave * triangle);
            }
            let pcm = (sample * i16::MAX as f32).round() as i16;
            wav.extend_from_slice(&pcm.to_le_bytes());
        }
        wav
    }
}

#[cfg(test)]
mod tests {
    use super::synth::{cue, wave};

    #[test]
    fn only_known_cues_are_accepted() {
        assert!(cue("file.wav").is_none());
        assert!(cue("").is_none());
        assert_eq!(wave(cue("test").unwrap()), wave(cue("start").unwrap()));
    }

    #[test]
    fn cues_have_expected_pcm_format_duration_and_gain() {
        for (kind, ms) in [("start", 212), ("stop", 228), ("cancel", 165)] {
            let wav = wave(cue(kind).unwrap());
            let field = |i| u32::from_le_bytes(wav[i..i + 4].try_into().unwrap());
            assert_eq!(&wav[..4], b"RIFF");
            assert_eq!(field(4) as usize + 8, wav.len());
            assert_eq!(&wav[8..16], b"WAVEfmt ");
            assert_eq!(field(16), 16);
            assert_eq!(&wav[20..24], &[1, 0, 1, 0]);
            assert_eq!(field(24), 48_000);
            assert_eq!(field(28), 96_000);
            assert_eq!(&wav[32..40], b"\x02\x00\x10\x00data");
            assert_eq!(field(40), ms * 96);
            assert_eq!(field(40) as usize + 44, wav.len());
            let peak = wav[44..]
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs())
                .max()
                .unwrap();
            assert!((1_000..2_500).contains(&peak), "{kind}: {peak}");
        }
    }
}
