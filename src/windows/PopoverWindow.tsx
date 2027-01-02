import { t } from '../lib/i18n';
import { useCallback, useEffect, useRef, useState } from 'react';
import { renderSafeHtmlTokens } from '../components/TranslatorView';
import {
  CloseIcon,
  PasteArrowIcon,
  SparklesIcon,
  SwapIcon,
  TranslateIcon,
} from '../components/ui/Icons';
import TactileCopyButton from '../components/ui/TactileCopyButton';
import {
  copyText,
  hidePopover,
  isTauri,
  bindOverlayEvents,
  listenEvent,
  openTextInStudio,
  replaceSelection,
  translateText,
} from '../lib/tauri';
import { formatLangShort, formatSecondsRu } from '../types';

const MOCK_SOURCE =
  'Unload unused models to save memory.';
const MOCK_TRANSLATED =
  'Выгружайте неиспользуемые модели для экономии памяти.';

export default function PopoverWindow() {
  const inTauri = isTauri();
  const [sourceText, setSourceText] = useState<string>(inTauri ? '' : MOCK_SOURCE);
  const [srcLang, setSrcLang] = useState<string>('en');
  const [tgtLang, setTgtLang] = useState<string>('ru');
  const [translatedText, setTranslatedText] = useState<string>(inTauri ? '' : MOCK_TRANSLATED);
  const [isHtml, setIsHtml] = useState<boolean>(false);
  const [elapsedMs, setElapsedMs] = useState<number>(inTauri ? 0 : 210);
  const [loading, setLoading] = useState<boolean>(false);
  const [swapRotated, setSwapRotated] = useState<boolean>(false);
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

    const unbind = bindOverlayEvents(
      listenEvent('popover:init', (ev) => {
        if (!active) return;
        setFeedback(null);
        setSwapRotated(false);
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
      }),
      listenEvent('translate:chunk', (ev) => {
        if (!active || ev.request_id !== activeReqRef.current) return;
        setTranslatedText(ev.text);
        setElapsedMs(ev.elapsed_ms);
        if (ev.done) setLoading(false);
      }),
    );

    return () => {
      active = false;
      unbind();
      if (fbTimerRef.current !== null) window.clearTimeout(fbTimerRef.current);
    };
  }, []);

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
    setSwapRotated((v) => !v);
    const nextSrc = tgtLang;
    const nextTgt = srcLang;
    const nextInput = translatedText || sourceText;
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    setSourceText(nextInput);

    if (!nextInput.trim()) return;
    const reqId = `pop-${Date.now()}`;
    activeReqRef.current = reqId;
    setTranslatedText('');
    setErrorMsg(null);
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
        setErrorMsg(t('Ошибка перевода'));
      }
    }
  };

  const handleCopy = async () => {
    if (!translatedText) return false;
    try {
      await copyText(translatedText);
      flash(t('Скопировано'));
      return true;
    } catch {
      flash(t('Ошибка копирования'));
      return false;
    }
  };

  const handleReplace = async () => {
    if (!translatedText) return;
    try {
      await replaceSelection(translatedText);
      await hidePopover();
    } catch {
      flash(t('Ошибка замены'));
    }
  };

  const handleToStudio = async () => {
    try {
      await openTextInStudio(sourceText || translatedText, srcLang, tgtLang);
      await hidePopover();
    } catch {
      flash(t('Не удалось открыть студию'));
    }
  };

  return (
    <div className="popover-shell">
      <section className="popover-card" role="dialog" aria-label={t('Перевод выделенного текста')}>
        <header className="popover-header" data-tauri-drag-region>
          <div className="popover-pair" data-tauri-drag-region>
            <span className="app-icon sm" aria-hidden="true">
              <TranslateIcon size={16} />
            </span>
            <span className="mono" data-tauri-drag-region>
              {formatLangShort(srcLang)} → {formatLangShort(tgtLang)}
            </span>
            <button
              type="button"
              className={`swap-btn sm${swapRotated ? ' rotated' : ''}`}
              title={t('Поменять языки местами')}
              aria-label={t('Поменять языки в поповере')}
              disabled={loading || !sourceText}
              onClick={() => void handleSwap()}
            >
              <SwapIcon size={13} />
            </button>
          </div>

          <div className="popover-header-right">
            <span className="meta-count tabular" data-tauri-drag-region>
              {feedback || (loading ? t('Перевожу…') : formatSecondsRu(elapsedMs))}
            </span>
            <button
              type="button"
              className="popover-close"
              title={t('Закрыть (Esc)')}
              aria-label={t('Закрыть поповер')}
              onClick={() => void hidePopover()}
            >
              <CloseIcon size={12.5} />
            </button>
          </div>
        </header>

        {sourceText && (
          <div className="popover-source" title={sourceText} tabIndex={0}>
            {sourceText}
          </div>
        )}

        <div className="popover-body" aria-live="polite" tabIndex={0}>
          {errorMsg ? (
            <span style={{ color: 'var(--rec)' }} role="alert">
              {errorMsg}
            </span>
          ) : translatedText ? (
            <>
              {renderSafeHtmlTokens(translatedText, isHtml)}
              {loading && <span className="live-voice-caret" aria-hidden="true" />}
            </>
          ) : (
            <span style={{ color: 'var(--text-muted)' }}>
              {loading ? t('Перевожу выделенный текст…') : t('Нет текста для перевода')}
            </span>
          )}
        </div>

        <footer className="popover-actions">
          <TactileCopyButton
            variant="primary"
            size="sm"
            label={t('Копировать')}
            disabled={loading || !translatedText || Boolean(errorMsg)}
            onCopy={handleCopy}
          />
          <button
            type="button"
            className="btn btn-sm"
            disabled={loading || !translatedText || Boolean(errorMsg)}
            onClick={() => void handleReplace()}
          >
            <PasteArrowIcon size={13} />
            <span>{t('Заменить')}</span>
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => void handleToStudio()}
          >
            <SparklesIcon size={13} />
            <span>{t('В студию')}</span>
          </button>
          <span className="popover-esc-hint">Esc</span>
        </footer>
      </section>
    </div>
  );
}
