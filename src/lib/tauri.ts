import type {
  AppSettings,
  AudioDeviceInfo,
  AudioLevelEvent,
  DictationErrorEvent,
  DictationResult,
  DictationStateEvent,
  DictationTranscriptEvent,
  DownloadProgressEvent,
  HistoryEntry,
  HotkeyStatus,
  ModelPackInfo,
  PopoverInitEvent,
  RamStatus,
  StartDictationOptions,
  StudioLoadTextEvent,
  TranslateChunkEvent,
  TranslateRequest,
} from '../types';

export interface TauriEventMap {
  'audio:level': AudioLevelEvent;
  'dictation:state': DictationStateEvent;
  'dictation:transcript': DictationTranscriptEvent;
  'dictation:error': DictationErrorEvent;
  'translate:chunk': TranslateChunkEvent;
  'popover:init': PopoverInitEvent;
  'studio:load_text': StudioLoadTextEvent;
  'download:progress': DownloadProgressEvent;
  'ram:status': RamStatus;
  'settings:changed': AppSettings;
}

export type UnlistenFn = () => void;

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

// ============================================================
// Browser Mock Store (active only outside Tauri runtime)
// ============================================================

type MockListener = (payload: unknown) => void;

const mockListeners = new Map<string, Set<MockListener>>();

function emitMock<K extends keyof TauriEventMap>(event: K, payload: TauriEventMap[K]): void {
  const set = mockListeners.get(event);
  if (!set) return;
  for (const fn of set) {
    try {
      fn(payload);
    } catch {
      // Ignore individual listener errors in mock mode
    }
  }
}

let mockSettings: AppSettings = {
  theme: 'dark',
  dictation_lang: 'auto',
  dictation_mode: 'toggle',
  pause_ms: 2000,
  auto_period_on_pause: false,
  mic_device: 'Default Microphone',
  cpu_threads: 8,
  idle_unload_minutes: 5,
  restore_clipboard: true,
  autostart: true,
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

let mockRam: RamStatus = {
  models_loaded: true,
  loaded_asr_packs: ['asr_en_ru_uk', 'asr_vad', 'asr_lid', 'asr_para'],
  loaded_tr_pairs: ['ru-en', 'en-ru'],
  process_ram_mb: 198,
  idle_seconds: 12,
};

let mockModels: ModelPackInfo[] = [
  {
    id: 'asr_en_ru_uk',
    name: 'tinyasr: en-ru-uk',
    kind: 'asr',
    lang_code: 'ru',
    size_mb: 31.9,
    installed: true,
    starter: true,
    description: 'Распознавание речи (RU, EN, UK) с потоковым и вторым проходом',
  },
  {
    id: 'asr_vad',
    name: 'Silero VAD',
    kind: 'vad',
    lang_code: null,
    size_mb: 1.9,
    installed: true,
    starter: true,
    description: 'Детектор речи и пауз (end-of-turn)',
  },
  {
    id: 'asr_lid',
    name: 'tinylid',
    kind: 'lid',
    lang_code: null,
    size_mb: 4.0,
    installed: true,
    starter: true,
    description: 'Автоопределение языка диктовки (RU / EN / UK)',
  },
  {
    id: 'asr_para',
    name: 'tinypar',
    kind: 'para',
    lang_code: null,
    size_mb: 0.7,
    installed: true,
    starter: true,
    description: 'Разбиение длинных промптов на абзацы (>300 символов)',
  },
  {
    id: 'tr_core',
    name: 'tinytranslate: core',
    kind: 'translate_core',
    lang_code: null,
    size_mb: 24.0,
    installed: true,
    starter: true,
    description: 'Общее ядро локального переводчика (SharedCore)',
  },
  {
    id: 'tr_ru',
    name: 'tinytranslate: Русский (RU)',
    kind: 'translate_lang',
    lang_code: 'ru',
    size_mb: 16.2,
    installed: true,
    starter: true,
    description: 'Кодировщик и декодировщик для русского языка',
  },
  {
    id: 'tr_en',
    name: 'tinytranslate: Английский (EN)',
    kind: 'translate_lang',
    lang_code: 'en',
    size_mb: 16.0,
    installed: true,
    starter: true,
    description: 'Кодировщик и декодировщик для английского языка',
  },
  {
    id: 'tr_uk',
    name: 'tinytranslate: Украинский (UK)',
    kind: 'translate_lang',
    lang_code: 'uk',
    size_mb: 10.6,
    installed: false,
    starter: false,
    description: 'Языковой пакет для украинского языка',
  },
  {
    id: 'tr-de',
    name: 'tinytranslate: Немецкий (DE)',
    kind: 'tr_lang',
    lang_code: 'de',
    size_mb: 10.4,
    installed: false,
    starter: false,
    description: 'Языковой пакет для немецкого языка',
  },
  {
    id: 'tr-fr',
    name: 'tinytranslate: Французский (FR)',
    kind: 'tr_lang',
    lang_code: 'fr',
    size_mb: 10.2,
    installed: false,
    starter: false,
    description: 'Языковой пакет для французского языка',
  },
  {
    id: 'tr-es',
    name: 'tinytranslate: Испанский (ES)',
    kind: 'tr_lang',
    lang_code: 'es',
    size_mb: 9.9,
    installed: false,
    starter: false,
    description: 'Языковой пакет для испанского языка',
  },
  {
    id: 'tr-zh',
    name: 'tinytranslate: Китайский (ZH)',
    kind: 'tr_lang',
    lang_code: 'zh',
    size_mb: 11.2,
    installed: false,
    starter: false,
    description: 'Языковой пакет для китайского языка',
  },
  {
    id: 'tr-ja',
    name: 'tinytranslate: Японский (JA)',
    kind: 'tr_lang',
    lang_code: 'ja',
    size_mb: 10.8,
    installed: false,
    starter: false,
    description: 'Языковой пакет для японского языка',
  },
];

let mockHistory: HistoryEntry[] = [
  {
    id: 'h-1',
    kind: 'voice_en',
    created_at: new Date(Date.now() - 2 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'en',
    source_text: 'Перепиши ресемплер аудио на кольцевой буфер без аллокаций и замерь задержку 16 кГц.',
    result_text:
      'Refactor the audio resampler to a zero-allocation ring buffer and benchmark 16 kHz output latency.',
    pinned: true,
  },
  {
    id: 'h-2',
    kind: 'translate',
    created_at: new Date(Date.now() - 14 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'en',
    source_text: 'Мы выпустили <b>обновление 2.0</b> 🚀 — подробности в официальном канале.',
    result_text: 'We released <b>update 2.0</b> 🚀 — details in the official channel.',
    pinned: false,
  },
  {
    id: 'h-3',
    kind: 'voice',
    created_at: new Date(Date.now() - 65 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'ru',
    source_text: 'Проверь, что при сворачивании в трей WebView2 не ест больше 40 мегабайт оперативки.',
    result_text: 'Проверь, что при сворачивании в трей WebView2 не ест больше 40 мегабайт оперативки.',
    pinned: false,
  },
  {
    id: 'h-4',
    kind: 'voice_en',
    created_at: new Date(Date.now() - 26 * 3600_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'en',
    source_text: 'Напиши интеграционные тесты для атомарной распаковки .ttpack.gz и авто-выгрузки памяти.',
    result_text:
      'Write integration tests for atomic .ttpack.gz unpacking and idle memory unloading.',
    pinned: false,
  },
];

let mockDownloadTimer: number | null = null;
let mockDictationTimer: number | null = null;
let mockDictationLevelTimer: number | null = null;
let mockTranslateTimer: number | null = null;
let mockDictationStartedAt = 0;
let mockDictationCommitted = '';
let mockDictationTranslated: string | null = null;
let mockDictationOpts: StartDictationOptions | null = null;

function buildMockHotkeyStatuses(settings: AppSettings): HotkeyStatus[] {
  const entries: Array<[keyof AppSettings['hotkeys'], string]> = [
    ['quick_dictate', settings.hotkeys.quick_dictate],
    ['quick_dictate_en', settings.hotkeys.quick_dictate_en],
    ['translate_selection', settings.hotkeys.translate_selection],
    ['open_studio', settings.hotkeys.open_studio],
  ];
  const seen = new Map<string, number>();
  for (const [, s] of entries) {
    const key = s.trim().toLowerCase();
    seen.set(key, (seen.get(key) ?? 0) + 1);
  }
  return entries.map(([action, shortcut]) => {
    const dup = (seen.get(shortcut.trim().toLowerCase()) ?? 0) > 1;
    return {
      action,
      shortcut,
      registered: !dup && shortcut.trim().length > 0,
      conflict_reason: dup ? 'Сочетание уже занято другой командой TinyBar' : null,
    };
  });
}

function stopMockDictationTimers(): void {
  if (mockDictationTimer !== null) {
    window.clearInterval(mockDictationTimer);
    mockDictationTimer = null;
  }
  if (mockDictationLevelTimer !== null) {
    window.clearInterval(mockDictationLevelTimer);
    mockDictationLevelTimer = null;
  }
}

function ensureMockModelsLoaded(): void {
  if (!mockRam.models_loaded) {
    mockRam = {
      models_loaded: true,
      loaded_asr_packs: ['asr-en-ru-uk', 'silero-vad', 'tinylid', 'tinypar'],
      loaded_tr_pairs: ['ru-en', 'en-ru'],
      process_ram_mb: 198,
      idle_seconds: 0,
    };
    emitMock('ram:status', mockRam);
  }
}

function getMockTranslationText(req: TranslateRequest): string {
  const src = req.src_lang.toLowerCase();
  const tgt = req.tgt_lang.toLowerCase();
  const text = req.text.trim();
  if (!text) return '';

  const isHtmlExampleRu =
    text.includes('обновление 2.0') || text.includes('t.me/channel') || text.includes('код доступа');
  const isHtmlExampleEn =
    text.includes('update 2.0') || text.includes('official channel') || text.includes('access code');
  const isReadmeEn = text.includes('keep models unloaded while idle');
  const isReadmeRu = text.includes('Держите модели выгруженными во время простоя');

  let out: string;
  if (isHtmlExampleRu && (tgt === 'en' || tgt === 'en-gb')) {
    out =
      tgt === 'en-gb'
        ? 'We released <b>update 2.0</b> 🚀 — details in <a href="https://t.me/channel">the official channel</a>, and the <spoiler>access code</spoiler> is inside.'
        : 'We released <b>update 2.0</b> 🚀 — details in <a href="https://t.me/channel">the official channel</a>, and the <spoiler>access code</spoiler> is inside.';
  } else if (isHtmlExampleEn && tgt === 'ru') {
    out =
      'Мы выпустили <b>обновление 2.0</b> 🚀 — подробности в <a href="https://t.me/channel">официальном канале</a>, а <spoiler>код доступа</spoiler> внутри.';
  } else if (isReadmeEn && tgt === 'ru') {
    out =
      'Держите модели выгруженными во время простоя, чтобы удерживать расход памяти ниже 40 МБ в системном трее.';
  } else if (isReadmeRu && (tgt === 'en' || tgt === 'en-gb')) {
    out = 'Keep models unloaded while idle to stay under 40 MB of RAM in the system tray.';
  } else if (src === 'ru' && (tgt === 'en' || tgt === 'en-gb')) {
    if (text.includes('авторизации')) {
      out =
        'Review the authentication handler on the backend, find the cause of the intermittent session drop during token refresh, and add a regression test without changing the public API.';
    } else if (text.includes('кэширование')) {
      out =
        'Add in-memory translation caching so repeated requests take under ten milliseconds, and verify that global hotkeys do not conflict with PowerToys.';
    } else {
      out = `[EN] ${text}`;
    }
  } else if ((src === 'en' || src === 'en-gb') && tgt === 'ru') {
    out = `[RU] ${text}`;
  } else {
    out = `[${src.toUpperCase()} → ${tgt.toUpperCase()}] ${text}`;
  }

  if (!req.is_html) {
    out = out.replace(/<[^>]+>/g, '');
  }
  return out;
}

// ============================================================
// Unified API Functions
// ============================================================

async function invokeTauri<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export async function listenEvent<K extends keyof TauriEventMap>(
  event: K,
  handler: (payload: TauriEventMap[K]) => void
): Promise<UnlistenFn> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<TauriEventMap[K]>(event, (ev) => handler(ev.payload));
  }
  let set = mockListeners.get(event);
  if (!set) {
    set = new Set();
    mockListeners.set(event, set);
  }
  const wrapped: MockListener = (payload) => handler(payload as TauriEventMap[K]);
  set.add(wrapped);
  return () => {
    set?.delete(wrapped);
  };
}

export async function startWindowDragging(): Promise<void> {
  if (!isTauri()) return;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    await getCurrentWindow().startDragging();
  } catch {
    // Ignore drag errors when not supported
  }
}

export async function getSettings(): Promise<AppSettings> {
  if (isTauri()) return invokeTauri<AppSettings>('get_settings');
  return structuredClone(mockSettings);
}

export async function saveSettings(settings: AppSettings): Promise<HotkeyStatus[]> {
  if (isTauri()) return invokeTauri<HotkeyStatus[]>('save_settings', { settings });
  mockSettings = structuredClone(settings);
  emitMock('settings:changed', structuredClone(mockSettings));
  return buildMockHotkeyStatuses(mockSettings);
}

export async function getHotkeyStatuses(): Promise<HotkeyStatus[]> {
  if (isTauri()) return invokeTauri<HotkeyStatus[]>('get_hotkey_statuses');
  return buildMockHotkeyStatuses(mockSettings);
}

export async function getRamStatus(): Promise<RamStatus> {
  if (isTauri()) return invokeTauri<RamStatus>('get_ram_status');
  return structuredClone(mockRam);
}

export async function unloadModels(): Promise<RamStatus> {
  if (isTauri()) return invokeTauri<RamStatus>('unload_models');
  mockRam = {
    models_loaded: false,
    loaded_asr_packs: [],
    loaded_tr_pairs: [],
    process_ram_mb: 29,
    idle_seconds: 0,
  };
  emitMock('ram:status', structuredClone(mockRam));
  return structuredClone(mockRam);
}

export async function listModels(): Promise<ModelPackInfo[]> {
  if (isTauri()) return invokeTauri<ModelPackInfo[]>('list_models');
  return structuredClone(mockModels);
}

export async function isStarterReady(): Promise<boolean> {
  if (isTauri()) return invokeTauri<boolean>('is_starter_ready');
  return mockModels.filter((m) => m.starter).every((m) => m.installed);
}

export async function downloadStarterPacks(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('download_starter_packs');
  if (mockDownloadTimer !== null) window.clearInterval(mockDownloadTimer);
  const starter = mockModels.filter((m) => m.starter && !m.installed);
  if (!starter.length) return;
  const totalBytes = Math.round(starter.reduce((acc, m) => acc + m.size_mb, 0) * 1024 * 1024);
  let pct = 0;
  mockDownloadTimer = window.setInterval(() => {
    pct = Math.min(100, pct + 14);
    const stage = pct < 88 ? 'downloading' : pct < 100 ? 'unpacking' : 'ready';
    const current = starter[Math.min(starter.length - 1, Math.floor((pct / 100) * starter.length))];
    emitMock('download:progress', {
      pack_id: current.id,
      downloaded_bytes: Math.round((totalBytes * pct) / 100),
      total_bytes: totalBytes,
      percent: pct,
      stage,
      error: null,
    });
    if (pct >= 100) {
      if (mockDownloadTimer !== null) {
        window.clearInterval(mockDownloadTimer);
        mockDownloadTimer = null;
      }
      mockModels = mockModels.map((m) => (m.starter ? { ...m, installed: true } : m));
    }
  }, 180);
}

export async function downloadModel(packId: string): Promise<void> {
  if (isTauri()) return invokeTauri<void>('download_model', { packId });
  const target = mockModels.find((m) => m.id === packId);
  if (!target) return;
  if (mockDownloadTimer !== null) window.clearInterval(mockDownloadTimer);
  const totalBytes = Math.round(target.size_mb * 1024 * 1024);
  let pct = 0;
  mockDownloadTimer = window.setInterval(() => {
    pct = Math.min(100, pct + 18);
    const stage = pct < 86 ? 'downloading' : pct < 100 ? 'unpacking' : 'ready';
    emitMock('download:progress', {
      pack_id: packId,
      downloaded_bytes: Math.round((totalBytes * pct) / 100),
      total_bytes: totalBytes,
      percent: pct,
      stage,
      error: null,
    });
    if (pct >= 100) {
      if (mockDownloadTimer !== null) {
        window.clearInterval(mockDownloadTimer);
        mockDownloadTimer = null;
      }
      mockModels = mockModels.map((m) => (m.id === packId ? { ...m, installed: true } : m));
    }
  }, 170);
}

export async function cancelDownload(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('cancel_download');
  if (mockDownloadTimer !== null) {
    window.clearInterval(mockDownloadTimer);
    mockDownloadTimer = null;
  }
  emitMock('download:progress', {
    pack_id: '',
    downloaded_bytes: 0,
    total_bytes: 0,
    percent: 0,
    stage: 'cancelled',
    error: null,
  });
}

export async function deleteModel(packId: string): Promise<void> {
  if (isTauri()) return invokeTauri<void>('delete_model', { packId });
  mockModels = mockModels.map((m) => (m.id === packId ? { ...m, installed: false } : m));
}

export async function listAudioDevices(): Promise<AudioDeviceInfo[]> {
  if (isTauri()) return invokeTauri<AudioDeviceInfo[]>('list_audio_devices');
  return [
    { name: 'Default Microphone', is_default: true },
    { name: 'По умолчанию Windows', is_default: false },
    { name: 'Realtek High Definition Audio', is_default: false },
  ];
}

export async function startDictation(opts: StartDictationOptions): Promise<void> {
  if (isTauri()) return invokeTauri<void>('start_dictation', { opts });
  stopMockDictationTimers();
  ensureMockModelsLoaded();
  mockDictationOpts = opts;
  mockDictationStartedAt = Date.now();
  mockDictationCommitted = '';
  mockDictationTranslated = opts.translate_to_en ? '' : null;

  const sampleRu =
    opts.mode === 'quick'
      ? 'Собери релизный билд и проверь потребление памяти в простое.'
      : 'Добавь кэширование переводов в памяти, чтобы повторный запрос занимал меньше десяти миллисекунд, и проверь что горячие клавиши не конфликтуют с PowerToys.';
  const sampleEn =
    opts.mode === 'quick'
      ? 'Build the release binary and check idle RAM usage.'
      : 'Add in-memory translation caching so repeated requests take under ten milliseconds, and verify that global hotkeys do not conflict with PowerToys.';

  const ruWords = sampleRu.split(' ');
  const enWords = sampleEn.split(' ');
  let idx = 0;

  emitMock('dictation:state', {
    recording: true,
    mode: opts.mode,
    translate_to_en: opts.translate_to_en,
    detected_lang: 'ru',
    elapsed_ms: 0,
    target_window_title: opts.mode === 'quick' ? 'VS Code — README.md' : undefined,
  });

  mockDictationLevelTimer = window.setInterval(() => {
    emitMock('audio:level', { level: 0.22 + Math.random() * 0.68 });
  }, 110);

  mockDictationTimer = window.setInterval(() => {
    if (idx >= ruWords.length) {
      mockDictationCommitted = sampleRu;
      mockDictationTranslated = opts.translate_to_en ? sampleEn : null;
      emitMock('dictation:transcript', {
        committed: mockDictationCommitted,
        partial: '',
        translated: mockDictationTranslated,
        detected_lang: 'ru',
      });
      stopMockDictationTimers();
      emitMock('dictation:state', {
        recording: false,
        mode: opts.mode,
        translate_to_en: opts.translate_to_en,
        detected_lang: 'ru',
        elapsed_ms: Date.now() - mockDictationStartedAt,
      });
      return;
    }
    const committedSlice = ruWords.slice(0, idx).join(' ');
    const partialWord = ruWords[idx];
    idx += 1;
    mockDictationCommitted = ruWords.slice(0, idx).join(' ');
    const enCount = Math.min(enWords.length, Math.ceil((idx / ruWords.length) * enWords.length));
    mockDictationTranslated = opts.translate_to_en ? enWords.slice(0, enCount).join(' ') : null;

    emitMock('dictation:transcript', {
      committed: committedSlice,
      partial: partialWord,
      translated: mockDictationTranslated,
      detected_lang: 'ru',
    });
    emitMock('dictation:state', {
      recording: true,
      mode: opts.mode,
      translate_to_en: opts.translate_to_en,
      detected_lang: 'ru',
      elapsed_ms: Date.now() - mockDictationStartedAt,
      target_window_title: opts.mode === 'quick' ? 'VS Code — README.md' : undefined,
    });
  }, 175);
}

export async function setDictationTranslate(enabled: boolean): Promise<void> {
  if (isTauri()) return invokeTauri<void>('set_dictation_translate', { enabled });
  if (mockDictationOpts) {
    mockDictationOpts.translate_to_en = enabled;
  }
}

export async function stopDictation(): Promise<DictationResult> {
  if (isTauri()) return invokeTauri<DictationResult>('stop_dictation');
  stopMockDictationTimers();
  const duration_ms = Math.max(400, Date.now() - mockDictationStartedAt);
  const text =
    mockDictationCommitted ||
    'Добавь кэширование переводов в памяти, чтобы повторный запрос занимал меньше десяти миллисекунд.';
  const translated_text = mockDictationOpts?.translate_to_en
    ? mockDictationTranslated ||
      'Add in-memory translation caching so repeated requests take under ten milliseconds.'
    : null;

  emitMock('dictation:state', {
    recording: false,
    mode: mockDictationOpts?.mode ?? 'studio',
    translate_to_en: Boolean(mockDictationOpts?.translate_to_en),
    detected_lang: 'ru',
    elapsed_ms: duration_ms,
  });

  mockHistory = [
    {
      id: `h-${Date.now()}`,
      kind: translated_text ? 'voice_en' : 'voice',
      created_at: new Date().toISOString(),
      src_lang: 'ru',
      tgt_lang: translated_text ? 'en' : 'ru',
      source_text: text,
      result_text: translated_text ?? text,
      pinned: false,
    },
    ...mockHistory,
  ];

  return { text, translated_text, detected_lang: 'ru', duration_ms };
}

export async function cancelDictation(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('cancel_dictation');
  stopMockDictationTimers();
  emitMock('dictation:state', {
    recording: false,
    mode: mockDictationOpts?.mode ?? 'studio',
    translate_to_en: Boolean(mockDictationOpts?.translate_to_en),
    detected_lang: null,
    elapsed_ms: 0,
  });
}

export async function pasteResult(text: string): Promise<void> {
  if (isTauri()) return invokeTauri<void>('paste_result', { text });
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text).catch(() => {});
  }
}

export async function copyText(text: string): Promise<void> {
  if (isTauri()) return invokeTauri<void>('copy_text', { text });
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text).catch(() => {});
  }
}

export async function translateText(req: TranslateRequest): Promise<string> {
  if (isTauri()) return invokeTauri<string>('translate_text', { req });
  ensureMockModelsLoaded();
  if (mockTranslateTimer !== null) {
    window.clearInterval(mockTranslateTimer);
    mockTranslateTimer = null;
  }
  const target = getMockTranslationText(req);
  const start = Date.now();
  const tokens = target.split(/(\s+)/);
  const delay = req.beam === 1 ? 18 : req.beam === 2 ? 26 : 32;
  let i = 0;
  let acc = '';

  return new Promise<string>((resolve) => {
    mockTranslateTimer = window.setInterval(() => {
      if (i >= tokens.length) {
        if (mockTranslateTimer !== null) {
          window.clearInterval(mockTranslateTimer);
          mockTranslateTimer = null;
        }
        emitMock('translate:chunk', {
          request_id: req.request_id,
          text: target,
          done: true,
          elapsed_ms: Math.max(120, Date.now() - start),
        });
        mockHistory = [
          {
            id: `h-${Date.now()}`,
            kind: 'translate',
            created_at: new Date().toISOString(),
            src_lang: req.src_lang,
            tgt_lang: req.tgt_lang,
            source_text: req.text,
            result_text: target,
            pinned: false,
          },
          ...mockHistory.slice(0, 49),
        ];
        resolve(target);
        return;
      }
      acc += tokens[i++];
      emitMock('translate:chunk', {
        request_id: req.request_id,
        text: acc,
        done: false,
        elapsed_ms: Date.now() - start,
      });
    }, delay);
  });
}

export async function listHistory(query?: string): Promise<HistoryEntry[]> {
  if (isTauri()) return invokeTauri<HistoryEntry[]>('list_history', { query });
  const q = (query ?? '').trim().toLowerCase();
  if (!q) return structuredClone(mockHistory);
  return structuredClone(
    mockHistory.filter(
      (entry) =>
        entry.source_text.toLowerCase().includes(q) ||
        entry.result_text.toLowerCase().includes(q) ||
        entry.src_lang.toLowerCase().includes(q) ||
        entry.tgt_lang.toLowerCase().includes(q)
    )
  );
}

export async function toggleHistoryPin(id: string): Promise<HistoryEntry[]> {
  if (isTauri()) return invokeTauri<HistoryEntry[]>('toggle_history_pin', { id });
  mockHistory = mockHistory.map((item) =>
    item.id === id ? { ...item, pinned: !item.pinned } : item
  );
  return structuredClone(mockHistory);
}

export async function deleteHistoryEntry(id: string): Promise<HistoryEntry[]> {
  if (isTauri()) return invokeTauri<HistoryEntry[]>('delete_history_entry', { id });
  mockHistory = mockHistory.filter((item) => item.id !== id);
  return structuredClone(mockHistory);
}

export async function clearUnpinnedHistory(): Promise<HistoryEntry[]> {
  if (isTauri()) return invokeTauri<HistoryEntry[]>('clear_unpinned_history');
  mockHistory = mockHistory.filter((item) => item.pinned);
  return structuredClone(mockHistory);
}

export async function windowMinimize(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('window_minimize');
}

export async function windowHideToTray(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('window_hide_to_tray');
}

export async function hideCapsule(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('hide_capsule');
}

export async function hidePopover(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('hide_popover');
}

export async function replaceSelection(text: string): Promise<void> {
  if (isTauri()) return invokeTauri<void>('replace_selection', { text });
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text).catch(() => {});
  }
}

export async function openTextInStudio(
  text: string,
  srcLang?: string,
  tgtLang?: string
): Promise<void> {
  if (isTauri()) {
    return invokeTauri<void>('open_text_in_studio', { text, srcLang, tgtLang });
  }
  emitMock('studio:load_text', { text, src_lang: srcLang, tgt_lang: tgtLang, tab: 'translate' });
}
