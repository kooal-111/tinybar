import { useEffect, useMemo, useRef, useState } from 'react';
import { playEarcon } from '../lib/earcons';
import { formatPromptPreset } from '../lib/promptPresets';
import {
  copyText,
  extractErrorMessage,
  listenEvent,
  pasteResult,
  setDictationTranslate,
  startDictation,
  stopDictation,
} from '../lib/tauri';
import type { AppSettings, DictationMode, PromptPreset } from '../types';
import { DICTATION_LANGUAGES, formatDurationClock, pluralRu } from '../types';
import {
  MicIcon,
  PasteArrowIcon,
  SparklesIcon,
  StopSquareIcon,
} from './ui/Icons';
import LiveTranscriptText from './ui/LiveTranscriptText';
import SegmentedControl from './ui/SegmentedControl';
import TactileCopyButton from './ui/TactileCopyButton';
import VoiceSpectrumCanvas from './ui/VoiceSpectrumCanvas';

interface PromptStudioProps {
  settings: AppSettings;
  audioLevel: number;
  audioBands?: readonly number[] | null;
  initialText?: string;
  onInitialTextConsumed?: () => void;
  onUpdateSettings?: (next: AppSettings) => Promise<void>;
  onToast: (msg: string) => void;
}

const IS_TAURI_RUNTIME =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const DEFAULT_RU = IS_TAURI_RUNTIME
  ? ''
  : 'Проверь обработчик авторизации в бэкенде, найди причину редкого сброса сессии при обновлении токена и добавь регрессионный тест без изменения публичного API.';
const DEFAULT_EN = IS_TAURI_RUNTIME
  ? ''
  : 'Review the authentication handler on the backend, find the cause of the intermittent session drop during token refresh, and add a regression test without changing the public API.';

export default function PromptStudio({
  settings,
  audioLevel,
  audioBands,
  initialText,
  onInitialTextConsumed,
  onUpdateSettings,
  onToast,
}: PromptStudioProps) {
  const [lang, setLang] = useState<string>(settings.dictation_lang || 'auto');
  const [translateToEn, setTranslateToEn] = useState<boolean>(true);
  const [preset, setPreset] = useState<PromptPreset>('raw');
  const [sourceText, setSourceText] = useState<string>(DEFAULT_RU);
  const [partialText, setPartialText] = useState<string>('');
  const [translatedBase, setTranslatedBase] = useState<string>(DEFAULT_EN);
  const [recording, setRecording] = useState<boolean>(false);
  const [elapsedMs, setElapsedMs] = useState<number>(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [detectedLang, setDetectedLang] = useState<string | null>(null);
  const lastStartedRef = useRef<number>(0);
  const stageRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!recording && settings.dictation_lang) {
      setLang(settings.dictation_lang);
    }
  }, [settings.dictation_lang, recording]);

  useEffect(() => {
    if (initialText && initialText.trim()) {
      setSourceText(initialText);
      setPartialText('');
      setTranslatedBase('');
      onInitialTextConsumed?.();
    }
  }, [initialText, onInitialTextConsumed]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      try {
        const u1 = await listenEvent('dictation:state', (ev) => {
          if (!active || ev.mode !== 'studio') return;
          setRecording(ev.recording);
          setElapsedMs(ev.elapsed_ms);
          if (ev.detected_lang) setDetectedLang(ev.detected_lang);
        });
        if (!active) {
          u1();
          return;
        }
        unlisteners.push(u1);

        const u2 = await listenEvent('dictation:transcript', (ev) => {
          if (!active || ev.mode === 'quick') return;
          const combined = [ev.committed, ev.partial].filter(Boolean).join(' ').trim();
          setSourceText(ev.committed || '');
          if (ev.partial || ev.translated === null) {
            setPartialText(ev.partial || '');
          }
          if (ev.translated !== null) {
            setTranslatedBase(ev.translated);
          } else if (!combined) {
            setTranslatedBase('');
          }
          if (ev.detected_lang) setDetectedLang(ev.detected_lang);
        });
        if (!active) {
          u2();
          return;
        }
        unlisteners.push(u2);

        const u3 = await listenEvent('dictation:error', (ev) => {
          if (!active) return;
          setRecording(false);
          setPartialText('');
          setErrorMsg(ev.message);
        });
        if (!active) {
          u3();
          return;
        }
        unlisteners.push(u3);
      } catch {
        // Ignore subscription error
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
    lastStartedRef.current = Date.now() - elapsedMs;
    const id = window.setInterval(() => {
      setElapsedMs(Date.now() - lastStartedRef.current);
    }, 220);
    return () => window.clearInterval(id);
  }, [recording]);

  const combinedSource = useMemo(() => {
    return [sourceText.trim(), partialText.trim()].filter(Boolean).join(' ').trim();
  }, [sourceText, partialText]);

  const formattedSource = useMemo(
    () => formatPromptPreset(combinedSource, preset, lang === 'en' ? true : undefined),
    [combinedSource, preset, lang]
  );

  const formattedEn = useMemo(() => {
    const base = translatedBase.trim();
    if (!base) return '';
    return formatPromptPreset(base, preset, true);
  }, [translatedBase, preset]);

  const wordCount = useMemo(() => {
    if (!combinedSource) return 0;
    return combinedSource.split(/\s+/).filter(Boolean).length;
  }, [combinedSource]);

  const handleToggleDictation = async () => {
    setErrorMsg(null);
    if (recording) {
      playEarcon('stop', settings.sound_cues);
      try {
        const res = await stopDictation();
        setRecording(false);
        setSourceText(res.text);
        setPartialText('');
        if (res.translated_text !== null) {
          setTranslatedBase(res.translated_text);
        }
        if (res.detected_lang) setDetectedLang(res.detected_lang);
        onToast('Второй проход завершён • пунктуация расставлена');
      } catch (err) {
        setRecording(false);
        setErrorMsg(extractErrorMessage(err, 'Не удалось остановить диктовку'));
      }
      return;
    }

    try {
      await startDictation({
        lang,
        translate_to_en: translateToEn,
        mode: 'studio',
        preset,
      });
      playEarcon('start', settings.sound_cues);
      setPartialText('');
      setSourceText('');
      if (translateToEn) setTranslatedBase('');
      setElapsedMs(0);
      setRecording(true);
    } catch (err) {
      setRecording(false);
      setErrorMsg(extractErrorMessage(err, 'Не удалось запустить диктовку'));
    }
  };

  const handleToggleTranslateLive = () => {
    const next = !translateToEn;
    setTranslateToEn(next);
    if (recording) {
      void setDictationTranslate(next).catch(() => {});
    }
  };

  const handleSetDictationMode = (mode: DictationMode) => {
    if (!onUpdateSettings || settings.dictation_mode === mode) return;
    void onUpdateSettings({
      ...settings,
      dictation_mode: mode,
    });
  };

  const getActiveOutput = () => {
    if (translateToEn && formattedEn) return formattedEn;
    return formattedSource;
  };

  const handleCopy = async () => {
    const out = getActiveOutput();
    if (!out) return false;
    try {
      await copyText(out);
      onToast('Промпт скопирован в буфер');
      return true;
    } catch {
      onToast('Не удалось скопировать текст');
      return false;
    }
  };

  const handlePaste = async () => {
    const out = getActiveOutput();
    if (!out) return;
    try {
      await pasteResult(out);
      onToast('Вставлено в активное окно (Ctrl+V + восстановление буфера)');
    } catch {
      onToast('Не удалось вставить результат');
    }
  };

  const hotkeyLabel = settings.hotkeys.quick_dictate.replace(/\+/g, ' + ');
  const activeVocabCount = settings.vocab_enabled ? settings.custom_vocab.length : 0;

  return (
    <section className="tab-panel" aria-label="Промпт-студия">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Промпт-студия</h1>
          <p className="panel-sub">
            Голосовая диктовка промпта с личным словарём и живым переводом RU → EN прямо во время речи
          </p>
        </div>
        <div className="chip-row">
          {activeVocabCount > 0 && (
            <span className="badge ok" title="Личный словарь активен (Context Biasing)">
              {`Словарь: ${activeVocabCount}`}
            </span>
          )}
          {detectedLang && (
            <span className="badge mono">{`Язык: ${detectedLang.toUpperCase()}`}</span>
          )}
          <span className="kbd">{hotkeyLabel}</span>
        </div>
      </div>

      {errorMsg && (
        <div className="inline-alert err" role="alert">
          <span>{errorMsg}</span>
          <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
            Закрыть
          </button>
        </div>
      )}

      {/* Centerpiece Voice Spectrum Stage */}
      <div
        ref={stageRef}
        className={`voice-stage${recording ? ' recording' : ''}`}
      >
        <div className="voice-stage-top">
          <div className="voice-stage-left">
            <button
              type="button"
              className={`btn btn-rec${recording ? ' recording' : ''}`}
              aria-pressed={recording}
              onClick={() => void handleToggleDictation()}
            >
              {recording ? <StopSquareIcon size={13} /> : <MicIcon size={15} />}
              <span>{recording ? 'Остановить диктовку' : 'Начать диктовку'}</span>
            </button>

            <div className="voice-stage-visualizer">
              <VoiceSpectrumCanvas
                active={recording}
                level={recording ? audioLevel : 0}
                bands={recording ? audioBands : null}
                variant="studio"
                palette="voice"
                auraTargetRef={stageRef}
              />
              <span className="tabular mono" style={{ color: recording ? 'var(--rec)' : 'var(--text-muted)' }}>
                {formatDurationClock(elapsedMs)}
              </span>
            </div>
          </div>

          <div className="studio-toolbar-group">
            <select
              className="select"
              aria-label="Язык диктовки"
              value={lang}
              onChange={(e) => setLang(e.target.value)}
            >
              {DICTATION_LANGUAGES.map((opt) => (
                <option key={opt.code} value={opt.code}>
                  {opt.label}
                </option>
              ))}
            </select>

            <button
              type="button"
              className={`toggle-pill${translateToEn ? ' active' : ''}`}
              aria-pressed={translateToEn}
              onClick={handleToggleTranslateLive}
            >
              <span>Живой RU → EN</span>
            </button>
          </div>
        </div>

        {(recording || partialText) && (
          <div className="partial-hint">
            <LiveTranscriptText
              committed={sourceText}
              partial={partialText}
              placeholder="Говорите естественно — слова проявляются на лету…"
              active={recording}
            />
          </div>
        )}
      </div>

      {/* Tactile Sliding Segmented Controls */}
      <div className="studio-toolbar">
        <SegmentedControl<PromptPreset>
          ariaLabel="Формат промпта"
          size="sm"
          value={preset}
          onChange={setPreset}
          options={[
            { value: 'raw', label: 'Как есть' },
            {
              value: 'agent',
              label: 'Для ИИ-агента',
              icon: <SparklesIcon size={12.5} />,
            },
            {
              value: 'short',
              label: 'Кратко',
              title: 'Очищает разговорные слова-паразиты без потери смысла',
            },
          ]}
        />

        <SegmentedControl<DictationMode>
          ariaLabel="Режим клавиши диктовки"
          size="sm"
          value={settings.dictation_mode}
          onChange={handleSetDictationMode}
          options={[
            {
              value: 'toggle',
              label: 'По нажатию',
              title: 'Нажали хоткей — говорите — нажали снова или Enter',
            },
            {
              value: 'hold',
              label: 'Push-to-Talk',
              title: 'Запись идёт, пока зажата горячая клавиша',
            },
          ]}
        />
      </div>

      <div className={`studio-panes${translateToEn ? ' split' : ''}`}>
        <div className="pane-box">
          <div className="pane-label">
            <span>Диктовка (оригинал)</span>
            <span className="tabular">{pluralRu(wordCount, 'слово', 'слова', 'слов')}</span>
          </div>
          <textarea
            className="textarea"
            aria-label="Текст диктовки"
            placeholder="Нажмите «Начать диктовку» или печатайте здесь…"
            value={sourceText}
            onChange={(e) => {
              setSourceText(e.target.value);
              setPartialText('');
            }}
          />
        </div>

        {translateToEn && (
          <div className="pane-box">
            <div className="pane-label">
              <span>Живой перевод для ИИ (EN)</span>
              <span className="mono" style={{ color: 'var(--accent)', fontSize: 11 }}>
                tinytranslate
              </span>
            </div>
            <div
              className={`tr-output${recording ? ' streaming' : ''}`}
              aria-live="polite"
              tabIndex={0}
              style={{ whiteSpace: 'pre-wrap' }}
            >
              {formattedEn ? (
                <>
                  {formattedEn}
                  {recording && <span className="live-voice-caret" aria-hidden="true" />}
                </>
              ) : (
                <span style={{ color: 'var(--text-muted)' }}>
                  Английский перевод обновляется по предложениям прямо по ходу речи…
                </span>
              )}
            </div>
          </div>
        )}
      </div>

      {!translateToEn && preset !== 'raw' && formattedSource && (
        <div className="pane-box">
          <div className="pane-label">
            <span>
              {`Готовый формат (${preset === 'agent' ? 'Для ИИ-агента' : 'Кратко'})`}
            </span>
          </div>
          <div className="tr-output" tabIndex={0} style={{ minHeight: 72, whiteSpace: 'pre-wrap' }}>
            {formattedSource}
          </div>
        </div>
      )}

      <div className="studio-footer">
        <span className="meta-count tabular">
          <span>{pluralRu(combinedSource.length, 'символ', 'символа', 'символов')}</span>
          <span>•</span>
          <span>{pluralRu(wordCount, 'слово', 'слова', 'слов')}</span>
        </span>
        <div className="footer-actions">
          <TactileCopyButton
            label="Копировать"
            disabled={!getActiveOutput()}
            onCopy={handleCopy}
          />
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void handlePaste()}
            disabled={!getActiveOutput()}
          >
            <PasteArrowIcon size={14} />
            <span>Вставить в окно</span>
          </button>
        </div>
      </div>
    </section>
  );
}
