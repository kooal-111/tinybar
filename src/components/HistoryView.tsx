import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  clearUnpinnedHistory,
  copyText,
  deleteHistoryEntry,
  listHistory,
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
      return 'Голос → EN';
    case 'translate':
      return 'Перевод';
    case 'file':
      return 'Файл';
    case 'ocr':
      return 'OCR экрана';
    case 'subtitles':
      return 'Субтитры ПК';
    default:
      return 'Голос';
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
  if (diffMin < 1) return 'Только что';
  if (diffMin < 60) return `${diffMin} мин назад`;
  const diffH = Math.floor(diffMin / 60);
  if (diffH < 24) {
    return `Сегодня, ${date.toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' })}`;
  }
  return date.toLocaleDateString('ru-RU', { day: '2-digit', month: '2-digit', year: 'numeric' });
}

export default function HistoryView({ onOpenInStudio, onToast }: HistoryViewProps) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<HistoryCategory>('all');
  const [items, setItems] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const load = useCallback(
    async (search: string) => {
      setLoading(true);
      try {
        const next = await listHistory(search.trim() || undefined);
        setItems(next);
      } catch {
        onToast('Не удалось загрузить историю');
      } finally {
        setLoading(false);
      }
    },
    [onToast]
  );

  useEffect(() => {
    const id = window.setTimeout(() => {
      void load(query);
    }, 120);
    return () => window.clearTimeout(id);
  }, [query, load]);

  const visibleItems = useMemo(
    () => items.filter((item) => matchesCategory(item.kind, category)),
    [items, category]
  );

  const handleTogglePin = async (id: string) => {
    try {
      await toggleHistoryPin(id);
      await load(query);
    } catch {
      onToast('Не удалось обновить закрепление');
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await deleteHistoryEntry(id);
      setItems((prev) => prev.filter((item) => item.id !== id));
      onToast('Запись удалена');
    } catch {
      onToast('Не удалось удалить запись');
    }
  };

  const handleClearUnpinned = async () => {
    try {
      await clearUnpinnedHistory();
      await load(query);
      onToast('Незакреплённые записи очищены');
    } catch {
      onToast('Не удалось очистить историю');
    }
  };

  const handleCopy = async (text: string) => {
    try {
      await copyText(text);
      onToast('Скопировано из истории');
      return true;
    } catch {
      onToast('Не удалось скопировать');
      return false;
    }
  };

  const hasUnpinned = items.some((i) => !i.pinned);

  return (
    <section className="tab-panel" aria-label="История">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">История</h1>
          <p className="panel-sub">Локальное хранилище последних диктовок и переводов на этом ПК</p>
        </div>
        <button
          type="button"
          className="btn btn-sm"
          disabled={!hasUnpinned}
          onClick={() => void handleClearUnpinned()}
        >
          <TrashIcon size={13} />
          <span>Очистить незакреплённые</span>
        </button>
      </div>

      <div className="history-toolbar">
        <SegmentedControl<HistoryCategory>
          ariaLabel="Фильтр истории по типу"
          size="sm"
          value={category}
          onChange={setCategory}
          options={[
            { value: 'all', label: 'Все' },
            { value: 'voice', label: 'Голос' },
            { value: 'translate', label: 'Переводы' },
            { value: 'media', label: 'Файлы и экран' },
          ]}
        />
        <span className="meta-count tabular">{`Записей: ${visibleItems.length}`}</span>
      </div>

      <div className="search-input-wrap">
        <span className="search-input-icon" aria-hidden="true">
          <SearchIcon size={14} />
        </span>
        <input
          type="search"
          className="search-input"
          placeholder="Поиск по промптам, расшифровкам и переводам…"
          aria-label="Поиск по истории"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        {query && (
          <button
            type="button"
            className="search-clear-btn"
            aria-label="Очистить поиск"
            title="Очистить поиск"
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
            <span>Загрузка истории…</span>
          </div>
        ) : visibleItems.length === 0 ? (
          <div className="card empty-state">
            <HistoryClockIcon size={22} />
            <span>Записей в этой категории пока нет</span>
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
                    <span>{entry.pinned ? 'Закреплено' : 'Закрепить'}</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => onOpenInStudio(entry)}
                  >
                    <SparklesIcon size={12} />
                    <span>В студию</span>
                  </button>
                  <TactileCopyButton
                    size="xs"
                    label="Копировать"
                    onCopy={() => handleCopy(entry.result_text)}
                  />
                  <button
                    type="button"
                    className="btn btn-xs btn-danger-ghost"
                    aria-label="Удалить запись"
                    title="Удалить запись"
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
