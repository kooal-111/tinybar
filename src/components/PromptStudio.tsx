import { useEffect, useMemo, useRef, useState } from 'react';
import {
  copyText,
  listenEvent,
  pasteResult,
  startDictation,
  stopDictation,
} from '../lib/tauri';
import type { AppSettings, PromptPreset } from '../types';
import { DICTATION_LANGUAGES, formatDurationClock, pluralRu } from '../types';

interface PromptStudioProps {
  settings: AppSettings;
  audioLevel: number;
  initialText?: string;
  onInitialTextConsumed?: () => void;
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

const WAVE_WEIGHTS = [0.45, 0.72, 1.0, 0.86, 0.94, 0.68, 0.42];

function formatPreset(text: string, preset: PromptPreset, isEnglish: boolean): string {
  const cleaned = text.trim();
  if (!cleaned) return '';

  if (preset === 'raw') {
    return cleaned;
  }

  if (preset === 'agent') {
    if (isEnglish) {
      return `Task: ${cleaned}\nConstraints: Keep changes minimal, run tests, report pass/fail status honestly.`;
    }
    return `Задача: ${cleaned}\nТребования: вноси минимальные изменения, запусти тесты и честно отчитайся о результате.`;
  }

  // 'short'
  const sentences = cleaned.split(/(?<=[.!?])\s+/).filter(Boolean);
  if (sentences.length > 1) {
    return sentences[0].trim();
  }
  if (cleaned.length > 140) {
    const cut = cleaned.slice(0, 140).replace(/\s+\S*$/, '');
    return `${cut}…`;
  }
  return cleaned;
}

export default function PromptStudio({
  settings,
  audioLevel,
  initialText,
  onInitialTextConsumed,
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

  // Sync language when settings update (only when not actively recording)
  useEffect(() => {
    if (!recording && settings.dictation_lang) {
      setLang(settings.dictation_lang);
    }
  }, [settings.dictation_lang, recording]);

  // Accept incoming text from studio:load_text
  useEffect(() => {
    if (initialText && initialText.trim()) {
      setSourceText(initialText);
      setPartialText('');
      setTranslatedBase('');
      onInitialTextConsumed?.();
    }
  }, [initialText, onInitialTextConsumed]);

  // Subscribe to dictation backend events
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
          setPartialText(ev.partial || '');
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

  // Local timer fallback while recording
  useEffect(() => {
    if (!recording) return;
    lastStartedRef.current = Date.now() - elapsedMs;
    const id = window.setInterval(() => {
      setElapsedMs(Date.now() - lastStartedRef.current);
    }, 250);
    return () => window.clearInterval(id);
  }, [recording]);

  const combinedSource = useMemo(() => {
    return [sourceText.trim(), partialText.trim()].filter(Boolean).join(' ').trim();
  }, [sourceText, partialText]);

  const formattedSource = useMemo(
    () => formatPreset(combinedSource, preset, lang === 'en'),
    [combinedSource, preset, lang]
  );

  const formattedEn = useMemo(() => {
    const base = translatedBase.trim();
    if (!base) return '';
    return formatPreset(base, preset, true);
  }, [translatedBase, preset]);

  const wordCount = useMemo(() => {
    if (!combinedSource) return 0;
    return combinedSource.split(/\s+/).filter(Boolean).length;
  }, [combinedSource]);

  const handleToggleDictation = async () => {
    setErrorMsg(null);
    if (recording) {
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
        setErrorMsg(err instanceof Error ? err.message : 'Не удалось остановить диктовку');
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
      setPartialText('');
      setSourceText('');
      if (translateToEn) setTranslatedBase('');
      setElapsedMs(0);
      setRecording(true);
    } catch (err) {
      setRecording(false);
      setErrorMsg(err instanceof Error ? err.message : 'Не удалось запустить диктовку');
    }
  };

  const getActiveOutput = () => {
    if (translateToEn && formattedEn) return formattedEn;
    return formattedSource;
  };

  const handleCopy = async () => {
    const out = getActiveOutput();
    if (!out) return;
    try {
      await copyText(out);
      onToast('Промпт скопирован в буфер');
    } catch {
      onToast('Не удалось скопировать текст');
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

  return (
    <div className="tab-panel" role="tabpanel" aria-label="Промпт-студия">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Промпт-студия</h1>
          <p className="panel-sub">
            Голосовая диктовка промпта с локальным распознаванием и переводом RU → EN
          </p>
        </div>
        <button
          type="button"
          className={`btn btn-rec${recording ? ' recording' : ''}`}
          aria-pressed={recording}
          onClick={handleToggleDictation}
        >
          <svg
            width="13"
            height="13"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
            aria-hidden="true"
          >
            <rect x="5" y="1.5" width="6" height="8" rx="3" />
            <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5v2" />
          </svg>
          <span>{recording ? 'Остановить' : 'Начать диктовку'}</span>
        </button>
      </div>

      {errorMsg && (
        <div className="inline-alert" role="alert">
          <span>{errorMsg}</span>
          <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
            Закрыть
          </button>
        </div>
      )}

      <div className="studio-toolbar">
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
          onClick={() => setTranslateToEn((v) => !v)}
        >
          <span>RU → EN перевод</span>
        </button>

        <div className={`wave${recording ? '' : ' idle'}`} aria-hidden="true">
          {WAVE_WEIGHTS.map((w, idx) => {
            const h = recording ? Math.max(4, Math.min(17, Math.round(4 + audioLevel * 13 * w))) : 4;
            return <span key={idx} style={{ height: `${h}px` }} />;
          })}
        </div>

        <span className="meta-count tabular" style={{ marginLeft: 'auto' }}>
          {recording
            ? `Слушаю (Silero VAD)… ${formatDurationClock(elapsedMs)}`
            : `Готово • ${hotkeyLabel}`}
        </span>
      </div>

      <div className="chip-row" role="group" aria-label="Формат промпта">
        {(
          [
            ['raw', 'Как есть'],
            ['agent', 'Для ИИ-агента'],
            ['short', 'Кратко'],
          ] as Array<[PromptPreset, string]>
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            className={`chip${preset === id ? ' active' : ''}`}
            aria-pressed={preset === id}
            onClick={() => setPreset(id)}
          >
            {label}
          </button>
        ))}
        {detectedLang && (
          <span className="badge" style={{ marginLeft: 'auto' }}>
            Определён: {detectedLang.toUpperCase()}
          </span>
        )}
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
            placeholder="Нажмите «Начать диктовку» или печатайте здесь..."
            value={sourceText}
            onChange={(e) => {
              setSourceText(e.target.value);
              setPartialText('');
            }}
          />
          {partialText && (
            <div className="partial-hint" aria-live="polite">
              {partialText}…
            </div>
          )}
        </div>

        {translateToEn && (
          <div className="pane-box">
            <div className="pane-label">
              <span>Перевод для ИИ (EN)</span>
              <span style={{ color: 'var(--accent)' }}>tinytranslate</span>
            </div>
            <div className="tr-output" aria-live="polite">
              {formattedEn || (
                <span style={{ color: 'var(--text-muted)' }}>
                  Здесь появится перевод для ИИ-агента…
                </span>
              )}
            </div>
          </div>
        )}
      </div>

      {!translateToEn && preset !== 'raw' && formattedSource && (
        <div className="pane-box">
          <div className="pane-label">
            <span>Готовый формат ({preset === 'agent' ? 'Для ИИ-агента' : 'Кратко'})</span>
          </div>
          <div className="tr-output" style={{ minHeight: 72 }}>
            {formattedSource}
          </div>
        </div>
      )}

      <div className="studio-footer">
        <span className="meta-count tabular">
          {pluralRu(combinedSource.length, 'символ', 'символа', 'символов')} •{' '}
          {pluralRu(wordCount, 'слово', 'слова', 'слов')}
        </span>
        <div className="footer-actions">
          <button
            type="button"
            className="btn"
            onClick={handleCopy}
            disabled={!getActiveOutput()}
          >
            Копировать
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={handlePaste}
            disabled={!getActiveOutput()}
          >
            Вставить в окно
          </button>
        </div>
      </div>
    </div>
  );
}
