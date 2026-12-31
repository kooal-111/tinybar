import type { ReactNode } from 'react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { copyText, listenEvent, translateText } from '../lib/tauri';
import type {
  AppSettings,
  GenderOption,
  TranslateBeam,
  TranslateTone,
} from '../types';
import { formatSecondsRu, TRANSLATE_LANGUAGES } from '../types';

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
  settings: AppSettings;
  incomingPayload?: { text: string; srcLang?: string; tgtLang?: string } | null;
  onIncomingConsumed?: () => void;
  onToast: (msg: string) => void;
}

export default function TranslatorView({
  settings,
  incomingPayload,
  onIncomingConsumed,
  onToast,
}: TranslatorViewProps) {
  const [srcLang, setSrcLang] = useState<string>(settings.default_src_lang || 'ru');
  const [tgtLang, setTgtLang] = useState<string>(settings.default_tgt_lang || 'en');
  const [isHtml, setIsHtml] = useState<boolean>(settings.translate_is_html);
  const [tone, setTone] = useState<TranslateTone>('neutral');
  const [speakerGender, setSpeakerGender] = useState<GenderOption>('none');
  const [addresseeGender, setAddresseeGender] = useState<GenderOption>('none');
  const [pluralYou, setPluralYou] = useState<boolean>(false);
  const [beam, setBeam] = useState<TranslateBeam>(settings.translate_beam || 4);
  const syncedDefaultsRef = useRef(false);

  useEffect(() => {
    if (syncedDefaultsRef.current) return;
    setSrcLang(settings.default_src_lang || 'ru');
    setTgtLang(settings.default_tgt_lang || 'en');
    setIsHtml(settings.translate_is_html);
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

  // Listen for streaming chunks
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    listenEvent('translate:chunk', (ev) => {
      if (!active || ev.request_id !== activeReqIdRef.current) return;
      setOutputText(ev.text);
      setElapsedMs(ev.elapsed_ms);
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
      .catch(() => {
        // Ignore
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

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
    }) => {
      const text = (override?.text ?? inputText).trim();
      if (!text) {
        setOutputText('');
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
        });
        if (activeReqIdRef.current === reqId) {
          setOutputText(result);
          setTranslating(false);
        }
      } catch (err) {
        if (activeReqIdRef.current === reqId) {
          setTranslating(false);
          setErrorMsg(err instanceof Error ? err.message : 'Ошибка перевода');
        }
      }
    },
    [inputText, srcLang, tgtLang, isHtml, beam, tone, speakerGender, addresseeGender, pluralYou]
  );

  // Consume incoming payload from Popover / History
  useEffect(() => {
    if (!incomingPayload) return;
    const nextSrc = incomingPayload.srcLang || srcLang;
    const nextTgt = incomingPayload.tgtLang || tgtLang;
    setInputText(incomingPayload.text);
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    void runTranslate({ text: incomingPayload.text, src: nextSrc, tgt: nextTgt });
    onIncomingConsumed?.();
  }, [incomingPayload, onIncomingConsumed, runTranslate, srcLang, tgtLang]);

  const handleSwap = () => {
    const nextSrc = tgtLang === 'en-gb' ? 'en' : tgtLang;
    const nextTgt = srcLang;
    setSrcLang(nextSrc);
    setTgtLang(nextTgt);
    void runTranslate({ src: nextSrc, tgt: nextTgt });
  };

  const handleLoadHtmlExample = () => {
    setSrcLang('ru');
    setTgtLang('en');
    setIsHtml(true);
    setInputText(HTML_EXAMPLE_RU);
    void runTranslate({ text: HTML_EXAMPLE_RU, src: 'ru', tgt: 'en', html: true });
  };

  const handleCopy = async () => {
    if (!outputText) return;
    try {
      await copyText(outputText);
      onToast('Перевод скопирован');
    } catch {
      onToast('Не удалось скопировать перевод');
    }
  };

  return (
    <div className="tab-panel" role="tabpanel" aria-label="Переводчик">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Переводчик</h1>
          <p className="panel-sub">
            Локальный перевод на 82 языка с сохранением HTML-тегов и эмодзи Telegram
          </p>
        </div>
        <button type="button" className="btn btn-sm" onClick={handleLoadHtmlExample}>
          Пример с HTML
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

      <div className="lang-bar">
        <select
          className="select"
          aria-label="Исходный язык"
          value={srcLang}
          onChange={(e) => setSrcLang(e.target.value)}
        >
          {TRANSLATE_LANGUAGES.map((l) => (
            <option key={l.code} value={l.code}>
              {l.label}
            </option>
          ))}
        </select>

        <button
          type="button"
          className="swap-btn"
          title="Поменять языки местами"
          aria-label="Поменять языки местами"
          onClick={handleSwap}
        >
          ⇄
        </button>

        <select
          className="select"
          aria-label="Целевой язык"
          value={tgtLang}
          onChange={(e) => setTgtLang(e.target.value)}
        >
          {TRANSLATE_LANGUAGES.map((l) => (
            <option key={l.code} value={l.code}>
              {l.label}
            </option>
          ))}
        </select>

        <button
          type="button"
          className={`toggle-pill${isHtml ? ' active' : ''}`}
          aria-pressed={isHtml}
          style={{ marginLeft: 'auto' }}
          onClick={() => {
            const next = !isHtml;
            setIsHtml(next);
            void runTranslate({ html: next });
          }}
        >
          HTML / Эмодзи
        </button>
      </div>

      <div className="options-row">
        <span className="options-label">Тон:</span>
        <select
          className="select"
          aria-label="Тон обращения"
          value={tone}
          onChange={(e) => setTone(e.target.value as TranslateTone)}
        >
          <option value="neutral">Нейтральный</option>
          <option value="informal">На «ты»</option>
          <option value="formal">На «Вы»</option>
        </select>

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
          style={{ padding: '4px 8px' }}
          onClick={() => setPluralYou((v) => !v)}
        >
          Вы (мн.)
        </button>

        <div className="options-spacer">
          <div className="seg-group" role="group" aria-label="Качество перевода">
            {(
              [
                [1, 'Быстрый'],
                [2, 'Баланс'],
                [4, 'Точный'],
              ] as Array<[TranslateBeam, string]>
            ).map(([b, label]) => (
              <button
                key={b}
                type="button"
                className={`seg-btn${beam === b ? ' active' : ''}`}
                aria-pressed={beam === b}
                onClick={() => {
                  setBeam(b);
                  void runTranslate({ beamVal: b });
                }}
              >
                {label}
              </button>
            ))}
          </div>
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
            placeholder="Введите или вставьте текст для перевода..."
          />
        </div>

        <div className="pane-box">
          <div className="pane-label">
            <span>Перевод</span>
            <span className="tabular">
              {translating ? 'Потоковый вывод…' : `${formatSecondsRu(elapsedMs)} • beam=${beam}`}
            </span>
          </div>
          <div className="tr-output" aria-live="polite">
            {outputText ? (
              renderSafeHtmlTokens(outputText, isHtml)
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
            onClick={() => void runTranslate()}
          >
            {translating ? 'Перевожу…' : 'Перевести'}
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={!outputText}
            onClick={handleCopy}
          >
            Копировать перевод
          </button>
        </div>
      </div>
    </div>
  );
}
