import { t, locale } from '../lib/i18n';
import { useEffect, useMemo, useState } from 'react';
import {
  bindEvents,
  clearUnpinnedHistory,
  copyText,
  deleteHistoryEntry,
  listHistory,
  listenEvent,
  toggleHistoryPin,
} from '../lib/tauri';
import type { HistoryEntry, HistoryKind } from '../types';
import { formatLangShort } from '../types';
import {
  CloseIcon,
  HistoryClockIcon,
  PinIcon,
  SearchIcon,
  SparklesIcon,
  TrashIcon,
} from './ui/Icons';
import SegmentedControl from './ui/SegmentedControl';
import TactileCopyButton from './ui/TactileCopyButton';

interface HistoryViewProps {
  onOpenInStudio: (entry: HistoryEntry) => void;
  onToast: (msg: string) => void;
}

type HistoryCategory = 'all' | 'voice' | 'translate' | 'media';

function kindBadgeLabel(kind: HistoryKind): string {
  switch (kind) {
    case 'voice_en':
      return t('Голос → EN');
    case 'translate':
      return t('Перевод');
    case 'file':
      return t('Файл');
    case 'ocr':
      return t('OCR экрана');
    case 'subtitles':
      return t('Субтитры ПК');
    default:
      return t('Голос');
  }
}

function matchesCategory(kind: HistoryKind, cat: HistoryCategory): boolean {
  if (cat === 'all') return true;
  if (cat === 'voice') return kind === 'voice' || kind === 'voice_en';
  if (cat === 'translate') return kind === 'translate';
  return kind === 'file' || kind === 'ocr' || kind === 'subtitles';
}

function formatCreatedAt(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const diffMin = Math.floor((Date.now() - date.getTime()) / 60_000);
  if (diffMin < 1) return t('Только что');
  if (diffMin < 60) return t('{n} мин назад', { n: diffMin });
  if (date.toDateString() === new Date().toDateString()) {
    return t('Сегодня, {time}', { time: date.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' }) });
  }
  return date.toLocaleDateString(locale(), { day: '2-digit', month: '2-digit', year: 'numeric' });
}

export default function HistoryView({ onOpenInStudio, onToast }: HistoryViewProps) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<HistoryCategory>('all');
  const [items, setItems] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const [revision, setRevision] = useState(0);

  useEffect(() => bindEvents(listenEvent('dictation:state', (ev) => {
    if (!ev.recording && ev.mode === 'quick') setRevision((value) => value + 1);
  })), []);

  useEffect(() => {
    let active = true;
    const id = window.setTimeout(async () => {
      setLoading(true);
      try {
        const next = await listHistory(query.trim() || undefined);
        if (active) setItems(next);
      } catch {
        if (active) onToast(t('Не удалось загрузить историю'));
      } finally {
        if (active) setLoading(false);
      }
    }, 120);
    return () => {
      active = false;
      window.clearTimeout(id);
    };
  }, [query, revision, onToast]);

  const visibleItems = useMemo(
    () => items.filter((item) => matchesCategory(item.kind, category)),
    [items, category]
  );

  const handleTogglePin = async (id: string) => {
    try {
      await toggleHistoryPin(id);
      setRevision((n) => n + 1);
    } catch {
      onToast(t('Не удалось обновить закрепление'));
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await deleteHistoryEntry(id);
      setItems((prev) => prev.filter((item) => item.id !== id));
      setRevision((n) => n + 1);
      onToast(t('Запись удалена'));
    } catch {
      onToast(t('Не удалось удалить запись'));
    }
  };

  const handleClearUnpinned = async () => {
    try {
      await clearUnpinnedHistory();
      setRevision((n) => n + 1);
      onToast(t('Незакреплённые записи очищены'));
    } catch {
      onToast(t('Не удалось очистить историю'));
    }
  };

  const handleCopy = async (text: string) => {
    try {
      await copyText(text);
      onToast(t('Скопировано из истории'));
      return true;
    } catch {
      onToast(t('Не удалось скопировать'));
      return false;
    }
  };

  const hasUnpinned = items.some((i) => !i.pinned);

  return (
    <section className="tab-panel" aria-label={t('История')}>
      <div className="panel-header">
        <div>
          <h1 className="panel-title">{t('История')}</h1>
          <p className="panel-sub">{t('Диктовки и переводы, сохранённые на этом устройстве.')}</p>
        </div>
        <button
          type="button"
          className="btn btn-sm"
          disabled={!hasUnpinned}
          onClick={() => void handleClearUnpinned()}
        >
          <TrashIcon size={13} />
          <span>{t('Очистить незакреплённые')}</span>
        </button>
      </div>

      <div className="history-toolbar">
        <SegmentedControl<HistoryCategory>
          ariaLabel={t('Фильтр истории по типу')}
          size="sm"
          value={category}
          onChange={setCategory}
          options={[
            { value: 'all', label: t('Все') },
            { value: 'voice', label: t('Голос') },
            { value: 'translate', label: t('Переводы') },
            { value: 'media', label: t('Файлы и экран') },
          ]}
        />
        <span className="meta-count tabular">{t('Записей: {n}', { n: visibleItems.length })}</span>
      </div>

      <div className="search-input-wrap">
        <span className="search-input-icon" aria-hidden="true">
          <SearchIcon size={14} />
        </span>
        <input
          type="search"
          className="search-input"
          placeholder={t('Поиск по промптам, расшифровкам и переводам…')}
          aria-label={t('Поиск по истории')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        {query && (
          <button
            type="button"
            className="search-clear-btn"
            aria-label={t('Очистить поиск')}
            title={t('Очистить поиск')}
            onClick={() => setQuery('')}
          >
            <CloseIcon size={11.5} />
          </button>
        )}
      </div>

      <div className="history-list" aria-live="polite">
        {loading && items.length === 0 ? (
          <div className="card empty-state">
            <HistoryClockIcon size={22} />
            <span>{t('Загрузка истории…')}</span>
          </div>
        ) : visibleItems.length === 0 ? (
          <div className="card empty-state">
            <HistoryClockIcon size={22} />
            <span>{t('Записей в этой категории пока нет')}</span>
          </div>
        ) : (
          visibleItems.map((entry) => (
            <article
              key={entry.id}
              className={`history-item${entry.pinned ? ' pinned' : ''}`}
            >
              <div className="history-top">
                <div className="history-top-left">
                  <span className={`badge${entry.kind === 'translate' ? ' ok' : ''}`}>
                    {kindBadgeLabel(entry.kind)}
                  </span>
                  <span className="meta-count tabular">
                    {formatLangShort(entry.src_lang)} → {formatLangShort(entry.tgt_lang)} •{' '}
                    {formatCreatedAt(entry.created_at)}
                  </span>
                </div>
                <div className="history-actions">
                  <button
                    type="button"
                    className={`btn btn-xs${entry.pinned ? ' btn-primary' : ''}`}
                    aria-pressed={entry.pinned}
                    onClick={() => void handleTogglePin(entry.id)}
                  >
                    <PinIcon size={12} />
                    <span>{entry.pinned ? t('Закреплено') : t('Закрепить')}</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => onOpenInStudio(entry)}
                  >
                    <SparklesIcon size={12} />
                    <span>{t('В студию')}</span>
                  </button>
                  <TactileCopyButton
                    size="xs"
                    label={t('Копировать')}
                    onCopy={() => handleCopy(entry.result_text)}
                  />
                  <button
                    type="button"
                    className="btn btn-xs btn-danger-ghost"
                    aria-label={t('Удалить запись')}
                    title={t('Удалить запись')}
                    onClick={() => void handleDelete(entry.id)}
                  >
                    <TrashIcon size={12.5} />
                  </button>
                </div>
              </div>
              <div className="history-text">{entry.result_text}</div>
              {entry.source_text && entry.source_text !== entry.result_text && (
                <div className="history-sub">{entry.source_text}</div>
              )}
            </article>
          ))
        )}
      </div>
    </section>
  );
}
