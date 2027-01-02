import TinySelect from './ui/TinySelect';
import { t, locale } from '../lib/i18n';
import type { HotkeyStatus } from '../types';
import { formatShortcut } from '../lib/hotkeyError';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  cancelMediaTranscription,
  copyText,
  exportTranscriptFile,
  extractErrorMessage,
  bindEvents,
  listenEvent,
  listLoopbackDevices,
  pickMediaFile,
  startLiveSubtitles,
  startOcrCapture,
  stopLiveSubtitles,
  transcribeMediaFile,
} from '../lib/tauri';
import type {
  AppSettings,
  AudioDeviceInfo,
  FileTranscriptionResult,
  MediaProgressEvent,
  TranscriptSegment,
} from '../types';
import {
  DICTATION_LANGUAGES,
  formatDurationClock,
  formatLangShort,
  formatTimestampSrt,
  TRANSLATE_LANGUAGES,
} from '../types';
import {
  CrosshairOcrIcon,
  DownloadIcon,
  SparklesIcon,
  SubtitlesCcIcon,
  UploadFileIcon,
} from './ui/Icons';
import SegmentedControl from './ui/SegmentedControl';
import TactileCopyButton from './ui/TactileCopyButton';

interface MediaScreenViewProps {
  visible: boolean;
  hotkeyStatuses: HotkeyStatus[];
  settings: AppSettings;
  droppedFilePath?: string | null;
  onDroppedFileConsumed?: () => void;
  onOpenInStudio: (text: string) => void;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onToast: (msg: string) => void;
}

type ResultViewMode = 'text' | 'segments' | 'translation';

function buildSrtFromSegments(segments: TranscriptSegment[]): string {
  return segments
    .map(
      (seg, idx) =>
        `${idx + 1}\n${formatTimestampSrt(seg.start_ms)} --> ${formatTimestampSrt(seg.end_ms)}\n${seg.text.trim()}\n`
    )
    .join('\n');
}

function formatSpeed(speed: number): string {
  return speed.toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

function stageLabel(stage: MediaProgressEvent['stage']): string {
  switch (stage) {
    case 'decoding':
      return t('Декодирование аудиодорожки (Symphonia / Opus)…');
    case 'transcribing':
      return t('Распознавание речи и расстановка абзацев (tinyasr)…');
    case 'translating':
      return t('Локальный перевод расшифровки (tinytranslate)…');
    case 'done':
      return t('Готово');
    case 'cancelled':
      return t('Отменено');
    default:
      return t('Ошибка обработки');
  }
}

export default function MediaScreenView({
  visible,
  hotkeyStatuses,
  settings,
  droppedFilePath,
  onDroppedFileConsumed,
  onOpenInStudio,
  onUpdateSettings,
  onToast,
}: MediaScreenViewProps) {
  const [asrLang, setAsrLang] = useState<string>(settings.dictation_lang || 'auto');
  const [translateTo, setTranslateTo] = useState<string>('none');
  const [dragOver, setDragOver] = useState<boolean>(false);
  const [busy, setBusy] = useState<boolean>(false);
  const busyRef = useRef<boolean>(false);
  const [progress, setProgress] = useState<MediaProgressEvent | null>(null);
  const [result, setResult] = useState<FileTranscriptionResult | null>(null);
  const [viewMode, setViewMode] = useState<ResultViewMode>('text');
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [loopbackDevices, setLoopbackDevices] = useState<AudioDeviceInfo[]>([]);
  const [subtitlesActive, setSubtitlesActive] = useState<boolean>(false);
  const [subtitlesPending, setSubtitlesPending] = useState(false);
  const lastSubtitleEvent = useRef<boolean | null>(null);
  const [subSrcLang, setSubSrcLang] = useState<string>(settings.subtitles_src_lang || 'en');
  const [subTgtLang, setSubTgtLang] = useState<string>(settings.subtitles_tgt_lang || 'ru');
  const [subDevice, setSubDevice] = useState<string>(settings.loopback_device || '');

  useEffect(() => {
    setAsrLang(settings.dictation_lang || 'auto');
  }, [settings.dictation_lang]);

  useEffect(() => {
    if (!visible) return;
    let active = true;
    listLoopbackDevices()
      .then((devs) => {
        if (active) setLoopbackDevices(devs);
      })
      .catch(() => {});
    return () => { active = false; };
  }, [visible]);

  useEffect(() => {
    let active = true;
    const unbind = bindEvents(
      listenEvent('media:progress', (ev) => {
        if (!active) return;
        setProgress(ev);
      }),
      listenEvent('subtitles:state', (ev) => {
        if (!active) return;
        lastSubtitleEvent.current = ev.active;
        setSubtitlesActive(ev.active);
        if (ev.error) {
          onToast(ev.error);
        }
      }),
    );

    return () => {
      active = false;
      unbind();
    };
  }, [onToast]);

  const runFileTranscription = useCallback(
    async (filePath: string) => {
      if (busyRef.current) {
        onToast(t('Дождитесь завершения текущей расшифровки или нажмите «Отмена»'));
        return;
      }
      busyRef.current = true;
      setErrorMsg(null);
      setBusy(true);
      setProgress({
        job_id: 'init',
        file_name: filePath.split(/[\\/]/).pop() || filePath,
        stage: 'decoding',
        percent: 2,
        segments_count: 0,
        elapsed_ms: 0,
        error: null,
      });

      try {
        const res = await transcribeMediaFile({
          path: filePath,
          lang: asrLang,
          translate_to: translateTo === 'none' ? null : translateTo,
        });
        setResult(res);
        setViewMode(res.translated_text ? 'translation' : 'text');
        busyRef.current = false;
        setBusy(false);
        onToast(
          t('Файл расшифрован ({speed}× быстрее реального времени)', { speed: formatSpeed(res.speedup_x) })
        );
      } catch (err) {
        busyRef.current = false;
        setBusy(false);
        const msg = extractErrorMessage(err, t('Ошибка расшифровки файла'));
        if (!/отмен|cancelled/i.test(String(err))) {
          setErrorMsg(msg);
        }
      }
    },
    [asrLang, translateTo, onToast]
  );

  useEffect(() => {
    if (droppedFilePath && droppedFilePath.trim()) {
      const path = droppedFilePath;
      onDroppedFileConsumed?.();
      void runFileTranscription(path);
    }
  }, [droppedFilePath, onDroppedFileConsumed, runFileTranscription]);

  const handlePickFile = async () => {
    try {
      const chosen = await pickMediaFile();
      if (chosen) {
        await runFileTranscription(chosen);
      }
    } catch (err) {
      setErrorMsg(extractErrorMessage(err, t('Не удалось выбрать файл')));
    }
  };

  const handleStartOcr = async () => {
    try {
      await startOcrCapture();
      onToast(t('Выделите область с текстом на экране (Esc — отмена)'));
    } catch (err) {
      onToast(extractErrorMessage(err, t('Не удалось запустить OCR экрана')));
    }
  };

  const handleToggleSubtitles = async () => {
    if (subtitlesPending) return;
    setSubtitlesPending(true);
    lastSubtitleEvent.current = null;
    if (subtitlesActive) {
      try {
        await stopLiveSubtitles();
        if (lastSubtitleEvent.current === true) return;
        setSubtitlesActive(false);
        onToast(t('Живые субтитры остановлены'));
      } catch {
        onToast(t('Не удалось остановить субтитры'));
      } finally {
        setSubtitlesPending(false);
      }
      return;
    }

    try {
      if (
        subSrcLang !== settings.subtitles_src_lang ||
        subTgtLang !== settings.subtitles_tgt_lang ||
        (subDevice || null) !== settings.loopback_device
      ) {
        void onUpdateSettings({
          ...settings,
          subtitles_src_lang: subSrcLang,
          subtitles_tgt_lang: subTgtLang,
          loopback_device: subDevice || null,
        });
      }
      await startLiveSubtitles({
        src_lang: subSrcLang,
        tgt_lang: subTgtLang,
        device_name: subDevice || null,
      });
      // An error or a stop from another window can arrive before IPC resolves.
      if (lastSubtitleEvent.current === false) return;
      setSubtitlesActive(true);
      onToast(t('Живые субтитры ПК запущены'));
    } catch (err) {
      onToast(extractErrorMessage(err, t('Не удалось запустить субтитры ПК')));
    } finally {
      setSubtitlesPending(false);
    }
  };

  const srtContent = useMemo(
    () => (result ? buildSrtFromSegments(result.segments) : ''),
    [result]
  );

  const handleCopyText = async () => {
    if (!result) return false;
    const text =
      viewMode === 'translation' && result.translated_text
        ? result.translated_text
        : result.full_text;
    try {
      await copyText(text);
      onToast(t('Текст скопирован в буфер'));
      return true;
    } catch {
      onToast(t('Не удалось скопировать'));
      return false;
    }
  };

  const handleCopySrt = async () => {
    if (!srtContent) return false;
    try {
      await copyText(srtContent);
      onToast(t('Субтитры SRT скопированы в буфер'));
      return true;
    } catch {
      onToast(t('Не удалось скопировать SRT'));
      return false;
    }
  };

  const handleSaveTxt = async () => {
    if (!result) return;
    const text =
      viewMode === 'translation' && result.translated_text
        ? result.translated_text
        : result.full_text;
    try {
      const saved = await exportTranscriptFile(result.file_name, 'txt', text);
      if (saved) onToast(t('Файл .txt сохранён'));
    } catch (e) {
      onToast(extractErrorMessage(e, t('Не удалось сохранить .txt')));
    }
  };

  const handleSaveSrt = async () => {
    if (!result || !srtContent) return;
    try {
      const saved = await exportTranscriptFile(result.file_name, 'srt', srtContent);
      if (saved) onToast(t('Субтитры .srt сохранены'));
    } catch (e) {
      onToast(extractErrorMessage(e, t('Не удалось сохранить .srt')));
    }
  };

  const uiLocale = locale();
  const viewOptions = useMemo(() => {
    if (!result) return [];
    const base: Array<{ value: ResultViewMode; label: string }> = [
      { value: 'text', label: t('Текст') },
      { value: 'segments', label: t('Таймкоды ({n})', { n: result.segments.length }) },
    ];
    if (result.translated_text) {
      base.push({ value: 'translation', label: t('Перевод') });
    }
    return base;
  }, [result, uiLocale]);

  if (!visible) return null;

  return (
    <section className="tab-panel" aria-label={t('Медиа и экран')}>
      <div className="panel-header">
        <div>
          <h1 className="panel-title">{t('Медиа и экран')}</h1>
          <p className="panel-sub">{t('Расшифровка файлов, перевод с экрана и живые субтитры.')}</p>
        </div>
      </div>

      {/* ShareX-style Power Tools */}
      <div className="quick-actions-grid">
        <section className="power-card" aria-label={t('Перевод с экрана')}>
          <div className="power-card-top">
            <div className="power-card-title-row">
              <span className="power-icon" aria-hidden="true">
                <CrosshairOcrIcon size={16} />
              </span>
              <div>
                <h2 className="power-card-title">{t('Перевод с экрана')}</h2>
                <p className="power-card-desc">
                  {t('Распознавание и перевод текста с выделенного участка экрана')}
                </p>
              </div>
            </div>
            {hotkeyStatuses.filter(s => s.action === 'ocr_capture' && s.registered).map(s => (
              <span className="kbd assigned-shortcut" title={s.shortcut} key={s.action}>{formatShortcut(s.shortcut)}</span>
            ))}
          </div>
          <div className="power-card-controls">
            <button
              type="button"
              className="btn btn-sm btn-primary"
              onClick={() => void handleStartOcr()}
            >
              <CrosshairOcrIcon size={13.5} />
              <span>{t('Выделить область на экране')}</span>
            </button>
          </div>
        </section>

        <section
          className={`power-card${subtitlesActive ? ' active-live' : ''}`}
          aria-label={t('Живые субтитры')}
        >
          <div className="power-card-top">
            <div className="power-card-title-row">
              <span className="power-icon" aria-hidden="true">
                <SubtitlesCcIcon size={16} />
              </span>
              <div>
                <h2 className="power-card-title">{t('Живые субтитры')}</h2>
                <p className="power-card-desc">
                  {t('Перевод видео, стримов и созвонов с выбранного источника системного звука')}
                </p>
              </div>
            </div>
            {hotkeyStatuses.filter(s => s.action === 'live_subtitles' && s.registered).map(s => (
              <span className="kbd assigned-shortcut" title={s.shortcut} key={s.action}>{formatShortcut(s.shortcut)}</span>
            ))}
          </div>

          <div className="power-card-controls">
            <TinySelect
              label={t('Язык речи в системном звуке')}
              value={subSrcLang}
              onChange={(next) => setSubSrcLang(next)}
              compact
              options={DICTATION_LANGUAGES}
            />
            <span aria-hidden="true" style={{ color: 'var(--text-muted)' }}>
              →
            </span>
            <TinySelect
              label={t('Язык перевода субтитров')}
              value={subTgtLang}
              onChange={(next) => setSubTgtLang(next)}
              compact
              options={TRANSLATE_LANGUAGES}
            />
            <TinySelect
              style={{ flex: '1 1 160px', minWidth: 0 }}
              label={t('Устройство системного звука')}
              value={subDevice}
              onChange={(next) => setSubDevice(next)}
              options={[
                { code: '', label: t('Звук ПК по умолчанию') },
                ...loopbackDevices.map(d => ({ code: d.name, label: d.name })),
              ]}
            />
            <button
              type="button"
              className={`btn btn-sm ${subtitlesActive ? 'btn-rec recording' : 'btn-primary'}`}
              onClick={() => void handleToggleSubtitles()}
              disabled={subtitlesPending}
            >
              {subtitlesActive ? t('Остановить') : t('Запустить')}
            </button>
          </div>
        </section>
      </div>

      {/* Main Card: Drag & Drop Audio / Video File Transcription */}
      <section className="media-main-card" aria-label={t('Расшифровка аудио- и видеофайлов')}>
        <div className="media-card-header">
          <div style={{ flex: '1 1 320px', minWidth: 0 }}>
            <h2 className="media-card-title">
              {t('Расшифровка файла')}
            </h2>
            <span className="setting-desc">
              {t('Аудио, видео и голосовые сообщения обрабатываются локально.')}
            </span>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={busy}
            onClick={() => void handlePickFile()}
          >
            <UploadFileIcon size={14} />
            <span>{t('Выбрать файл…')}</span>
          </button>
        </div>

        <div className="media-options-row">
          <span className="options-label">{t('Язык записи:')}</span>
          <TinySelect
            label={t('Язык аудиофайла')}
            value={asrLang}
            onChange={(next) => setAsrLang(next)}
            options={DICTATION_LANGUAGES}
          />

          <span className="options-label">{t('Сразу перевести:')}</span>
          <TinySelect
            label={t('Перевести расшифровку на язык')}
            value={translateTo}
            onChange={(next) => setTranslateTo(next)}
            options={[
              { code: 'none', label: t('Без перевода') },
              ...TRANSLATE_LANGUAGES,
            ]}
          />
        </div>

        {errorMsg && (
          <div className="inline-alert err" role="alert">
            <span>{errorMsg}</span>
            <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
              {t('Закрыть')}
            </button>
          </div>
        )}

        <div
          className={`dropzone${dragOver ? ' drag-over' : ''}`}
          onDragOver={(e) => {
            e.preventDefault();
            setDragOver(true);
          }}
          onDragLeave={() => setDragOver(false)}
          onDrop={() => setDragOver(false)}
        >
          <span className="dropzone-icon-ring" aria-hidden="true">
            <UploadFileIcon size={20} />
          </span>
          <div className="dropzone-title">
            {busy
              ? `${progress?.file_name || t('Файл')} — ${stageLabel(progress?.stage || 'transcribing')}`
              : t('Перетащите сюда голосовое из Telegram, аудио или видеофайл')}
          </div>
          <div className="dropzone-formats" aria-label={t('Поддерживаемые форматы')}>
            {['.ogg (Telegram)', '.mp3', '.wav', '.flac', '.m4a', '.mp4', '.mkv', '.webm'].map(
              (fmt) => (
                <span key={fmt} className="format-pill">
                  {fmt}
                </span>
              )
            )}
          </div>

          {busy && progress && (
            <div
              style={{
                width: '100%',
                maxWidth: 460,
                display: 'flex',
                alignItems: 'center',
                gap: 8,
                marginTop: 4,
              }}
            >
              <div
                className="progress-wrap-sm"
                style={{ flex: 1 }}
                role="progressbar"
                aria-label={t('Прогресс расшифровки файла')}
                aria-valuenow={Math.round(progress.percent)}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div
                  className="progress-fill"
                  style={{ width: `${Math.round(progress.percent)}%` }}
                />
              </div>
              <span className="meta-count tabular">{`${Math.round(progress.percent)}%`}</span>
              <button
                type="button"
                className="btn btn-xs"
                onClick={() => void cancelMediaTranscription()}
              >
                {t('Отмена')}
              </button>
            </div>
          )}
        </div>

        {result && (
          <>
            <div className="media-result-bar">
              <div className="media-badges">
                <span className="badge ok tabular">
                  {t('{speed}× быстрее реального времени', { speed: formatSpeed(result.speedup_x) })}
                </span>
                <span className="badge">
                  {t('Язык: {lang}', { lang: formatLangShort(result.detected_lang) })}
                </span>
                <span className="badge mono">{result.decoder_used}</span>
                <span className="meta-count tabular">
                  {t('Длительность: {duration}', { duration: formatDurationClock(result.duration_ms) })}
                </span>
              </div>

              <SegmentedControl<ResultViewMode>
                ariaLabel={t('Режим просмотра расшифровки')}
                size="sm"
                value={viewMode}
                onChange={setViewMode}
                options={viewOptions}
              />
            </div>

            {viewMode === 'segments' ? (
              <div className="segments-list" role="list" aria-label={t('Сегменты по таймкодам')}>
                {result.segments.map((seg, idx) => (
                  <button
                    key={`${seg.start_ms}-${idx}`}
                    type="button"
                    className="segment-row"
                    title={t('Нажмите, чтобы скопировать сегмент')}
                    onClick={() => {
                      void copyText(seg.text).then(() => onToast(t('Сегмент скопирован')));
                    }}
                  >
                    <span className="segment-time tabular">
                      {`${formatDurationClock(seg.start_ms)} – ${formatDurationClock(seg.end_ms)}`}
                    </span>
                    <span className="segment-text">{seg.text}</span>
                  </button>
                ))}
              </div>
            ) : (
              <div
                className="tr-output"
                tabIndex={0}
                style={{ minHeight: 112, whiteSpace: 'pre-wrap' }}
              >
                {viewMode === 'translation' && result.translated_text
                  ? result.translated_text
                  : result.full_text || t('Речь в файле не обнаружена.')}
              </div>
            )}

            <div className="studio-footer">
              <span className="meta-count">{result.file_name}</span>
              <div className="footer-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() =>
                    onOpenInStudio(
                      viewMode === 'translation' && result.translated_text
                        ? result.translated_text
                        : result.full_text
                    )
                  }
                >
                  <SparklesIcon size={13} />
                  <span>{t('В Студию')}</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={result.segments.length === 0}
                  onClick={() => void handleSaveSrt()}
                >
                  <DownloadIcon size={13} />
                  <span>{t('Сохранить .srt')}</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void handleSaveTxt()}
                >
                  <DownloadIcon size={13} />
                  <span>{t('Сохранить .txt')}</span>
                </button>
                <TactileCopyButton
                  size="sm"
                  label={t('Копировать SRT')}
                  disabled={result.segments.length === 0}
                  onCopy={handleCopySrt}
                />
                <TactileCopyButton
                  size="sm"
                  variant="primary"
                  label={t('Копировать текст')}
                  onCopy={handleCopyText}
                />
              </div>
            </div>
          </>
        )}
      </section>
    </section>
  );
}
