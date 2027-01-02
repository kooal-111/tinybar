import { useEffect, useState, useSyncExternalStore } from 'react';
import { locale, setLanguage, subscribeLanguage } from './lib/i18n';
import { getSettings, isTauri, listenEvent } from './lib/tauri';
import type { ThemeMode, WindowMode } from './types';
import MainWindow from './windows/MainWindow';
import CapsuleWindow from './windows/CapsuleWindow';
import PopoverWindow from './windows/PopoverWindow';
import OcrOverlayWindow from './windows/OcrOverlayWindow';
import SubtitlesWindow from './windows/SubtitlesWindow';

function readWindowMode(): WindowMode {
  const param = new URLSearchParams(window.location.search).get('window');
  if (
    param === 'capsule' ||
    param === 'popover' ||
    param === 'ocr' ||
    param === 'subtitles'
  ) {
    return param;
  }
  return 'main';
}

function resolveTheme(mode: ThemeMode): 'dark' | 'light' {
  if (mode === 'light') return 'light';
  if (mode === 'dark') return 'dark';
  if (typeof window !== 'undefined' && window.matchMedia) {
    return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  return 'dark';
}

export default function App() {
  const [windowMode] = useState<WindowMode>(() => readWindowMode());
  const language = useSyncExternalStore(subscribeLanguage, locale);
  useEffect(() => {
    if (windowMode !== 'main' || !isTauri()) return;
    void import('@tauri-apps/api/core').then(({ invoke }) =>
      invoke('set_tray_language', { language })).catch(console.warn);
  }, [windowMode, language]);
  const [themeMode, setThemeMode] = useState<ThemeMode>('dark');

  useEffect(() => {
    document.documentElement.dataset.window = windowMode;
    const syncVisibility = () => document.documentElement.toggleAttribute('data-hidden', document.hidden);
    syncVisibility();
    document.addEventListener('visibilitychange', syncVisibility);
    return () => document.removeEventListener('visibilitychange', syncVisibility);
  }, [windowMode]);

  useEffect(() => {
    const apply = () => {
      document.documentElement.dataset.theme = resolveTheme(themeMode);
    };
    apply();

    if (themeMode !== 'system' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: light)');
    const onChange = () => apply();
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [themeMode]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    let changed = false;
    let preferred = 'system';
    const applyLanguage = () => setLanguage(preferred);
    window.addEventListener('languagechange', applyLanguage);
    getSettings()
      .then((s) => {
        if (!active) return;
        if (!changed) {
          preferred = s.ui_language;
          applyLanguage();
          setThemeMode(s.theme);
        }
        if (windowMode === 'main' && new URLSearchParams(location.search).get('ciSmoke') === '1') {
          requestAnimationFrame(async () => {
            const editor = document.querySelector('.studio-view textarea');
            if (!active || !editor?.getBoundingClientRect().width) return;
            const { invoke } = await import('@tauri-apps/api/core');
            await invoke('ci_window_ready');
          });
        }
      })
      .catch(() => {
        // Keep default theme on transient error
      });

    listenEvent('settings:changed', (next) => {
      if (!active) return;
      changed = true;
      preferred = next.ui_language;
      applyLanguage();
      setThemeMode(next.theme);
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Ignore
      });

    return () => {
      window.removeEventListener('languagechange', applyLanguage);
      active = false;
      unlisten?.();
    };
  }, [windowMode]);

  if (windowMode === 'capsule') {
    return <CapsuleWindow />;
  }
  if (windowMode === 'popover') {
    return <PopoverWindow />;
  }
  if (windowMode === 'ocr') {
    return <OcrOverlayWindow />;
  }
  if (windowMode === 'subtitles') {
    return <SubtitlesWindow />;
  }
  return <MainWindow />;
}
