import type { RefObject } from 'react';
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
  /** Color theme: 'voice' (coral-rose -> warm amber-cyan aura) or 'cyan' (cool ice-cyan). */
  palette?: 'voice' | 'cyan';
  /** Optional DOM container whose `--voice-energy` CSS custom property is updated at 60 FPS without React re-renders. */
  auraTargetRef?: RefObject<HTMLElement | null>;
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
  auraTargetRef,
  className,
}: VoiceSpectrumCanvasProps) {
  const spec = VARIANT_SPECS[variant];
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const latestRef = useRef({ active, level, bands, palette });
  latestRef.current = { active, level, bands, palette };

  const barsRef = useRef<Float32Array>(new Float32Array(spec.barCount));
  const peaksRef = useRef<Float32Array>(new Float32Array(spec.barCount));
  const energyRef = useRef<number>(0);
  const wakeLoopRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    if (barsRef.current.length !== spec.barCount) {
      barsRef.current = new Float32Array(spec.barCount);
      peaksRef.current = new Float32Array(spec.barCount);
    }
  }, [spec.barCount]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let rafId: number | null = null;
    let running = false;
    let lastTs = performance.now();
    let phase = 0;

    const mediaQuery =
      typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(prefers-reduced-motion: reduce)')
        : null;

    const drawFrame = (now: number) => {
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

      const bars = barsRef.current;
      const peaks = peaksRef.current;
      const n = spec.barCount;
      let maxVal = 0;
      let sumVal = 0;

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
        sumVal += bars[i];
      }

      // Smooth overall voice energy for ambient perimeter aura (0..1)
      const avgEnergy = isAct ? Math.min(1, (sumVal / Math.max(1, n)) * 1.65) : 0;
      const eAlpha = avgEnergy >= energyRef.current ? 0.34 : 0.12;
      energyRef.current += (avgEnergy - energyRef.current) * eAlpha;
      if (energyRef.current < 0.003) energyRef.current = 0;

      if (auraTargetRef?.current) {
        auraTargetRef.current.style.setProperty(
          '--voice-energy',
          energyRef.current.toFixed(3)
        );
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

        if (pal === 'cyan') {
          const alpha = isAct ? 0.34 + val * 0.66 : 0.22;
          ctx.fillStyle = isLight
            ? `rgba(0, 98, 184, ${alpha.toFixed(3)})`
            : `rgba(76, 201, 255, ${alpha.toFixed(3)})`;
        } else {
          if (!isAct && val < 0.02) {
            ctx.fillStyle = isLight ? 'rgba(15, 23, 42, 0.20)' : 'rgba(255, 255, 255, 0.22)';
          } else {
            // Smooth dynamic gradient from coral-rose core to electric ice-cyan tips on strong formants
            const grad = ctx.createLinearGradient(0, y, 0, y + h);
            const alpha = Math.min(1, 0.42 + val * 0.58);
            if (isLight) {
              grad.addColorStop(0, `rgba(214, 48, 49, ${alpha.toFixed(3)})`);
              grad.addColorStop(0.5, `rgba(225, 65, 58, ${Math.min(1, alpha + 0.1).toFixed(3)})`);
              grad.addColorStop(1, `rgba(0, 98, 184, ${(alpha * 0.88).toFixed(3)})`);
            } else {
              grad.addColorStop(0, `rgba(255, 132, 124, ${alpha.toFixed(3)})`);
              grad.addColorStop(0.52, `rgba(255, 98, 108, ${Math.min(1, alpha + 0.12).toFixed(3)})`);
              grad.addColorStop(1, `rgba(92, 209, 255, ${(alpha * 0.9).toFixed(3)})`);
            }
            ctx.fillStyle = grad;
          }
        }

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
        (isAct || maxVal > 0.004 || energyRef.current > 0.004);

      if (shouldContinue) {
        rafId = window.requestAnimationFrame(drawFrame);
      } else {
        running = false;
        rafId = null;
        if (auraTargetRef?.current) {
          auraTargetRef.current.style.setProperty('--voice-energy', '0');
        }
      }
    };

    const ensureRunning = () => {
      if (running) return;
      if (typeof document !== 'undefined' && document.hidden) return;
      running = true;
      lastTs = performance.now();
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
      } else if (latestRef.current.active) {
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
      if (auraTargetRef?.current) {
        auraTargetRef.current.style.setProperty('--voice-energy', '0');
      }
    };
  }, [spec.width, spec.height, spec.barCount, spec.barWidth, spec.gap, variant, auraTargetRef]);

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
