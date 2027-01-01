import { useEffect, useMemo, useState } from 'react';
import {
  cancelDownload,
  deleteModel,
  downloadModel,
  listAudioDevices,
} from '../lib/tauri';
import type {
  AppSettings,
  AudioDeviceInfo,
  DictationMode,
  DownloadProgressEvent,
  HotkeyConfig,
  HotkeyStatus,
  ModelPackInfo,
  RamStatus,
  ThemeMode,
} from '../types';
import { DICTATION_LANGUAGES, formatSizeMb } from '../types';

interface SettingsModelsViewProps {
  settings: AppSettings;
  hotkeyStatuses: HotkeyStatus[];
  ramStatus: RamStatus;
  models: ModelPackInfo[];
  downloadProgress: DownloadProgressEvent | null;
  audioLevel: number;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onUnloadRam: () => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onToast: (msg: string) => void;
}

const HOTKEY_META: Array<{ id: keyof HotkeyConfig; name: string; desc: string }> = [
  {
    id: 'quick_dictate',
    name: 'Быстрая диктовка со вставкой',
    desc: 'Открывает капсулу и вставляет текст в активное окно',
  },
  {
    id: 'quick_dictate_en',
    name: 'Диктовка с переводом RU → EN',
    desc: 'Сразу вставляет английский промпт в курсор',
  },
  {
    id: 'translate_selection',
    name: 'Перевод выделенного текста',
    desc: 'Открывает мини-карточку рядом с курсором',
  },
  {
    id: 'open_studio',
    name: 'Открыть главное окно',
    desc: 'Промпт-студия, переводчик и история',
  },
];

function keyEventToShortcut(e: KeyboardEvent): string | null {
  if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) {
    return null;
  }
  const parts: string[] = [];
  if (e.ctrlKey) parts.push('Ctrl');
  if (e.altKey) parts.push('Alt');
  if (e.shiftKey) parts.push('Shift');
  if (e.metaKey) parts.push('Super');
  if (parts.length === 0) return null;

  // Map from physical e.code so Russian keyboard layout produces valid Latin names.
  let key = '';
  if (e.code.startsWith('Key') && e.code.length === 4) {
    key = e.code.slice(3);
  } else if (e.code.startsWith('Digit') && e.code.length === 6) {
    key = e.code.slice(5);
  } else if (e.code === 'Space') {
    key = 'Space';
  } else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) {
    key = e.code;
  } else if (e.key === ' ') {
    key = 'Space';
  } else if (e.key.length === 1 && /^[a-zA-Z0-9]$/.test(e.key)) {
    key = e.key.toUpperCase();
  } else {
    key = e.code || e.key;
  }
  parts.push(key);
  return parts.join('+');
}

export default function SettingsModelsView({
  settings,
  hotkeyStatuses,
  ramStatus,
  models,
  downloadProgress,
  audioLevel,
  onUpdateSettings,
  onUnloadRam,
  onRefreshModels,
  onToast,
}: SettingsModelsViewProps) {
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [modelFilter, setModelFilter] = useState('');
  const [capturingHotkey, setCapturingHotkey] = useState<keyof HotkeyConfig | null>(null);
  const [busyPackId, setBusyPackId] = useState<string | null>(null);
  const [pendingThreads, setPendingThreads] = useState<number>(settings.cpu_threads);

  useEffect(() => {
    setPendingThreads(settings.cpu_threads);
  }, [settings.cpu_threads]);

  useEffect(() => {
    let active = true;
    listAudioDevices()
      .then((list) => {
        if (active) setDevices(list);
      })
      .catch(() => {
        // Keep empty list
      });
    return () => {
      active = false;
    };
  }, []);

  // Capture keyboard shortcut when editing a hotkey (cancels safely on Escape or window blur)
  useEffect(() => {
    if (!capturingHotkey) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Tab') {
        setCapturingHotkey(null);
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') {
        setCapturingHotkey(null);
        return;
      }
      const combo = keyEventToShortcut(e);
      if (!combo) return;
      const next: AppSettings = {
        ...settings,
        hotkeys: {
          ...settings.hotkeys,
          [capturingHotkey]: combo,
        },
      };
      setCapturingHotkey(null);
      void onUpdateSettings(next);
    };
    const onBlur = () => setCapturingHotkey(null);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('blur', onBlur);
    };
  }, [capturingHotkey, settings, onUpdateSettings]);

  // Clear local busy state when download finishes or cancels
  useEffect(() => {
    if (
      downloadProgress?.stage === 'ready' ||
      downloadProgress?.stage === 'cancelled' ||
      downloadProgress?.stage === 'error'
    ) {
      setBusyPackId(null);
    }
  }, [downloadProgress]);

  const filteredModels = useMemo(() => {
    const q = modelFilter.trim().toLowerCase();
    if (!q) return models;
    return models.filter(
      (m) =>
        m.name.toLowerCase().includes(q) ||
        m.description.toLowerCase().includes(q) ||
        (m.lang_code ?? '').toLowerCase().includes(q)
    );
  }, [models, modelFilter]);

  const statusById = useMemo(() => {
    const map = new Map<string, HotkeyStatus>();
    for (const s of hotkeyStatuses) {
      map.set(s.action, s);
    }
    return map;
  }, [hotkeyStatuses]);

  const handleDownload = async (packId: string) => {
    setBusyPackId(packId);
    try {
      await downloadModel(packId);
    } catch (err) {
      setBusyPackId(null);
      onToast(err instanceof Error ? err.message : 'Не удалось начать загрузку');
    }
  };

  const handleCancelDownload = async () => {
    try {
      await cancelDownload();
      setBusyPackId(null);
      onToast('Загрузка отменена');
    } catch {
      onToast('Не удалось отменить загрузку');
    }
  };

  const handleDeleteModel = async (pack: ModelPackInfo) => {
    try {
      await deleteModel(pack.id);
      await onRefreshModels();
      onToast(`${pack.name} удалена`);
    } catch {
      onToast('Не удалось удалить пакет');
    }
  };

  const meterPercent = Math.max(4, Math.min(100, Math.round(audioLevel * 100)));

  return (
    <div className="tab-panel" role="tabpanel" aria-label="Модели и настройки">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Модели и настройки</h1>
          <p className="panel-sub">
            Память, языковые пакеты, горячие клавиши и автозапуск Windows 11
          </p>
        </div>
      </div>

      {/* RAM Status Card */}
      <div className="setting-row ram-highlight">
        <div className="setting-info">
          <span className="setting-name tabular">
            {`Занято в RAM: ${Math.round(ramStatus.process_ram_mb)} МБ (${
              ramStatus.models_loaded ? 'модели загружены' : 'модели выгружены'
            })`}
          </span>
          <span className="setting-desc">
            {settings.idle_unload_minutes > 0
              ? `Авто-выгрузка после простоя ${settings.idle_unload_minutes} мин снижает расход в трее до ~29 МБ`
              : 'Авто-выгрузка отключена — модели остаются в памяти'}
          </span>
        </div>
        <div className="setting-right">
          <button
            type="button"
            className="btn btn-sm"
            disabled={!ramStatus.models_loaded}
            onClick={() => void onUnloadRam()}
          >
            {ramStatus.models_loaded ? 'Выгрузить сейчас' : 'Выгружено'}
          </button>
        </div>
      </div>

      {/* Models List */}
      <div className="section-label">
        <span>Языковые пакеты (%LOCALAPPDATA%\TinyBar\models\)</span>
        <span className="meta-count tabular">
          {models.filter((m) => m.installed).length} из {models.length}
        </span>
      </div>

      <input
        type="search"
        className="search-input"
        placeholder="Фильтр моделей (например, DE, ZH, VAD)..."
        aria-label="Фильтр языковых пакетов"
        value={modelFilter}
        onChange={(e) => setModelFilter(e.target.value)}
      />

      <div className="model-grid">
        {filteredModels.map((pack) => {
          const isActiveDl =
            (busyPackId === pack.id || downloadProgress?.pack_id === pack.id) &&
            (downloadProgress?.stage === 'downloading' ||
              downloadProgress?.stage === 'unpacking');
          const pct = isActiveDl ? Math.round(downloadProgress?.percent ?? 0) : 0;

          return (
            <div key={pack.id} className="setting-row">
              <div className="setting-info">
                <span className="setting-name">{pack.name}</span>
                <span className="setting-desc tabular">
                  {formatSizeMb(pack.size_mb)} •{' '}
                  {pack.installed ? 'Установлено' : 'Доступно к загрузке'} • {pack.description}
                </span>
              </div>
              <div className="setting-right">
                {pack.installed ? (
                  <>
                    <span className="badge ok">Готово</span>
                    {!pack.starter && (
                      <button
                        type="button"
                        className="btn btn-xs btn-danger-ghost"
                        aria-label={`Удалить ${pack.name}`}
                        onClick={() => void handleDeleteModel(pack)}
                      >
                        Удалить
                      </button>
                    )}
                  </>
                ) : isActiveDl ? (
                  <>
                    <div
                      className="progress-wrap-sm"
                      role="progressbar"
                      aria-label={`Загрузка ${pack.name}`}
                      aria-valuenow={pct}
                      aria-valuemin={0}
                      aria-valuemax={100}
                    >
                      <div className="progress-fill" style={{ width: `${pct}%` }} />
                    </div>
                    <span className="meta-count tabular" style={{ width: 32, textAlign: 'right' }}>
                      {pct}%
                    </span>
                    <button type="button" className="btn btn-xs" onClick={handleCancelDownload}>
                      Отмена
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    aria-label={`Скачать ${pack.name}`}
                    disabled={busyPackId !== null}
                    onClick={() => void handleDownload(pack.id)}
                  >
                    Скачать
                  </button>
                )}
              </div>
            </div>
          );
        })}
        {filteredModels.length === 0 && (
          <div className="card empty-state">Модели не найдены</div>
        )}
      </div>

      {/* Hotkeys */}
      <div className="section-label">Горячие клавиши (нажмите для изменения, Esc — отмена)</div>
      {HOTKEY_META.map((item) => {
        const st = statusById.get(item.id);
        const hasConflict = Boolean(st && (!st.registered || st.conflict_reason));
        const isCap = capturingHotkey === item.id;
        return (
          <div key={item.id} className="setting-row">
            <div className="setting-info">
              <span className="setting-name">{item.name}</span>
              <span className="setting-desc">{item.desc}</span>
              {hasConflict && (
                <span className="setting-err" role="alert">
                  {st?.conflict_reason || 'Не удалось зарегистрировать сочетание'}
                </span>
              )}
            </div>
            <div className="setting-right">
              <button
                type="button"
                className={`hotkey-btn${isCap ? ' recording' : ''}${hasConflict ? ' conflict' : ''}`}
                aria-label={`Изменить горячую клавишу: ${item.name}`}
                onClick={() => setCapturingHotkey(isCap ? null : item.id)}
              >
                {isCap ? 'Нажмите клавиши…' : settings.hotkeys[item.id].replace(/\+/g, ' + ')}
              </button>
            </div>
          </div>
        );
      })}

      {/* System & Audio */}
      <div className="section-label">Аудио и система</div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Тема оформления</span>
          <span className="setting-desc">Mica/Acrylic синхронизируется с темой Windows 11</span>
        </div>
        <select
          className="select"
          aria-label="Тема оформления"
          value={settings.theme}
          onChange={(e) =>
            void onUpdateSettings({ ...settings, theme: e.target.value as ThemeMode })
          }
        >
          <option value="system">Системная</option>
          <option value="dark">Тёмная Mica</option>
          <option value="light">Светлая Mica</option>
        </select>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Язык и режим диктовки</span>
          <span className="setting-desc">Переключение (нажал-сказал-нажал) или удержание</span>
        </div>
        <div className="setting-right">
          <select
            className="select"
            aria-label="Язык диктовки по умолчанию"
            value={settings.dictation_lang}
            onChange={(e) =>
              void onUpdateSettings({ ...settings, dictation_lang: e.target.value })
            }
          >
            {DICTATION_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.short}
              </option>
            ))}
          </select>
          <select
            className="select"
            aria-label="Режим диктовки"
            value={settings.dictation_mode}
            onChange={(e) =>
              void onUpdateSettings({
                ...settings,
                dictation_mode: e.target.value as DictationMode,
              })
            }
          >
            <option value="toggle">Переключение</option>
            <option value="hold">Удержание</option>
          </select>
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Пауза для конца фразы</span>
          <span className="setting-desc">Сколько тишины ждать, прежде чем закрыть предложение</span>
        </div>
        <select
          className="select"
          aria-label="Пауза для конца фразы"
          value={settings.pause_ms}
          onChange={(e) =>
            void onUpdateSettings({ ...settings, pause_ms: Number(e.target.value) })
          }
        >
          <option value={0}>Только по кнопке стоп (не рвать фразы)</option>
          <option value={1200}>Быстро (1,2 сек)</option>
          <option value={2000}>Комфортно (2,0 сек)</option>
          <option value={3500}>Неспешная диктовка (3,5 сек)</option>
          <option value={480}>Как в Telegram (0,5 сек)</option>
        </select>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Авто-точка на паузах</span>
          <span className="setting-desc">
            Если выключено, знаки препинания ставит только сама модель по смыслу без принудительной точки на паузах
          </span>
        </div>
        <button
          type="button"
          className={`switch${settings.auto_period_on_pause ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.auto_period_on_pause}
          aria-label="Авто-точка на паузах"
          onClick={() =>
            void onUpdateSettings({
              ...settings,
              auto_period_on_pause: !settings.auto_period_on_pause,
            })
          }
        />
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Микрофон (WASAPI)</span>
          <span className="setting-desc">Ресемплинг в 16 kHz mono с Silero VAD</span>
        </div>
        <div className="setting-right">
          <div className="meter" aria-hidden="true">
            <div className="meter-fill" style={{ width: `${meterPercent}%` }} />
          </div>
          <select
            className="select"
            aria-label="Устройство микрофона"
            value={settings.mic_device ?? ''}
            onChange={(e) =>
              void onUpdateSettings({
                ...settings,
                mic_device: e.target.value || null,
              })
            }
          >
            <option value="">По умолчанию Windows</option>
            {devices.map((d) => (
              <option key={d.name} value={d.name}>
                {d.name}
              </option>
            ))}
          </select>
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Потоки CPU</span>
          <span className="setting-desc">Ускоряет второй проход и beam=4 перевод</span>
        </div>
        <div className="setting-right">
          <input
            type="range"
            className="slider"
            min={2}
            max={16}
            step={2}
            aria-label="Количество потоков CPU"
            value={pendingThreads}
            onChange={(e) => setPendingThreads(Number(e.target.value))}
            onPointerUp={() => {
              if (pendingThreads !== settings.cpu_threads) {
                void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
              }
            }}
            onKeyUp={() => {
              if (pendingThreads !== settings.cpu_threads) {
                void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
              }
            }}
            onBlur={() => {
              if (pendingThreads !== settings.cpu_threads) {
                void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
              }
            }}
          />
          <span className="tabular" style={{ width: 22, textAlign: 'right', fontWeight: 600 }}>
            {pendingThreads}
          </span>
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Выгрузка моделей при простое</span>
          <span className="setting-desc">Освобождает веса из оперативной памяти</span>
        </div>
        <select
          className="select"
          aria-label="Таймер выгрузки моделей"
          value={settings.idle_unload_minutes}
          onChange={(e) =>
            void onUpdateSettings({
              ...settings,
              idle_unload_minutes: Number(e.target.value),
            })
          }
        >
          <option value={1}>1 мин</option>
          <option value={3}>3 мин</option>
          <option value={5}>5 мин</option>
          <option value={10}>10 мин</option>
          <option value={15}>15 мин</option>
          <option value={0}>Не выгружать</option>
        </select>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Восстанавливать буфер обмена</span>
          <span className="setting-desc">Возвращает исходный буфер через 650 мс после авто-вставки</span>
        </div>
        <button
          type="button"
          className={`switch${settings.restore_clipboard ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.restore_clipboard}
          aria-label="Восстанавливать буфер обмена"
          onClick={() =>
            void onUpdateSettings({
              ...settings,
              restore_clipboard: !settings.restore_clipboard,
            })
          }
        />
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Запускать вместе с Windows 11</span>
          <span className="setting-desc">Стартует сразу в трее без всплывающего окна</span>
        </div>
        <button
          type="button"
          className={`switch${settings.autostart ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.autostart}
          aria-label="Автозапуск с Windows 11"
          onClick={() =>
            void onUpdateSettings({
              ...settings,
              autostart: !settings.autostart,
            })
          }
        />
      </div>
    </div>
  );
}
