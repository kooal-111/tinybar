import { locale, t } from './lib/i18n';
export type ThemeMode = 'system' | 'dark' | 'light';
export type WindowMode = 'main' | 'capsule' | 'popover' | 'ocr' | 'subtitles';
export type MainTab = 'studio' | 'translate' | 'media' | 'history' | 'settings';
export type PromptPreset = 'raw' | 'agent' | 'short';
export type DictationMode = 'toggle' | 'hold';
export type DictationLaunchMode = 'studio' | 'quick';
export type TranslateBeam = 1 | 2 | 4;
export type TranslateTone = 'neutral' | 'informal' | 'formal';
export type GenderOption = 'none' | 'm' | 'f';
export type ModelKind =
  | 'asr'
  | 'vad'
  | 'lid'
  | 'par'
  | 'para'
  | 'tr_core'
  | 'tr_lang'
  | 'translate_core'
  | 'translate_lang';
export type HistoryKind = 'voice' | 'voice_en' | 'translate' | 'file' | 'ocr' | 'subtitles';
export type DownloadStage = 'downloading' | 'unpacking' | 'ready' | 'error' | 'cancelled';

export interface HotkeyConfig {
  quick_dictate: string;
  quick_dictate_en: string;
  translate_selection: string;
  open_studio: string;
  ocr_capture: string;
  live_subtitles: string;
}

export interface AppSettings {
  theme: ThemeMode;
  dictation_lang: string;
  dictation_mode: DictationMode;
  pause_ms: number;
  auto_period_on_pause: boolean;
  vocab_enabled: boolean;
  custom_vocab: string[];
  mic_device: string | null;
  loopback_device: string | null;
  cpu_threads: number;
  idle_unload_minutes: number;
  ui_language: string;
  low_memory_webview: boolean;
  restore_clipboard: boolean;
  quick_paste_policy: 'allow' | 'ask' | 'never';
  autostart: boolean;
  sound_cues: boolean;
  default_src_lang: string;
  default_tgt_lang: string;
  translate_beam: TranslateBeam;
  translate_is_html: boolean;
  translate_auto: boolean;
  subtitles_src_lang: string;
  subtitles_tgt_lang: string;
  hotkeys: HotkeyConfig;
}

export interface HotkeyStatus {
  action: keyof HotkeyConfig | string;
  shortcut: string;
  registered: boolean;
  conflict?:
    | { kind: 'pending' | 'unavailable' | 'empty' | 'reserved' | 'duplicate' }
    | { kind: 'invalid' | 'registration'; detail: string }
    | null;
  conflict_reason: string | null;
}

export interface RamStatus {
  models_loaded: boolean;
  loaded_asr_packs: string[];
  loaded_tr_pairs: string[];
  process_ram_mb: number;
  idle_seconds: number;
}

export interface ModelPackInfo {
  id: string;
  name: string;
  kind: ModelKind;
  lang_code: string | null;
  size_mb: number;
  installed: boolean;
  starter: boolean;
  description: string;
}

export interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
}

export interface StartDictationOptions {
  lang: string;
  translate_to_en: boolean;
  mode: DictationLaunchMode;
  preset?: string;
}

export interface DictationResult {
  text: string;
  translated_text: string | null;
  detected_lang: string;
  duration_ms: number;
}

export interface TranslateRequest {
  request_id: string;
  src_lang: string;
  tgt_lang: string;
  text: string;
  is_html: boolean;
  beam: number;
  tone: TranslateTone;
  speaker_gender: GenderOption;
  addressee_gender: GenderOption;
  plural_you: boolean;
  record_history?: boolean;
}

export interface HistoryEntry {
  id: string;
  kind: HistoryKind;
  created_at: string;
  src_lang: string;
  tgt_lang: string;
  source_text: string;
  result_text: string;
  pinned: boolean;
}

export interface TranscriptSegment {
  start_ms: number;
  end_ms: number;
  text: string;
}

export interface FileTranscribeOptions {
  path: string;
  lang: string;
  translate_to?: string | null;
}

export interface FileTranscriptionResult {
  file_name: string;
  file_path: string;
  duration_ms: number;
  processing_ms: number;
  speedup_x: number;
  detected_lang: string;
  full_text: string;
  translated_text: string | null;
  segments: TranscriptSegment[];
  decoder_used: string;
}

export interface MediaProgressEvent {
  job_id: string;
  file_name: string;
  stage: 'decoding' | 'transcribing' | 'translating' | 'done' | 'cancelled' | 'error';
  percent: number;
  segments_count: number;
  elapsed_ms: number;
  error: string | null;
}

export interface OcrSnapshotEvent {
  image_data_url: string;
  origin_x: number;
  origin_y: number;
  width: number;
  height: number;
  scale_factor: number;
}

export interface OcrRegionRequest {
  x: number;
  y: number;
  width: number;
  height: number;
  scale_factor: number;
}

export interface OcrResult {
  recognized_text: string;
  detected_lang: string;
  translated_text: string | null;
  tgt_lang: string;
  elapsed_ms: number;
}

export interface SubtitlesOptions {
  src_lang: string;
  tgt_lang: string;
  device_name?: string | null;
}

export interface SubtitlesStateEvent {
  active: boolean;
  paused: boolean;
  src_lang: string;
  tgt_lang: string;
  device_name: string | null;
  error: string | null;
}

export interface SubtitlesUpdateEvent {
  committed_source: string;
  partial_source: string;
  translated: string;
  detected_lang: string | null;
  audio_level: number;
  elapsed_ms: number;
}

export interface AppUpdateInfo {
  current_version: string;
  available: boolean;
  latest_version: string | null;
  notes: string | null;
  pub_date: string | null;
  status_message: string;
}

export interface UpdateProgressEvent {
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  stage: 'checking' | 'downloading' | 'installing' | 'done' | 'error';
  error: string | null;
}

export interface AudioLevelEvent {
  level: number;
  peak?: number;
  bands?: number[];
  source?: 'mic' | 'loopback' | 'mic_test' | string;
}

export interface DictationStateEvent {
  recording: boolean;
  mode: DictationLaunchMode;
  dictation_mode?: DictationMode;
  translate_to_en: boolean;
  detected_lang: string | null;
  elapsed_ms: number;
  target_window_title?: string;
}

export interface DictationTranscriptEvent {
  mode?: DictationLaunchMode;
  committed: string;
  partial: string;
  translated: string | null;
  detected_lang: string | null;
}

export interface DictationErrorEvent {
  message: string;
}

export interface TranslateChunkEvent {
  request_id: string;
  text: string;
  done: boolean;
  elapsed_ms: number;
  detected_src_lang?: string;
}

export interface PopoverInitEvent {
  request_id?: string;
  source_text: string;
  src_lang: string;
  tgt_lang: string;
  translated_text: string;
  is_html: boolean;
  elapsed_ms: number;
  loading?: boolean;
  error?: string | null;
}

export interface StudioLoadTextEvent {
  text: string;
  src_lang?: string;
  tgt_lang?: string;
  tab: MainTab;
}

export interface DownloadProgressEvent {
  pack_id: string;
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  stage: DownloadStage;
  error: string | null;
}

export interface LanguageOption {
  code: string;
  label: string;
  short: string;
  baseCode?: string;
}

export const DEFAULT_IT_VOCAB: string[] = [
  'TinyBar',
  'Tauri',
  'TypeScript',
  'React',
  'Rust',
  'Vite',
  'Playwright',
  'Docker',
  'Kubernetes',
  'GitHub',
  'GitHub Actions',
  'PostgreSQL',
  'Supabase',
  'WebView2',
  'TON',
  'Telegram',
  'JSON',
  'REST API',
  'GraphQL',
  'CI/CD',
];

/**
 * Full 82+ language & regional variant catalog supported by `tinytranslate` (`models.json`).
 */
const names = new Map<string, Intl.DisplayNames>();
function localizedLanguage(option: LanguageOption): LanguageOption {
  const { label, code, short } = option;
  const variants: Record<string, string> = { en: 'en-US', pt: 'pt-BR', es: 'es-419', zh: 'zh-Hans', 'zh-tw': 'zh-Hant' };
  return {
    ...option,
    get short() { return code === 'auto' ? t('Авто') : short; },
    get label() {
      if (locale() === 'ru') return label;
      if (code === 'auto') return t(label);
      if (!Intl.DisplayNames) return short;
      const lang = locale();
      if (!names.has(lang)) names.set(lang, new Intl.DisplayNames([lang], { type: 'language' }));
      const tag = option.baseCode ? variants[code] ?? code : code;
      return (names.get(lang)?.of(tag) ?? code) + ' (' + short + ')';
    },
  };
}

export const TRANSLATE_LANGUAGES: LanguageOption[] = [
  { code: 'ru', label: 'Русский (RU)', short: 'RU', baseCode: 'ru' },
  { code: 'en', label: 'Английский — США (EN-US)', short: 'EN', baseCode: 'en' },
  { code: 'en-gb', label: 'Английский — Британия (EN-GB)', short: 'EN-GB', baseCode: 'en' },
  { code: 'uk', label: 'Украинский (UK)', short: 'UK', baseCode: 'uk' },
  { code: 'be', label: 'Белорусский (BE)', short: 'BE', baseCode: 'be' },
  { code: 'de', label: 'Немецкий (DE)', short: 'DE', baseCode: 'de' },
  { code: 'de-ch', label: 'Немецкий — Швейцария (DE-CH)', short: 'DE-CH', baseCode: 'de' },
  { code: 'fr', label: 'Французский (FR)', short: 'FR', baseCode: 'fr' },
  { code: 'fr-ca', label: 'Французский — Канада (FR-CA)', short: 'FR-CA', baseCode: 'fr' },
  { code: 'es', label: 'Испанский — Лат. Америка (ES)', short: 'ES', baseCode: 'es' },
  { code: 'es-es', label: 'Испанский — Испания (ES-ES)', short: 'ES-ES', baseCode: 'es' },
  { code: 'pt', label: 'Португальский — Бразилия (PT-BR)', short: 'PT', baseCode: 'pt' },
  { code: 'pt-pt', label: 'Португальский — Португалия (PT-PT)', short: 'PT-PT', baseCode: 'pt' },
  { code: 'it', label: 'Итальянский (IT)', short: 'IT', baseCode: 'it' },
  { code: 'zh', label: 'Китайский — Упрощённый (ZH-Hans)', short: 'ZH', baseCode: 'zh' },
  { code: 'zh-tw', label: 'Китайский — Традиционный (ZH-Hant)', short: 'ZH-TW', baseCode: 'zh' },
  { code: 'yue', label: 'Кантонский (YUE)', short: 'YUE', baseCode: 'yue' },
  { code: 'ja', label: 'Японский (JA)', short: 'JA', baseCode: 'ja' },
  { code: 'ko', label: 'Корейский (KO)', short: 'KO', baseCode: 'ko' },
  { code: 'tr', label: 'Турецкий (TR)', short: 'TR', baseCode: 'tr' },
  { code: 'ar', label: 'Арабский (AR)', short: 'AR', baseCode: 'ar' },
  { code: 'ar-eg', label: 'Арабский — Египет (AR-EG)', short: 'AR-EG', baseCode: 'ar' },
  { code: 'fa', label: 'Персидский / Фарси (FA)', short: 'FA', baseCode: 'fa' },
  { code: 'he', label: 'Иврит (HE)', short: 'HE', baseCode: 'he' },
  { code: 'pl', label: 'Польский (PL)', short: 'PL', baseCode: 'pl' },
  { code: 'cs', label: 'Чешский (CS)', short: 'CS', baseCode: 'cs' },
  { code: 'sk', label: 'Словацкий (SK)', short: 'SK', baseCode: 'sk' },
  { code: 'nl', label: 'Нидерландский (NL)', short: 'NL', baseCode: 'nl' },
  { code: 'sv', label: 'Шведский (SV)', short: 'SV', baseCode: 'sv' },
  { code: 'no', label: 'Норвежский (NO)', short: 'NO', baseCode: 'no' },
  { code: 'da', label: 'Датский (DA)', short: 'DA', baseCode: 'da' },
  { code: 'fi', label: 'Финский (FI)', short: 'FI', baseCode: 'fi' },
  { code: 'is', label: 'Исландский (IS)', short: 'IS', baseCode: 'is' },
  { code: 'hu', label: 'Венгерский (HU)', short: 'HU', baseCode: 'hu' },
  { code: 'ro', label: 'Румынский (RO)', short: 'RO', baseCode: 'ro' },
  { code: 'bg', label: 'Болгарский (BG)', short: 'BG', baseCode: 'bg' },
  { code: 'sr', label: 'Сербский — Кириллица (SR)', short: 'SR', baseCode: 'sr' },
  { code: 'sr-latn', label: 'Сербский — Латиница (SR-Latn)', short: 'SR-LATN', baseCode: 'sr' },
  { code: 'hr', label: 'Хорватский (HR)', short: 'HR', baseCode: 'hr' },
  { code: 'bs', label: 'Боснийский (BS)', short: 'BS', baseCode: 'bs' },
  { code: 'sl', label: 'Словенский (SL)', short: 'SL', baseCode: 'sl' },
  { code: 'mk', label: 'Македонский (MK)', short: 'MK', baseCode: 'mk' },
  { code: 'el', label: 'Греческий (EL)', short: 'EL', baseCode: 'el' },
  { code: 'lt', label: 'Литовский (LT)', short: 'LT', baseCode: 'lt' },
  { code: 'lv', label: 'Латышский (LV)', short: 'LV', baseCode: 'lv' },
  { code: 'et', label: 'Эстонский (ET)', short: 'ET', baseCode: 'et' },
  { code: 'sq', label: 'Албанский (SQ)', short: 'SQ', baseCode: 'sq' },
  { code: 'ca', label: 'Каталанский (CA)', short: 'CA', baseCode: 'ca' },
  { code: 'gl', label: 'Галисийский (GL)', short: 'GL', baseCode: 'gl' },
  { code: 'cy', label: 'Валлийский (CY)', short: 'CY', baseCode: 'cy' },
  { code: 'mt', label: 'Мальтийский (MT)', short: 'MT', baseCode: 'mt' },
  { code: 'af', label: 'Африкаанс (AF)', short: 'AF', baseCode: 'af' },
  { code: 'kk', label: 'Казахский (KK)', short: 'KK', baseCode: 'kk' },
  { code: 'uz', label: 'Узбекский — Латиница (UZ)', short: 'UZ', baseCode: 'uz' },
  { code: 'uz-cyrl', label: 'Узбекский — Кириллица (UZ-Cyrl)', short: 'UZ-CYRL', baseCode: 'uz' },
  { code: 'ky', label: 'Киргизский (KY)', short: 'KY', baseCode: 'ky' },
  { code: 'tg', label: 'Таджикский (TG)', short: 'TG', baseCode: 'tg' },
  { code: 'tk', label: 'Туркменский (TK)', short: 'TK', baseCode: 'tk' },
  { code: 'az', label: 'Азербайджанский (AZ)', short: 'AZ', baseCode: 'az' },
  { code: 'hy', label: 'Армянский (HY)', short: 'HY', baseCode: 'hy' },
  { code: 'ka', label: 'Грузинский (KA)', short: 'KA', baseCode: 'ka' },
  { code: 'tt', label: 'Татарский (TT)', short: 'TT', baseCode: 'tt' },
  { code: 'ba', label: 'Башкирский (BA)', short: 'BA', baseCode: 'ba' },
  { code: 'mn', label: 'Монгольский (MN)', short: 'MN', baseCode: 'mn' },
  { code: 'hi', label: 'Хинди (HI)', short: 'HI', baseCode: 'hi' },
  { code: 'bn', label: 'Бенгальский (BN)', short: 'BN', baseCode: 'bn' },
  { code: 'ur', label: 'Урду (UR)', short: 'UR', baseCode: 'ur' },
  { code: 'pa', label: 'Панджаби (PA)', short: 'PA', baseCode: 'pa' },
  { code: 'gu', label: 'Гуджарати (GU)', short: 'GU', baseCode: 'gu' },
  { code: 'mr', label: 'Маратхи (MR)', short: 'MR', baseCode: 'mr' },
  { code: 'ta', label: 'Тамильский (TA)', short: 'TA', baseCode: 'ta' },
  { code: 'te', label: 'Телугу (TE)', short: 'TE', baseCode: 'te' },
  { code: 'kn', label: 'Каннада (KN)', short: 'KN', baseCode: 'kn' },
  { code: 'ml', label: 'Малаялам (ML)', short: 'ML', baseCode: 'ml' },
  { code: 'or', label: 'Ория (OR)', short: 'OR', baseCode: 'or' },
  { code: 'as', label: 'Ассамский (AS)', short: 'AS', baseCode: 'as' },
  { code: 'si', label: 'Сингальский (SI)', short: 'SI', baseCode: 'si' },
  { code: 'ne', label: 'Непальский (NE)', short: 'NE', baseCode: 'ne' },
  { code: 'vi', label: 'Вьетнамский (VI)', short: 'VI', baseCode: 'vi' },
  { code: 'id', label: 'Индонезийский (ID)', short: 'ID', baseCode: 'id' },
  { code: 'ms', label: 'Малайский (MS)', short: 'MS', baseCode: 'ms' },
  { code: 'th', label: 'Тайский (TH)', short: 'TH', baseCode: 'th' },
  { code: 'lo', label: 'Лаосский (LO)', short: 'LO', baseCode: 'lo' },
  { code: 'km', label: 'Кхмерский (KM)', short: 'KM', baseCode: 'km' },
  { code: 'my', label: 'Бирманский (MY)', short: 'MY', baseCode: 'my' },
  { code: 'tl', label: 'Тагальский / Филиппинский (TL)', short: 'TL', baseCode: 'tl' },
  { code: 'jv', label: 'Яванский (JV)', short: 'JV', baseCode: 'jv' },
  { code: 'am', label: 'Амхарский (AM)', short: 'AM', baseCode: 'am' },
  { code: 'ku', label: 'Курдский (KU)', short: 'KU', baseCode: 'ku' },
  { code: 'ps', label: 'Пушту (PS)', short: 'PS', baseCode: 'ps' },
  { code: 'so', label: 'Сомалийский (SO)', short: 'SO', baseCode: 'so' },
].map(localizedLanguage);

export const SOURCE_TRANSLATE_LANGUAGES: LanguageOption[] = [
  localizedLanguage({ code: 'auto', label: 'Автоопределение (Авто)', short: 'АВТО' }),
  ...TRANSLATE_LANGUAGES,
];

export const DICTATION_LANGUAGES: LanguageOption[] = [
  { code: 'auto', label: 'Авто (RU / EN / UK)', short: 'Авто' },
  { code: 'ru', label: 'Русский (RU)', short: 'RU' },
  { code: 'en', label: 'Английский (EN)', short: 'EN' },
  { code: 'uk', label: 'Украинский (UK)', short: 'UK' },
  { code: 'de', label: 'Немецкий (DE)', short: 'DE' },
  { code: 'fr', label: 'Французский (FR)', short: 'FR' },
  { code: 'es', label: 'Испанский (ES)', short: 'ES' },
  { code: 'it', label: 'Итальянский (IT)', short: 'IT' },
  { code: 'pt', label: 'Португальский (PT)', short: 'PT' },
  { code: 'zh', label: 'Китайский (ZH)', short: 'ZH' },
  { code: 'ja', label: 'Японский (JA)', short: 'JA' },
  { code: 'ko', label: 'Корейский (KO)', short: 'KO' },
  { code: 'tr', label: 'Турецкий (TR)', short: 'TR' },
  { code: 'pl', label: 'Польский (PL)', short: 'PL' },
  { code: 'ar', label: 'Арабский (AR)', short: 'AR' },
  { code: 'kk', label: 'Казахский (KK)', short: 'KK' },
  { code: 'uz', label: 'Узбекский (UZ)', short: 'UZ' },
  { code: 'be', label: 'Белорусский (BE)', short: 'BE' },
  { code: 'hi', label: 'Хинди (HI)', short: 'HI' },
  { code: 'vi', label: 'Вьетнамский (VI)', short: 'VI' },
].map(localizedLanguage);

export function baseLangCode(code: string): string {
  const c = code.trim().toLowerCase();
  if (c === 'auto') return 'auto';
  const found = TRANSLATE_LANGUAGES.find((l) => l.code === c);
  if (found?.baseCode) return found.baseCode;
  return c.split('-')[0] || c;
}

export function formatLangShort(code: string): string {
  if (code.toLowerCase() === 'auto') return t('Авто').toUpperCase();
  const found = TRANSLATE_LANGUAGES.find((l) => l.code === code.toLowerCase());
  return found ? found.short : code.toUpperCase();
}

export function formatSizeMb(mb: number): string {
  const size = mb.toLocaleString(locale(), { minimumFractionDigits: mb < 1 ? 1 : 0, maximumFractionDigits: 1 });
  return size + ' ' + t('МБ');
}

export function formatSecondsRu(ms: number): string {
  const sec = Math.max(0, ms / 1000);
  return sec.toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + ' ' + t('сек');
}

export function pluralRu(n: number, one: string, few: string, many: string): string {
  if (locale() !== 'ru') return n + ' ' + t(n === 1 ? one : many);
  const abs = Math.abs(Math.floor(n)) % 100;
  const n1 = abs % 10;
  if (abs > 10 && abs < 20) return `${n} ${many}`;
  if (n1 > 1 && n1 < 5) return `${n} ${few}`;
  if (n1 === 1) return `${n} ${one}`;
  return `${n} ${many}`;
}

export function formatDurationClock(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const min = Math.floor(totalSec / 60);
  const sec = totalSec % 60;
  return `${String(min).padStart(2, '0')}:${String(sec).padStart(2, '0')}`;
}

export function formatTimestampSrt(ms: number): string {
  const clamped = Math.max(0, Math.floor(ms));
  const hrs = Math.floor(clamped / 3_600_000);
  const mins = Math.floor((clamped % 3_600_000) / 60_000);
  const secs = Math.floor((clamped % 60_000) / 1000);
  const millis = clamped % 1000;
  return `${String(hrs).padStart(2, '0')}:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')},${String(millis).padStart(3, '0')}`;
}
