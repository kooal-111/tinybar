import { localizedError } from './diagnostics';
import { locale } from './i18n';
import type {
  AppSettings,
  AppUpdateInfo,
  AudioDeviceInfo,
  AudioLevelEvent,
  DictationErrorEvent,
  DictationResult,
  DictationStateEvent,
  DictationTranscriptEvent,
  DownloadProgressEvent,
  FileTranscribeOptions,
  FileTranscriptionResult,
  HistoryEntry,
  HotkeyStatus,
  MediaProgressEvent,
  ModelPackInfo,
  OcrRegionRequest,
  OcrResult,
  OcrSnapshotEvent,
  PopoverInitEvent,
  RamStatus,
  StartDictationOptions,
  StudioLoadTextEvent,
  SubtitlesOptions,
  SubtitlesStateEvent,
  SubtitlesUpdateEvent,
  TranslateChunkEvent,
  TranslateRequest,
  UpdateProgressEvent,
} from '../types';
import { baseLangCode, TRANSLATE_LANGUAGES } from '../types';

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
  'hotkeys:changed': HotkeyStatus[];
  'media:progress': MediaProgressEvent;
  'ocr:snapshot': OcrSnapshotEvent;
  'ocr:cleared': null;
  'subtitles:state': SubtitlesStateEvent;
  'subtitles:update': SubtitlesUpdateEvent;
  'updater:progress': UpdateProgressEvent;
}

export type UnlistenFn = () => void;

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Extracts a human-readable error message from both Tauri v2 string rejections
 * (`Result<T, String>`) and standard JavaScript `Error` objects.
 */
export function extractErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === 'string' && err.trim()) {
    return localizedError(err.trim(), fallback);
  }
  if (err instanceof Error && err.message.trim()) {
    return localizedError(err.message.trim(), fallback);
  }
  return fallback;
}

export const MEDIA_FILE_EXTENSIONS: readonly string[] = [
  'ogg',
  'oga',
  'mp3',
  'wav',
  'flac',
  'm4a',
  'aac',
  'mp4',
  'mkv',
  'webm',
  'mov',
];

export function isSupportedMediaPath(pathOrName: string): boolean {
  const clean = pathOrName.trim().toLowerCase();
  const dot = clean.lastIndexOf('.');
  if (dot < 0) return false;
  const ext = clean.slice(dot + 1);
  return MEDIA_FILE_EXTENSIONS.includes(ext);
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
  theme: new URLSearchParams(location.search).get('theme') === 'light' ? 'light' : 'dark',
  dictation_lang: 'auto',
  dictation_mode: 'toggle',
  pause_ms: 2000,
  auto_period_on_pause: false,
  vocab_enabled: true,
  custom_vocab: [
    'TinyBar',
    'Tauri',
    'TypeScript',
    'tinyasr',
    'tinytranslate',
    'Symphonia',
    'WebView2',
  ],
  mic_device: 'Default Microphone',
  loopback_device: null,
  cpu_threads: 8,
  idle_unload_minutes: 5,
  ui_language: new URLSearchParams(location.search).get('lang') || 'system',
  low_memory_webview: false,
  restore_clipboard: true,
  quick_paste_policy: 'allow',
  autostart: true,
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

let mockRam: RamStatus = {
  models_loaded: true,
  loaded_asr_packs: ['asr_en_ru_uk', 'asr_vad', 'asr_lid', 'asr_para'],
  loaded_tr_pairs: ['ru-en', 'en-ru'],
  process_ram_mb: 198,
  idle_seconds: 12,
};

function buildInitialMockModels(): ModelPackInfo[] {
  const corePacks: ModelPackInfo[] = [
    {
      id: 'asr_en_ru_uk',
      name: 'tinyasr: en-ru-uk',
      kind: 'asr',
      lang_code: 'ru',
      size_mb: 31.9,
      installed: true,
      starter: true,
      description: 'Распознавание речи (RU, EN, UK) с потоковым, вторым проходом и личным словарём',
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
      description: 'Автоопределение языка диктовки и файлов',
    },
    {
      id: 'asr_para',
      name: 'tinypar',
      kind: 'para',
      lang_code: null,
      size_mb: 0.7,
      installed: true,
      starter: true,
      description: 'Разбиение длинных расшифровок и промптов на абзацы',
    },
    {
      id: 'tr_core',
      name: 'tinytranslate: core',
      kind: 'translate_core',
      lang_code: null,
      size_mb: 24.0,
      installed: true,
      starter: true,
      description: 'Общее ядро локального переводчика на 82 языка (SharedCore)',
    },
  ];

  const seenBases = new Set<string>();
  const langPacks: ModelPackInfo[] = [];

  for (const lang of TRANSLATE_LANGUAGES) {
    const base = baseLangCode(lang.code);
    if (seenBases.has(base)) continue;
    seenBases.add(base);
    const isStarter = base === 'ru' || base === 'en';
    const cleanLabel = lang.label.replace(/\s+—\s+[^(]+/, '');
    langPacks.push({
      id: `tr_${base}`,
      name: `tinytranslate: ${cleanLabel}`,
      kind: 'translate_lang',
      lang_code: base,
      size_mb: isStarter ? (base === 'ru' ? 16.2 : 16.0) : 15.8,
      installed: isStarter,
      starter: isStarter,
      description: `Кодировщик и декодировщик для языка ${base.toUpperCase()}`,
    });
  }

  return [...corePacks, ...langPacks];
}

let mockModels: ModelPackInfo[] = buildInitialMockModels();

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
    kind: 'file',
    created_at: new Date(Date.now() - 8 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'en',
    source_text:
      'Голосовое из Telegram (telegram_voice_2027.ogg): Проверь дедупликацию сегментов Symphonia Opus и экспорт таймкодов в SRT.',
    result_text:
      'Verify Symphonia Opus segment deduplication and SRT timestamp export.',
    pinned: false,
  },
  {
    id: 'h-3',
    kind: 'ocr',
    created_at: new Date(Date.now() - 19 * 60_000).toISOString(),
    src_lang: 'en',
    tgt_lang: 'ru',
    source_text:
      'Error E0597: borrowed value does not live long enough — drop mutex guard before await.',
    result_text:
      'Ошибка E0597: заимствованное значение живёт недостаточно долго — освободите mutex guard перед точкой await.',
    pinned: false,
  },
  {
    id: 'h-4',
    kind: 'subtitles',
    created_at: new Date(Date.now() - 34 * 60_000).toISOString(),
    src_lang: 'en',
    tgt_lang: 'ru',
    source_text:
      'Notice how WASAPI loopback captures desktop audio with zero virtual cable drivers.',
    result_text:
      'Обратите внимание, как WASAPI Loopback захватывает системный звук ПК без виртуальных аудиокабелей.',
    pinned: false,
  },
  {
    id: 'h-5',
    kind: 'translate',
    created_at: new Date(Date.now() - 52 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'en',
    source_text: 'Мы выпустили <b>обновление 2.0</b> 🚀 — подробности в официальном канале.',
    result_text: 'We released <b>update 2.0</b> 🚀 — details in the official channel.',
    pinned: false,
  },
  {
    id: 'h-6',
    kind: 'voice',
    created_at: new Date(Date.now() - 95 * 60_000).toISOString(),
    src_lang: 'ru',
    tgt_lang: 'ru',
    source_text: 'Проверь расход памяти после сворачивания в трей.',
    result_text: 'Проверь расход памяти после сворачивания в трей.',
    pinned: false,
  },
];

let mockDownloadTimer: number | null = null;
let mockDictationTimer: number | null = null;
let mockDictationLevelTimer: number | null = null;
let mockTranslateTimer: number | null = null;
let mockMediaTimer: number | null = null;
let mockMediaCancelReject: (() => void) | null = null;
let mockSubtitlesTimer: number | null = null;
let mockSubtitlesLevelTimer: number | null = null;
let mockSubtitlesState: SubtitlesStateEvent = {
  active: false,
  paused: false,
  src_lang: 'en',
  tgt_lang: 'ru',
  device_name: 'Динамики (Realtek Audio) — WASAPI Loopback',
  error: null,
};
let mockSubtitlesLastSrc = '';
let mockSubtitlesLastTgt = '';
let mockUpdaterTimer: number | null = null;
let mockDictationStartedAt = 0;
let mockDictationCommitted = '';
let mockDictationTranslated: string | null = null;
let mockDictationOpts: StartDictationOptions | null = null;

export function getMockOcrSnapshotDataUrl(): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1440" height="900" viewBox="0 0 1440 900">
    <rect width="1440" height="900" fill="#181a1f"/>
    <rect x="0" y="0" width="1440" height="36" fill="#20232a"/>
    <circle cx="20" cy="18" r="5" fill="#60cdff"/>
    <text x="36" y="23" fill="#c9ccd1" font-family="Segoe UI, sans-serif" font-size="13" font-weight="600">VS Code — src-tauri/src/ocr.rs • TinyBar v0.2.0</text>
    <rect x="88" y="84" width="760" height="320" rx="10" fill="#23262e" stroke="#363b46"/>
    <text x="116" y="126" fill="#60cdff" font-family="Consolas, monospace" font-size="15">error[E0597]: \`guard\` does not live long enough</text>
    <text x="116" y="158" fill="#e5e7eb" font-family="Consolas, monospace" font-size="14">  --&gt; src-tauri/src/loopback.rs:142:18</text>
    <text x="116" y="192" fill="#9ca3af" font-family="Consolas, monospace" font-size="14">   |  note: drop the MutexGuard before crossing the async await boundary</text>
    <text x="116" y="226" fill="#6ccb5f" font-family="Consolas, monospace" font-size="14">   = help: clone the Arc&lt;AiRuntime&gt; handle before spawning worker thread</text>
    <rect x="888" y="84" width="464" height="320" rx="10" fill="#23262e" stroke="#363b46"/>
    <text x="916" y="128" fill="#f5f5f5" font-family="Segoe UI, sans-serif" font-size="17" font-weight="600">Release Notes — Documentation</text>
    <text x="916" y="164" fill="#c9ccd1" font-family="Segoe UI, sans-serif" font-size="14">Offline neural speech recognition and translation</text>
    <text x="916" y="190" fill="#c9ccd1" font-family="Segoe UI, sans-serif" font-size="14">runs locally on CPU with under 35 MB idle tray RAM.</text>
    <text x="916" y="228" fill="#a1a6ae" font-family="Segoe UI, sans-serif" font-size="13">Select any region on screen to recognize &amp; translate.</text>
    <rect x="88" y="436" width="1264" height="360" rx="10" fill="#202228" stroke="#323640"/>
    <text x="116" y="478" fill="#60cdff" font-family="Consolas, monospace" font-size="14">$ cargo test --manifest-path src-tauri/Cargo.toml</text>
    <text x="116" y="510" fill="#6ccb5f" font-family="Consolas, monospace" font-size="14">test media::tests::decodes_ogg_opus_voice_message ... ok (94.2x realtime)</text>
    <text x="116" y="540" fill="#6ccb5f" font-family="Consolas, monospace" font-size="14">test models::tests::verifies_starter_sha256_digests ... ok</text>
    <text x="116" y="570" fill="#6ccb5f" font-family="Consolas, monospace" font-size="14">test translator::tests::detects_82_languages_offline ... ok</text>
  </svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

function buildMockHotkeyStatuses(settings: AppSettings): HotkeyStatus[] {
  const entries: Array<[keyof AppSettings['hotkeys'], string]> = [
    ['quick_dictate', settings.hotkeys.quick_dictate],
    ['quick_dictate_en', settings.hotkeys.quick_dictate_en],
    ['translate_selection', settings.hotkeys.translate_selection],
    ['ocr_capture', settings.hotkeys.ocr_capture],
    ['live_subtitles', settings.hotkeys.live_subtitles],
    ['open_studio', settings.hotkeys.open_studio],
  ];
  const seen = new Set<string>();
  return entries.map(([action, shortcut]): HotkeyStatus => {
    const key = shortcut.trim().toLowerCase();
    const dup = seen.has(key);
    seen.add(key);
    return {
      action,
      shortcut,
      registered: !dup && key.length > 0,
      conflict: !key ? { kind: 'empty' } : dup ? { kind: 'duplicate' } : null,
      conflict_reason: null,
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

function stopMockSubtitlesTimers(): void {
  if (mockSubtitlesTimer !== null) {
    window.clearInterval(mockSubtitlesTimer);
    mockSubtitlesTimer = null;
  }
  if (mockSubtitlesLevelTimer !== null) {
    window.clearInterval(mockSubtitlesLevelTimer);
    mockSubtitlesLevelTimer = null;
  }
}

function ensureMockModelsLoaded(): void {
  if (!mockRam.models_loaded) {
    mockRam = {
      models_loaded: true,
      loaded_asr_packs: ['asr_en_ru_uk', 'asr_vad', 'asr_lid', 'asr_para'],
      loaded_tr_pairs: ['ru-en', 'en-ru'],
      process_ram_mb: 198,
      idle_seconds: 0,
    };
    emitMock('ram:status', mockRam);
  }
}

function detectMockLanguage(text: string, currentTgt: string): string {
  let cyrillic = 0;
  let latin = 0;
  let cjk = 0;
  let arabic = 0;
  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 0;
    if (cp >= 0x0400 && cp <= 0x052f) cyrillic += 1;
    else if ((cp >= 0x41 && cp <= 0x5a) || (cp >= 0x61 && cp <= 0x7a)) latin += 1;
    else if (cp >= 0x4e00 && cp <= 0x9fff) cjk += 1;
    else if (cp >= 0x0600 && cp <= 0x06ff) arabic += 1;
  }
  if (cjk > 0 && cjk >= latin) return 'zh';
  if (arabic > 0 && arabic >= latin) return 'ar';
  if (cyrillic > latin) return 'ru';
  if (latin > 0) return 'en';
  return baseLangCode(currentTgt) === 'ru' ? 'en' : 'ru';
}

function getMockTranslationText(req: TranslateRequest, effectiveSrc: string): string {
  const src = effectiveSrc.toLowerCase();
  const tgt = req.tgt_lang.toLowerCase();
  const text = req.text.trim();
  if (!text) return '';

  const isHtmlExampleRu =
    text.includes('обновление 2.0') || text.includes('t.me/channel') || text.includes('код доступа');
  const isHtmlExampleEn =
    text.includes('update 2.0') || text.includes('official channel') || text.includes('access code');
  const isReadmeEn = text.includes('Unload unused models to save memory');
  const isReadmeRu = text.includes('Выгружайте неиспользуемые модели');

  let out: string;
  if (isHtmlExampleRu && (tgt === 'en' || tgt === 'en-gb')) {
    out =
      'We released <b>update 2.0</b> 🚀 — details in <a href="https://t.me/channel">the official channel</a>, and the <spoiler>access code</spoiler> is inside.';
  } else if (isHtmlExampleEn && tgt === 'ru') {
    out =
      'Мы выпустили <b>обновление 2.0</b> 🚀 — подробности в <a href="https://t.me/channel">официальном канале</a>, а <spoiler>код доступа</spoiler> внутри.';
  } else if (isReadmeEn && tgt === 'ru') {
    out =
      'Выгружайте неиспользуемые модели для экономии памяти.';
  } else if (isReadmeRu && (tgt === 'en' || tgt === 'en-gb')) {
    out = 'Unload unused models to save memory.';
  } else if (src === 'ru' && (tgt === 'en' || tgt === 'en-gb')) {
    if (text.includes('авторизации')) {
      out =
        'Review the authentication handler on the backend, find the cause of the intermittent session drop during token refresh, and add a regression test without changing the public API.';
    } else if (text.includes('кэширование')) {
      out =
        'Add in-memory translation caching so repeated requests take under ten milliseconds, and verify that global hotkeys do not conflict with PowerToys.';
    } else if (text.includes('Symphonia')) {
      out =
        'Good afternoon! Verify pure-Rust Symphonia Opus decoding for Telegram voice messages, context biasing for IT terms in tinyasr, and timestamped SRT export without installing FFmpeg.';
    } else {
      out = `Translated (RU → EN): ${text}`;
    }
  } else if ((src === 'en' || src === 'en-gb') && tgt === 'ru') {
    out = `Перевод (EN → RU): ${text}`;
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
  const deliver = (value: TauriEventMap[K]) => {
    if (value && 'error' in value && value.error) {
      handler({ ...value, error: localizedError(value.error) });
    } else if (value && 'message' in value && event === 'dictation:error') {
      handler({ ...value, message: localizedError(value.message) });
    } else {
      handler(value);
    }
  };
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event');
    if (event === 'audio:level') {
      const { getCurrentWebviewWindow } = await import('@tauri-apps/api/webviewWindow');
      return listen<TauriEventMap[K]>(event, (ev) => deliver(ev.payload), {
        target: getCurrentWebviewWindow().label,
      });
    }
    const options = event === 'ocr:snapshot' || event === 'ocr:cleared' ? { target: 'ocr' } : undefined;
    return listen<TauriEventMap[K]>(event, (ev) => deliver(ev.payload), options);
  }
  let set = mockListeners.get(event);
  if (!set) {
    set = new Set();
    mockListeners.set(event, set);
  }
  const wrapped: MockListener = (payload) => deliver(payload as TauriEventMap[K]);
  set.add(wrapped);
  return () => {
    set?.delete(wrapped);
  };
}

// Register independently: a rejected or slow IPC subscription must not strand the others.
export function bindEvents(...subscriptions: Promise<UnlistenFn>[]): UnlistenFn {
  let disposed = false;
  const cleanups: UnlistenFn[] = [];
  for (const subscription of subscriptions) {
    void subscription.then((unlisten) => {
      if (disposed) unlisten();
      else cleanups.push(unlisten);
    }).catch((error) => console.error('Ошибка подписки Tauri', error));
  }
  return () => {
    disposed = true;
    for (const unlisten of cleanups) unlisten();
  };
}

// Only acknowledge the live React mount after all native subscriptions exist.
export function bindOverlayEvents(...subscriptions: Promise<UnlistenFn>[]): UnlistenFn {
  const unbind = bindEvents(...subscriptions);
  let disposed = false;
  if (isTauri()) {
    void Promise.all(subscriptions).then(async () => {
      const { getCurrentWebviewWindow } = await import('@tauri-apps/api/webviewWindow');
      const { emit } = await import('@tauri-apps/api/event');
      if (!disposed) await emit(`overlay-ready-${getCurrentWebviewWindow().label}`);
    }).catch((error) => console.error('Ошибка инициализации окна', error));
  }
  return () => {
    disposed = true;
    unbind();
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

export async function setSubtitlesClickThrough(enabled: boolean): Promise<void> {
  if (!isTauri()) return;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    await getCurrentWindow().setIgnoreCursorEvents(enabled);
  } catch {
    // Ignore when unsupported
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
    process_ram_mb: 31,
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
    if (pct >= 100) {
      if (mockDownloadTimer !== null) {
        window.clearInterval(mockDownloadTimer);
        mockDownloadTimer = null;
      }
      mockModels = mockModels.map((m) => (m.starter ? { ...m, installed: true } : m));
    }
    emitMock('download:progress', {
      pack_id: current.id,
      downloaded_bytes: Math.round((totalBytes * pct) / 100),
      total_bytes: totalBytes,
      percent: pct,
      stage,
      error: null,
    });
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
    pct = Math.min(100, pct + 20);
    const stage = pct < 86 ? 'downloading' : pct < 100 ? 'unpacking' : 'ready';
    if (pct >= 100) {
      if (mockDownloadTimer !== null) {
        window.clearInterval(mockDownloadTimer);
        mockDownloadTimer = null;
      }
      mockModels = mockModels.map((m) => (m.id === packId ? { ...m, installed: true } : m));
    }
    emitMock('download:progress', {
      pack_id: packId,
      downloaded_bytes: Math.round((totalBytes * pct) / 100),
      total_bytes: totalBytes,
      percent: pct,
      stage,
      error: null,
    });
  }, 140);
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
    { name: 'Микрофон (USB Condenser Mic)', is_default: false },
    { name: 'Realtek High Definition Audio', is_default: false },
  ];
}

export function synthesizeMockVoiceFrame(timeSec: number): {
  level: number;
  peak: number;
  bands: number[];
} {
  // Natural syllable envelope (~3.4 syllables/sec with micro-pauses)
  const syllable = Math.max(0, Math.sin(timeSec * 6.8) * 0.65 + Math.sin(timeSec * 2.9 + 0.8) * 0.45);
  const env = 0.16 + 0.72 * Math.pow(Math.min(1, syllable), 0.78);
  const f1Center = 3.2 + Math.sin(timeSec * 2.3) * 1.6; // shifting vowel F1 (bands 1..5)
  const f2Center = 8.4 + Math.cos(timeSec * 3.1) * 2.4; // shifting vowel F2 (bands 6..11)
  const sibilantBurst = Math.max(0, Math.sin(timeSec * 11.5 - 1.1)); // occasional consonant crispness

  const bands: number[] = [];
  let sum = 0;
  let peak = 0;
  for (let b = 0; b < 16; b++) {
    const f1 = Math.exp(-Math.pow((b - f1Center) / 2.2, 2));
    const f2 = Math.exp(-Math.pow((b - f2Center) / 2.6, 2)) * 0.86;
    const sib = b >= 11 ? Math.pow(sibilantBurst, 3) * 0.78 : 0;
    const jitter = (Math.sin(timeSec * 17.3 + b * 1.7) * 0.5 + 0.5) * 0.12;
    const val = Math.max(0.03, Math.min(1, env * (f1 * 0.75 + f2 * 0.6 + jitter) + sib));
    bands.push(Number(val.toFixed(3)));
    sum += val;
    if (val > peak) peak = val;
  }
  const level = Number(Math.min(1, (sum / 16) * 1.15).toFixed(3));
  return { level, peak: Number(Math.min(1, Math.max(level, peak)).toFixed(3)), bands };
}

let mockMicTestTimer: number | null = null;

export async function startMicTest(deviceName?: string | null): Promise<void> {
  if (isTauri()) {
    return invokeTauri<void>('start_mic_test', { deviceName: deviceName ?? null });
  }
  if (mockMicTestTimer !== null) {
    window.clearInterval(mockMicTestTimer);
  }
  const t0 = performance.now();
  mockMicTestTimer = window.setInterval(() => {
    const frame = synthesizeMockVoiceFrame((performance.now() - t0) / 1000);
    emitMock('audio:level', { ...frame, source: 'mic_test' });
  }, 42);
}

export async function stopMicTest(): Promise<void> {
  if (isTauri()) {
    return invokeTauri<void>('stop_mic_test');
  }
  if (mockMicTestTimer !== null) {
    window.clearInterval(mockMicTestTimer);
    mockMicTestTimer = null;
  }
  emitMock('audio:level', {
    level: 0,
    peak: 0,
    bands: new Array<number>(16).fill(0),
    source: 'mic_test',
  });
}

export async function listLoopbackDevices(): Promise<AudioDeviceInfo[]> {
  if (isTauri()) return invokeTauri<AudioDeviceInfo[]>('list_loopback_devices');
  return [
    { name: 'Динамики (Realtek Audio) — WASAPI Loopback', is_default: true },
    { name: 'Наушники (USB DAC) — WASAPI Loopback', is_default: false },
    { name: 'Монитор HDMI Audio — WASAPI Loopback', is_default: false },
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
    dictation_mode: mockSettings.dictation_mode,
    translate_to_en: opts.translate_to_en,
    detected_lang: 'ru',
    elapsed_ms: 0,
    target_window_title: opts.mode === 'quick' ? 'VS Code — README.md' : undefined,
  });

  mockDictationLevelTimer = window.setInterval(() => {
    const frame = synthesizeMockVoiceFrame((Date.now() - mockDictationStartedAt) / 1000);
    emitMock('audio:level', { ...frame, source: 'mic' });
  }, 45);

  mockDictationTimer = window.setInterval(() => {
    if (idx >= ruWords.length) {
      mockDictationCommitted = sampleRu;
      mockDictationTranslated = opts.translate_to_en ? sampleEn : null;
      emitMock('dictation:transcript', {
        mode: opts.mode,
        committed: mockDictationCommitted,
        partial: '',
        translated: mockDictationTranslated,
        detected_lang: 'ru',
      });
      stopMockDictationTimers();
      emitMock('dictation:state', {
        recording: false,
        mode: opts.mode,
        dictation_mode: mockSettings.dictation_mode,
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
      mode: opts.mode,
      committed: committedSlice,
      partial: partialWord,
      translated: mockDictationTranslated,
      detected_lang: 'ru',
    });
    emitMock('dictation:state', {
      recording: true,
      mode: opts.mode,
      dictation_mode: mockSettings.dictation_mode,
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
    dictation_mode: mockSettings.dictation_mode,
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
    dictation_mode: mockSettings.dictation_mode,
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
  const detectedSrc =
    req.src_lang.toLowerCase() === 'auto'
      ? detectMockLanguage(req.text, req.tgt_lang)
      : req.src_lang.toLowerCase();
  const target = getMockTranslationText(req, detectedSrc);
  const start = Date.now();
  const tokens = target.split(/(\s+)/);
  const delay = req.beam === 1 ? 14 : req.beam === 2 ? 20 : 26;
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
          elapsed_ms: Math.max(85, Date.now() - start),
          detected_src_lang: detectedSrc,
        });
        if (req.record_history !== false && req.text.trim()) {
          mockHistory = [
            {
              id: `h-${Date.now()}`,
              kind: 'translate',
              created_at: new Date().toISOString(),
              src_lang: detectedSrc,
              tgt_lang: req.tgt_lang,
              source_text: req.text,
              result_text: target,
              pinned: false,
            },
            ...mockHistory.slice(0, 49),
          ];
        }
        resolve(target);
        return;
      }
      acc += tokens[i++];
      emitMock('translate:chunk', {
        request_id: req.request_id,
        text: acc,
        done: false,
        elapsed_ms: Date.now() - start,
        detected_src_lang: detectedSrc,
      });
    }, delay);
  });
}

export async function pickMediaFile(): Promise<string | null> {
  if (isTauri()) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const selected = await open({
      multiple: false,
      filters: [
        {
          name: 'Аудио и видео',
          extensions: [...MEDIA_FILE_EXTENSIONS],
        },
      ],
    });
    if (Array.isArray(selected)) return selected[0] ?? null;
    return selected ?? null;
  }
  return 'telegram_voice_2027.ogg';
}

export async function transcribeMediaFile(
  opts: FileTranscribeOptions
): Promise<FileTranscriptionResult> {
  if (isTauri()) {
    return invokeTauri<FileTranscriptionResult>('transcribe_media_file', { opts });
  }
  ensureMockModelsLoaded();
  if (mockMediaTimer !== null) {
    window.clearInterval(mockMediaTimer);
    mockMediaTimer = null;
  }

  const rawName = opts.path.split(/[\\/]/).pop() || 'telegram_voice_2027.ogg';
  const lower = rawName.toLowerCase();
  const decoderUsed =
    lower.endsWith('.ogg') || lower.endsWith('.oga')
      ? 'Symphonia Opus'
      : lower.endsWith('.mp4') || lower.endsWith('.m4a') || lower.endsWith('.mov')
        ? 'Symphonia AAC/ISOMP4'
        : lower.endsWith('.mkv') || lower.endsWith('.webm')
          ? 'Symphonia Matroska/WebM'
          : 'Symphonia Audio';

  const segments = [
    {
      start_ms: 0,
      end_ms: 14_200,
      text: 'Добрый день! Проверяем чистый Rust-декодер Symphonia Opus для голосовых сообщений из Telegram без установки FFmpeg.',
    },
    {
      start_ms: 14_200,
      end_ms: 31_600,
      text: 'Контекстный словарь tinyasr повышает точность распознавания терминов TypeScript, Tauri, WebView2 и PostgreSQL прямо во время потокового beam search.',
    },
    {
      start_ms: 31_600,
      end_ms: 48_400,
      text: 'Готовую расшифровку можно скопировать сплошным текстом, экспортировать с таймкодами SRT или сразу перевести на любой из восьмидесяти двух языков.',
    },
  ];
  const fullText = segments.map((s) => s.text).join('\n\n');
  const wantTranslate = Boolean(opts.translate_to && opts.translate_to.trim());
  const tgt = (opts.translate_to || '').trim().toLowerCase();
  const translatedText = wantTranslate
    ? tgt === 'en' || tgt === 'en-gb'
      ? 'Good afternoon! We are verifying the pure-Rust Symphonia Opus decoder for Telegram voice messages without installing FFmpeg.\n\nThe tinyasr context vocabulary boosts recognition accuracy for TypeScript, Tauri, WebView2, and PostgreSQL terms directly during streaming beam search.\n\nThe finished transcript can be copied as plain text, exported with SRT timestamps, or translated immediately into any of eighty-two languages.'
      : `[RU → ${tgt.toUpperCase()}] ${fullText}`
    : null;

  const jobId = `media-${Date.now()}`;
  const startedAt = Date.now();
  let pct = 0;

  return new Promise<FileTranscriptionResult>((resolve, reject) => {
    mockMediaCancelReject = () => {
      mockMediaCancelReject = null;
      emitMock('media:progress', {
        job_id: jobId,
        file_name: rawName,
        stage: 'cancelled',
        percent: pct,
        segments_count: 0,
        elapsed_ms: Date.now() - startedAt,
        error: null,
      });
      reject(new Error('Расшифровка файла отменена'));
    };

    mockMediaTimer = window.setInterval(() => {
      pct = Math.min(100, pct + 16);
      const stage: MediaProgressEvent['stage'] =
        pct < 28
          ? 'decoding'
          : pct < (wantTranslate ? 80 : 100)
            ? 'transcribing'
            : pct < 100
              ? 'translating'
              : 'done';
      const segCount = Math.min(segments.length, Math.ceil((pct / 100) * segments.length));

      emitMock('media:progress', {
        job_id: jobId,
        file_name: rawName,
        stage,
        percent: pct,
        segments_count: segCount,
        elapsed_ms: Date.now() - startedAt,
        error: null,
      });

      if (pct >= 100) {
        if (mockMediaTimer !== null) {
          window.clearInterval(mockMediaTimer);
          mockMediaTimer = null;
        }
        mockMediaCancelReject = null;
        const result: FileTranscriptionResult = {
          file_name: rawName,
          file_path: opts.path,
          duration_ms: 48_400,
          processing_ms: 514,
          speedup_x: 94.2,
          detected_lang: opts.lang === 'auto' ? 'ru' : opts.lang,
          full_text: fullText,
          translated_text: translatedText,
          segments,
          decoder_used: decoderUsed,
        };
        mockHistory = [
          {
            id: `h-${Date.now()}`,
            kind: 'file',
            created_at: new Date().toISOString(),
            src_lang: result.detected_lang,
            tgt_lang: wantTranslate ? tgt : result.detected_lang,
            source_text: `${rawName}: ${fullText}`,
            result_text: translatedText ?? fullText,
            pinned: false,
          },
          ...mockHistory.slice(0, 49),
        ];
        resolve(result);
      }
    }, 115);
  });
}

export async function cancelMediaTranscription(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('cancel_media_transcription');
  if (mockMediaTimer !== null) {
    window.clearInterval(mockMediaTimer);
    mockMediaTimer = null;
  }
  if (mockMediaCancelReject) {
    mockMediaCancelReject();
  }
}

export async function exportTranscriptFile(
  defaultBaseName: string,
  ext: 'txt' | 'srt',
  content: string
): Promise<boolean> {
  const safeBase =
    defaultBaseName.replace(/\.[^/.\\]+$/, '').replace(/[<>:"/\\|?*]+/g, '_') ||
    'transcript';
  const suggested = `${safeBase}.${ext}`;

  if (isTauri()) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const chosen = await save({
      defaultPath: suggested,
      filters: [
        ext === 'srt'
          ? { name: 'Субтитры SubRip (.srt)', extensions: ['srt'] }
          : { name: 'Текстовый файл (.txt)', extensions: ['txt'] },
      ],
    });
    if (!chosen) return false;
    const finalPath = chosen.toLowerCase().endsWith(`.${ext}`)
      ? chosen
      : `${chosen}.${ext}`;
    await invokeTauri<void>('save_export_file', {
      path: finalPath,
      content,
    });
    return true;
  }

  if (typeof document !== 'undefined') {
    const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = suggested;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    return true;
  }
  return false;
}

export async function startOcrCapture(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('start_ocr_capture');
  emitMock('ocr:snapshot', {
    image_data_url: getMockOcrSnapshotDataUrl(),
    origin_x: 0,
    origin_y: 0,
    width: 1440,
    height: 900,
    scale_factor: typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1,
  });
}

export async function submitOcrSelection(rect: OcrRegionRequest): Promise<OcrResult> {
  if (isTauri()) return invokeTauri<OcrResult>('submit_ocr_selection', { rect });
  ensureMockModelsLoaded();
  const recognized =
    rect.x > 700
      ? 'Offline neural speech recognition and translation runs locally on CPU with under 35 MB idle tray RAM.'
      : 'error[E0597]: `guard` does not live long enough — drop the MutexGuard before crossing the async await boundary.';
  const tgtLang =
    baseLangCode(mockSettings.default_tgt_lang || 'ru') === 'en'
      ? 'ru'
      : mockSettings.default_tgt_lang || 'ru';
  const translated =
    rect.x > 700
      ? 'Локальное нейросетевое распознавание речи и перевод работают оффлайн на CPU, занимая менее 35 МБ RAM в системном трее.'
      : 'ошибка[E0597]: значение `guard` живёт недостаточно долго — освободите MutexGuard перед пересечением границы async await.';

  const result: OcrResult = {
    recognized_text: recognized,
    detected_lang: 'en',
    translated_text: translated,
    tgt_lang: tgtLang,
    elapsed_ms: 138,
  };

  mockHistory = [
    {
      id: `h-${Date.now()}`,
      kind: 'ocr',
      created_at: new Date().toISOString(),
      src_lang: result.detected_lang,
      tgt_lang: result.tgt_lang,
      source_text: result.recognized_text,
      result_text: result.translated_text ?? result.recognized_text,
      pinned: false,
    },
    ...mockHistory.slice(0, 49),
  ];

  emitMock('popover:init', {
    request_id: `ocr-${Date.now()}`,
    source_text: result.recognized_text,
    src_lang: result.detected_lang,
    tgt_lang: result.tgt_lang,
    translated_text: result.translated_text ?? '',
    is_html: false,
    elapsed_ms: result.elapsed_ms,
    loading: false,
    error: null,
  });

  return result;
}

export async function cancelOcrCapture(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('cancel_ocr_capture');
}

export async function startLiveSubtitles(opts: SubtitlesOptions): Promise<void> {
  if (isTauri()) return invokeTauri<void>('start_live_subtitles', { opts });
  stopMockSubtitlesTimers();
  ensureMockModelsLoaded();

  mockSubtitlesState = {
    active: true,
    paused: false,
    src_lang: opts.src_lang,
    tgt_lang: opts.tgt_lang,
    device_name: opts.device_name || 'Динамики (Realtek Audio) — WASAPI Loopback',
    error: null,
  };
  emitMock('subtitles:state', structuredClone(mockSubtitlesState));

  const lines: Array<{ committed: string; partial: string; ru: string }> = [
    {
      committed: 'WASAPI loopback captures system audio directly from your render endpoint',
      partial: 'with zero latency overhead…',
      ru: 'WASAPI Loopback захватывает системный звук напрямую с устройства вывода без лишней задержки…',
    },
    {
      committed: 'Every committed phrase is translated offline by tinytranslate on CPU.',
      partial: 'No audio ever leaves this PC.',
      ru: 'Каждая завершённая фраза переводится оффлайн через tinytranslate на CPU — звук не покидает ваш ПК.',
    },
    {
      committed: 'You can lock the floating bar for click-through mode over fullscreen video.',
      partial: '',
      ru: 'Плавающую панель можно закрепить в режиме сквозных кликов поверх полноэкранного видео.',
    },
  ];

  let step = 0;
  const startedAt = Date.now();

  const emitLine = (idx: number) => {
    const item = lines[idx % lines.length];
    mockSubtitlesLastSrc = [item.committed, item.partial].filter(Boolean).join(' ');
    mockSubtitlesLastTgt =
      baseLangCode(opts.tgt_lang) === 'ru'
        ? item.ru
        : `[${opts.src_lang.toUpperCase()} → ${opts.tgt_lang.toUpperCase()}] ${mockSubtitlesLastSrc}`;
    emitMock('subtitles:update', {
      committed_source: item.committed,
      partial_source: item.partial,
      translated: mockSubtitlesLastTgt,
      detected_lang: opts.src_lang === 'auto' ? 'en' : opts.src_lang,
      audio_level: 0.56,
      elapsed_ms: Date.now() - startedAt,
    });
  };

  emitLine(0);

  mockSubtitlesLevelTimer = window.setInterval(() => {
    if (mockSubtitlesState.paused || !mockSubtitlesState.active) return;
    const item = lines[step % lines.length];
    const frame = synthesizeMockVoiceFrame((Date.now() - startedAt) / 1000);
    emitMock('audio:level', { ...frame, source: 'loopback' });
    emitMock('subtitles:update', {
      committed_source: item.committed,
      partial_source: item.partial,
      translated: mockSubtitlesLastTgt,
      detected_lang: opts.src_lang === 'auto' ? 'en' : opts.src_lang,
      audio_level: frame.level,
      elapsed_ms: Date.now() - startedAt,
    });
  }, 95);

  mockSubtitlesTimer = window.setInterval(() => {
    if (mockSubtitlesState.paused || !mockSubtitlesState.active) return;
    step += 1;
    emitLine(step);
  }, 3200);
}

export async function pauseLiveSubtitles(paused: boolean): Promise<void> {
  if (isTauri()) return invokeTauri<void>('pause_live_subtitles', { paused });
  mockSubtitlesState = {
    ...mockSubtitlesState,
    paused,
  };
  emitMock('subtitles:state', structuredClone(mockSubtitlesState));
}

export async function stopLiveSubtitles(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('stop_live_subtitles');
  stopMockSubtitlesTimers();
  if (mockSubtitlesState.active && mockSubtitlesLastTgt) {
    mockHistory = [
      {
        id: `h-${Date.now()}`,
        kind: 'subtitles',
        created_at: new Date().toISOString(),
        src_lang: mockSubtitlesState.src_lang === 'auto' ? 'en' : mockSubtitlesState.src_lang,
        tgt_lang: mockSubtitlesState.tgt_lang,
        source_text: mockSubtitlesLastSrc,
        result_text: mockSubtitlesLastTgt,
        pinned: false,
      },
      ...mockHistory.slice(0, 49),
    ];
  }
  mockSubtitlesState = {
    ...mockSubtitlesState,
    active: false,
    paused: false,
  };
  emitMock('subtitles:state', structuredClone(mockSubtitlesState));
}

export async function checkAppUpdate(): Promise<AppUpdateInfo> {
  if (isTauri()) {
    const info = await invokeTauri<AppUpdateInfo>('check_app_update');
    const version = info.available ? info.latest_version : info.current_version;
    const label = info.available
      ? {ru:'Доступно обновление', en:'Update available', de:'Update verfügbar', es:'Actualización disponible', zh:'可用更新'}
      : {ru:'Установленная версия', en:'Installed version', de:'Installierte Version', es:'Versión instalada', zh:'已安装版本'};
    return { ...info, status_message: label[locale()] + ' · TinyBar v' + version };
  }
  emitMock('updater:progress', {
    downloaded_bytes: 0,
    total_bytes: 0,
    percent: 100,
    stage: 'done',
    error: null,
  });
  return {
    current_version: '0.2.0',
    available: false,
    latest_version: '0.2.0',
    notes:
      'Контекстный словарь tinyasr, Drag & Drop расшифровка аудио/видео (Symphonia Opus), 82 языка tinytranslate с автопереводом, OCR области экрана и живые субтитры звука ПК.',
    pub_date: new Date().toISOString(),
    status_message: 'TinyBar v0.2.0',
  };
}

export async function installAppUpdate(): Promise<void> {
  if (isTauri()) return invokeTauri<void>('install_app_update');
  if (mockUpdaterTimer !== null) window.clearInterval(mockUpdaterTimer);
  const totalBytes = 14 * 1024 * 1024;
  let pct = 0;
  mockUpdaterTimer = window.setInterval(() => {
    pct = Math.min(100, pct + 25);
    const stage: UpdateProgressEvent['stage'] =
      pct < 80 ? 'downloading' : pct < 100 ? 'installing' : 'done';
    emitMock('updater:progress', {
      downloaded_bytes: Math.round((totalBytes * pct) / 100),
      total_bytes: totalBytes,
      percent: pct,
      stage,
      error: null,
    });
    if (pct >= 100 && mockUpdaterTimer !== null) {
      window.clearInterval(mockUpdaterTimer);
      mockUpdaterTimer = null;
    }
  }, 160);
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
