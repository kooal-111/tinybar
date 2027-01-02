import { resolveLanguage } from './locale';
import main from '../locales/main';
import windows from '../locales/windows';
import media from '../locales/media';
import settings from '../locales/settings';
import hotkeys from '../locales/hotkeys';

const columns = { en: 0, de: 1, es: 2, zh: 3 } as const;
type Row = readonly [string, string, string, string];
const messages: Record<string, Row> = { ...main, ...windows, ...media, ...settings, ...hotkeys };

let current = resolveLanguage('system', navigator.language);
const listeners = new Set<() => void>();
export const locale = () => current;
export function subscribeLanguage(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
export function setLanguage(requested: string) {
  const next = resolveLanguage(requested || 'system', navigator.language);
  document.documentElement.lang = next === 'zh' ? 'zh-CN' : next;
  if (current === next) return;
  current = next;
  listeners.forEach(fn => fn());
}

export function t(source: string, values?: Record<string, string | number>): string {
  const text = current === 'ru' ? source : messages[source]?.[columns[current]] ?? source;
  return values ? text.replace(/\{(\w+)\}/g, (token, key: string) =>
    Object.hasOwn(values, key) ? String(values[key]) : token) : text;
}
