import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  cancelMediaTranscription,
  copyText,
  exportTranscriptFile,
  extractErrorMessage,
  isSupportedMediaPath,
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

function stageLabelRu(stage: MediaProgressEvent['stage']): string {
  switch (stage) {
    case 'decoding':
      return 'Декодирование аудиодорожки (Symphonia / Opus)…';
    case 'transcribing':
      return 'Распознавание речи и расстановка абзацев (tinyasr)…';
    case 'translating':
      return 'Локальный перевод расшифровки (tinytranslate)…';
    case 'done':
      return 'Готово';
    case 'cancelled':
      return 'Отменено';
    default:
      return 'Ошибка обработки';
  }
}

export default function MediaScreenView({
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
  const [subSrcLang, setSubSrcLang] = useState<string>(settings.subtitles_src_lang || 'en');
  const [subTgtLang, setSubTgtLang] = useState<string>(settings.subtitles_tgt_lang || 'ru');
  const [subDevice, setSubDevice] = useState<string>(settings.loopback_device || '');

  useEffect(() => {
    let active = true;
    listLoopbackDevices()
      .then((devs) => {
        if (active) setLoopbackDevices(devs);
      })
      .catch(() => {});

    const unlisteners: Array<() => void> = [];
    const bind = async () => {
      const u1 = await listenEvent('media:progress', (ev) => {
        if (!active) return;
        setProgress(ev);
      });
      const u2 = await listenEvent('subtitles:state', (ev) => {
        if (!active) return;
        setSubtitlesActive(ev.active);
        if (ev.error) {
          onToast(ev.error);
        }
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
    };
  }, [onToast]);

  const runFileTranscription = useCallback(
    async (filePath: string) => {
      if (busyRef.current) {
        onToast('Дождитесь завершения текущей расшифровки или нажмите «Отмена»');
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
          `Файл расшифрован (${res.speedup_x.toFixed(1).replace('.', ',')}× быстрее реального времени)`
        );
      } catch (err) {
        busyRef.current = false;
        setBusy(false);
        const msg = extractErrorMessage(err, 'Ошибка расшифровки файла');
        if (!msg.toLowerCase().includes('отмен')) {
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
      setErrorMsg(extractErrorMessage(err, 'Не удалось выбрать файл'));
    }
  };

  const handleHtmlDrop = (e: React.DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragOver(false);
    const file = e.dataTransfer.files?.[0];
    if (!file) return;
    const candidatePath = (file as File & { path?: string }).path || file.name;
    if (!isSupportedMediaPath(candidatePath)) {
      setErrorMsg(
        'Поддерживаются аудио- и видеофайлы (.ogg, .mp3, .wav, .flac, .m4a, .mp4, .mkv, .webm)'
      );
      return;
    }
    void runFileTranscription(candidatePath);
  };

  const handleStartOcr = async () => {
    try {
      await startOcrCapture();
      onToast('Выделите область с текстом на экране (Esc — отмена)');
    } catch (err) {
      onToast(extractErrorMessage(err, 'Не удалось запустить OCR экрана'));
    }
  };

  const handleToggleSubtitles = async () => {
    if (subtitlesActive) {
      try {
        await stopLiveSubtitles();
        setSubtitlesActive(false);
        onToast('Живые субтитры остановлены');
      } catch {
        onToast('Не удалось остановить субтитры');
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
      setSubtitlesActive(true);
      onToast('Живые субтитры ПК запущены');
    } catch (err) {
      onToast(extractErrorMessage(err, 'Не удалось запустить субтитры ПК'));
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
      onToast('Текст скопирован в буфер');
      return true;
    } catch {
      onToast('Не удалось скопировать');
      return false;
    }
  };

  const handleCopySrt = async () => {
    if (!srtContent) return false;
    try {
      await copyText(srtContent);
      onToast('Субтитры SRT скопированы в буфер');
      return true;
    } catch {
      onToast('Не удалось скопировать SRT');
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
      if (saved) onToast('Файл .txt сохранён');
    } catch (e) {
      onToast(extractErrorMessage(e, 'Не удалось сохранить .txt'));
    }
  };

  const handleSaveSrt = async () => {
    if (!result || !srtContent) return;
    try {
      const saved = await exportTranscriptFile(result.file_name, 'srt', srtContent);
      if (saved) onToast('Субтитры .srt сохранены');
    } catch (e) {
      onToast(extractErrorMessage(e, 'Не удалось сохранить .srt'));
    }
  };

  const viewOptions = useMemo(() => {
    if (!result) return [];
    const base: Array<{ value: ResultViewMode; label: string }> = [
      { value: 'text', label: 'Текст' },
      { value: 'segments', label: `Таймкоды (${result.segments.length})` },
    ];
    if (result.translated_text) {
      base.push({ value: 'translation', label: 'Перевод' });
    }
    return base;
  }, [result]);

  return (
    <section className="tab-panel" aria-label="Файлы и экран">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Файлы и экран</h1>
          <p className="panel-sub">
            Оффлайн-расшифровка аудио и видео Drag & Drop, OCR-перевод экрана и живые субтитры ПК
          </p>
        </div>
      </div>

      {/* ShareX-style Power Tools */}
      <div className="quick-actions-grid">
        <section className="power-card" aria-label="OCR-перевод области экрана">
          <div className="power-card-top">
            <div className="power-card-title-row">
              <span className="power-icon" aria-hidden="true">
                <CrosshairOcrIcon size={16} />
              </span>
              <div>
                <h2 className="power-card-title">OCR-перевод области экрана</h2>
                <p className="power-card-desc">
                  Системный офлайн-OCR Windows 11 (0 МБ доп. веса) → мгновенный перевод любого участка экрана
                </p>
              </div>
            </div>
            <span className="kbd">
              {settings.hotkeys.ocr_capture.replace(/\+/g, ' + ')}
            </span>
          </div>
          <div className="power-card-controls">
            <button
              type="button"
              className="btn btn-sm btn-primary"
              onClick={() => void handleStartOcr()}
            >
              <CrosshairOcrIcon size={13.5} />
              <span>Выделить область на экране</span>
            </button>
          </div>
        </section>

        <section
          className={`power-card${subtitlesActive ? ' active-live' : ''}`}
          aria-label="Живые субтитры звука ПК"
        >
          <div className="power-card-top">
            <div className="power-card-title-row">
              <span className="power-icon" aria-hidden="true">
                <SubtitlesCcIcon size={16} />
              </span>
              <div>
                <h2 className="power-card-title">Живые субтитры звука ПК</h2>
                <p className="power-card-desc">
                  Перевод видео, стримов и созвонов через WASAPI Loopback без виртуальных кабелей
                </p>
              </div>
            </div>
            <span className="kbd">
              {settings.hotkeys.live_subtitles.replace(/\+/g, ' + ')}
            </span>
          </div>

          <div className="power-card-controls">
            <select
              className="select"
              aria-label="Язык речи в системном звуке"
              value={subSrcLang}
              onChange={(e) => setSubSrcLang(e.target.value)}
            >
              {DICTATION_LANGUAGES.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.short}
                </option>
              ))}
            </select>
            <span aria-hidden="true" style={{ color: 'var(--text-muted)' }}>
              →
            </span>
            <select
              className="select"
              aria-label="Язык перевода субтитров"
              value={subTgtLang}
              onChange={(e) => setSubTgtLang(e.target.value)}
            >
              {TRANSLATE_LANGUAGES.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.short}
                </option>
              ))}
            </select>
            <select
              className="select"
              style={{ flex: '1 1 160px', minWidth: 0 }}
              aria-label="Устройство системного звука"
              value={subDevice}
              onChange={(e) => setSubDevice(e.target.value)}
            >
              <option value="">Звук ПК по умолчанию</option>
              {loopbackDevices.map((d) => (
                <option key={d.name} value={d.name}>
                  {d.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className={`btn btn-sm ${subtitlesActive ? 'btn-rec recording' : 'btn-primary'}`}
              onClick={() => void handleToggleSubtitles()}
            >
              {subtitlesActive ? 'Остановить' : 'Запустить'}
            </button>
          </div>
        </section>
      </div>

      {/* Main Card: Drag & Drop Audio / Video File Transcription */}
      <section className="media-main-card" aria-label="Расшифровка аудио- и видеофайлов">
        <div className="media-card-header">
          <div style={{ flex: '1 1 320px', minWidth: 0 }}>
            <h2 className="media-card-title">
              Расшифровка аудио, видео и голосовых Drag & Drop
            </h2>
            <span className="setting-desc">
              Встроенный Rust-декодер Symphonia + Opus (50–150× быстрее реального времени, без FFmpeg)
            </span>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={busy}
            onClick={() => void handlePickFile()}
          >
            <UploadFileIcon size={14} />
            <span>Выбрать файл…</span>
          </button>
        </div>

        <div className="media-options-row">
          <span className="options-label">Язык записи:</span>
          <select
            className="select"
            aria-label="Язык аудиофайла"
            value={asrLang}
            onChange={(e) => setAsrLang(e.target.value)}
          >
            {DICTATION_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>

          <span className="options-label">Сразу перевести:</span>
          <select
            className="select"
            aria-label="Перевести расшифровку на язык"
            value={translateTo}
            onChange={(e) => setTranslateTo(e.target.value)}
          >
            <option value="none">Без перевода</option>
            {TRANSLATE_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
        </div>

        {errorMsg && (
          <div className="inline-alert err" role="alert">
            <span>{errorMsg}</span>
            <button type="button" className="btn btn-xs" onClick={() => setErrorMsg(null)}>
              Закрыть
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
          onDrop={handleHtmlDrop}
        >
          <span className="dropzone-icon-ring" aria-hidden="true">
            <UploadFileIcon size={20} />
          </span>
          <div className="dropzone-title">
            {busy
              ? `${progress?.file_name || 'Файл'} — ${stageLabelRu(progress?.stage || 'transcribing')}`
              : 'Перетащите сюда голосовое из Telegram, аудио или видеофайл'}
          </div>
          <div className="dropzone-formats" aria-label="Поддерживаемые форматы">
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
                aria-label="Прогресс расшифровки файла"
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
                Отмена
              </button>
            </div>
          )}
        </div>

        {result && (
          <>
            <div className="media-result-bar">
              <div className="media-badges">
                <span className="badge ok tabular">
                  {`${result.speedup_x.toFixed(1).replace('.', ',')}× быстрее реального времени`}
                </span>
                <span className="badge">
                  {`Язык: ${formatLangShort(result.detected_lang)}`}
                </span>
                <span className="badge mono">{result.decoder_used}</span>
                <span className="meta-count tabular">
                  {`Длительность: ${formatDurationClock(result.duration_ms)}`}
                </span>
              </div>

              <SegmentedControl<ResultViewMode>
                ariaLabel="Режим просмотра расшифровки"
                size="sm"
                value={viewMode}
                onChange={setViewMode}
                options={viewOptions}
              />
            </div>

            {viewMode === 'segments' ? (
              <div className="segments-list" role="list" aria-label="Сегменты по таймкодам">
                {result.segments.map((seg, idx) => (
                  <button
                    key={`${seg.start_ms}-${idx}`}
                    type="button"
                    className="segment-row"
                    title="Нажмите, чтобы скопировать сегмент"
                    onClick={() => {
                      void copyText(seg.text).then(() => onToast('Сегмент скопирован'));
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
                  : result.full_text || 'Речь в файле не обнаружена.'}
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
                  <span>В Студию</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={result.segments.length === 0}
                  onClick={() => void handleSaveSrt()}
                >
                  <DownloadIcon size={13} />
                  <span>Сохранить .srt</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void handleSaveTxt()}
                >
                  <DownloadIcon size={13} />
                  <span>Сохранить .txt</span>
                </button>
                <TactileCopyButton
                  size="sm"
                  label="Копировать SRT"
                  disabled={result.segments.length === 0}
                  onCopy={handleCopySrt}
                />
                <TactileCopyButton
                  size="sm"
                  variant="primary"
                  label="Копировать текст"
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
