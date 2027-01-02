import TinySelect from './ui/TinySelect';
import { t } from '../lib/i18n';
import type { ReactNode } from 'react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  copyText,
  downloadModel,
  extractErrorMessage,
  listenEvent,
  translateText,
} from '../lib/tauri';
import type {
  AppSettings,
  GenderOption,
  ModelPackInfo,
  TranslateBeam,
  TranslateTone,
} from '../types';
import {
  baseLangCode,
  formatLangShort,
  formatSecondsRu,
  formatSizeMb,
  SOURCE_TRANSLATE_LANGUAGES,
  TRANSLATE_LANGUAGES,
} from '../types';
import { SparklesIcon, SwapIcon } from './ui/Icons';
import SegmentedControl from './ui/SegmentedControl';
import TactileCopyButton from './ui/TactileCopyButton';

const IS_TAURI_RUNTIME =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const HTML_EXAMPLE_RU =
  'Мы выпустили <b>обновление 2.0</b> 🚀 — подробности в <a href="https://t.me/channel">официальном канале</a>, а <spoiler>код доступа</spoiler> внутри.';

const ALLOWED_TAG_SPLIT_RE =
  /(<\/?(?:b|i|u|s|em|strong|spoiler|tg-spoiler|a|code|pre|blockquote|tg-emoji)(?:\s+[^<>]*)?>)/gi;
const ALLOWED_TAG_TEST_RE =
  /^<\/?(?:b|i|u|s|em|strong|spoiler|tg-spoiler|a|code|pre|blockquote|tg-emoji)(?:\s+[^<>]*)?>$/i;

export function renderSafeHtmlTokens(text: string, highlightHtml: boolean): ReactNode {
  if (!text) return null;
  if (!highlightHtml) {
    return text;
  }
  const parts = text.split(ALLOWED_TAG_SPLIT_RE);
  return parts.map((part, idx) => {
    if (part && ALLOWED_TAG_TEST_RE.test(part)) {
      return (
        <span key={idx} className="html-tag">
          {part}
        </span>
      );
    }
    return <span key={idx}>{part}</span>;
  });
}

interface TranslatorViewProps {
  visible: boolean;
  settings: AppSettings;
  models?: ModelPackInfo[];
  incomingPayload?: { text: string; srcLang?: string; tgtLang?: string } | null;
  onIncomingConsumed?: () => void;
  onRefreshModels?: () => Promise<void>;
  onUpdateSettings?: (next: AppSettings) => Promise<void>;
  onToast: (msg: string) => void;
}

export default function TranslatorView({
  visible,
  settings,
  models = [],
  incomingPayload,
  onIncomingConsumed,
  onRefreshModels,
  onUpdateSettings,
  onToast,
}: TranslatorViewProps) {
  const [srcLang, setSrcLang] = useState<string>(settings.default_src_lang || 'auto');
  const [tgtLang, setTgtLang] = useState<string>(settings.default_tgt_lang || 'en');
  const [detectedSrc, setDetectedSrc] = useState<string | null>(null);
  const [isHtml, setIsHtml] = useState<boolean>(settings.translate_is_html);
  const autoTranslate = settings.translate_auto ?? true;
  const [tone, setTone] = useState<TranslateTone>('neutral');
  const [speakerGender, setSpeakerGender] = useState<GenderOption>('none');
  const [addresseeGender, setAddresseeGender] = useState<GenderOption>('none');
  const [pluralYou, setPluralYou] = useState<boolean>(false);
  const [beam, setBeam] = useState<TranslateBeam>(settings.translate_beam || 4);
  const [swapRotated, setSwapRotated] = useState<boolean>(false);
  const [downloadingPackId, setDownloadingPackId] = useState<string | null>(null);
  const skipNextDebounceRef = useRef(false);
  const debounceTimer = useRef<number | undefined>(undefined);
  const consumedPayload = useRef<TranslatorViewProps['incomingPayload']>(null);

  const [inputText, setInputText] = useState<string>(IS_TAURI_RUNTIME ? '' : HTML_EXAMPLE_RU);
  const [outputText, setOutputText] = useState<string>(
    IS_TAURI_RUNTIME
      ? ''
      : 'We released <b>update 2.0</b> 🚀 — details in <a href="https://t.me/channel">the official channel</a>, and the <spoiler>access code</spoiler> is inside.'
  );
  const [elapsedMs, setElapsedMs] = useState<number>(IS_TAURI_RUNTIME ? 0 : 280);
  const [translating, setTranslating] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const activeReqIdRef = useRef<string>('');
  const invalidateTranslation = () => {
    window.clearTimeout(debounceTimer.current);
    activeReqIdRef.current = '';
    skipNextDebounceRef.current = false;
    setTranslating(false);
    setOutputText('');
    setElapsedMs(0);
    setErrorMsg(null);
  };

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    listenEvent('translate:chunk', (ev) => {
      if (!active || ev.request_id !== activeReqIdRef.current) return;
      setOutputText(ev.text);
      setElapsedMs(ev.elapsed_ms);
      if (ev.detected_src_lang) {
        setDetectedSrc(ev.detected_src_lang);
      }
      if (ev.done) {
        setTranslating(false);
      }
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const missingPack = useMemo(() => {
    if (models.length === 0) return null;
    const neededCodes: string[] = [];
    if (srcLang !== 'auto') neededCodes.push(baseLangCode(srcLang));
    else if (detectedSrc) neededCodes.push(baseLangCode(detectedSrc));
    neededCodes.push(baseLangCode(tgtLang));

    for (const code of neededCodes) {
      if (!code || code === 'auto') continue;
      const pack = models.find(
        (m) =>
          (m.kind === 'translate_lang' || m.kind === 'tr_lang') &&
          (m.lang_code === code || m.id === `tr_${code}` || m.id === `tr-${code}`)
      );
      if (pack && !pack.installed) {
        return pack;
      }
    }
    return null;
  }, [models, srcLang, tgtLang, detectedSrc]);

  const runTranslate = useCallback(
    async (override?: {
      text?: string;
      src?: string;
      tgt?: string;
      html?: boolean;
      beamVal?: TranslateBeam;
      toneVal?: TranslateTone;
      spGender?: GenderOption;
      adGender?: GenderOption;
      plural?: boolean;
      recordHistory?: boolean;
    }) => {
      window.clearTimeout(debounceTimer.current);
      const text = (override?.text ?? inputText).trim();
      if (!text) {
        activeReqIdRef.current = '';
        setTranslating(false);
        setOutputText('');
        setDetectedSrc(null);
        return;
      }
      const reqId = `tr-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      activeReqIdRef.current = reqId;
      setOutputText('');
      setTranslating(true);
      setErrorMsg(null);
      try {
        const result = await translateText({
          request_id: reqId,
          src_lang: override?.src ?? srcLang,
          tgt_lang: override?.tgt ?? tgtLang,
          text,
          is_html: override?.html ?? isHtml,
          beam: override?.beamVal ?? beam,
          tone: override?.toneVal ?? tone,
          speaker_gender: override?.spGender ?? speakerGender,
          addressee_gender: override?.adGender ?? addresseeGender,
          plural_you: override?.plural ?? pluralYou,
          record_history: override?.recordHistory ?? true,
        });
        if (activeReqIdRef.current === reqId) {
          setOutputText(result);
          setTranslating(false);
        }
      } catch (err) {
        if (activeReqIdRef.current === reqId) {
          setTranslating(false);
          setErrorMsg(extractErrorMessage(err, t('Ошибка перевода')));
        }
      }
    },
    [inputText, srcLang, tgtLang, isHtml, beam, tone, speakerGender, addresseeGender, pluralYou]
  );

  // 320 ms debounced live auto-translation while typing
  useEffect(() => {
    if (skipNextDebounceRef.current) {
      skipNextDebounceRef.current = false;
      return;
    }
    if (!autoTranslate) return;
    if (!inputText.trim()) {
      setOutputText('');
      setDetectedSrc(null);
      return;
    }
    if (missingPack) return;

    debounceTimer.current = window.setTimeout(() => {
      void runTranslate({ recordHistory: false });
    }, 320);

    return () => window.clearTimeout(debounceTimer.current);
  }, [
    autoTranslate,
    inputText,
    srcLang,
    tgtLang,
    isHtml,
    tone,
    speakerGender,
    addresseeGender,
    pluralYou,
    beam,
    missingPack,
    runTranslate,
  ]);

  useEffect(() => {
    if (!incomingPayload || consumedPayload.current === incomingPayload) return;
    consumedPayload.current = incomingPayload;
    const nextSrc = incomingPayload.srcLang || srcLang;
    const nextTgt = incomingPayload.tgtLang || tgtLang;
    skipNextDebounceRef.current = incomingPayload.text !== inputText || nextSrc !== srcLang || nextTgt !== tgtLang;
    setDetectedSrc(null);
    setInputText(incomingPayload.text);
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    void runTranslate({
      text: incomingPayload.text,
      src: nextSrc,
      tgt: nextTgt,
      recordHistory: true,
    });
    onIncomingConsumed?.();
  }, [incomingPayload, onIncomingConsumed, runTranslate, srcLang, tgtLang, inputText]);

  const handleSwap = () => {
    setSwapRotated((v) => !v);
    const resolvedCurrentSrc =
      srcLang === 'auto' ? detectedSrc || 'ru' : srcLang;
    const nextSrc = tgtLang;
    const nextTgt = resolvedCurrentSrc;
    const nextInput = !translating && outputText ? outputText : inputText;
    skipNextDebounceRef.current = nextInput !== inputText || nextSrc !== srcLang || nextTgt !== tgtLang;
    setInputText(nextInput);
    setDetectedSrc(null);
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    void runTranslate({ text: nextInput, src: nextSrc, tgt: nextTgt, recordHistory: false });
  };

  const handleLoadHtmlExample = () => {
    skipNextDebounceRef.current = srcLang !== 'ru' || tgtLang !== 'en' || !isHtml || inputText !== HTML_EXAMPLE_RU;
    setDetectedSrc(null);
    setSrcLang('ru');
    setTgtLang('en');
    setIsHtml(true);
    setInputText(HTML_EXAMPLE_RU);
    void runTranslate({
      text: HTML_EXAMPLE_RU,
      src: 'ru',
      tgt: 'en',
      html: true,
      recordHistory: false,
    });
  };

  const handleToggleAutoTranslate = () => {
    const next = !autoTranslate;
    if (onUpdateSettings) {
      void onUpdateSettings({
        ...settings,
        translate_auto: next,
      });
    }
  };

  const handleDownloadMissingPack = async (pack: ModelPackInfo) => {
    setDownloadingPackId(pack.id);
    setErrorMsg(null);
    try {
      await downloadModel(pack.id);
      await onRefreshModels?.();
      setDownloadingPackId(null);
      onToast(t('{name} установлена', { name: pack.name }));
    } catch (err) {
      setDownloadingPackId(null);
      setErrorMsg(extractErrorMessage(err, t('Не удалось скачать языковой пакет')));
    }
  };

  const handleCopy = async () => {
    if (!outputText) return false;
    try {
      await copyText(outputText);
      onToast(t('Перевод скопирован'));
      return true;
    } catch {
      onToast(t('Не удалось скопировать перевод'));
      return false;
    }
  };

  if (!visible) return null;

  return (
    <section className="tab-panel translator-view" aria-label={t('Переводчик')}>
      <div className="panel-header">
        <div>
          <h1 className="panel-title">{t('Переводчик')}</h1>
          <p className="panel-sub">{t('82 языка · Автоопределение языка и поддержка HTML.')}</p>
        </div>
        <button type="button" className="btn btn-sm" onClick={handleLoadHtmlExample}>
          <SparklesIcon size={13} />
          <span>{t('Пример с HTML')}</span>
        </button>
      </div>

      {missingPack && (
        <div className="pack-notice" role="status">
          <span>
            {t('Для выбранной языковой пары нужен пакет «{name}» ({size}).', { name: missingPack.name, size: formatSizeMb(missingPack.size_mb) })}
          </span>
          <button
            type="button"
            className="btn btn-xs btn-primary"
            disabled={downloadingPackId !== null}
            onClick={() => void handleDownloadMissingPack(missingPack)}
          >
            {downloadingPackId === missingPack.id
              ? t('Скачиваю…')
              : t('Скачать пакет ({size})', { size: formatSizeMb(missingPack.size_mb) })}
          </button>
        </div>
      )}

      {errorMsg && (
        <div className="inline-alert err" role="alert">
          <span>{errorMsg}</span>
          <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
            {t('Закрыть')}
          </button>
        </div>
      )}

      <div className="lang-bar">
        <TinySelect
          label={t('Исходный язык')}
          value={srcLang}
          options={SOURCE_TRANSLATE_LANGUAGES}
          onChange={(code) => {
            if (code === srcLang) return;
            invalidateTranslation();
            setDetectedSrc(null);
            setSrcLang(code);
          }}
        />

        {srcLang === 'auto' && detectedSrc && (
          <span className="badge ok" title={t('Автоматически определённый язык')}>
            {t('Авто: {lang}', { lang: formatLangShort(detectedSrc) })}
          </span>
        )}

        <button
          type="button"
          className={`swap-btn${swapRotated ? ' rotated' : ''}`}
          title={t('Поменять языки местами')}
          aria-label={t('Поменять языки местами')}
          onClick={handleSwap}
        >
          <SwapIcon size={14} />
        </button>

        <TinySelect
          label={t('Целевой язык')}
          value={tgtLang}
          options={TRANSLATE_LANGUAGES}
          onChange={(code) => {
            if (code === tgtLang) return;
            invalidateTranslation();
            setTgtLang(code);
          }}
        />

        <button
          type="button"
          className={`toggle-pill${autoTranslate ? ' active' : ''}`}
          aria-pressed={autoTranslate}
          style={{ marginLeft: 'auto' }}
          title={t('Переводить автоматически через 320 мс после ввода текста')}
          onClick={handleToggleAutoTranslate}
        >
          {t('Автоперевод')}
        </button>

        <button
          type="button"
          className={`toggle-pill${isHtml ? ' active' : ''}`}
          aria-pressed={isHtml}
          onClick={() => {
            const next = !isHtml;
            invalidateTranslation();
            setIsHtml(next);
            if (!autoTranslate) {
              void runTranslate({ html: next, recordHistory: false });
            }
          }}
        >
          {t('HTML / Эмодзи')}
        </button>
      </div>

      <details className="translation-settings">
        <summary>{t('Тон, обращение и качество перевода')}</summary>
        <div className="options-row">
          <span className="options-label">{t('Тон:')}</span>
          <SegmentedControl<TranslateTone>
            ariaLabel={t('Тон обращения')}
            size="sm"
            value={tone}
            onChange={(nextTone) => {
              if (nextTone === tone) return;
              invalidateTranslation();
              setTone(nextTone);
              if (!autoTranslate) {
                void runTranslate({ toneVal: nextTone, recordHistory: false });
              }
            }}
            options={[
              { value: 'neutral', label: t('Нейтральный') },
              { value: 'informal', label: t('На «ты»') },
              { value: 'formal', label: t('На «Вы»') },
            ]}
          />

          <span className="options-label">{t('Я:')}</span>
          <TinySelect
            label={t('Род говорящего')}
            value={speakerGender}
            onChange={(next) => {
              invalidateTranslation();
              setSpeakerGender(next as GenderOption);
            }}
            options={[
              { code: 'none', label: t('Не указывать') },
              { code: 'm', label: t('Муж.') },
              { code: 'f', label: t('Жен.') },
            ]}
          />

          <span className="options-label">{t('Собеседник:')}</span>
          <TinySelect
            label={t('Род собеседника')}
            value={addresseeGender}
            onChange={(next) => {
              invalidateTranslation();
              setAddresseeGender(next as GenderOption);
            }}
            options={[
              { code: 'none', label: t('Авто') },
              { code: 'm', label: t('Муж.') },
              { code: 'f', label: t('Жен.') },
            ]}
          />

          <button
            type="button"
            className={`toggle-pill${pluralYou ? ' active' : ''}`}
            aria-pressed={pluralYou}
            style={{ padding: '4px 9px' }}
            onClick={() => {
              invalidateTranslation();
              setPluralYou((v) => !v);
            }}
          >
            {t('Вы (мн.)')}
          </button>

          <div className="options-spacer">
            <SegmentedControl<TranslateBeam>
              ariaLabel={t('Качество перевода')}
              size="sm"
              value={beam}
              onChange={(b) => {
                if (b === beam) return;
                invalidateTranslation();
                setBeam(b);
                if (!autoTranslate) {
                  void runTranslate({ beamVal: b, recordHistory: false });
                }
              }}
              options={[
                { value: 1, label: t('Быстрый') },
                { value: 2, label: t('Баланс') },
                { value: 4, label: t('Точный') },
              ]}
            />
          </div>
        </div>
      </details>

      <div className="tr-grid">
        <div className="pane-box">
          <div className="pane-label">
            <span>{t('Исходный текст')}</span>
            {isHtml && <span className="mono">HTML</span>}
          </div>
          <textarea
            className="textarea mono"
            aria-label={t('Исходный текст для перевода')}
            value={inputText}
            onChange={(e) => {
              invalidateTranslation();
              setDetectedSrc(null);
              setInputText(e.target.value);
            }}
            placeholder={t('Введите или вставьте текст на любом из 82 языков…')}
          />
        </div>

        <div className="pane-box">
          <div className="pane-label">
            <span>{t('Перевод')}</span>
            <span className="tabular">
              {translating ? t('Перевожу…') : `${formatSecondsRu(elapsedMs)} • beam=${beam}`}
            </span>
          </div>
          <div
            className={`tr-output${translating ? ' streaming' : ''}`}
            aria-live="polite"
            tabIndex={0}
          >
            {outputText ? (
              <>
                {renderSafeHtmlTokens(outputText, isHtml)}
                {translating && <span className="live-voice-caret" aria-hidden="true" />}
              </>
            ) : (
              <span style={{ color: 'var(--text-muted)' }}>{t('Здесь появится перевод…')}</span>
            )}
          </div>
        </div>
      </div>

      <div className="studio-footer">
        <span className="meta-count">
          {isHtml ? t('HTML-теги сохраняются') : t('Обычный текст')}
        </span>
        <div className="footer-actions">
          <button
            type="button"
            className="btn"
            disabled={translating || !inputText.trim()}
            onClick={() => void runTranslate({ recordHistory: true })}
          >
            {translating ? t('Перевожу…') : t('Перевести')}
          </button>
          <TactileCopyButton
            variant="primary"
            label={t('Копировать перевод')}
            disabled={!outputText}
            onCopy={handleCopy}
          />
        </div>
      </div>
    </section>
  );
}
