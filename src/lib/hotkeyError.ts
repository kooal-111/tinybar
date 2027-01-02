import type { HotkeyStatus } from '../types';
import { t } from './i18n';

const mac = /Macintosh|Mac OS X/.test(navigator.userAgent);
export const tabModifier = mac ? '⌘' : 'Ctrl';

export function formatShortcut(shortcut: string): string {
  const keys = shortcut.split('+').map(part => part.trim());
  if (!mac) return keys.join(' + ');
  const labels: Record<string, string> = {
    super: '⌘', cmd: '⌘', command: '⌘', meta: '⌘', ctrl: '⌃', control: '⌃',
    alt: '⌥', option: '⌥', shift: '⇧', space: 'Space', enter: '↩', escape: 'Esc',
  };
  return keys.map(key => labels[key.toLowerCase()] ?? key).join(' ');
}

export function tabIndexForShortcut(event: KeyboardEvent): number {
  if (event.isComposing || event.shiftKey || event.altKey || event.ctrlKey === event.metaKey) return -1;
  return ['Digit1', 'Digit2', 'Digit3', 'Digit4', 'Digit5'].indexOf(event.code);
}

export function hotkeyError(status: HotkeyStatus): string {
  const key = formatShortcut(status.shortcut);
  const problem = status.conflict;
  switch (problem?.kind) {
    case 'pending':
      return t('Ожидаем подтверждения сочетаний в системном окне.');
    case 'unavailable':
      return t('Глобальные клавиши недоступны в этом сеансе. Используйте окно TinyBar или меню трея.');
    case 'empty':
      return t('Сочетание клавиш не задано.');
    case 'reserved':
      return t('Эта клавиша зарезервирована для диктовки и OCR.');
    case 'duplicate':
      return t('Сочетание {key} уже назначено другой команде TinyBar.', { key });
    case 'invalid':
      return t('Не удалось распознать сочетание {key}.', { key }) + ' ' + problem.detail;
    case 'registration': {
      const message = t('Не удалось зарегистрировать {key}. Возможно, сочетание занято другим приложением.', { key });
      const hint = status.shortcut === 'Alt+Space' && /Windows/.test(navigator.userAgent)
        ? ' ' + t('Проверьте сочетание вызова PowerToys Run.') : '';
      return message + hint + ' ' + problem.detail;
    }
    default:
      return status.conflict_reason || t('Конфликт клавиши {key}', { key });
  }
}
