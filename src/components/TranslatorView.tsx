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
  LanguageOption,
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
import { SearchIcon, SparklesIcon, SwapIcon } from './ui/Icons';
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

interface SearchableLangSelectProps {
  label: string;
  value: string;
  options: LanguageOption[];
  onChange: (code: string) => void;
}

function SearchableLangSelect({
  label,
  value,
  options,
  onChange,
}: SearchableLangSelectProps) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState('');
  const [highlightedIdx, setHighlightedIdx] = useState(0);
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false);
        triggerBtnRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', onDocClick);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return options;
    return options.filter(
      (opt) =>
        opt.label.toLowerCase().includes(q) ||
        opt.code.toLowerCase().includes(q) ||
        opt.short.toLowerCase().includes(q)
    );
  }, [options, filter]);

  return (
    <div className="lang-select-wrap" ref={wrapRef}>
      <select
        className="select"
        aria-label={label}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {options.map((l) => (
          <option key={l.code} value={l.code}>
            {l.label}
          </option>
        ))}
      </select>

      <button
        ref={triggerBtnRef}
        type="button"
        className={`lang-search-trigger${open ? ' open' : ''}`}
        title={`Быстрый поиск языка (${options.length})`}
        aria-label={`${label}: быстрый поиск по 82 языкам`}
        aria-expanded={open}
        onClick={() => {
          setFilter('');
          setHighlightedIdx(0);
          setOpen((v) => !v);
        }}
      >
        <SearchIcon size={13.5} />
      </button>

      {open && (
        <div className="lang-popover" role="dialog" aria-label={`Поиск: ${label}`}>
          <input
            type="search"
            className="search-input"
            placeholder="Поиск среди 82 языков…"
            aria-label="Строка поиска языка"
            autoFocus
            value={filter}
            onChange={(e) => {
              setFilter(e.target.value);
              setHighlightedIdx(0);
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setHighlightedIdx((prev) =>
                  filtered.length > 0 ? (prev + 1) % filtered.length : 0
                );
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setHighlightedIdx((prev) =>
                  filtered.length > 0 ? (prev - 1 + filtered.length) % filtered.length : 0
                );
              } else if (e.key === 'Enter' && filtered[highlightedIdx]) {
                e.preventDefault();
                onChange(filtered[highlightedIdx].code);
                setOpen(false);
                triggerBtnRef.current?.focus();
              }
            }}
          />
          <div className="lang-popover-list" role="listbox" aria-label={label}>
            {filtered.map((opt, idx) => (
              <button
                key={opt.code}
                type="button"
                role="option"
                aria-selected={opt.code === value}
                className={`lang-popover-opt${opt.code === value ? ' selected' : ''}${
                  idx === highlightedIdx ? ' highlighted' : ''
                }`}
                onClick={() => {
                  onChange(opt.code);
                  setOpen(false);
                  triggerBtnRef.current?.focus();
                }}
              >
                <span>{opt.label}</span>
                <span className="mono">{opt.short}</span>
              </button>
            ))}
            {filtered.length === 0 && (
              <span className="setting-desc" style={{ padding: '6px 8px' }}>
                Язык не найден
              </span>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

interface TranslatorViewProps {
  settings: AppSettings;
  models?: ModelPackInfo[];
  incomingPayload?: { text: string; srcLang?: string; tgtLang?: string } | null;
  onIncomingConsumed?: () => void;
  onRefreshModels?: () => Promise<void>;
  onUpdateSettings?: (next: AppSettings) => Promise<void>;
  onToast: (msg: string) => void;
}

export default function TranslatorView({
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
  const [autoTranslate, setAutoTranslate] = useState<boolean>(settings.translate_auto ?? true);
  const [tone, setTone] = useState<TranslateTone>('neutral');
  const [speakerGender, setSpeakerGender] = useState<GenderOption>('none');
  const [addresseeGender, setAddresseeGender] = useState<GenderOption>('none');
  const [pluralYou, setPluralYou] = useState<boolean>(false);
  const [beam, setBeam] = useState<TranslateBeam>(settings.translate_beam || 4);
  const [swapRotated, setSwapRotated] = useState<boolean>(false);
  const [downloadingPackId, setDownloadingPackId] = useState<string | null>(null);
  const syncedDefaultsRef = useRef(false);
  const skipNextDebounceRef = useRef(false);

  useEffect(() => {
    if (syncedDefaultsRef.current) return;
    setSrcLang(settings.default_src_lang || 'auto');
    setTgtLang(settings.default_tgt_lang || 'en');
    setIsHtml(settings.translate_is_html);
    setAutoTranslate(settings.translate_auto ?? true);
    setBeam(settings.translate_beam || 4);
    syncedDefaultsRef.current = true;
  }, [settings]);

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
      const text = (override?.text ?? inputText).trim();
      if (!text) {
        setOutputText('');
        setDetectedSrc(null);
        return;
      }
      const reqId = `tr-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      activeReqIdRef.current = reqId;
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
          setErrorMsg(extractErrorMessage(err, 'Ошибка перевода'));
        }
      }
    },
    [inputText, srcLang, tgtLang, isHtml, beam, tone, speakerGender, addresseeGender, pluralYou]
  );

  // 320 ms debounced live auto-translation while typing
  useEffect(() => {
    if (!autoTranslate) return;
    if (skipNextDebounceRef.current) {
      skipNextDebounceRef.current = false;
      return;
    }
    if (!inputText.trim()) {
      setOutputText('');
      setDetectedSrc(null);
      return;
    }
    if (missingPack) return;

    const timer = window.setTimeout(() => {
      void runTranslate({ recordHistory: false });
    }, 320);

    return () => window.clearTimeout(timer);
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
    if (!incomingPayload) return;
    const nextSrc = incomingPayload.srcLang || srcLang;
    const nextTgt = incomingPayload.tgtLang || tgtLang;
    skipNextDebounceRef.current = true;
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
  }, [incomingPayload, onIncomingConsumed, runTranslate, srcLang, tgtLang]);

  const handleSwap = () => {
    setSwapRotated((v) => !v);
    const resolvedCurrentSrc =
      srcLang === 'auto' ? detectedSrc || 'ru' : srcLang;
    const nextSrc = tgtLang;
    const nextTgt = resolvedCurrentSrc;
    skipNextDebounceRef.current = true;
    setDetectedSrc(null);
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    void runTranslate({ src: nextSrc, tgt: nextTgt, recordHistory: false });
  };

  const handleLoadHtmlExample = () => {
    skipNextDebounceRef.current = true;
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
    setAutoTranslate(next);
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
      onToast(`${pack.name} установлена`);
      if (inputText.trim()) {
        void runTranslate({ recordHistory: false });
      }
    } catch (err) {
      setDownloadingPackId(null);
      setErrorMsg(extractErrorMessage(err, 'Не удалось скачать языковой пакет'));
    }
  };

  const handleCopy = async () => {
    if (!outputText) return false;
    try {
      await copyText(outputText);
      onToast('Перевод скопирован');
      return true;
    } catch {
      onToast('Не удалось скопировать перевод');
      return false;
    }
  };

  return (
    <section className="tab-panel" aria-label="Переводчик">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Переводчик (82 языка)</h1>
          <p className="panel-sub">
            Локальный автоперевод на все 82 языка с автоопределением и сохранением HTML-тегов Telegram
          </p>
        </div>
        <button type="button" className="btn btn-sm" onClick={handleLoadHtmlExample}>
          <SparklesIcon size={13} />
          <span>Пример с HTML</span>
        </button>
      </div>

      {missingPack && (
        <div className="pack-notice" role="status">
          <span>
            {`Для выбранной языковой пары нужен пакет «${missingPack.name}» (${formatSizeMb(
              missingPack.size_mb
            )}).`}
          </span>
          <button
            type="button"
            className="btn btn-xs btn-primary"
            disabled={downloadingPackId !== null}
            onClick={() => void handleDownloadMissingPack(missingPack)}
          >
            {downloadingPackId === missingPack.id
              ? 'Скачиваю…'
              : `Скачать пакет (${formatSizeMb(missingPack.size_mb)})`}
          </button>
        </div>
      )}

      {errorMsg && (
        <div className="inline-alert err" role="alert">
          <span>{errorMsg}</span>
          <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
            Закрыть
          </button>
        </div>
      )}

      <div className="lang-bar">
        <SearchableLangSelect
          label="Исходный язык"
          value={srcLang}
          options={SOURCE_TRANSLATE_LANGUAGES}
          onChange={(code) => {
            setDetectedSrc(null);
            setSrcLang(code);
          }}
        />

        {srcLang === 'auto' && detectedSrc && (
          <span className="badge ok" title="Автоматически определённый язык">
            {`Авто: ${formatLangShort(detectedSrc)}`}
          </span>
        )}

        <button
          type="button"
          className={`swap-btn${swapRotated ? ' rotated' : ''}`}
          title="Поменять языки местами"
          aria-label="Поменять языки местами"
          onClick={handleSwap}
        >
          <SwapIcon size={14} />
        </button>

        <SearchableLangSelect
          label="Целевой язык"
          value={tgtLang}
          options={TRANSLATE_LANGUAGES}
          onChange={setTgtLang}
        />

        <button
          type="button"
          className={`toggle-pill${autoTranslate ? ' active' : ''}`}
          aria-pressed={autoTranslate}
          style={{ marginLeft: 'auto' }}
          title="Переводить автоматически через 320 мс после ввода текста"
          onClick={handleToggleAutoTranslate}
        >
          Автоперевод
        </button>

        <button
          type="button"
          className={`toggle-pill${isHtml ? ' active' : ''}`}
          aria-pressed={isHtml}
          onClick={() => {
            const next = !isHtml;
            setIsHtml(next);
            if (!autoTranslate) {
              void runTranslate({ html: next, recordHistory: false });
            }
          }}
        >
          HTML / Эмодзи
        </button>
      </div>

      <div className="options-row">
        <span className="options-label">Тон:</span>
        <SegmentedControl<TranslateTone>
          ariaLabel="Тон обращения"
          size="sm"
          value={tone}
          onChange={(nextTone) => {
            setTone(nextTone);
            if (!autoTranslate) {
              void runTranslate({ toneVal: nextTone, recordHistory: false });
            }
          }}
          options={[
            { value: 'neutral', label: 'Нейтральный' },
            { value: 'informal', label: 'На «ты»' },
            { value: 'formal', label: 'На «Вы»' },
          ]}
        />

        <span className="options-label">Я:</span>
        <select
          className="select"
          aria-label="Род говорящего"
          value={speakerGender}
          onChange={(e) => setSpeakerGender(e.target.value as GenderOption)}
        >
          <option value="none">Не указывать</option>
          <option value="m">Муж.</option>
          <option value="f">Жен.</option>
        </select>

        <span className="options-label">Собеседник:</span>
        <select
          className="select"
          aria-label="Род собеседника"
          value={addresseeGender}
          onChange={(e) => setAddresseeGender(e.target.value as GenderOption)}
        >
          <option value="none">Авто</option>
          <option value="m">Муж.</option>
          <option value="f">Жен.</option>
        </select>

        <button
          type="button"
          className={`toggle-pill${pluralYou ? ' active' : ''}`}
          aria-pressed={pluralYou}
          style={{ padding: '4px 9px' }}
          onClick={() => setPluralYou((v) => !v)}
        >
          Вы (мн.)
        </button>

        <div className="options-spacer">
          <SegmentedControl<TranslateBeam>
            ariaLabel="Качество перевода"
            size="sm"
            value={beam}
            onChange={(b) => {
              setBeam(b);
              if (!autoTranslate) {
                void runTranslate({ beamVal: b, recordHistory: false });
              }
            }}
            options={[
              { value: 1, label: 'Быстрый' },
              { value: 2, label: 'Баланс' },
              { value: 4, label: 'Точный' },
            ]}
          />
        </div>
      </div>

      <div className="tr-grid">
        <div className="pane-box">
          <div className="pane-label">
            <span>Исходный текст</span>
            <span className="mono">{`is_html: ${String(isHtml)}`}</span>
          </div>
          <textarea
            className="textarea mono"
            aria-label="Исходный текст для перевода"
            value={inputText}
            onChange={(e) => setInputText(e.target.value)}
            placeholder="Введите или вставьте текст на любом из 82 языков…"
          />
        </div>

        <div className="pane-box">
          <div className="pane-label">
            <span>Перевод</span>
            <span className="tabular">
              {translating ? 'Потоковый вывод…' : `${formatSecondsRu(elapsedMs)} • beam=${beam}`}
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
              <span style={{ color: 'var(--text-muted)' }}>Здесь появится перевод…</span>
            )}
          </div>
        </div>
      </div>

      <div className="studio-footer">
        <span className="meta-count">
          Теги &lt;b&gt;, &lt;a&gt;, &lt;spoiler&gt;, &lt;code&gt; и эмодзи сохраняются автоматически
        </span>
        <div className="footer-actions">
          <button
            type="button"
            className="btn"
            disabled={translating || !inputText.trim()}
            onClick={() => void runTranslate({ recordHistory: true })}
          >
            {translating ? 'Перевожу…' : 'Перевести'}
          </button>
          <TactileCopyButton
            variant="primary"
            label="Копировать перевод"
            disabled={!outputText}
            onCopy={handleCopy}
          />
        </div>
      </div>
    </section>
  );
}
