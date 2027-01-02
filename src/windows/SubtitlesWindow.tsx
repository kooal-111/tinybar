import { t } from '../lib/i18n';
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  CheckIcon,
  CloseIcon,
  CopyIcon,
  LockClickThroughIcon,
  PauseIcon,
  PlayIcon,
} from '../components/ui/Icons';
import VoiceSpectrumCanvas from '../components/ui/VoiceSpectrumCanvas';
import {
  copyText,
  isTauri,
  bindOverlayEvents,
  listenEvent,
  pauseLiveSubtitles,
  stopLiveSubtitles,
  synthesizeMockVoiceFrame,
} from '../lib/tauri';
import { formatLangShort } from '../types';

export default function SubtitlesWindow() {
  const inTauri = isTauri();
  const [activeStream, setActiveStream] = useState<boolean>(!inTauri);
  const [paused, setPaused] = useState<boolean>(false);
  const [srcLang, setSrcLang] = useState<string>('en');
  const [tgtLang, setTgtLang] = useState<string>('ru');
  const [committedSource, setCommittedSource] = useState<string>(
    inTauri
      ? ''
      : 'WASAPI captures system audio'
  );
  const [partialSource, setPartialSource] = useState<string>(
    inTauri ? '' : 'without virtual cables.'
  );
  const [translated, setTranslated] = useState<string>(
    inTauri
      ? ''
      : 'WASAPI записывает системный звук без виртуальных кабелей.'
  );
  const [audioLevel, setAudioLevel] = useState<number>(inTauri ? 0 : 0.58);
  const [audioBands, setAudioBands] = useState<number[] | null>(() =>
    inTauri ? null : synthesizeMockVoiceFrame(2.1).bands
  );
  const [clickThrough, setClickThrough] = useState<boolean>(false);
  const [largeFont, setLargeFont] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copiedFlash, setCopiedFlash] = useState<boolean>(false);
  const copyTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    let active = true;

    const unbind = bindOverlayEvents(
      listenEvent('subtitles:state', (ev) => {
        if (!active) return;
        setActiveStream(ev.active);
        setPaused(ev.paused);
        if (ev.src_lang) setSrcLang(ev.src_lang);
        if (ev.tgt_lang) setTgtLang(ev.tgt_lang);
        setErrorMsg(ev.error);
        if (!ev.active) {
          setClickThrough(false);
          setCommittedSource('');
          setPartialSource('');
          setTranslated('');
          setAudioLevel(0);
          setAudioBands(null);
        } else if (!ev.paused) {
          setClickThrough(false);
        }
      }),
      listenEvent('subtitles:update', (ev) => {
        if (!active) return;
        setActiveStream(true);
        setCommittedSource(ev.committed_source);
        setPartialSource(ev.partial_source);
        if (ev.translated) {
          setTranslated(ev.translated);
        }
        if (ev.detected_lang) {
          setSrcLang(ev.detected_lang);
        }
        setAudioLevel(Math.max(0, Math.min(1, ev.audio_level)));
      }),
      listenEvent('audio:level', (ev) => {
        if (!active) return;
        if (ev.source && ev.source !== 'loopback') return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
      }),
    );

    return () => {
      active = false;
      window.clearTimeout(copyTimer.current);
      unbind();
    };
  }, []);

  useEffect(() => {
    if (inTauri || !activeStream || paused) return;
    const t0 = performance.now();
    const id = window.setInterval(() => {
      const frame = synthesizeMockVoiceFrame((performance.now() - t0) / 1000);
      setAudioLevel(frame.level);
      setAudioBands(frame.bands);
    }, 52);
    return () => window.clearInterval(id);
  }, [inTauri, activeStream, paused]);

  const handleTogglePause = useCallback(async () => {
    const next = !paused;
    setPaused(next);
    try {
      await pauseLiveSubtitles(next);
    } catch {
      setPaused(paused);
      setErrorMsg(t('Не удалось переключить паузу'));
    }
  }, [paused]);

  const handleCopy = useCallback(async () => {
    const text = (
      translated || [committedSource, partialSource].filter(Boolean).join(' ')
    ).trim();
    if (!text) return;
    try {
      await copyText(text);
      setCopiedFlash(true);
      window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopiedFlash(false), 1400);
    } catch {
      // Ignore
    }
  }, [translated, committedSource, partialSource]);

  const handleToggleClickThrough = useCallback(async () => {
    const next = !clickThrough;
    setClickThrough(next);
    if (inTauri) {
      try {
        const { getCurrentWindow } = await import('@tauri-apps/api/window');
        await getCurrentWindow().setIgnoreCursorEvents(next);
      } catch {
        setClickThrough(false);
      }
    }
  }, [clickThrough, inTauri]);

  const handleClose = useCallback(async () => {
    try {
      await stopLiveSubtitles();
    } catch {
      // Ignore
    }
  }, []);

  const sourceCombined = [committedSource, partialSource].filter(Boolean).join(' ').trim();

  return (
    <div className="subtitles-shell">
      <section
        className={`subtitles-bar${clickThrough ? ' locked' : ''}`}
        role="region"
        aria-label={t('Живые субтитры системного звука')}
        data-tauri-drag-region
      >
        <div className="subtitles-left" data-tauri-drag-region>
          <span className="badge ok mono" data-tauri-drag-region>
            {`${formatLangShort(srcLang)} → ${formatLangShort(tgtLang)}`}
          </span>
          <div data-tauri-drag-region>
            <VoiceSpectrumCanvas
              active={activeStream && !paused}
              level={paused ? 0 : audioLevel}
              bands={paused ? null : audioBands}
              variant="subtitles"
              palette="neutral"
            />
          </div>
        </div>

        <div className="subtitles-center" data-tauri-drag-region>
          <div className="subtitles-source-line" data-tauri-drag-region>
            {errorMsg
              ? errorMsg
              : sourceCombined ||
                (paused
                  ? t('Субтитры на паузе')
                  : t('Слушаю системный звук… включите видео или созвон'))}
          </div>
          <div
            className={`subtitles-translated-line${largeFont ? ' lg' : ''}`}
            aria-live="polite"
            data-tauri-drag-region
          >
            {copiedFlash
              ? t('Субтитры скопированы в буфер обмена')
              : translated ||
                sourceCombined ||
                t('Ожидание речи в системном аудиопотоке…')}
          </div>
        </div>

        <div className="subtitles-controls">
          <button
            type="button"
            className={`sub-icon-btn${largeFont ? ' active' : ''}`}
            title={t('Крупный шрифт субтитров')}
            aria-label={t('Увеличить размер шрифта субтитров')}
            aria-pressed={largeFont}
            onClick={() => setLargeFont((v) => !v)}
          >
            <span style={{ fontWeight: 700, fontSize: 11 }}>Aa</span>
          </button>

          <button
            type="button"
            className={`sub-icon-btn${paused ? ' active' : ''}`}
            title={paused ? t('Продолжить субтитры') : t('Пауза')}
            aria-label={paused ? t('Продолжить субтитры') : t('Поставить субтитры на паузу')}
            aria-pressed={paused}
            onClick={() => void handleTogglePause()}
          >
            {paused ? <PlayIcon size={13} /> : <PauseIcon size={13} />}
          </button>

          <button
            type="button"
            className={`sub-icon-btn${copiedFlash ? ' active' : ''}`}
            title={t('Копировать текущие субтитры')}
            aria-label={t('Копировать текущие субтитры')}
            onClick={() => void handleCopy()}
          >
            {copiedFlash ? <CheckIcon size={13} /> : <CopyIcon size={13} />}
          </button>

          <button
            type="button"
            className={`sub-icon-btn${clickThrough ? ' active' : ''}`}
            title={
              clickThrough
                ? t('Сквозные клики включены. Чтобы выйти, остановите субтитры в приложении.')
                : t('Включить сквозные клики поверх видео')
            }
            aria-label={t('Режим сквозных кликов поверх видео')}
            aria-pressed={clickThrough}
            onClick={() => void handleToggleClickThrough()}
          >
            <LockClickThroughIcon size={13} />
          </button>

          <button
            type="button"
            className="sub-icon-btn close"
            title={t('Остановить живые субтитры')}
            aria-label={t('Остановить и закрыть живые субтитры')}
            onClick={() => void handleClose()}
          >
            <CloseIcon size={13} />
          </button>
        </div>
      </section>
    </div>
  );
}
