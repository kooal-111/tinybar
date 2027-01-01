import { useCallback, useEffect, useRef, useState } from 'react';
import FirstRunBanner from '../components/FirstRunBanner';
import HistoryView from '../components/HistoryView';
import PromptStudio from '../components/PromptStudio';
import SettingsModelsView from '../components/SettingsModelsView';
import TranslatorView from '../components/TranslatorView';
import {
  cancelDownload,
  downloadStarterPacks,
  getHotkeyStatuses,
  getRamStatus,
  getSettings,
  isStarterReady,
  listenEvent,
  listModels,
  saveSettings,
  unloadModels,
  windowHideToTray,
  windowMinimize,
} from '../lib/tauri';
import type {
  AppSettings,
  DownloadProgressEvent,
  HistoryEntry,
  HotkeyStatus,
  MainTab,
  ModelPackInfo,
  RamStatus,
} from '../types';

const DEFAULT_SETTINGS: AppSettings = {
  theme: 'system',
  dictation_lang: 'auto',
  dictation_mode: 'toggle',
  pause_ms: 2000,
  auto_period_on_pause: false,
  mic_device: null,
  cpu_threads: 8,
  idle_unload_minutes: 5,
  restore_clipboard: true,
  autostart: false,
  default_src_lang: 'ru',
  default_tgt_lang: 'en',
  translate_beam: 4,
  translate_is_html: true,
  hotkeys: {
    quick_dictate: 'Alt+Space',
    quick_dictate_en: 'Alt+Shift+D',
    translate_selection: 'Alt+T',
    open_studio: 'Alt+Shift+Space',
  },
};

const DEFAULT_RAM: RamStatus = {
  models_loaded: false,
  loaded_asr_packs: [],
  loaded_tr_pairs: [],
  process_ram_mb: 29,
  idle_seconds: 0,
};

function AppIcon() {
  return (
    <span className="app-icon" aria-hidden="true">
      <svg
        width="11"
        height="11"
        viewBox="0 0 16 16"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
      >
        <rect x="5" y="2" width="6" height="8" rx="3" />
        <path d="M3 8a5 5 0 0 0 10 0M8 13v2" />
      </svg>
    </span>
  );
}

export default function MainWindow() {
  const [activeTab, setActiveTab] = useState<MainTab>('studio');
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [hotkeyStatuses, setHotkeyStatuses] = useState<HotkeyStatus[]>([]);
  const [ramStatus, setRamStatus] = useState<RamStatus>(DEFAULT_RAM);
  const [models, setModels] = useState<ModelPackInfo[]>([]);
  const [starterReady, setStarterReady] = useState<boolean>(true);
  const [downloadProgress, setDownloadProgress] = useState<DownloadProgressEvent | null>(null);
  const [starterDownloading, setStarterDownloading] = useState<boolean>(false);
  const [audioLevel, setAudioLevel] = useState<number>(0);
  const [toastMsg, setToastMsg] = useState<string>('');
  const [toastOpen, setToastOpen] = useState<boolean>(false);
  const toastTimerRef = useRef<number | null>(null);

  const [studioIncoming, setStudioIncoming] = useState<string | undefined>(undefined);
  const [translatorIncoming, setTranslatorIncoming] = useState<{
    text: string;
    srcLang?: string;
    tgtLang?: string;
  } | null>(null);

  const showToast = useCallback((msg: string) => {
    setToastMsg(msg);
    setToastOpen(true);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToastOpen(false);
    }, 2400);
  }, []);

  const refreshModels = useCallback(async () => {
    try {
      const [list, ready] = await Promise.all([listModels(), isStarterReady()]);
      setModels(list);
      setStarterReady(ready);
    } catch {
      // Ignore transient error
    }
  }, []);

  // Initial data hydration
  useEffect(() => {
    let active = true;
    Promise.all([
      getSettings(),
      getHotkeyStatuses(),
      getRamStatus(),
      listModels(),
      isStarterReady(),
    ])
      .then(([s, hk, ram, list, ready]) => {
        if (!active) return;
        setSettings(s);
        setHotkeyStatuses(hk);
        setRamStatus(ram);
        setModels(list);
        setStarterReady(ready);
      })
      .catch(() => {
        // Keep safe defaults
      });

    return () => {
      active = false;
    };
  }, []);

  // Global window events subscription
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      const u1 = await listenEvent('ram:status', (status) => {
        if (active) setRamStatus(status);
      });
      const u2 = await listenEvent('audio:level', (ev) => {
        if (active) setAudioLevel(Math.max(0, Math.min(1, ev.level)));
      });
      const u3 = await listenEvent('settings:changed', (next) => {
        if (active) setSettings(next);
      });
      const u4 = await listenEvent('download:progress', (ev) => {
        if (!active) return;
        setDownloadProgress(ev);
        if (ev.stage === 'ready') {
          setStarterDownloading(false);
          void refreshModels();
          showToast('Модель скачана и распакована');
        } else if (ev.stage === 'cancelled' || ev.stage === 'error') {
          setStarterDownloading(false);
        }
      });
      const u5 = await listenEvent('studio:load_text', (ev) => {
        if (!active) return;
        if (ev.tab === 'translate') {
          setTranslatorIncoming({
            text: ev.text,
            srcLang: ev.src_lang,
            tgtLang: ev.tgt_lang,
          });
          setActiveTab('translate');
        } else {
          setStudioIncoming(ev.text);
          setActiveTab('studio');
        }
      });

      const list = [u1, u2, u3, u4, u5];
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
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, [refreshModels, showToast]);

  const handleUpdateSettings = useCallback(
    async (next: AppSettings) => {
      setSettings(next);
      try {
        const statuses = await saveSettings(next);
        setHotkeyStatuses(statuses);
        const bad = statuses.find((s) => !s.registered);
        if (bad) {
          showToast(bad.conflict_reason || `Конфликт клавиши ${bad.shortcut}`);
        } else {
          showToast('Настройки сохранены');
        }
      } catch {
        showToast('Не удалось сохранить настройки');
      }
    },
    [showToast]
  );

  const handleUnloadRam = useCallback(async () => {
    try {
      const next = await unloadModels();
      setRamStatus(next);
      showToast(`Модели выгружены — расход снижен до ${Math.round(next.process_ram_mb)} МБ`);
    } catch {
      showToast('Не удалось выгрузить модели');
    }
  }, [showToast]);

  const handleStartStarterDownload = useCallback(async () => {
    setStarterDownloading(true);
    setDownloadProgress({
      pack_id: 'starter',
      downloaded_bytes: 0,
      total_bytes: 95 * 1024 * 1024,
      percent: 0,
      stage: 'downloading',
      error: null,
    });
    try {
      await downloadStarterPacks();
    } catch (err) {
      setStarterDownloading(false);
      setDownloadProgress({
        pack_id: 'starter',
        downloaded_bytes: 0,
        total_bytes: 0,
        percent: 0,
        stage: 'error',
        error: err instanceof Error ? err.message : 'Ошибка запуска загрузки',
      });
    }
  }, []);

  const handleCancelStarterDownload = useCallback(async () => {
    try {
      await cancelDownload();
    } finally {
      setStarterDownloading(false);
    }
  }, []);

  const handleOpenHistoryInStudio = useCallback((entry: HistoryEntry) => {
    if (entry.kind === 'translate') {
      setTranslatorIncoming({
        text: entry.source_text || entry.result_text,
        srcLang: entry.src_lang,
        tgtLang: entry.tgt_lang,
      });
      setActiveTab('translate');
    } else {
      setStudioIncoming(entry.source_text || entry.result_text);
      setActiveTab('studio');
    }
  }, []);

  const clearStudioIncoming = useCallback(() => setStudioIncoming(undefined), []);
  const clearTranslatorIncoming = useCallback(() => setTranslatorIncoming(null), []);

  const ramRounded = Math.round(ramStatus.process_ram_mb);
  const loadedCount =
    ramStatus.loaded_asr_packs.length + ramStatus.loaded_tr_pairs.length;

  return (
    <div className="win-main" role="application" aria-label="TinyBar">
      {/* Custom Frameless Fluent Titlebar */}
      <header className="titlebar" data-tauri-drag-region>
        <div className="titlebar-left" data-tauri-drag-region>
          <AppIcon />
          <span className="titlebar-title" data-tauri-drag-region>
            TinyBar
          </span>
          <span className="ram-badge tabular" data-tauri-drag-region>
            <span className={`ram-dot${ramStatus.models_loaded ? ' active' : ''}`} />
            <span>
              {`RAM: ${ramRounded} МБ • ${ramStatus.models_loaded ? 'Активно' : 'В трее'}`}
            </span>
          </span>
        </div>

        <div className="titlebar-right">
          <button
            type="button"
            className="win-btn"
            title="Свернуть"
            aria-label="Свернуть окно"
            onClick={() => {
              void windowMinimize();
            }}
          >
            <svg width="11" height="11" viewBox="0 0 12 12" aria-hidden="true">
              <line x1="2" y1="6" x2="10" y2="6" stroke="currentColor" strokeWidth="1.2" />
            </svg>
          </button>
          <button
            type="button"
            className="win-btn close"
            title="Скрыть в трей"
            aria-label="Скрыть в системный трей"
            onClick={() => {
              void windowHideToTray();
              showToast('TinyBar продолжает работать в трее');
            }}
          >
            <svg width="11" height="11" viewBox="0 0 12 12" aria-hidden="true">
              <path
                d="M2.5 2.5l7 7M9.5 2.5l-7 7"
                stroke="currentColor"
                strokeWidth="1.2"
                strokeLinecap="round"
              />
            </svg>
          </button>
        </div>
      </header>

      {/* Main Layout */}
      <div className="win-body">
        <nav className="nav-rail" aria-label="Разделы TinyBar">
          <div className="nav-list">
            <button
              type="button"
              className={`nav-item${activeTab === 'studio' ? ' active' : ''}`}
              aria-current={activeTab === 'studio' ? 'page' : undefined}
              onClick={() => setActiveTab('studio')}
            >
              <svg
                className="nav-icon"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <rect x="5" y="1.5" width="6" height="8" rx="3" />
                <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5v2M5.5 14.5h5" />
              </svg>
              <span>Промпт-студия</span>
            </button>

            <button
              type="button"
              className={`nav-item${activeTab === 'translate' ? ' active' : ''}`}
              aria-current={activeTab === 'translate' ? 'page' : undefined}
              onClick={() => setActiveTab('translate')}
            >
              <svg
                className="nav-icon"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M2 4h7M5.5 2v2M7.5 4c-.6 2.5-2.2 4.5-4.5 5.5M4 6.5c.8 1.2 2 2.2 3.2 2.8" />
                <path d="M9.5 14l2.2-5.5L14 14M10.3 12.2h3" />
              </svg>
              <span>Переводчик</span>
            </button>

            <button
              type="button"
              className={`nav-item${activeTab === 'history' ? ' active' : ''}`}
              aria-current={activeTab === 'history' ? 'page' : undefined}
              onClick={() => setActiveTab('history')}
            >
              <svg
                className="nav-icon"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <circle cx="8" cy="8" r="6" />
                <path d="M8 4.8V8l2.2 1.6" />
              </svg>
              <span>История</span>
            </button>

            <button
              type="button"
              className={`nav-item${activeTab === 'settings' ? ' active' : ''}`}
              aria-current={activeTab === 'settings' ? 'page' : undefined}
              onClick={() => setActiveTab('settings')}
            >
              <svg
                className="nav-icon"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <circle cx="8" cy="8" r="2.2" />
                <path d="M8 2v1.6M8 12.4V14M2 8h1.6M12.4 8H14M3.8 3.8l1.1 1.1M11.1 11.1l1.1 1.1M12.2 3.8l-1.1 1.1M4.9 11.1l-1.1 1.1" />
              </svg>
              <span>Модели и настройки</span>
            </button>
          </div>

          <div className="nav-footer">
            <div className="nav-footer-row">
              <span>Оффлайн CPU</span>
              <span className={starterReady ? 'nav-status-ok' : 'nav-status-warn'}>
                {starterReady ? 'Готов' : 'Нужны модели'}
              </span>
            </div>
            <div className="tabular">
              {settings.cpu_threads} потоков • {loadedCount} в RAM
            </div>
            <div>tinyasr + tinytranslate</div>
          </div>
        </nav>

        <main className="content-pane">
          {!starterReady && (
            <FirstRunBanner
              progress={downloadProgress}
              busy={starterDownloading}
              onStartDownload={() => void handleStartStarterDownload()}
              onCancel={() => void handleCancelStarterDownload()}
            />
          )}

          {activeTab === 'studio' && (
            <PromptStudio
              settings={settings}
              audioLevel={audioLevel}
              initialText={studioIncoming}
              onInitialTextConsumed={clearStudioIncoming}
              onToast={showToast}
            />
          )}

          {activeTab === 'translate' && (
            <TranslatorView
              settings={settings}
              incomingPayload={translatorIncoming}
              onIncomingConsumed={clearTranslatorIncoming}
              onToast={showToast}
            />
          )}

          {activeTab === 'history' && (
            <HistoryView
              onOpenInStudio={handleOpenHistoryInStudio}
              onToast={showToast}
            />
          )}

          {activeTab === 'settings' && (
            <SettingsModelsView
              settings={settings}
              hotkeyStatuses={hotkeyStatuses}
              ramStatus={ramStatus}
              models={models}
              downloadProgress={downloadProgress}
              audioLevel={audioLevel}
              onUpdateSettings={handleUpdateSettings}
              onUnloadRam={handleUnloadRam}
              onRefreshModels={refreshModels}
              onToast={showToast}
            />
          )}
        </main>
      </div>

      <div className={`toast${toastOpen ? ' show' : ''}`} role="status" aria-live="polite">
        {toastMsg}
      </div>
    </div>
  );
}
