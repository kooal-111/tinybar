import test from 'node:test';
import assert from 'node:assert/strict';
import { resolveLanguage } from '../src/lib/locale.ts';

for (const [tag, expected] of Object.entries({
  'ru-RU': 'ru', 'en-US': 'en', 'de-AT': 'de', 'es-MX': 'es', 'zh-CN': 'zh',
  'zh-TW': 'en', 'zh-Hant': 'en', 'zh-Hans-CN': 'zh', 'fr-FR': 'en',
  'uk-UA': 'en', '': 'en', 'not_a_locale!': 'en',
})) {
  test('system locale ' + JSON.stringify(tag), () => {
    assert.equal(resolveLanguage('system', tag), expected);
    for (const manual of ['ru', 'en', 'de', 'es', 'zh']) {
      assert.equal(resolveLanguage(manual, tag), manual);
    }
  });
}

test('all UI messages have four translations and preserve placeholders', async () => {
  const keys = new Set();
  const slots = text => (text.match(/\{\w+\}/g) ?? []).sort();
  for (const file of ['main', 'settings', 'windows', 'media', 'hotkeys']) {
    const { default: messages } = await import('../src/locales/' + file + '.ts');
    for (const [source, translations] of Object.entries(messages)) {
      assert(!keys.has(source), 'Duplicate translation: ' + source);
      keys.add(source);
      assert.equal(translations.length, 4, source);
      for (const text of translations) {
        assert(text.trim(), source);
        assert.deepEqual(slots(text), slots(source), source);
      }
    }
  }
});
