export type Locale = 'ru' | 'en' | 'de' | 'es' | 'zh';

/** Only Simplified Chinese is shipped. Traditional locales use the English fallback. */
export function resolveLanguage(preference: string, system: string): Locale {
  const tag = (preference === 'system' ? system : preference).trim().replaceAll('_', '-');
  if (!tag) return 'en';
  try {
    const { language, region, script } = new Intl.Locale(tag);
    if (language === 'zh') {
      return script === 'Hant' || (script !== 'Hans' && region && ['TW', 'HK', 'MO'].includes(region))
        ? 'en' : 'zh';
    }
    return language === 'ru' || language === 'de' || language === 'es' ? language : 'en';
  } catch {
    return 'en';
  }
}
