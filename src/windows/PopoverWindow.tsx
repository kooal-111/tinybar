import { useCallback, useEffect, useRef, useState } from 'react';
import { renderSafeHtmlTokens } from '../components/TranslatorView';
import {
  copyText,
  hidePopover,
  isTauri,
  listenEvent,
  openTextInStudio,
  replaceSelection,
  translateText,
} from '../lib/tauri';
import { formatLangShort, formatSecondsRu } from '../types';

const MOCK_SOURCE =
  'keep models unloaded while idle to stay under 40 MB of RAM in the system tray.';
const MOCK_TRANSLATED =
  'Держите модели выгруженными во время простоя, чтобы удерживать расход памяти ниже 40 МБ в системном трее.';

export default function PopoverWindow() {
  const inTauri = isTauri();
  const [sourceText, setSourceText] = useState<string>(inTauri ? '' : MOCK_SOURCE);
  const [srcLang, setSrcLang] = useState<string>('en');
  const [tgtLang, setTgtLang] = useState<string>('ru');
  const [translatedText, setTranslatedText] = useState<string>(inTauri ? '' : MOCK_TRANSLATED);
  const [isHtml, setIsHtml] = useState<boolean>(false);
  const [elapsedMs, setElapsedMs] = useState<number>(inTauri ? 0 : 210);
  const [loading, setLoading] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const activeReqRef = useRef<string>('');
  const fbTimerRef = useRef<number | null>(null);

  const flash = useCallback((msg: string) => {
    setFeedback(msg);
    if (fbTimerRef.current !== null) window.clearTimeout(fbTimerRef.current);
    fbTimerRef.current = window.setTimeout(() => setFeedback(null), 1600);
  }, []);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      const u1 = await listenEvent('popover:init', (ev) => {
        if (!active) return;
        if (ev.request_id) {
          activeReqRef.current = ev.request_id;
        }
        setSourceText(ev.source_text);
        setSrcLang(ev.src_lang);
        setTgtLang(ev.tgt_lang);
        setTranslatedText(ev.translated_text);
        setIsHtml(ev.is_html);
        setElapsedMs(ev.elapsed_ms);
        setLoading(Boolean(ev.loading));
        setErrorMsg(ev.error ?? null);
      });

      const u2 = await listenEvent('translate:chunk', (ev) => {
        if (!active || ev.request_id !== activeReqRef.current) return;
        setTranslatedText(ev.text);
        setElapsedMs(ev.elapsed_ms);
        if (ev.done) setLoading(false);
      });

      const list = [u1, u2];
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
      if (fbTimerRef.current !== null) window.clearTimeout(fbTimerRef.current);
    };
  }, []);

  // Escape hides popover
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        void hidePopover();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const handleSwap = async () => {
    const nextSrc = tgtLang;
    const nextTgt = srcLang;
    const nextInput = translatedText || sourceText;
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    setSourceText(nextInput);

    if (!nextInput.trim()) return;
    const reqId = `pop-${Date.now()}`;
    activeReqRef.current = reqId;
    setLoading(true);
    try {
      const out = await translateText({
        request_id: reqId,
        src_lang: nextSrc,
        tgt_lang: nextTgt,
        text: nextInput,
        is_html: isHtml,
        beam: 2,
        tone: 'neutral',
        speaker_gender: 'none',
        addressee_gender: 'none',
        plural_you: false,
      });
      if (activeReqRef.current === reqId) {
        setTranslatedText(out);
        setLoading(false);
      }
    } catch {
      if (activeReqRef.current === reqId) {
        setLoading(false);
        flash('Ошибка перевода');
      }
    }
  };

  const handleCopy = async () => {
    if (!translatedText) return;
    try {
      await copyText(translatedText);
      flash('Скопировано');
    } catch {
      flash('Ошибка копирования');
    }
  };

  const handleReplace = async () => {
    if (!translatedText) return;
    try {
      await replaceSelection(translatedText);
      await hidePopover();
    } catch {
      flash('Ошибка замены');
    }
  };

  const handleToStudio = async () => {
    try {
      await openTextInStudio(sourceText || translatedText, srcLang, tgtLang);
      await hidePopover();
    } catch {
      flash('Не удалось открыть студию');
    }
  };

  return (
    <div className="popover-shell">
      <section className="popover-card" role="dialog" aria-label="Перевод выделенного текста">
        <header className="popover-header" data-tauri-drag-region>
          <div className="popover-pair" data-tauri-drag-region>
            <span className="app-icon sm" aria-hidden="true">
              <svg
                width="10"
                height="10"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="2.1"
                strokeLinecap="round"
              >
                <rect x="5" y="2" width="6" height="8" rx="3" />
                <path d="M3 8a5 5 0 0 0 10 0" />
              </svg>
            </span>
            <span data-tauri-drag-region>
              {formatLangShort(srcLang)} → {formatLangShort(tgtLang)}
            </span>
            <button
              type="button"
              className="swap-btn sm"
              title="Поменять языки местами"
              aria-label="Поменять языки в поповере"
              disabled={Boolean(errorMsg) && !sourceText}
              onClick={() => void handleSwap()}
            >
              ⇄
            </button>
          </div>

          <div className="popover-header-right">
            <span className="meta-count tabular" data-tauri-drag-region>
              {feedback || (loading ? 'Перевожу…' : formatSecondsRu(elapsedMs))}
            </span>
            <button
              type="button"
              className="popover-close"
              title="Закрыть (Esc)"
              aria-label="Закрыть поповер"
              onClick={() => void hidePopover()}
            >
              <svg width="10" height="10" viewBox="0 0 12 12" aria-hidden="true">
                <path
                  d="M2.5 2.5l7 7M9.5 2.5l-7 7"
                  stroke="currentColor"
                  strokeWidth="1.3"
                  strokeLinecap="round"
                />
              </svg>
            </button>
          </div>
        </header>

        {sourceText && (
          <div className="popover-source" title={sourceText}>
            {sourceText}
          </div>
        )}

        <div className="popover-body" aria-live="polite">
          {errorMsg ? (
            <span style={{ color: 'var(--rec)' }} role="alert">
              {errorMsg}
            </span>
          ) : translatedText ? (
            renderSafeHtmlTokens(translatedText, isHtml)
          ) : (
            <span style={{ color: 'var(--text-muted)' }}>
              {loading ? 'Перевожу выделенный текст…' : 'Нет текста для перевода'}
            </span>
          )}
        </div>

        <footer className="popover-actions">
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={!translatedText || Boolean(errorMsg)}
            onClick={() => void handleCopy()}
          >
            Копировать
          </button>
          <button
            type="button"
            className="btn btn-sm"
            disabled={!translatedText || Boolean(errorMsg)}
            onClick={() => void handleReplace()}
          >
            Заменить
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => void handleToStudio()}
          >
            В студию
          </button>
          <span className="popover-esc-hint">Esc</span>
        </footer>
      </section>
    </div>
  );
}
