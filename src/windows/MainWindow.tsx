import { t } from '../lib/i18n';
import { hotkeyError, tabIndexForShortcut, tabModifier } from '../lib/hotkeyError';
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
  bindEvents,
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
  ui_language: 'system',
  low_memory_webview: false,
  restore_clipboard: true,
  quick_paste_policy: 'allow',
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
  { id: 'studio', label: 'Студия', hint: '1', Icon: MicIcon },
  { id: 'translate', label: 'Переводчик', hint: '2', Icon: TranslateIcon },
  { id: 'media', label: 'Медиа и экран', hint: '3', Icon: MediaWaveIcon },
  { id: 'history', label: 'История', hint: '4', Icon: HistoryClockIcon },
  { id: 'settings', label: 'Настройки', hint: '5', Icon: SlidersIcon },
];

const THEME_CYCLE: ThemeMode[] = ['system', 'dark', 'light'];

function themeLabel(mode: ThemeMode): string {
  switch (mode) {
    case 'dark':
      return t('Тёмная');
    case 'light':
      return t('Светлая');
    default:
      return t('Системная тема');
  }
}

function AppIcon() {
  return <img className="app-icon" alt="" src="/tinybar.svg" draggable={false} />;
}

export default function MainWindow() {
  const [activeTab, setActiveTab] = useState<MainTab>('studio');
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [settingsReady, setSettingsReady] = useState(false);
  const [settingsFailed, setSettingsFailed] = useState(false);
  const saveQueue = useRef(Promise.resolve());
  const saveRevision = useRef(0);
  const saving = useRef(false);
  const [translatorOpened, setTranslatorOpened] = useState(false);
  useEffect(() => {
    if (activeTab === 'translate') setTranslatorOpened(true);
  }, [activeTab]);
  const hotkeyRevision = useRef(0);
  const [hotkeyStatuses, setHotkeyStatuses] = useState<HotkeyStatus[]>([]);
  const [ramStatus, setRamStatus] = useState<RamStatus>(DEFAULT_RAM);
  const ramRevision = useRef(0);
  const [models, setModels] = useState<ModelPackInfo[]>([]);
  const [starterReady, setStarterReady] = useState<boolean>(true);
  const [downloadProgress, setDownloadProgress] = useState<DownloadProgressEvent | null>(null);
  const [starterDownloading, setStarterDownloading] = useState<boolean>(false);
  const [audioLevel, setAudioLevel] = useState<number>(0);
  const [audioBands, setAudioBands] = useState<number[] | null>(null);
  const [studioRecording, setStudioRecording] = useState<boolean>(false);
  const audioSource = useRef<string | null>(null);
  useLayoutEffect(() => {
    audioSource.current = activeTab === 'settings' ? 'mic_test'
      : activeTab === 'studio' && studioRecording ? 'mic' : null;
    setAudioLevel(0);
    setAudioBands(null);
  }, [activeTab, studioRecording]);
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

  const previousTab = useRef(activeTab);
  const paneRef = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const index = (tab: MainTab) => NAV_ITEMS.findIndex((entry) => entry.id === tab);
    const direction = Math.sign(index(activeTab) - index(previousTab.current));
    previousTab.current = activeTab;
    const pane = paneRef.current;
    if (!pane || !direction) return;
    pane.scrollTop = 0;
    pane.style.setProperty('--tab-travel', `${direction * 12}px`);
  }, [activeTab]);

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
      if (e.defaultPrevented) return;
      const idx = tabIndexForShortcut(e);
      if (idx >= 0 && NAV_ITEMS[idx]) {
        e.preventDefault();
        setActiveTab(NAV_ITEMS[idx].id);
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
    getSettings()
      .then((s) => {
        if (!active || saveRevision.current) return;
        setSettings(s);
        setSettingsReady(true);
      })
      .catch(() => {
        if (active) setSettingsFailed(true);
      });
    let ramFrame: number | undefined;
    const refreshRam = () => {
      if (ramFrame !== undefined) window.cancelAnimationFrame(ramFrame);
      if (document.hidden) return;
      const revision = ++ramRevision.current;
      // Some native WebViews regain focus without a visibilitychange on tray restore.
      ramFrame = window.requestAnimationFrame(() => {
        ramFrame = undefined;
        if (revision !== ramRevision.current || document.hidden) return;
        getRamStatus().then((ram) => {
          if (active && revision === ramRevision.current && !document.hidden) setRamStatus(ram);
        }).catch(() => {});
      });
    };
    document.addEventListener('visibilitychange', refreshRam);
    window.addEventListener('focus', refreshRam);
    refreshRam();
    void refreshModels();

    return () => {
      active = false;
      if (ramFrame !== undefined) window.cancelAnimationFrame(ramFrame);
      document.removeEventListener('visibilitychange', refreshRam);
      window.removeEventListener('focus', refreshRam);
    };
  }, [refreshModels]);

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
                t('Поддерживаются аудио- и видеофайлы') + ' (.ogg, .mp3, .wav, .flac, .m4a, .mp4, .mkv, .webm)'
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

    const unbind = bindEvents(
      // Subscribe before reading the initial snapshot so a portal decision during
      // startup cannot be missed or overwritten by a slower IPC response.
      listenEvent('hotkeys:changed', (statuses) => {
        if (!active) return;
        hotkeyRevision.current++;
        setHotkeyStatuses(statuses);
      }).finally(() => {
        if (!active) return;
        const revision = hotkeyRevision.current;
        void getHotkeyStatuses().then((statuses) => {
          if (active && revision === hotkeyRevision.current) setHotkeyStatuses(statuses);
        }).catch(() => {});
      }),
      listenEvent('ram:status', (status) => {
        if (!active || document.hidden) return;
        ramRevision.current++;
        setRamStatus(status);
      }),
      listenEvent('audio:level', (ev) => {
        if (!active || !audioSource.current || ev.source !== audioSource.current || document.hidden) return;
        setAudioLevel(Math.max(0, Math.min(1, ev.level)));
        if (ev.bands && ev.bands.length > 0) {
          setAudioBands(ev.bands);
        }
      }),
      listenEvent('settings:changed', (next) => {
        if (active && !saving.current) {
          setSettings(next);
          setSettingsReady(true);
        }
      }),
      listenEvent('download:progress', (ev) => {
        if (!active) return;
        setDownloadProgress(ev);
        if (ev.stage === 'ready') {
          setStarterDownloading(false);
          void refreshModels();
          showToast(t('Модель скачана, проверена и распакована'));
        } else if (ev.stage === 'cancelled' || ev.stage === 'error') {
          setStarterDownloading(false);
        }
      }),
      listenEvent('studio:load_text', (ev) => {
        if (!active) return;
        if (ev.tab === 'translate') {
          // A navigation-only event must not replace an existing translation draft.
          if (ev.text.trim()) {
            setTranslatorIncoming({
              text: ev.text,
              srcLang: ev.src_lang,
              tgtLang: ev.tgt_lang,
            });
          }
          setActiveTab('translate');
        } else if (ev.tab === 'media') {
          setActiveTab('media');
        } else if (ev.tab === 'history' || ev.tab === 'settings') {
          setActiveTab(ev.tab);
        } else {
          if (ev.text) setStudioIncoming(ev.text);
          setActiveTab('studio');
        }
      }),
      listenEvent('dictation:state', (ev) => {
        if (!active) return;
        setStudioRecording(ev.mode === 'studio' && ev.recording);
        if (!ev.recording) {
          setAudioLevel(0);
          setAudioBands(null);
        }
      }),
      listenEvent('dictation:error', () => {
        if (!active) return;
        setStudioRecording(false);
        setAudioLevel(0);
        setAudioBands(null);
      }),
    );

    return () => {
      active = false;
      unbind();
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, [refreshModels, showToast]);

  const handleUpdateSettings = useCallback(
    async (next: AppSettings) => {
      if (!settingsReady) {
        showToast(t('Настройки ещё не загружены'));
        return;
      }
      const revision = ++saveRevision.current;
      const changedKeys = (Object.keys(next.hotkeys) as Array<keyof AppSettings['hotkeys']>)
        .filter(action => next.hotkeys[action] !== settings.hotkeys[action]);
      saving.current = true;
      setSettings(next);
      saveQueue.current = saveQueue.current.then(async () => {
        try {
          const before = hotkeyRevision.current;
          let statuses = await saveSettings(next);
          if (before !== hotkeyRevision.current) {
            // A portal response may belong to the previous binding or this save.
            const latest = hotkeyRevision.current;
            const snapshot = await getHotkeyStatuses().catch(() => null);
            if (!snapshot || latest !== hotkeyRevision.current) return;
            statuses = snapshot;
          }
          hotkeyRevision.current++;
          setHotkeyStatuses(statuses);
          if (revision !== saveRevision.current) return;
          const bad = changedKeys.length > 0 && statuses.find((s) =>
            !s.registered && (changedKeys.some(key => s.action === key) || s.conflict?.kind === 'duplicate'));
          showToast(bad ? hotkeyError(bad) : t('Настройки сохранены'));
        } catch {
          if (revision !== saveRevision.current) return;
          const persisted = await getSettings().catch(() => null);
          if (revision !== saveRevision.current) return;
          if (persisted) setSettings(persisted);
          showToast(t('Не удалось сохранить настройки'));
        } finally {
          if (revision === saveRevision.current) saving.current = false;
        }
      });
      await saveQueue.current;
    },
    [settingsReady, settings.hotkeys, showToast]
  );

  const handleCycleTheme = () => {
    const idx = THEME_CYCLE.indexOf(settings.theme);
    const nextTheme = THEME_CYCLE[(idx + 1) % THEME_CYCLE.length];
    void handleUpdateSettings({ ...settings, theme: nextTheme });
  };

  const handleUnloadRam = useCallback(async () => {
    try {
      const next = await unloadModels();
      ramRevision.current++;
      setRamStatus(next);
      showToast(next.models_loaded
        ? t('Модели ещё используются. Повторите после завершения работы')
        : t('Модели выгружены · основной процесс {n} МБ', { n: Math.round(next.process_ram_mb) }));
    } catch {
      showToast(t('Не удалось выгрузить модели'));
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
        error: extractErrorMessage(err, t('Ошибка запуска загрузки')),
      });
    }
  }, []);

  const handleCancelStarterDownload = useCallback(async () => {
    try {
      await cancelDownload();
      setStarterDownloading(false);
    } catch (err) {
      showToast(extractErrorMessage(err, t('Не удалось отменить загрузку')));
    }
  }, [showToast]);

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
          } else if (f) {
            showToast(t('Неподдерживаемый формат аудио или видео'));
          }
        }
      }}
    >
      {windowDragActive && (
        <div className="window-drop-overlay" aria-live="polite">
          <UploadFileIcon size={30} />
          <div className="window-drop-title">{t('Отпустите файл для локальной расшифровки')}</div>
          <div className="window-drop-sub">
            .ogg ({t('голосовые Telegram')}), .mp3, .wav, .flac, .m4a, .mp4, .mkv, .webm
          </div>
        </div>
      )}

      {/* Frameless title bar */}
      <header className="titlebar" data-tauri-drag-region>
        <div className="titlebar-left" data-tauri-drag-region>
          <AppIcon />
          <span className="titlebar-title" data-tauri-drag-region>
            TinyBar
          </span>
        </div>

        <div className="titlebar-actions">
          {ramStatus.models_loaded && (
            <button
              type="button"
              className="titlebar-pill-btn"
              title={t('Выгрузить модели из ОЗУ прямо сейчас')}
              aria-label={t('Выгрузить модели из памяти')}
              onClick={() => void handleUnloadRam()}
            >
              <BoltRamIcon size={12.5} />
              <span>{t('Выгрузить')}</span>
            </button>
          )}

          <button
            type="button"
            className="titlebar-pill-btn"
            title={t('Тема: {theme} (нажмите для смены)', { theme: themeLabel(settings.theme) })}
            aria-label={t('Переключить тему оформления ({theme})', { theme: themeLabel(settings.theme) })}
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
            title={t('Свернуть')}
            aria-label={t('Свернуть окно')}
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
            title={t('Скрыть в трей')}
            aria-label={t('Скрыть в системный трей')}
            onClick={() => {
              void windowHideToTray();
              showToast(t('TinyBar продолжает работать в трее'));
            }}
          >
            <CloseIcon size={12} />
          </button>
        </div>
      </header>

      {/* Main Layout */}
      <div className="win-body">
        <nav className="nav-rail" aria-label={t('Разделы TinyBar')}>
          <div ref={navListRef} className="nav-list">
            <div className="nav-section-title">{t('Рабочее пространство')}</div>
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
                    <span>{t(item.label)}</span>
                  </span>
                  {item.id === 'studio' && studioRecording ? (
                    <span className="nav-live-dot" title={t('Идёт запись голоса')} aria-hidden="true" />
                  ) : (
                    <span className="nav-shortcut-hint" aria-hidden="true">
                      {tabModifier} {item.hint}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          <div className="nav-footer" title={t('Потоков CPU — {cpu}. Загружено моделей — {count}', { cpu: settings.cpu_threads, count: loadedCount })}>
            <div className="nav-footer-row">
              <span className={starterReady ? 'nav-status-ok' : 'nav-status-warn'}>
                {starterReady ? t('Работает локально') : t('Нужны модели')}
              </span>
            </div>
            <div className="tabular" title={t('Память основного процесса без WebView')}>{ramRounded} {t('МБ')} · {ramStatus.models_loaded ? t('В работе') : t('Ожидание')}</div>
          </div>
        </nav>

        <main ref={paneRef} className="content-pane">
          {settingsFailed && !settingsReady && (
            <div className="inline-alert err" role="alert">
              {t('Не удалось загрузить настройки. Перезапустите TinyBar')}
            </div>
          )}
          {!starterReady && (
            <FirstRunBanner
              progress={downloadProgress}
              busy={starterDownloading}
              onStartDownload={() => void handleStartStarterDownload()}
              onCancel={() => void handleCancelStarterDownload()}
            />
          )}

          {/* Keep drafts and in-flight native sessions alive across tab switches. */}
          <PromptStudio
            hotkeyStatuses={hotkeyStatuses}
            visible={activeTab === 'studio'}
            settings={settings}
            audioLevel={audioLevel}
            audioBands={audioBands}
            initialText={studioIncoming}
            onInitialTextConsumed={clearStudioIncoming}
            onUpdateSettings={handleUpdateSettings}
            onToast={showToast}
          />

          {(activeTab === 'translate' || translatorOpened) && settingsReady && (
            <TranslatorView
              visible={activeTab === 'translate'}
              settings={settings}
              models={models}
              incomingPayload={translatorIncoming}
              onIncomingConsumed={clearTranslatorIncoming}
              onRefreshModels={refreshModels}
              onUpdateSettings={handleUpdateSettings}
              onToast={showToast}
            />
          )}

          {settingsReady && (
            <MediaScreenView
              hotkeyStatuses={hotkeyStatuses}
              visible={activeTab === 'media'}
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
