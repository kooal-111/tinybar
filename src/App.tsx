import { useEffect, useState } from 'react';
import { getSettings, listenEvent } from './lib/tauri';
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
  const [themeMode, setThemeMode] = useState<ThemeMode>('dark');

  useEffect(() => {
    document.documentElement.dataset.window = windowMode;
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

    getSettings()
      .then((s) => {
        if (active) setThemeMode(s.theme);
      })
      .catch(() => {
        // Keep default theme on transient error
      });

    listenEvent('settings:changed', (next) => {
      if (active) setThemeMode(next.theme);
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
      active = false;
      unlisten?.();
    };
  }, []);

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
