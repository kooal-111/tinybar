import { useEffect, useRef } from 'react';

export type SpectrumVariant = 'capsule' | 'studio' | 'subtitles' | 'meter';

export interface VoiceSpectrumCanvasProps {
  /** Whether live audio capture/playback is currently active. Halts rAF at 0% CPU when false & settled. */
  active: boolean;
  /** Normalized RMS voice level in 0..1. */
  level: number;
  /** Optional 16-band real-time Constant-Q vocal spectrum from Rust (`audio:level`). */
  bands?: readonly number[] | null;
  /** Layout preset controlling bar count, symmetry, and geometry. */
  variant?: SpectrumVariant;
  palette?: 'voice' | 'neutral';
  className?: string;
}

const VARIANT_SPECS: Record<
  SpectrumVariant,
  { width: number; height: number; barCount: number; barWidth: number; gap: number }
> = {
  capsule: { width: 76, height: 26, barCount: 16, barWidth: 3, gap: 1.8 },
  subtitles: { width: 58, height: 22, barCount: 12, barWidth: 3, gap: 1.8 },
  studio: { width: 208, height: 36, barCount: 28, barWidth: 4, gap: 3.4 },
  meter: { width: 236, height: 34, barCount: 30, barWidth: 4.2, gap: 3.6 },
};

// Center-weighted vocal envelope so symmetric capsule waves look organic like Wispr Flow / Superwhisper
function centerEnvelope(normPos: number): number {
  const d = Math.abs(normPos * 2 - 1);
  return 0.42 + 0.58 * Math.cos(d * Math.PI * 0.48);
}

/**
 * Maps 16 log-spaced vocal harmonic bands onto `barCount` symmetric center-focused bars
 * (fundamental & rich formants near the center, crisp upper harmonics & sibilants toward the wings).
 */
function sampleTargetBar(
  barIdx: number,
  barCount: number,
  level: number,
  bands: readonly number[] | null | undefined,
  phase: number,
  reducedMotion: boolean
): number {
  const norm = barCount > 1 ? barIdx / (barCount - 1) : 0.5;
  const distFromCenter = Math.abs(norm * 2 - 1); // 0 at center -> 1 at edges
  const env = centerEnvelope(norm);

  if (bands && bands.length >= 8) {
    // Map center -> rich vocal core (bands 2..9), wings -> fundamental & crisp sibilants (bands 0..1 & 10..15)
    const bandPos = distFromCenter * (bands.length - 1);
    const i0 = Math.min(bands.length - 1, Math.floor(bandPos));
    const i1 = Math.min(bands.length - 1, i0 + 1);
    const frac = bandPos - i0;
    const rawBand = bands[i0] * (1 - frac) + bands[i1] * frac;
    // Slight left/right harmonic shimmer offset so stereo symmetry feels alive rather than robotic
    const microShimmer = reducedMotion
      ? 0
      : Math.sin(phase * 3.1 + barIdx * 0.75) * 0.045 * Math.min(1, level * 1.6);
    return Math.max(0, Math.min(1, (rawBand * 0.82 + level * 0.26) * env + microShimmer));
  }

  // Fallback when only scalar `level` is supplied: multi-harmonic standing wave driven by real level
  if (level <= 0.01) return 0;
  const h1 = Math.sin(phase * 5.2 + barIdx * 0.62) * 0.5 + 0.5;
  const h2 = Math.cos(phase * 8.3 - barIdx * 1.05) * 0.5 + 0.5;
  const wave = reducedMotion ? 0.75 : 0.38 + 0.62 * (h1 * 0.65 + h2 * 0.35);
  return Math.max(0, Math.min(1, level * wave * env));
}

export default function VoiceSpectrumCanvas({
  active,
  level,
  bands,
  variant = 'capsule',
  palette = 'voice',
  className,
}: VoiceSpectrumCanvasProps) {
  const spec = VARIANT_SPECS[variant];
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const latestRef = useRef({ active, level, bands, palette });
  latestRef.current = { active, level, bands, palette };

  const wakeLoopRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const bars = new Float32Array(spec.barCount);
    const peaks = new Float32Array(spec.barCount);
    let rafId: number | null = null;
    let running = false;
    let lastTs = performance.now();
    let phase = 0;

    const mediaQuery =
      typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(prefers-reduced-motion: reduce)')
        : null;

    const drawFrame = (now: number) => {
      // Native level events arrive at ~30 Hz. Avoid repainting at 120/144 Hz.
      if (running && now - lastTs < 1000 / 30 - 1) {
        rafId = window.requestAnimationFrame(drawFrame);
        return;
      }
      const dt = Math.min(0.064, Math.max(0.004, (now - lastTs) / 1000));
      lastTs = now;
      const reducedMotion = Boolean(mediaQuery?.matches);
      const { active: isAct, level: lvl, bands: bnds, palette: pal } = latestRef.current;

      if (isAct && !reducedMotion) {
        phase += dt * (1.8 + lvl * 2.6);
      }

      const dpr = typeof window !== 'undefined' ? Math.min(3, window.devicePixelRatio || 1) : 1;
      const targetW = Math.round(spec.width * dpr);
      const targetH = Math.round(spec.height * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, spec.width, spec.height);

      const n = spec.barCount;
      let maxVal = 0;

      // Time-step-invariant spring attack / release coefficients
      const attackAlpha = reducedMotion ? 0.85 : 1 - Math.pow(0.0012, dt);
      const releaseAlpha = reducedMotion ? 0.65 : 1 - Math.pow(0.0018, dt * 0.28);

      for (let i = 0; i < n; i++) {
        let target = 0;
        if (isAct) {
          const voiceVal = sampleTargetBar(i, n, lvl, bnds, phase, reducedMotion);
          // Subtle living breathing baseline while mic is open and waiting for speech
          const idleBreath = reducedMotion
            ? 0.06
            : 0.045 + 0.04 * Math.sin(phase * 1.9 + i * 0.48) * centerEnvelope(i / Math.max(1, n - 1));
          target = Math.max(idleBreath, voiceVal);
        }

        const prev = bars[i];
        const alpha = target >= prev ? attackAlpha : releaseAlpha;
        const next = prev + (target - prev) * alpha;
        bars[i] = next < 0.002 ? 0 : next;

        if (bars[i] >= peaks[i]) {
          peaks[i] = bars[i];
        } else {
          peaks[i] = Math.max(0, peaks[i] - dt * 0.52);
        }

        if (bars[i] > maxVal) maxVal = bars[i];
      }

      const isLight =
        typeof document !== 'undefined' &&
        document.documentElement.getAttribute('data-theme') === 'light';

      const totalBarsW = n * spec.barWidth + (n - 1) * spec.gap;
      const startX = Math.max(0, (spec.width - totalBarsW) * 0.5);
      const midY = spec.height * 0.5;
      const minBarH = 3.2;
      const maxBarH = spec.height - 3;

      for (let i = 0; i < n; i++) {
        const val = bars[i];
        const h = Math.max(minBarH, minBarH + val * (maxBarH - minBarH));
        const x = startX + i * (spec.barWidth + spec.gap);
        const y = midY - h * 0.5;
        const r = Math.min(spec.barWidth * 0.5, h * 0.5);

        // A single flat fill avoids allocating a gradient for every bar on every frame.
        ctx.fillStyle = pal === 'neutral' || !isAct
          ? (isLight ? '#48484a' : '#dedee3')
          : (isLight ? '#cd3734' : '#ff7777');
        ctx.globalAlpha = isAct ? Math.min(1, 0.44 + val * 0.66) : 0.22;
        ctx.beginPath();
        ctx.roundRect(x, y, spec.barWidth, h, r);
        ctx.fill();

        // Subtle peak-hold specular dot on studio/meter variants when speaking energetically
        if ((variant === 'studio' || variant === 'meter') && peaks[i] > 0.24 && peaks[i] > val + 0.05) {
          const ph = minBarH + peaks[i] * (maxBarH - minBarH);
          const pyTop = Math.max(1, midY - ph * 0.5 - 2);
          ctx.fillStyle = isLight ? 'rgba(214, 48, 49, 0.45)' : 'rgba(255, 178, 178, 0.55)';
          ctx.beginPath();
          ctx.roundRect(x, pyTop, spec.barWidth, 1.6, 0.8);
          ctx.fill();
        }
      }

      ctx.restore();

      const shouldContinue =
        typeof document !== 'undefined' &&
        !document.hidden &&
        (isAct || maxVal > 0.004);

      if (shouldContinue) {
        running = true;
        rafId = window.requestAnimationFrame(drawFrame);
      } else {
        running = false;
        rafId = null;
      }
    };

    const ensureRunning = () => {
      if (running) return;
      if (typeof document !== 'undefined' && document.hidden) return;
      running = true;
      lastTs = performance.now() - 1000 / 30;
      rafId = window.requestAnimationFrame(drawFrame);
    };

    wakeLoopRef.current = ensureRunning;
    // Always paint initial resting state once; continues only if active
    drawFrame(performance.now());

    const onVisibility = () => {
      if (document.hidden) {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        running = false;
      } else {
        ensureRunning();
      }
    };

    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      wakeLoopRef.current = null;
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
      }
    };
  }, [spec.width, spec.height, spec.barCount, spec.barWidth, spec.gap, variant]);

  // Wake rAF loop whenever `active`, `level`, or `bands` updates
  useEffect(() => {
    wakeLoopRef.current?.();
  }, [active, level, bands, palette]);

  return (
    <canvas
      ref={canvasRef}
      width={spec.width}
      height={spec.height}
      style={{ width: `${spec.width}px`, height: `${spec.height}px` }}
      className={`voice-spectrum-canvas variant-${variant}${active ? ' is-active' : ''}${
        className ? ` ${className}` : ''
      }`}
      aria-hidden="true"
    />
  );
}
