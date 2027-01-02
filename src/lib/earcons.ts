/**
 * TinyBar cues use native Windows playback when available. Keep the Web Audio
 * fallback in sync with the timing and gain in src-tauri/src/earcons.rs.
 *
 * Uses soft sine + gentle triangle harmonics with click-free exponential
 * envelopes at subtle headphone-friendly gain (<= 0.065).
 */
import { isTauri } from './tauri';

export type EarconKind = 'start' | 'stop' | 'cancel' | 'test';

let sharedCtx: AudioContext | null = null;
let suspendTimer: number | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  if (!sharedCtx || sharedCtx.state === 'closed') {
    sharedCtx = new Ctor();
  }
  return sharedCtx;
}

function scheduleNote(
  ctx: AudioContext,
  freqHz: number,
  startOffsetSec: number,
  durationSec: number,
  peakGain: number,
  overtoneRatio = 0.18
): void {
  const t0 = ctx.currentTime + startOffsetSec;
  const tAttack = t0 + 0.008;
  const tEnd = t0 + durationSec;

  const master = ctx.createGain();
  master.gain.setValueAtTime(0.0001, t0);
  master.gain.linearRampToValueAtTime(peakGain, tAttack);
  master.gain.exponentialRampToValueAtTime(0.0001, tEnd);
  master.connect(ctx.destination);

  // Fundamental warm glass-sine
  const osc1 = ctx.createOscillator();
  osc1.type = 'sine';
  osc1.frequency.setValueAtTime(freqHz, t0);
  osc1.connect(master);
  osc1.start(t0);
  osc1.stop(tEnd + 0.01);

  // Subtle octave harmonic for tactile presence on laptop speakers
  if (overtoneRatio > 0) {
    const subGain = ctx.createGain();
    subGain.gain.setValueAtTime(overtoneRatio, t0);
    subGain.connect(master);

    const osc2 = ctx.createOscillator();
    osc2.type = 'triangle';
    osc2.frequency.setValueAtTime(freqHz * 2, t0);
    osc2.connect(subGain);
    osc2.start(t0);
    osc2.stop(tEnd + 0.01);
  }
}

export function playEarcon(kind: EarconKind, enabled = true): void {
  if (!enabled) return;
  if (isTauri() && /Windows/i.test(navigator.userAgent)) {
    void import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke<boolean>('play_earcon', { kind }))
      .catch(() => false)
      .then((played) => {
        if (!played) playWebEarcon(kind);
      });
    return;
  }
  playWebEarcon(kind);
}

function playWebEarcon(kind: EarconKind): void {
  try {
    const ctx = getAudioContext();
    if (!ctx) return;

    if (ctx.state === 'suspended') {
      void ctx.resume().catch(() => {});
    }

    if (suspendTimer !== null) {
      window.clearTimeout(suspendTimer);
    }

    switch (kind) {
      case 'start':
      case 'test':
        // Ascending velvety major-third glass interval (C5 -> E5)
        scheduleNote(ctx, 523.25, 0.0, 0.11, 0.055, 0.16);
        scheduleNote(ctx, 659.25, 0.052, 0.15, 0.062, 0.14);
        break;
      case 'stop':
        // Warm resolving fifth interval (D5 -> G5)
        scheduleNote(ctx, 587.33, 0.0, 0.1, 0.05, 0.12);
        scheduleNote(ctx, 783.99, 0.058, 0.16, 0.058, 0.12);
        break;
      case 'cancel':
        // Soft descending muted woody tap (G4 -> Eb4)
        scheduleNote(ctx, 392.0, 0.0, 0.085, 0.042, 0.06);
        scheduleNote(ctx, 311.13, 0.045, 0.11, 0.036, 0.05);
        break;
    }

    // Auto-suspend AudioContext after playback so background OS audio/power stays untouched
    suspendTimer = window.setTimeout(() => {
      suspendTimer = null;
      if (sharedCtx && sharedCtx.state === 'running') {
        void sharedCtx.suspend().catch(() => {});
      }
    }, 650);
  } catch {
    // Ignore Web Audio policy errors silently
  }
}
