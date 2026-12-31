import { useCallback, useEffect, useState } from 'react';
import {
  clearUnpinnedHistory,
  copyText,
  deleteHistoryEntry,
  listHistory,
  toggleHistoryPin,
} from '../lib/tauri';
import type { HistoryEntry, HistoryKind } from '../types';
import { formatLangShort } from '../types';

interface HistoryViewProps {
  onOpenInStudio: (entry: HistoryEntry) => void;
  onToast: (msg: string) => void;
}

function kindBadgeLabel(kind: HistoryKind): string {
  if (kind === 'voice_en') return 'Голос → EN';
  if (kind === 'translate') return 'Перевод';
  return 'Голос';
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
  const [items, setItems] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async (search: string) => {
    setLoading(true);
    try {
      const next = await listHistory(search.trim() || undefined);
      setItems(next);
    } catch {
      onToast('Не удалось загрузить историю');
    } finally {
      setLoading(false);
    }
  }, [onToast]);

  useEffect(() => {
    const id = window.setTimeout(() => {
      void load(query);
    }, 120);
    return () => window.clearTimeout(id);
  }, [query, load]);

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
    } catch {
      onToast('Не удалось скопировать');
    }
  };

  const hasUnpinned = items.some((i) => !i.pinned);

  return (
    <div className="tab-panel" role="tabpanel" aria-label="История">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">История</h1>
          <p className="panel-sub">Локальное хранилище последних диктовок и переводов на этом ПК</p>
        </div>
        <button
          type="button"
          className="btn btn-sm"
          disabled={!hasUnpinned}
          onClick={handleClearUnpinned}
        >
          Очистить незакреплённые
        </button>
      </div>

      <input
        type="search"
        className="search-input"
        placeholder="Поиск по промптам и переводам..."
        aria-label="Поиск по истории"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />

      <div className="history-list" aria-live="polite">
        {loading && items.length === 0 ? (
          <div className="card empty-state">Загрузка истории…</div>
        ) : items.length === 0 ? (
          <div className="card empty-state">Ничего не найдено</div>
        ) : (
          items.map((entry) => (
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
                    className="btn btn-xs"
                    aria-pressed={entry.pinned}
                    onClick={() => handleTogglePin(entry.id)}
                  >
                    {entry.pinned ? 'Закреплено' : 'Закрепить'}
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => onOpenInStudio(entry)}
                  >
                    В студию
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => handleCopy(entry.result_text)}
                  >
                    Копировать
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs btn-danger-ghost"
                    aria-label="Удалить запись"
                    title="Удалить"
                    onClick={() => handleDelete(entry.id)}
                  >
                    ✕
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
    </div>
  );
}
