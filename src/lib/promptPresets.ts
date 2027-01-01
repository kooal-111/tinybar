import type { PromptPreset } from '../types';

const FILLER_MULTI_WORDS: readonly string[] = [
  'как бы',
  'в общем',
  'в принципе',
  'на самом деле',
  'так сказать',
  'то есть',
  'you know',
  'i mean',
  'kind of',
  'sort of',
];

const FILLER_SINGLE_WORDS = new Set<string>([
  'ну',
  'короче',
  'типа',
  'значит',
  'собственно',
  'слушай',
  'слушайте',
  'вот',
  'эм',
  'ээ',
  'эээ',
  'э',
  'э-э',
  'мм',
  'хм',
  'аа',
  'ааа',
  'uh',
  'um',
  'erm',
  'er',
  'hmm',
  'basically',
  'literally',
]);

export function isPredominantlyLatin(text: string): boolean {
  let latin = 0;
  let cyrillic = 0;
  for (const ch of text) {
    const code = ch.codePointAt(0) ?? 0;
    if ((code >= 0x41 && code <= 0x5a) || (code >= 0x61 && code <= 0x7a)) {
      latin += 1;
    } else if (code >= 0x0400 && code <= 0x052f) {
      cyrillic += 1;
    }
  }
  return latin > cyrillic;
}

export function condenseShortPrompt(text: string): string {
  const originalTrimmed = text.trim();
  if (!originalTrimmed) return '';
  const origStartedUpper = /\p{Lu}/u.test(
    Array.from(originalTrimmed).find((c) => /\p{L}/u.test(c)) ?? ''
  );
  let working = originalTrimmed;
  let strippedLeading = false;

  for (const phrase of FILLER_MULTI_WORDS) {
    const escaped = phrase.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const leadRe = new RegExp(`^\\s*${escaped}(?=\\s|$|[,.;:!?])`, 'iu');
    if (leadRe.test(working)) {
      strippedLeading = true;
    }
    const re = new RegExp(`(?:^|\\s),?\\s*${escaped}\\s*,?(?=\\s|$|[.!?])`, 'giu');
    working = working.replace(re, ' ');
  }

  const tokens = working.split(/\s+/).filter(Boolean);
  const kept: string[] = [];

  for (const tok of tokens) {
    const bare = tok
      .replace(/^[«"'(,;:—–\-]+|[»"'),;:—–.!?…\-]+$/gu, '')
      .toLowerCase();
    const trail = tok.match(/[.!?…]+$/u)?.[0] ?? '';
    if (bare && FILLER_SINGLE_WORDS.has(bare)) {
      if (kept.length === 0) {
        strippedLeading = true;
      }
      if (trail && kept.length > 0 && !/[.!?…]$/u.test(kept[kept.length - 1])) {
        kept[kept.length - 1] = `${kept[kept.length - 1].replace(/[,;]+$/, '')}${trail}`;
      }
      continue;
    }
    kept.push(tok);
  }

  let out = kept
    .join(' ')
    .replace(/\s+([,.;:!?])/g, '$1')
    .replace(/,{2,}/g, ',')
    .replace(/^[,;]\s*/, '')
    .replace(/\s{2,}/g, ' ')
    .trim();

  if (strippedLeading && origStartedUpper && out.length > 0) {
    const first = Array.from(out);
    if (first[0] && /\p{Ll}/u.test(first[0])) {
      first[0] = first[0].toUpperCase();
      out = first.join('');
    }
  }

  return out;
}

/**
 * Single unified prompt preset formatter matching Rust `asr::format_prompt_preset` 1-to-1.
 */
export function formatPromptPreset(
  text: string,
  preset: PromptPreset = 'raw',
  forceEnglish?: boolean
): string {
  const cleaned = text.trim();
  if (!cleaned) return '';

  if (preset === 'raw') {
    return cleaned;
  }

  if (preset === 'agent') {
    const useEn = forceEnglish ?? isPredominantlyLatin(cleaned);
    if (useEn) {
      return `Task:\n${cleaned}\n\nConstraints:\n- Keep changes minimal and accurate.\n- Verify the result before finishing.`;
    }
    return `Задача:\n${cleaned}\n\nОграничения:\n- Вноси минимальные и точные изменения.\n- Проверь результат перед завершением.`;
  }

  return condenseShortPrompt(cleaned);
}
