export type ThemeMode = 'system' | 'dark' | 'light';
export type WindowMode = 'main' | 'capsule' | 'popover';
export type MainTab = 'studio' | 'translate' | 'history' | 'settings';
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
export type HistoryKind = 'voice' | 'voice_en' | 'translate';
export type DownloadStage = 'downloading' | 'unpacking' | 'ready' | 'error' | 'cancelled';

export interface HotkeyConfig {
  quick_dictate: string;
  quick_dictate_en: string;
  translate_selection: string;
  open_studio: string;
}

export interface AppSettings {
  theme: ThemeMode;
  dictation_lang: string;
  dictation_mode: DictationMode;
  pause_ms: number;
  auto_period_on_pause: boolean;
  mic_device: string | null;
  cpu_threads: number;
  idle_unload_minutes: number;
  restore_clipboard: boolean;
  autostart: boolean;
  default_src_lang: string;
  default_tgt_lang: string;
  translate_beam: TranslateBeam;
  translate_is_html: boolean;
  hotkeys: HotkeyConfig;
}

export interface HotkeyStatus {
  action: keyof HotkeyConfig | string;
  shortcut: string;
  registered: boolean;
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

export interface AudioLevelEvent {
  level: number;
}

export interface DictationStateEvent {
  recording: boolean;
  mode: DictationLaunchMode;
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
  tab: 'studio' | 'translate';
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
}

export const TRANSLATE_LANGUAGES: LanguageOption[] = [
  { code: 'ru', label: 'Русский (RU)', short: 'RU' },
  { code: 'en', label: 'Английский (EN-US)', short: 'EN' },
  { code: 'en-gb', label: 'Английский (EN-GB)', short: 'EN-GB' },
  { code: 'uk', label: 'Украинский (UK)', short: 'UK' },
  { code: 'de', label: 'Немецкий (DE)', short: 'DE' },
  { code: 'fr', label: 'Французский (FR)', short: 'FR' },
  { code: 'es', label: 'Испанский (ES)', short: 'ES' },
  { code: 'zh', label: 'Китайский (ZH)', short: 'ZH' },
  { code: 'ja', label: 'Японский (JA)', short: 'JA' },
  { code: 'ko', label: 'Корейский (KO)', short: 'KO' },
  { code: 'pl', label: 'Польский (PL)', short: 'PL' },
  { code: 'it', label: 'Итальянский (IT)', short: 'IT' },
  { code: 'pt', label: 'Португальский (PT)', short: 'PT' },
  { code: 'tr', label: 'Турецкий (TR)', short: 'TR' },
];

export const DICTATION_LANGUAGES: LanguageOption[] = [
  { code: 'auto', label: 'Авто (RU / EN)', short: 'Авто' },
  { code: 'ru', label: 'Русский (RU)', short: 'RU' },
  { code: 'en', label: 'Английский (EN)', short: 'EN' },
  { code: 'uk', label: 'Украинский (UK)', short: 'UK' },
];

export function formatLangShort(code: string): string {
  const found = TRANSLATE_LANGUAGES.find((l) => l.code === code.toLowerCase());
  return found ? found.short : code.toUpperCase();
}

export function formatSizeMb(mb: number): string {
  if (mb < 1) {
    return `${mb.toFixed(1).replace('.', ',')} МБ`;
  }
  return `${(Math.round(mb * 10) / 10).toString().replace('.', ',')} МБ`;
}

export function formatSecondsRu(ms: number): string {
  const sec = Math.max(0, ms / 1000);
  return `${sec.toFixed(2).replace('.', ',')} сек`;
}

export function pluralRu(n: number, one: string, few: string, many: string): string {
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
