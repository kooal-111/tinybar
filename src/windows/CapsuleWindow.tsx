import { useCallback, useEffect, useRef, useState } from 'react';
import { CheckIcon, CloseIcon } from '../components/ui/Icons';
import LiveTranscriptText from '../components/ui/LiveTranscriptText';
import VoiceSpectrumCanvas from '../components/ui/VoiceSpectrumCanvas';
import { playEarcon } from '../lib/earcons';
import {
  cancelDictation,
  extractErrorMessage,
  getSettings,
  hideCapsule,
  isTauri,
  listenEvent,
  pasteResult,
  setDictationTranslate,
  stopDictation,
  synthesizeMockVoiceFrame,
} from '../lib/tauri';
import type { DictationMode } from '../types';
import { formatDurationClock } from '../types';

export default function CapsuleWindow() {
  const inTauri = isTauri();
  const [recording, setRecording] = useState<boolean>(!inTauri);
  const [dictationMode, setDictationMode] = useState<DictationMode>('toggle');
  const [translateToEn, setTranslateToEn] = useState<boolean>(true);
  const [committed, setCommitted] = useState<string>(
    inTauri ? '' : 'Собери релизный билд и проверь потребление памяти'
  );
  const [partial, setPartial] = useState<string>(inTauri ? '' : 'в простое…');
  const [translated, setTranslated] = useState<string | null>(
    inTauri ? null : 'Build the release binary and check idle RAM usage'
  );
  const [elapsedMs, setElapsedMs] = useState<number>(inTauri ? 0 : 7200);
  const [audioLevel, setAudioLevel] = useState<number>(inTauri ? 0 : 0.64);
  const [audioBands, setAudioBands] = useState<number[] | null>(() =>
    inTauri ? null : synthesizeMockVoiceFrame(1.4).bands
  );
  const [targetWindow, setTargetWindow] = useState<string>(
    inTauri ? '' : 'VS Code — README.md'
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const capsuleRef = useRef<HTMLDivElement | null>(null);
  const startedAtRef = useRef<number>(Date.now() - elapsedMs);
  const submittingRef = useRef<boolean>(false);
  const wasRecordingRef = useRef<boolean>(!inTauri);
  const soundCuesRef = useRef<boolean>(true);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    getSettings()
      .then((s) => {
        if (active) soundCuesRef.current = s.sound_cues ?? true;
      })
      .catch(() => {});

    const bind = async () => {
      const u0 = await listenEvent('settings:changed', (next) => {
        if (active) soundCuesRef.current = next.sound_cues ?? true;
      });

      const u1 = await listenEvent('dictation:state', (ev) => {
        if (!active) return;
        const prevRec = wasRecordingRef.current;
        wasRecordingRef.current = ev.recording;
        setRecording(ev.recording);
        if (ev.dictation_mode) {
          setDictationMode(ev.dictation_mode);
        }
        setTranslateToEn(ev.translate_to_en);
        setElapsedMs(ev.elapsed_ms);
        if (ev.target_window_title) setTargetWindow(ev.target_window_title);

        if (ev.recording) {
          submittingRef.current = false;
          setCommitted('');
          setPartial('');
          setTranslated(null);
          setErrorMsg(null);
          startedAtRef.current = Date.now() - ev.elapsed_ms;
          if (!prevRec && ev.mode === 'quick') {
            playEarcon('start', soundCuesRef.current);
          }
        } else {
          setAudioLevel(0);
          setAudioBands(null);
        }
      });

      const u2 = await listenEvent('dictation:transcript', (ev) => {
        if (!active) return;
        setCommitted(ev.committed);
        if (ev.partial || ev.translated === null) {
          setPartial(ev.partial);
        }
        if (ev.translated !== null) {
          setTranslated(ev.translated);
        } else if (!ev.committed && !ev.partial) {
          setTranslated(null);
        }
      });

      const u3 = await listenEvent('audio:level', (ev) => {
        if (!active) return;
        if (ev.source && ev.source !== 'mic') return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
      });

      const u4 = await listenEvent('dictation:error', (ev) => {
        if (!active) return;
        wasRecordingRef.current = false;
        setRecording(false);
        setErrorMsg(ev.message);
      });

      const list = [u0, u1, u2, u3, u4];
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

  useEffect(() => {
    if (!recording) return;
    startedAtRef.current = Date.now() - elapsedMs;
    const intervalMs = inTauri ? 200 : 48;
    const id = window.setInterval(() => {
      const nowElapsed = Date.now() - startedAtRef.current;
      setElapsedMs(nowElapsed);
      if (!inTauri) {
        const frame = synthesizeMockVoiceFrame(nowElapsed / 1000);
        setAudioLevel(frame.level);
        setAudioBands(frame.bands);
      }
    }, intervalMs);
    return () => window.clearInterval(id);
  }, [recording, inTauri]);

  const handleInsert = useCallback(async () => {
    if (submittingRef.current) return;
    submittingRef.current = true;
    playEarcon('stop', soundCuesRef.current);
    try {
      let textToPaste = '';
      if (recording) {
        const res = await stopDictation();
        textToPaste = (
          translateToEn && res.translated_text ? res.translated_text : res.text
        ).trim();
      } else {
        const raw = [committed, partial].filter(Boolean).join(' ').trim();
        textToPaste = (translateToEn && translated ? translated : raw).trim();
      }
      if (textToPaste) {
        await pasteResult(textToPaste);
      }
      await hideCapsule();
    } catch (err) {
      setErrorMsg(extractErrorMessage(err, 'Не удалось вставить текст'));
    } finally {
      submittingRef.current = false;
    }
  }, [recording, translateToEn, committed, partial, translated]);

  const handleCancel = useCallback(async () => {
    playEarcon('cancel', soundCuesRef.current);
    try {
      if (recording) {
        await cancelDictation();
      }
      await hideCapsule();
    } catch {
      // Ignore hide failure
    }
  }, [recording]);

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
      void setDictationTranslate(next).catch(() => {});
    }
  };

  const hasLiveTranslation = Boolean(translateToEn && translated && translated.trim());
  const spokenSummary = [committed, partial].filter(Boolean).join(' ').trim();
  const placeholderText = targetWindow
    ? `Слушаю для ${targetWindow}…`
    : 'Слушаю… говорите естественно';

  return (
    <div className="capsule-shell">
      <div
        ref={capsuleRef}
        className={`capsule${recording ? ' is-recording' : ''}`}
        role="region"
        aria-label="Капсула голосовой диктовки"
        data-tauri-drag-region
      >
        <span
          className={`capsule-dot${recording ? ' pulse' : ' idle'}`}
          aria-hidden="true"
          data-tauri-drag-region
        />

        <div data-tauri-drag-region>
          <VoiceSpectrumCanvas
            active={recording}
            level={audioLevel}
            bands={audioBands}
            variant="capsule"
            palette="voice"
            auraTargetRef={capsuleRef}
          />
        </div>

        <div className="capsule-text-col" data-tauri-drag-region>
          {errorMsg ? (
            <span className="capsule-text err" role="alert" data-tauri-drag-region>
              {errorMsg}
            </span>
          ) : hasLiveTranslation ? (
            <>
              <LiveTranscriptText
                committed={translated ?? ''}
                partial={partial ? `(${partial})` : ''}
                placeholder={placeholderText}
                active={recording}
                singleLine
              />
              {spokenSummary && (
                <span className="capsule-subtext" data-tauri-drag-region>
                  {spokenSummary}
                </span>
              )}
            </>
          ) : (
            <LiveTranscriptText
              committed={committed}
              partial={partial}
              placeholder={placeholderText}
              active={recording}
              singleLine
            />
          )}
        </div>

        <span className="capsule-timer tabular mono" data-tauri-drag-region>
          {formatDurationClock(elapsedMs)}
        </span>

        <button
          type="button"
          className={`chip${translateToEn ? ' active' : ''}`}
          style={{ padding: '3px 8px', minHeight: 26, fontSize: '11px' }}
          aria-pressed={translateToEn}
          title="Живой перевод речи на английский (RU → EN)"
          onClick={handleToggleRuEn}
        >
          RU→EN
        </button>

        <button
          type="button"
          className="btn btn-xs btn-primary"
          aria-label="Остановить и вставить промпт (Enter)"
          title="Enter — остановить и вставить в активное окно"
          onClick={() => void handleInsert()}
        >
          <CheckIcon size={12.5} />
          <span>Вставить</span>
        </button>

        <button
          type="button"
          className="sub-icon-btn close"
          style={{ width: 26, height: 26 }}
          aria-label="Отменить диктовку (Esc)"
          title="Esc — отменить диктовку"
          onClick={() => void handleCancel()}
        >
          <CloseIcon size={12.5} />
        </button>
      </div>

      <div className="capsule-meta-bar" aria-hidden="true">
        <span className="capsule-hint-pill">
          {targetWindow && (
            <>
              <span className="capsule-target-tag">{`→ ${targetWindow}`}</span>
              <span>•</span>
            </>
          )}
          {dictationMode === 'hold' ? (
            <span>Отпустите хоткей — вставить</span>
          ) : (
            <>
              <span className="kbd">Enter</span>
              <span>вставить</span>
            </>
          )}
          <span>•</span>
          <span className="kbd">Esc</span>
          <span>отмена</span>
        </span>
      </div>
    </div>
  );
}
