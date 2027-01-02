import { t } from '../lib/i18n';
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
  bindOverlayEvents,
  listenEvent,
  setDictationTranslate,
  stopDictation,
  synthesizeMockVoiceFrame,
} from '../lib/tauri';
import type { AppSettings, DictationMode } from '../types';
import { formatDurationClock } from '../types';

export default function CapsuleWindow() {
  const inTauri = isTauri();
  const [recording, setRecording] = useState<boolean>(!inTauri);
  const [dictationMode, setDictationMode] = useState<DictationMode>('toggle');
  const [pastePolicy, setPastePolicy] = useState<AppSettings['quick_paste_policy']>('allow');
  const [translateToEn, setTranslateToEn] = useState<boolean>(true);
  const [committed, setCommitted] = useState<string>(
    inTauri ? '' : 'Проверь расход памяти'
  );
  const [partial, setPartial] = useState<string>(inTauri ? '' : 'в простое…');
  const [translated, setTranslated] = useState<string | null>(
    inTauri ? null : 'Check memory usage while idle'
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

  const startedAtRef = useRef<number>(Date.now() - elapsedMs);
  const submittingRef = useRef<boolean>(false);
  const wasRecordingRef = useRef<boolean>(!inTauri);
  const soundCuesRef = useRef<boolean>(true);

  useEffect(() => {
    let active = true;

    getSettings()
      .then((s) => {
        if (!active) return;
        soundCuesRef.current = s.sound_cues ?? true;
        setPastePolicy(s.quick_paste_policy);
      })
      .catch(() => {});

    const unbind = bindOverlayEvents(
      listenEvent('settings:changed', (next) => {
        if (!active) return;
        soundCuesRef.current = next.sound_cues ?? true;
        setPastePolicy(next.quick_paste_policy);
      }),
      listenEvent('dictation:state', (ev) => {
        if (!active || ev.mode !== 'quick') return;
        const prevRec = wasRecordingRef.current;
        wasRecordingRef.current = ev.recording;
        setRecording(ev.recording);
        if (ev.dictation_mode) {
          setDictationMode(ev.dictation_mode);
        }
        setTranslateToEn(ev.translate_to_en);
        setElapsedMs(ev.elapsed_ms);
        if (ev.recording && !prevRec) {
          setTargetWindow(ev.target_window_title ?? '');
          submittingRef.current = false;
          setCommitted('');
          setPartial('');
          setTranslated(null);
          setErrorMsg(null);
          startedAtRef.current = Date.now() - ev.elapsed_ms;
          playEarcon('start', soundCuesRef.current);
        } else if (!ev.recording) {
          setAudioLevel(0);
          setAudioBands(null);
        }
      }),
      listenEvent('dictation:transcript', (ev) => {
        if (!active || ev.mode === 'studio') return;
        if (!wasRecordingRef.current || ev.partial || ev.translated === null) {
          setCommitted(ev.committed);
          setPartial(ev.partial);
        }
        if (ev.translated !== null) {
          setTranslated(ev.translated);
        } else if (!ev.committed && !ev.partial) {
          setTranslated(null);
        }
      }),
      listenEvent('audio:level', (ev) => {
        if (!active || !wasRecordingRef.current) return;
        if (ev.source && ev.source !== 'mic') return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
      }),
      listenEvent('dictation:error', (ev) => {
        if (!active) return;
        wasRecordingRef.current = false;
        setRecording(false);
        setErrorMsg(ev.message);
      }),
    );

    return () => {
      active = false;
      unbind();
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
    if (submittingRef.current || !recording) return;
    submittingRef.current = true;
    playEarcon('stop', soundCuesRef.current);
    try {
      await stopDictation();
      if (!inTauri) await hideCapsule();
    } catch (err) {
      setErrorMsg(extractErrorMessage(err, t('Не удалось завершить диктовку')));
    } finally {
      submittingRef.current = false;
    }
  }, [recording, inTauri]);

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

  const action = pastePolicy === 'never' ? t('В историю') : pastePolicy === 'ask' ? t('Просмотр') : t('Вставить');
  const hasLiveTranslation = Boolean(translateToEn && translated && translated.trim());
  const spokenSummary = [committed, partial].filter(Boolean).join(' ').trim();
  const placeholderText = targetWindow
    ? t('Слушаю для {target}…', { target: targetWindow })
    : t('Слушаю… говорите естественно');

  return (
    <div className="capsule-shell">
      <div
        className={`capsule${recording ? ' is-recording' : ''}`}
        role="region"
        aria-label={t('Капсула голосовой диктовки')}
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
          title={t('Живой перевод речи на английский (RU → EN)')}
          onClick={handleToggleRuEn}
        >
          RU→EN
        </button>

        <button
          type="button"
          className="btn btn-xs btn-primary"
          aria-label={t('Завершить диктовку — {action}', { action })}
          title={action}
          disabled={!recording}
          onClick={() => void handleInsert()}
        >
          <CheckIcon size={12.5} />
          <span>{action}</span>
        </button>

        <button
          type="button"
          className="sub-icon-btn close"
          style={{ width: 26, height: 26 }}
          aria-label={t('Отменить диктовку (Esc)')}
          title={t('Esc — отменить диктовку')}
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
            <span>{t('Отпустите хоткей — {action}', { action: action.toLowerCase() })}</span>
          ) : (
            <>
              <span className="kbd">Enter</span>
              <span>{action.toLowerCase()}</span>
            </>
          )}
          <span>•</span>
          <span className="kbd">Esc</span>
          <span>{t('отмена')}</span>
        </span>
      </div>
    </div>
  );
}
