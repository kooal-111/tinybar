import { useCallback, useEffect, useRef, useState } from 'react';
import {
  cancelDictation,
  hideCapsule,
  isTauri,
  listenEvent,
  pasteResult,
  setDictationTranslate,
  stopDictation,
} from '../lib/tauri';
import { formatDurationClock } from '../types';

const WAVE_WEIGHTS = [0.45, 0.72, 1.0, 0.88, 0.94, 0.68, 0.4];

export default function CapsuleWindow() {
  const inTauri = isTauri();
  const [recording, setRecording] = useState<boolean>(!inTauri);
  const [translateToEn, setTranslateToEn] = useState<boolean>(true);
  const [committed, setCommitted] = useState<string>(
    inTauri ? '' : 'Собери релизный билд и проверь потребление памяти в простое…'
  );
  const [partial, setPartial] = useState<string>('');
  const [translated, setTranslated] = useState<string | null>(
    inTauri ? null : 'Build the release binary and check idle RAM usage…'
  );
  const [elapsedMs, setElapsedMs] = useState<number>(inTauri ? 0 : 7000);
  const [audioLevel, setAudioLevel] = useState<number>(inTauri ? 0 : 0.62);
  const [targetWindow, setTargetWindow] = useState<string>('');
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const startedAtRef = useRef<number>(Date.now() - elapsedMs);

  // Event subscriptions from Rust backend
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      const u1 = await listenEvent('dictation:state', (ev) => {
        if (!active) return;
        setRecording(ev.recording);
        setTranslateToEn(ev.translate_to_en);
        setElapsedMs(ev.elapsed_ms);
        if (ev.target_window_title) setTargetWindow(ev.target_window_title);
        if (ev.recording) {
          setCommitted('');
          setPartial('');
          setTranslated(null);
          setErrorMsg(null);
          startedAtRef.current = Date.now() - ev.elapsed_ms;
        }
      });

      const u2 = await listenEvent('dictation:transcript', (ev) => {
        if (!active) return;
        setCommitted(ev.committed);
        setPartial(ev.partial);
        setTranslated(ev.translated);
      });

      const u3 = await listenEvent('audio:level', (ev) => {
        if (!active) return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
      });

      const u4 = await listenEvent('dictation:error', (ev) => {
        if (!active) return;
        setRecording(false);
        setErrorMsg(ev.message);
      });

      const list = [u1, u2, u3, u4];
      if (!active) {
        for (const fn of list) fn();
      } else {
        unlisteners.push(...list);
      }
    };

    void bind();

    return () => {
      active = false;
      for (const fn of unlisteners) fn();
    };
  }, []);

  // Elapsed timer while recording
  useEffect(() => {
    if (!recording) return;
    startedAtRef.current = Date.now() - elapsedMs;
    const id = window.setInterval(() => {
      setElapsedMs(Date.now() - startedAtRef.current);
      if (!inTauri) {
        setAudioLevel(0.28 + Math.random() * 0.65);
      }
    }, 220);
    return () => window.clearInterval(id);
  }, [recording, inTauri]);

  const handleInsert = useCallback(async () => {
    try {
      let textToPaste = '';
      if (recording) {
        const res = await stopDictation();
        textToPaste = (translateToEn && res.translated_text ? res.translated_text : res.text).trim();
      } else {
        const raw = [committed, partial].filter(Boolean).join(' ').trim();
        textToPaste = (translateToEn && translated ? translated : raw).trim();
      }
      if (textToPaste) {
        await pasteResult(textToPaste);
      }
      await hideCapsule();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Не удалось вставить текст');
    }
  }, [recording, translateToEn, committed, partial, translated]);

  const handleCancel = useCallback(async () => {
    try {
      if (recording) {
        await cancelDictation();
      }
      await hideCapsule();
    } catch {
      // Ignore hide failure
    }
  }, [recording]);

  // Keyboard shortcuts: Enter -> Insert, Escape -> Cancel
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        void handleCancel();
      } else if (e.key === 'Enter' && !e.shiftKey) {
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag === 'BUTTON') return;
        e.preventDefault();
        void handleInsert();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [handleCancel, handleInsert]);

  const handleToggleRuEn = () => {
    const next = !translateToEn;
    setTranslateToEn(next);
    if (recording) {
      void setDictationTranslate(next).catch(() => {
        // Ignore if stream just ended
      });
    }
  };

  const liveLine = errorMsg
    ? errorMsg
    : translateToEn && translated
      ? translated
      : [committed, partial].filter(Boolean).join(' ').trim() ||
        (targetWindow ? `Слушаю для: ${targetWindow}` : 'Слушаю… говорите');

  return (
    <div className="capsule-shell">
      <div
        className="capsule"
        role="region"
        aria-label="Капсула голосовой диктовки"
        data-tauri-drag-region
      >
        <span
          className={`capsule-dot${recording ? ' pulse' : ' idle'}`}
          aria-hidden="true"
          data-tauri-drag-region
        />

        <div className={`wave${recording ? '' : ' idle'}`} aria-hidden="true" data-tauri-drag-region>
          {WAVE_WEIGHTS.map((w, idx) => {
            const h = recording ? Math.max(4, Math.min(17, Math.round(4 + audioLevel * 13 * w))) : 4;
            return <span key={idx} style={{ height: `${h}px` }} />;
          })}
        </div>

        <div
          className={`capsule-text${errorMsg ? ' err' : !committed && !partial && !translated ? ' muted' : ''}`}
          title={liveLine}
          aria-live="polite"
          data-tauri-drag-region
        >
          {liveLine}
        </div>

        <button
          type="button"
          className={`toggle-pill btn-sm${translateToEn ? ' active' : ''}`}
          aria-pressed={translateToEn}
          onClick={handleToggleRuEn}
        >
          RU → EN
        </button>

        <span className="capsule-timer tabular" data-tauri-drag-region>
          {formatDurationClock(elapsedMs)}
        </span>

        <button type="button" className="btn btn-primary btn-sm" onClick={() => void handleInsert()}>
          Вставить
        </button>

        <button
          type="button"
          className="btn btn-sm"
          aria-label="Отменить диктовку"
          onClick={() => void handleCancel()}
        >
          Esc
        </button>
      </div>
    </div>
  );
}
