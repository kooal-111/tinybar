import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import FirstRunBanner from '../components/FirstRunBanner';
import HistoryView from '../components/HistoryView';
import MediaScreenView from '../components/MediaScreenView';
import PromptStudio from '../components/PromptStudio';
import SettingsModelsView from '../components/SettingsModelsView';
import TranslatorView from '../components/TranslatorView';
import {
  BoltRamIcon,
  CloseIcon,
  HistoryClockIcon,
  LaptopSystemIcon,
  MediaWaveIcon,
  MicIcon,
  MoonIcon,
  SlidersIcon,
  SunIcon,
  TranslateIcon,
  UploadFileIcon,
} from '../components/ui/Icons';
import {
  cancelDownload,
  downloadStarterPacks,
  extractErrorMessage,
  getHotkeyStatuses,
  getRamStatus,
  getSettings,
  isStarterReady,
  isSupportedMediaPath,
  isTauri,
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
  ThemeMode,
} from '../types';

const DEFAULT_SETTINGS: AppSettings = {
  theme: 'system',
  dictation_lang: 'auto',
  dictation_mode: 'toggle',
  pause_ms: 2000,
  auto_period_on_pause: false,
  vocab_enabled: true,
  custom_vocab: [],
  mic_device: null,
  loopback_device: null,
  cpu_threads: 8,
  idle_unload_minutes: 5,
  restore_clipboard: true,
  autostart: false,
  sound_cues: true,
  default_src_lang: 'auto',
  default_tgt_lang: 'en',
  translate_beam: 4,
  translate_is_html: true,
  translate_auto: true,
  subtitles_src_lang: 'en',
  subtitles_tgt_lang: 'ru',
  hotkeys: {
    quick_dictate: 'Alt+Space',
    quick_dictate_en: 'Alt+Shift+D',
    translate_selection: 'Alt+T',
    ocr_capture: 'Alt+Shift+T',
    live_subtitles: 'Alt+Shift+S',
    open_studio: 'Alt+Shift+Space',
  },
};

const DEFAULT_RAM: RamStatus = {
  models_loaded: false,
  loaded_asr_packs: [],
  loaded_tr_pairs: [],
  process_ram_mb: 30,
  idle_seconds: 0,
};

const NAV_ITEMS: Array<{
  id: MainTab;
  label: string;
  hint: string;
  Icon: typeof MicIcon;
}> = [
  { id: 'studio', label: 'Промпт-студия', hint: '^1', Icon: MicIcon },
  { id: 'translate', label: 'Переводчик (82)', hint: '^2', Icon: TranslateIcon },
  { id: 'media', label: 'Файлы и экран', hint: '^3', Icon: MediaWaveIcon },
  { id: 'history', label: 'История', hint: '^4', Icon: HistoryClockIcon },
  { id: 'settings', label: 'Модели и настройки', hint: '^5', Icon: SlidersIcon },
];

const THEME_CYCLE: ThemeMode[] = ['system', 'dark', 'light'];

function themeLabelRu(mode: ThemeMode): string {
  switch (mode) {
    case 'dark':
      return 'Тёмная (Obsidian Glass)';
    case 'light':
      return 'Светлая (Frosted Pearl)';
    default:
      return 'Системная тема';
  }
}

function AppIcon() {
  return (
    <span className="app-icon" aria-hidden="true">
      <MicIcon size={12} />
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
  const [audioBands, setAudioBands] = useState<number[] | null>(null);
  const [studioRecording, setStudioRecording] = useState<boolean>(false);
  const [windowDragActive, setWindowDragActive] = useState<boolean>(false);
  const [droppedMediaPath, setDroppedMediaPath] = useState<string | null>(null);
  const [toastMsg, setToastMsg] = useState<string>('');
  const [toastOpen, setToastOpen] = useState<boolean>(false);
  const toastTimerRef = useRef<number | null>(null);

  const navListRef = useRef<HTMLDivElement | null>(null);
  const navBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const [railThumb, setRailThumb] = useState<{ y: number; h: number; ready: boolean }>({
    y: 0,
    h: 36,
    ready: false,
  });

  const [studioIncoming, setStudioIncoming] = useState<string | undefined>(undefined);
  const [translatorIncoming, setTranslatorIncoming] = useState<{
    text: string;
    srcLang?: string;
    tgtLang?: string;
  } | null>(null);

  const measureRail = useCallback(() => {
    const idx = NAV_ITEMS.findIndex((item) => item.id === activeTab);
    const activeBtn = navBtnRefs.current[idx];
    if (!activeBtn) return;
    const y = activeBtn.offsetTop;
    const h = activeBtn.offsetHeight;
    setRailThumb((prev) =>
      prev.y === y && prev.h === h && prev.ready ? prev : { y, h, ready: h > 0 }
    );
  }, [activeTab]);

  useLayoutEffect(() => {
    measureRail();
  }, [measureRail]);

  useEffect(() => {
    const navEl = navListRef.current;
    if (!navEl || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => measureRail());
    ro.observe(navEl);
    for (const btn of navBtnRefs.current) {
      if (btn) ro.observe(btn);
    }
    return () => ro.disconnect();
  }, [measureRail]);

  // Ctrl+1 .. Ctrl+5 quick keyboard tab switching
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
        const idx = ['Digit1', 'Digit2', 'Digit3', 'Digit4', 'Digit5'].indexOf(e.code);
        if (idx >= 0 && NAV_ITEMS[idx]) {
          e.preventDefault();
          setActiveTab(NAV_ITEMS[idx].id);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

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
      .catch(() => {});

    return () => {
      active = false;
    };
  }, []);

  // Native Tauri v2 file drag-and-drop anywhere on MainWindow
  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let unlistenDrop: (() => void) | undefined;

    import('@tauri-apps/api/webview')
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          if (!active) return;
          if (event.payload.type === 'over' || event.payload.type === 'enter') {
            setWindowDragActive(true);
          } else if (event.payload.type === 'leave') {
            setWindowDragActive(false);
          } else if (event.payload.type === 'drop') {
            setWindowDragActive(false);
            const firstPath = event.payload.paths?.[0];
            if (firstPath && isSupportedMediaPath(firstPath)) {
              setDroppedMediaPath(firstPath);
              setActiveTab('media');
            } else if (firstPath) {
              showToast(
                'Поддерживаются аудио- и видеофайлы (.ogg, .mp3, .wav, .flac, .m4a, .mp4, .mkv, .webm)'
              );
            }
          }
        })
      )
      .then((fn) => {
        if (active) unlistenDrop = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      unlistenDrop?.();
    };
  }, [showToast]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const bind = async () => {
      const u1 = await listenEvent('ram:status', (status) => {
        if (active) setRamStatus(status);
      });
      const u2 = await listenEvent('audio:level', (ev) => {
        if (!active) return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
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
          showToast('Модель скачана, проверена и распакована');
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
        } else if (ev.tab === 'media') {
          setActiveTab('media');
        } else if (ev.tab === 'history' || ev.tab === 'settings') {
          setActiveTab(ev.tab);
        } else {
          if (ev.text) setStudioIncoming(ev.text);
          setActiveTab('studio');
        }
      });
      const u6 = await listenEvent('dictation:state', (ev) => {
        if (active) setStudioRecording(ev.recording);
      });

      const list = [u1, u2, u3, u4, u5, u6];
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

  const handleCycleTheme = () => {
    const idx = THEME_CYCLE.indexOf(settings.theme);
    const nextTheme = THEME_CYCLE[(idx + 1) % THEME_CYCLE.length];
    void handleUpdateSettings({ ...settings, theme: nextTheme });
  };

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
        error: extractErrorMessage(err, 'Ошибка запуска загрузки'),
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
    if (entry.kind === 'translate' || entry.kind === 'ocr') {
      setTranslatorIncoming({
        text: entry.source_text || entry.result_text,
        srcLang: entry.src_lang,
        tgtLang: entry.tgt_lang,
      });
      setActiveTab('translate');
    } else {
      setStudioIncoming(entry.result_text || entry.source_text);
      setActiveTab('studio');
    }
  }, []);

  const clearStudioIncoming = useCallback(() => setStudioIncoming(undefined), []);
  const clearTranslatorIncoming = useCallback(() => setTranslatorIncoming(null), []);
  const clearDroppedMedia = useCallback(() => setDroppedMediaPath(null), []);

  const ramRounded = Math.round(ramStatus.process_ram_mb);
  const loadedCount =
    ramStatus.loaded_asr_packs.length + ramStatus.loaded_tr_pairs.length;

  return (
    <div
      className="win-main"
      onDragOver={(e) => {
        if (!isTauri() && e.dataTransfer.types.includes('Files')) {
          e.preventDefault();
          setWindowDragActive(true);
        }
      }}
      onDragLeave={(e) => {
        if (!isTauri() && e.currentTarget === e.target) {
          setWindowDragActive(false);
        }
      }}
      onDrop={(e) => {
        if (!isTauri()) {
          e.preventDefault();
          setWindowDragActive(false);
          const f = e.dataTransfer.files?.[0];
          if (f && isSupportedMediaPath(f.name)) {
            setDroppedMediaPath(f.name);
            setActiveTab('media');
          }
        }
      }}
    >
      {windowDragActive && (
        <div className="window-drop-overlay" aria-live="polite">
          <UploadFileIcon size={30} />
          <div className="window-drop-title">Отпустите файл для локальной расшифровки</div>
          <div className="window-drop-sub">
            .ogg (голосовые Telegram), .mp3, .wav, .flac, .m4a, .mp4, .mkv, .webm
          </div>
        </div>
      )}

      {/* Custom Frameless Obsidian Glass Titlebar */}
      <header className="titlebar" data-tauri-drag-region>
        <div className="titlebar-left" data-tauri-drag-region>
          <AppIcon />
          <span className="titlebar-title" data-tauri-drag-region>
            TinyBar
          </span>
          <span className="badge mono" style={{ fontSize: 10 }} data-tauri-drag-region>
            v0.2.0
          </span>
          <span className="ram-badge tabular" data-tauri-drag-region>
            <span className={`ram-dot${ramStatus.models_loaded ? ' active' : ''}`} />
            <span>
              {`RAM: ${ramRounded} МБ • ${ramStatus.models_loaded ? 'Активно' : 'В трее'}`}
            </span>
          </span>
        </div>

        <div className="titlebar-actions">
          {ramStatus.models_loaded && (
            <button
              type="button"
              className="titlebar-pill-btn"
              title="Выгрузить модели из ОЗУ прямо сейчас (~31 МБ в трее)"
              aria-label="Выгрузить модели из памяти"
              onClick={() => void handleUnloadRam()}
            >
              <BoltRamIcon size={12.5} />
              <span>Выгрузить</span>
            </button>
          )}

          <button
            type="button"
            className="titlebar-pill-btn"
            title={`Тема: ${themeLabelRu(settings.theme)} (нажмите для смены)`}
            aria-label={`Переключить тему оформления (${themeLabelRu(settings.theme)})`}
            onClick={handleCycleTheme}
          >
            {settings.theme === 'dark' ? (
              <MoonIcon size={13.5} />
            ) : settings.theme === 'light' ? (
              <SunIcon size={13.5} />
            ) : (
              <LaptopSystemIcon size={13.5} />
            )}
          </button>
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
            <CloseIcon size={12} />
          </button>
        </div>
      </header>

      {/* Main Layout */}
      <div className="win-body">
        <nav className="nav-rail" aria-label="Разделы TinyBar">
          <div ref={navListRef} className="nav-list">
            {railThumb.ready && (
              <span
                className="nav-rail-indicator"
                aria-hidden="true"
                style={{
                  height: `${railThumb.h}px`,
                  transform: `translate3d(0, ${railThumb.y}px, 0)`,
                }}
              />
            )}

            {NAV_ITEMS.map((item, idx) => {
              const isActive = activeTab === item.id;
              const Icon = item.Icon;
              return (
                <button
                  key={item.id}
                  ref={(el) => {
                    navBtnRefs.current[idx] = el;
                  }}
                  type="button"
                  className={`nav-item${isActive ? ' active' : ''}${
                    !railThumb.ready ? ' has-no-indicator' : ''
                  }`}
                  aria-current={isActive ? 'page' : undefined}
                  onClick={() => setActiveTab(item.id)}
                >
                  <span className="nav-item-main">
                    <Icon className="nav-icon" size={16} />
                    <span>{item.label}</span>
                  </span>
                  {item.id === 'studio' && studioRecording ? (
                    <span className="nav-live-dot" title="Идёт запись голоса" aria-hidden="true" />
                  ) : (
                    <span className="nav-shortcut-hint" aria-hidden="true">
                      {item.hint}
                    </span>
                  )}
                </button>
              );
            })}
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
              audioBands={audioBands}
              initialText={studioIncoming}
              onInitialTextConsumed={clearStudioIncoming}
              onUpdateSettings={handleUpdateSettings}
              onToast={showToast}
            />
          )}

          {activeTab === 'translate' && (
            <TranslatorView
              settings={settings}
              models={models}
              incomingPayload={translatorIncoming}
              onIncomingConsumed={clearTranslatorIncoming}
              onRefreshModels={refreshModels}
              onUpdateSettings={handleUpdateSettings}
              onToast={showToast}
            />
          )}

          {activeTab === 'media' && (
            <MediaScreenView
              settings={settings}
              droppedFilePath={droppedMediaPath}
              onDroppedFileConsumed={clearDroppedMedia}
              onOpenInStudio={(txt) => {
                setStudioIncoming(txt);
                setActiveTab('studio');
              }}
              onUpdateSettings={handleUpdateSettings}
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
              audioBands={audioBands}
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
