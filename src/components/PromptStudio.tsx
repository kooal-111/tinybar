import TinySelect from './ui/TinySelect';
import { t } from '../lib/i18n';
import type { HotkeyStatus } from '../types';
import { formatShortcut } from '../lib/hotkeyError';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { playEarcon } from '../lib/earcons';
import { formatPromptPreset } from '../lib/promptPresets';
import {
  copyText,
  extractErrorMessage,
  bindEvents,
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
  visible: boolean;
  hotkeyStatuses: HotkeyStatus[];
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
  visible,
  hotkeyStatuses,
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
  const [pending, setPending] = useState(false);
  const [quickRecording, setQuickRecording] = useState(false);
  const [elapsedMs, setElapsedMs] = useState<number>(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [detectedLang, setDetectedLang] = useState<string | null>(null);
  const lastStartedRef = useRef<number>(0);
  // Keep the last editable draft in memory until a non-empty final result arrives.
  const beforeRecording = useRef<{
    sourceText: string;
    translatedBase: string;
    detectedLang: string | null;
    elapsedMs: number;
  } | null>(null);
  const restoreDraft = useCallback((saved = beforeRecording.current) => {
    if (!saved) return;
    beforeRecording.current = null;
    setSourceText(saved.sourceText);
    setTranslatedBase(saved.translatedBase);
    setDetectedLang(saved.detectedLang);
    setElapsedMs(saved.elapsedMs);
    setPartialText('');
    setRecording(false);
  }, []);

  useEffect(() => {
    setLang(settings.dictation_lang || 'auto');
  }, [settings.dictation_lang]);

  useEffect(() => {
    if (!pending && !recording && initialText?.trim()) {
      setSourceText(initialText);
      setPartialText('');
      setTranslatedBase('');
      setDetectedLang(null);
      setElapsedMs(0);
      onInitialTextConsumed?.();
    }
  }, [initialText, onInitialTextConsumed, pending, recording]);

  useEffect(() => {
    let active = true;

    const unbind = bindEvents(
      listenEvent('dictation:state', (ev) => {
        if (!active) return;
        if (ev.mode === 'quick') {
          setQuickRecording(ev.recording);
          return;
        }
        if (ev.mode !== 'studio' || !beforeRecording.current) return;
        if (!ev.recording && ev.elapsed_ms === 0) {
          restoreDraft();
          return;
        }
        // Native studio starts and finishes through the IPC promises below.
        // Preview sessions can also finish on their own.
        if (IS_TAURI_RUNTIME) return;
        if (!ev.recording) beforeRecording.current = null;
        setRecording(ev.recording);
        setElapsedMs(ev.elapsed_ms);
        if (ev.detected_lang) setDetectedLang(ev.detected_lang);
      }),
      listenEvent('dictation:transcript', (ev) => {
        if (!active || !beforeRecording.current || ev.mode !== 'studio') return;
        const combined = [ev.committed, ev.partial].filter(Boolean).join(' ').trim();
        // Live translation can lag behind ASR. Never rewind the source to its older snapshot.
        if (!IS_TAURI_RUNTIME || ev.partial || ev.translated === null) {
          setSourceText(ev.committed || '');
          setPartialText(ev.partial || '');
        }
        if (ev.translated !== null) {
          setTranslatedBase(ev.translated);
        } else if (!combined) {
          setTranslatedBase('');
        }
        if (ev.detected_lang) setDetectedLang(ev.detected_lang);
      }),
      listenEvent('dictation:error', (ev) => {
        if (!active) return;
        setQuickRecording(false);
        setErrorMsg(ev.message);
      }),
    );

    return () => {
      active = false;
      unbind();
    };
  }, [restoreDraft]);

  useEffect(() => {
    if (!recording || !visible) return;
    let timer: number | undefined;
    const tick = () => setElapsedMs(Date.now() - lastStartedRef.current);
    const syncTimer = () => {
      window.clearInterval(timer);
      if (document.hidden) return;
      tick();
      timer = window.setInterval(tick, 220);
    };
    document.addEventListener('visibilitychange', syncTimer);
    syncTimer();
    return () => {
      document.removeEventListener('visibilitychange', syncTimer);
      window.clearInterval(timer);
    };
  }, [recording, visible]);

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
    if (pending || quickRecording) return;
    setPending(true);
    setErrorMsg(null);
    if (recording) {
      // Stop returns the authoritative result. Ignore duplicate final events and
      // any in-flight partial events once the stop command has been issued.
      const saved = beforeRecording.current;
      beforeRecording.current = null;
      playEarcon('stop', settings.sound_cues);
      try {
        const res = await stopDictation();
        setRecording(false);
        if (!res.text.trim()) {
          restoreDraft(saved);
          onToast(t('Речь не распознана. Текст сохранён без изменений'));
          return;
        }
        setSourceText(res.text);
        setPartialText('');
        setTranslatedBase(res.translated_text ?? '');
        setDetectedLang(res.detected_lang || null);
        setElapsedMs(res.duration_ms);
        onToast(t('Второй проход завершён • пунктуация расставлена'));
      } catch (err) {
        restoreDraft(saved);
        setErrorMsg(extractErrorMessage(err, t('Не удалось остановить диктовку')));
      } finally {
        setPending(false);
      }
      return;
    }

    beforeRecording.current = { sourceText, translatedBase, detectedLang, elapsedMs };
    setSourceText('');
    setTranslatedBase('');
    setPartialText('');
    setDetectedLang(null);
    setElapsedMs(0);
    try {
      await startDictation({
        lang,
        translate_to_en: translateToEn,
        mode: 'studio',
        preset,
      });
      if (!beforeRecording.current) return;
      lastStartedRef.current = Date.now();
      setRecording(true);
      playEarcon('start', settings.sound_cues);
    } catch (err) {
      restoreDraft();
      setErrorMsg(extractErrorMessage(err, t('Не удалось запустить диктовку')));
    } finally {
      setPending(false);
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
      onToast(t('Промпт скопирован в буфер'));
      return true;
    } catch {
      onToast(t('Не удалось скопировать текст'));
      return false;
    }
  };

  const handlePaste = async () => {
    const out = getActiveOutput();
    if (!out) return;
    try {
      await pasteResult(out);
      onToast(t('Команда вставки отправлена'));
    } catch (err) {
      onToast(extractErrorMessage(err, t('Не удалось вставить результат')));
    }
  };

  const hotkeyLabel = hotkeyStatuses.find(s => s.action === 'quick_dictate' && s.registered)?.shortcut;
  const activeVocabCount = settings.vocab_enabled ? settings.custom_vocab.length : 0;

  if (!visible) return null;

  return (
    <section className="tab-panel studio-view" aria-label={t('Студия диктовки')}>
      <div className="panel-header">
        <div>
          <h1 className="panel-title">{t('Студия диктовки')}</h1>
          <p className="panel-sub">
            {t('Диктуйте, редактируйте и вставляйте текст в любое окно.')}
          </p>
        </div>
        <div className="chip-row">
          {activeVocabCount > 0 && (
            <span className="badge ok" title={t('Личный словарь активен (Context Biasing)')}>
              {t('Словарь · {n}', { n: activeVocabCount })}
            </span>
          )}
          {detectedLang && (
            <span className="badge mono">{t('Язык: {lang}', { lang: detectedLang.toUpperCase() })}</span>
          )}
          {hotkeyLabel && <span className="kbd assigned-shortcut" title={hotkeyLabel}>{formatShortcut(hotkeyLabel)}</span>}
        </div>
      </div>

      {errorMsg && (
        <div className="inline-alert err" role="alert">
          <span>{errorMsg}</span>
          <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
            {t('Закрыть')}
          </button>
        </div>
      )}

      {/* Centerpiece Voice Spectrum Stage */}
      <div
        className={`voice-stage${recording ? ' recording' : ''}`}
      >
        <div className="voice-stage-top">
          <div className="voice-stage-left">
            <button
              type="button"
              className={`btn btn-rec${recording ? ' recording' : ''}`}
              aria-pressed={recording}
              disabled={pending || quickRecording}
              onClick={() => void handleToggleDictation()}
            >
              {recording ? <StopSquareIcon size={13} /> : <MicIcon size={15} />}
              <span>{recording ? t('Остановить') : t('Начать диктовку')}</span>
            </button>

            <div className="voice-stage-visualizer">
              {!recording && (
                <svg className="idle-wave" viewBox="0 0 320 48" preserveAspectRatio="none" aria-hidden="true">
                  {Array.from({ length: 80 }, (_, i) => {
                    const x = i / 80;
                    const peak = (at: number, width: number) => Math.exp(-(((x - at) / width) ** 2));
                    const h = 1.4 + (6 * peak(.16,.06) + 19 * peak(.35,.085) + 11 * peak(.55,.055) + 15 * peak(.73,.07) + 5 * peak(.89,.035)) * (.34 + .66 * Math.abs(Math.sin(i * 3.74)));
                    return <rect key={i} x={i * 4} y={24-h} width="2.4" height={h*2} rx="1.2" />;
                  })}
                </svg>
              )}
              <VoiceSpectrumCanvas
                active={recording}
                level={recording ? audioLevel : 0}
                bands={recording ? audioBands : null}
                variant="studio"
                palette="voice"
              />
              <span className="tabular mono" style={{ color: recording ? 'var(--rec)' : 'var(--text-muted)' }}>
                {formatDurationClock(elapsedMs)}
              </span>
            </div>
          </div>

          </div>
          <div className="studio-toolbar-group">
            <TinySelect
              label={t('Язык диктовки')}
              disabled={recording || pending}
              value={lang}
              onChange={(next) => setLang(next)}
              options={DICTATION_LANGUAGES}
            />

            <button
              type="button"
              className={`toggle-pill${translateToEn ? ' active' : ''}`}
              aria-pressed={translateToEn}
              disabled={pending}
              onClick={handleToggleTranslateLive}
            >
              <span>{t('Перевод на EN')}</span>
            </button>
            <SegmentedControl<DictationMode>
              ariaLabel={t('Режим клавиши диктовки')}
              size="sm"
              value={settings.dictation_mode}
              onChange={handleSetDictationMode}
              options={[
                {
                  value: 'toggle',
                  label: t('По нажатию'),
                  title: t('Нажали хоткей — говорите — нажали снова или Enter'),
                },
                {
                  value: 'hold',
                  label: t('Удержание'),
                  title: t('Запись идёт, пока зажата горячая клавиша'),
                },
              ]}
            />
        </div>

        {(recording || partialText) && (
          <div className="partial-hint">
            <LiveTranscriptText
              committed={sourceText}
              partial={partialText}
              placeholder={t('Говорите естественно — слова проявляются на лету…')}
              active={recording}
            />
          </div>
        )}
      </div>

      {/* Tactile Sliding Segmented Controls */}
      <div className="studio-toolbar">
        <span className="format-label">{t('Формат текста')}</span>
        <SegmentedControl<PromptPreset>
          ariaLabel={t('Формат промпта')}
          size="sm"
          value={preset}
          onChange={setPreset}
          options={[
            { value: 'raw', label: t('Как есть') },
            {
              value: 'agent',
              label: t('Для ИИ'),
              icon: <SparklesIcon size={12.5} />,
            },
            {
              value: 'short',
              label: t('Кратко'),
              title: t('Очищает разговорные слова-паразиты без потери смысла'),
            },
          ]}
        />
      </div>

      <div className={`studio-panes${translateToEn ? ' split' : ''}`}>
        <div className="pane-box">
          <div className="pane-label">
            <span>{t('Исходный текст')}</span>

          </div>
          <textarea
            className="textarea"
            aria-label={t('Текст диктовки')}
            placeholder={t('Нажмите «Начать диктовку» или печатайте здесь…')}
            value={sourceText}
            readOnly={recording || pending}
            onChange={(e) => {
              setSourceText(e.target.value);
              setPartialText('');
              setTranslatedBase('');
              setDetectedLang(null);
            }}
          />
        </div>

        {translateToEn && (
          <div className="pane-box">
            <div className="pane-label">
              <span>{t('Перевод')}</span>
              <span className="mono" style={{ color: 'var(--accent)', fontSize: 11 }}>
                EN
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
                  {t('Английский перевод обновляется по предложениям прямо по ходу речи…')}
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
              {t('Готовый формат ({preset})', { preset: preset === 'agent' ? t('Для ИИ') : t('Кратко') })}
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
            label={t('Копировать')}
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
            <span>{t('Вставить в окно')}</span>
          </button>
        </div>
      </div>
    </section>
  );
}
