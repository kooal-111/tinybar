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
      : 'WASAPI loopback captures system audio directly from your render endpoint'
  );
  const [partialSource, setPartialSource] = useState<string>(
    inTauri ? '' : 'with zero virtual audio cables…'
  );
  const [translated, setTranslated] = useState<string>(
    inTauri
      ? ''
      : 'WASAPI Loopback захватывает системный звук напрямую с устройства вывода без виртуальных аудиокабелей.'
  );
  const [audioLevel, setAudioLevel] = useState<number>(inTauri ? 0 : 0.58);
  const [audioBands, setAudioBands] = useState<number[] | null>(() =>
    inTauri ? null : synthesizeMockVoiceFrame(2.1).bands
  );
  const [clickThrough, setClickThrough] = useState<boolean>(false);
  const [largeFont, setLargeFont] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copiedFlash, setCopiedFlash] = useState<boolean>(false);
  const barRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      const u1 = await listenEvent('subtitles:state', (ev) => {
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
      });

      const u2 = await listenEvent('subtitles:update', (ev) => {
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
      });

      const u3 = await listenEvent('audio:level', (ev) => {
        if (!active) return;
        if (ev.source && ev.source !== 'loopback') return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
      });

      const list = [u1, u2, u3];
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
      // Ignore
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
      window.setTimeout(() => setCopiedFlash(false), 1400);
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
        ref={barRef}
        className={`subtitles-bar${clickThrough ? ' locked' : ''}`}
        role="region"
        aria-label="Живые субтитры системного звука"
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
              palette="cyan"
              auraTargetRef={barRef}
            />
          </div>
        </div>

        <div className="subtitles-center" data-tauri-drag-region>
          <div className="subtitles-source-line" data-tauri-drag-region>
            {errorMsg
              ? errorMsg
              : sourceCombined ||
                (paused
                  ? 'Субтитры на паузе'
                  : 'Слушаю системный звук ПК (WASAPI Loopback)… включите видео или созвон')}
          </div>
          <div
            className={`subtitles-translated-line${largeFont ? ' lg' : ''}`}
            aria-live="polite"
            data-tauri-drag-region
          >
            {copiedFlash
              ? 'Субтитры скопированы в буфер обмена'
              : translated ||
                sourceCombined ||
                'Ожидание речи в системном аудиопотоке…'}
          </div>
        </div>

        <div className="subtitles-controls">
          <button
            type="button"
            className={`sub-icon-btn${largeFont ? ' active' : ''}`}
            title="Крупный шрифт субтитров"
            aria-label="Увеличить размер шрифта субтитров"
            aria-pressed={largeFont}
            onClick={() => setLargeFont((v) => !v)}
          >
            <span style={{ fontWeight: 700, fontSize: 11 }}>Aa</span>
          </button>

          <button
            type="button"
            className={`sub-icon-btn${paused ? ' active' : ''}`}
            title={paused ? 'Продолжить субтитры' : 'Пауза'}
            aria-label={paused ? 'Продолжить субтитры' : 'Поставить субтитры на паузу'}
            aria-pressed={paused}
            onClick={() => void handleTogglePause()}
          >
            {paused ? <PlayIcon size={13} /> : <PauseIcon size={13} />}
          </button>

          <button
            type="button"
            className={`sub-icon-btn${copiedFlash ? ' active' : ''}`}
            title="Копировать текущие субтитры"
            aria-label="Копировать текущие субтитры"
            onClick={() => void handleCopy()}
          >
            {copiedFlash ? <CheckIcon size={13} /> : <CopyIcon size={13} />}
          </button>

          <button
            type="button"
            className={`sub-icon-btn${clickThrough ? ' active' : ''}`}
            title={
              clickThrough
                ? 'Сквозные клики включены (отключите через хоткей Alt+Shift+S)'
                : 'Включить сквозные клики поверх видео'
            }
            aria-label="Режим сквозных кликов поверх видео"
            aria-pressed={clickThrough}
            onClick={() => void handleToggleClickThrough()}
          >
            <LockClickThroughIcon size={13} />
          </button>

          <button
            type="button"
            className="sub-icon-btn close"
            title="Остановить живые субтитры"
            aria-label="Остановить и закрыть живые субтитры"
            onClick={() => void handleClose()}
          >
            <CloseIcon size={13} />
          </button>
        </div>
      </section>
    </div>
  );
}
