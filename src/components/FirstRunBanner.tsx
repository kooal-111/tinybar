import type { DownloadProgressEvent } from '../types';
import { formatSizeMb } from '../types';

interface FirstRunBannerProps {
  progress: DownloadProgressEvent | null;
  busy: boolean;
  onStartDownload: () => void;
  onCancel: () => void;
}

export default function FirstRunBanner({
  progress,
  busy,
  onStartDownload,
  onCancel,
}: FirstRunBannerProps) {
  const isDownloading =
    busy && (progress?.stage === 'downloading' || progress?.stage === 'unpacking' || !progress);
  const isError = progress?.stage === 'error';
  const pct = Math.max(0, Math.min(100, Math.round(progress?.percent ?? 0)));

  const downloadedMb = progress ? progress.downloaded_bytes / (1024 * 1024) : 0;
  const totalMb = progress ? progress.total_bytes / (1024 * 1024) : 0;

  let stageLabel = 'Подготовка загрузки…';
  if (progress?.stage === 'downloading') {
    stageLabel = `Скачивание ${progress.pack_id || 'пакета'}…`;
  } else if (progress?.stage === 'unpacking') {
    stageLabel = `Распаковка ${progress.pack_id || 'пакета'}…`;
  } else if (progress?.stage === 'ready') {
    stageLabel = 'Стартовый набор готов';
  }

  return (
    <section className="first-run-banner" role="region" aria-label="Первоначальная загрузка моделей">
      <div className="first-run-top">
        <div className="first-run-info">
          <div className="first-run-title">Нужен стартовый набор локальных моделей (~95 МБ)</div>
          <div className="first-run-desc">
            Включает tinyasr (en-ru-uk), Silero VAD, tinylid, tinypar и tinytranslate (core + RU + EN). Всё работает оффлайн.
          </div>
        </div>

        <div className="footer-actions">
          {isDownloading ? (
            <button type="button" className="btn btn-sm" onClick={onCancel}>
              Отмена
            </button>
          ) : (
            <button type="button" className="btn btn-primary btn-sm" onClick={onStartDownload}>
              {isError ? 'Повторить загрузку' : 'Скачать стартовый набор (~95 МБ)'}
            </button>
          )}
        </div>
      </div>

      {isDownloading && (
        <div className="first-run-progress" aria-live="polite">
          <div className="first-run-progress-meta tabular">
            <span>{stageLabel}</span>
            <span>
              {totalMb > 0
                ? `${formatSizeMb(downloadedMb)} / ${formatSizeMb(totalMb)} • ${pct}%`
                : `${pct}%`}
            </span>
          </div>
          <div className="progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
            <div className="progress-fill" style={{ width: `${pct}%` }} />
          </div>
        </div>
      )}

      {isError && (
        <div className="setting-err" role="alert">
          Ошибка загрузки: {progress?.error || 'проверьте соединение и попробуйте снова'}
        </div>
      )}
    </section>
  );
}
