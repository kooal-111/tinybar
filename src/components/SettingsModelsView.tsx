import TinySelect from './ui/TinySelect';
import { t, locale } from '../lib/i18n';
import { formatShortcut, hotkeyError, tabIndexForShortcut } from '../lib/hotkeyError';
import { useEffect, useMemo, useRef, useState } from 'react';
import { playEarcon } from '../lib/earcons';
import {
  bindEvents,
  cancelDownload,
  checkAppUpdate,
  deleteModel,
  downloadModel,
  extractErrorMessage,
  installAppUpdate,
  listAudioDevices,
  listenEvent,
  startMicTest,
  stopMicTest,
} from '../lib/tauri';
import type {
  AppSettings,
  AppUpdateInfo,
  AudioDeviceInfo,
  DictationMode,
  DownloadProgressEvent,
  HotkeyConfig,
  HotkeyStatus,
  ModelPackInfo,
  RamStatus,
  ThemeMode,
  UpdateProgressEvent,
} from '../types';
import { DEFAULT_IT_VOCAB, DICTATION_LANGUAGES, formatSizeMb } from '../types';
import {
  BoltRamIcon,
  CloseIcon,
  MicIcon,
  SearchIcon,
  StopSquareIcon,
  VolumeCueIcon,
} from './ui/Icons';
import SegmentedControl from './ui/SegmentedControl';
import VoiceSpectrumCanvas from './ui/VoiceSpectrumCanvas';

interface SettingsModelsViewProps {
  settings: AppSettings;
  hotkeyStatuses: HotkeyStatus[];
  ramStatus: RamStatus;
  models: ModelPackInfo[];
  downloadProgress: DownloadProgressEvent | null;
  audioLevel: number;
  audioBands?: readonly number[] | null;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onUnloadRam: () => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onToast: (msg: string) => void;
}

type ModelCategoryFilter = 'all' | 'installed' | 'asr' | 'translate';

const HOTKEY_META: Array<{ id: keyof HotkeyConfig; name: string; desc: string }> = [
  {
    id: 'quick_dictate',
    name: 'Быстрая диктовка со вставкой',
    desc: 'Открывает капсулу (Enter — вставить, Esc — отмена) и вставляет текст в активное окно',
  },
  {
    id: 'quick_dictate_en',
    name: 'Диктовка с живым переводом RU → EN',
    desc: 'Переводит фразы по мере речи и вставляет английский промпт в курсор',
  },
  {
    id: 'translate_selection',
    name: 'Перевод выделенного текста',
    desc: 'Открывает мини-карточку перевода рядом с курсором',
  },
  {
    id: 'ocr_capture',
    name: 'OCR-перевод любой области экрана',
    desc: 'Выделение рамкой → системный офлайн-OCR → мгновенный перевод',
  },
  {
    id: 'live_subtitles',
    name: 'Живые субтитры системного звука ПК',
    desc: 'Включает и выключает плавающую панель перевода системного звука',
  },
  {
    id: 'open_studio',
    name: 'Открыть главное окно TinyBar',
    desc: 'Студия, переводчик на 82 языка, файлы и история',
  },
];

function keyEventToShortcut(e: KeyboardEvent): string | null {
  if (e.repeat || e.isComposing || ['Control', 'Alt', 'AltGraph', 'Shift', 'Meta', 'OS'].includes(e.key)) {
    return null;
  }
  const parts: string[] = [];
  if (e.ctrlKey) parts.push('Ctrl');
  if (e.altKey) parts.push('Alt');
  if (e.shiftKey) parts.push('Shift');
  if (e.metaKey) parts.push('Super');
  if (parts.length === 0) return null;

  let key = '';
  if (e.code.startsWith('Key') && e.code.length === 4) {
    key = e.code.slice(3);
  } else if (e.code.startsWith('Digit') && e.code.length === 6) {
    key = e.code.slice(5);
  } else if (e.code === 'Space') {
    key = 'Space';
  } else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) {
    key = e.code;
  } else if (e.key === ' ') {
    key = 'Space';
  } else if ((!e.code || e.code === 'Unidentified') && /^[a-zA-Z0-9]$/.test(e.key)) {
    key = e.key.toUpperCase();
  } else {
    if (!e.code || e.code === 'Unidentified') return null;
    key = e.code;
  }
  parts.push(key);
  return parts.join('+');
}

export default function SettingsModelsView({
  settings,
  hotkeyStatuses,
  ramStatus,
  models,
  downloadProgress,
  audioLevel,
  audioBands,
  onUpdateSettings,
  onUnloadRam,
  onRefreshModels,
  onToast,
}: SettingsModelsViewProps) {
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [modelLimit, setModelLimit] = useState(12);
  const [modelFilter, setModelFilter] = useState('');
  const [modelCat, setModelCat] = useState<ModelCategoryFilter>('all');
  const [capturingHotkey, setCapturingHotkey] = useState<keyof HotkeyConfig | null>(null);
  const [busyPackId, setBusyPackId] = useState<string | null>(null);
  const [pendingThreads, setPendingThreads] = useState<number>(settings.cpu_threads);
  const [vocabInput, setVocabInput] = useState<string>('');
  const [testingMic, setTestingMic] = useState<boolean>(false);

  const [checkingUpdate, setCheckingUpdate] = useState<boolean>(false);
  const [installingUpdate, setInstallingUpdate] = useState<boolean>(false);
  const [updateInfo, setUpdateInfo] = useState<AppUpdateInfo | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgressEvent | null>(null);

  const vocabSecRef = useRef<HTMLDivElement | null>(null);
  const audioSecRef = useRef<HTMLDivElement | null>(null);
  const hotkeysSecRef = useRef<HTMLDivElement | null>(null);
  const modelsSecRef = useRef<HTMLDivElement | null>(null);
  const systemSecRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setPendingThreads(settings.cpu_threads);
  }, [settings.cpu_threads]);

  useEffect(() => {
    let active = true;
    listAudioDevices()
      .then((list) => {
        if (active) setDevices(list);
      })
      .catch(() => {});

    let unlisten: (() => void) | undefined;
    listenEvent('updater:progress', (ev) => {
      if (!active) return;
      setUpdateProgress(ev);
      if (ev.stage === 'done' || ev.stage === 'error') {
        setInstallingUpdate(false);
      }
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!testingMic) return;
    let active = true;
    const stopWhenHidden = () => {
      if (document.hidden) setTestingMic(false);
    };
    document.addEventListener('visibilitychange', stopWhenHidden);
    const unbind = bindEvents(listenEvent('dictation:state', (ev) => {
      if (active && ev.recording) setTestingMic(false);
    }));
    void startMicTest(settings.mic_device).catch((err) => {
      if (!active) return;
      setTestingMic(false);
      onToast(extractErrorMessage(err, t('Не удалось запустить проверку микрофона')));
    });
    return () => {
      active = false;
      document.removeEventListener('visibilitychange', stopWhenHidden);
      unbind();
      void stopMicTest().catch(() => onToast(t('Не удалось остановить проверку микрофона')));
    };
  }, [testingMic, settings.mic_device, onToast]);

  useEffect(() => {
    if (!capturingHotkey) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Tab') {
        setCapturingHotkey(null);
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') {
        setCapturingHotkey(null);
        return;
      }
      const combo = keyEventToShortcut(e);
      if (!combo) return;
      if (tabIndexForShortcut(e) >= 0) {
        onToast(t('Сочетание {key} используется для перехода между вкладками.', { key: formatShortcut(combo) }));
        return;
      }
      const next: AppSettings = {
        ...settings,
        hotkeys: {
          ...settings.hotkeys,
          [capturingHotkey]: combo,
        },
      };
      setCapturingHotkey(null);
      void onUpdateSettings(next);
    };
    const onBlur = () => setCapturingHotkey(null);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('blur', onBlur);
    };
  }, [capturingHotkey, settings, onUpdateSettings, onToast]);

  useEffect(() => {
    if (
      downloadProgress?.stage === 'ready' ||
      downloadProgress?.stage === 'cancelled' ||
      downloadProgress?.stage === 'error'
    ) {
      setBusyPackId(null);
    }
  }, [downloadProgress]);

  const language = locale();
  const localizedModels = useMemo(() => {
    if (language === 'ru') return models;
    const names = typeof Intl.DisplayNames === 'function'
      ? new Intl.DisplayNames([language], { type: 'language' })
      : null;
    const languageName = (code: string) =>
      /^[a-z]{2,3}$/i.test(code) ? names?.of(code) ?? code.toUpperCase() : code;
    return models.map((pack) => {
      const code = pack.lang_code ?? '';
      const translated = (name: string, description: string) => ({ ...pack, name, description });
      switch (pack.kind) {
        case 'asr': {
          const langs = pack.starter ? 'en-ru-uk' : code;
          return translated(pack.name, t('Распознавание речи · {langs}', {
            langs: langs.split('-').map(languageName).join(', '),
          }));
        }
        case 'vad':
          return translated(pack.name, t('Определение речи и пауз'));
        case 'lid':
          return translated(pack.name, t('Автоопределение языка речи'));
        case 'par':
        case 'para':
          return translated(pack.name, t('Разбиение текста на строки и абзацы'));
        case 'translate_core':
        case 'tr_core':
          return translated('TinyTranslate Core', t('Общее ядро переводчика'));
        case 'translate_lang':
        case 'tr_lang':
          return translated(t('Перевод · {lang} ({code})', {
            lang: languageName(code), code: code.toUpperCase(),
          }), t('Языковой пакет TinyTranslate'));
        default:
          return pack;
      }
    });
  }, [models, language]);

  const filteredModels = useMemo(() => {
    const q = modelFilter.trim().toLowerCase();
    return localizedModels.filter((m) => {
      if (modelCat === 'installed' && !m.installed) return false;
      if (
        modelCat === 'asr' &&
        !(m.kind === 'asr' || m.kind === 'vad' || m.kind === 'lid' || m.kind === 'para' || m.kind === 'par')
      ) {
        return false;
      }
      if (
        modelCat === 'translate' &&
        !(
          m.kind === 'translate_lang' ||
          m.kind === 'tr_lang' ||
          m.kind === 'translate_core' ||
          m.kind === 'tr_core'
        )
      ) {
        return false;
      }
      if (!q) return true;
      return (
        m.name.toLowerCase().includes(q) ||
        m.description.toLowerCase().includes(q) ||
        (m.lang_code ?? '').toLowerCase().includes(q)
      );
    });
  }, [localizedModels, modelFilter, modelCat]);

  const statusById = useMemo(() => {
    const map = new Map<string, HotkeyStatus>();
    for (const s of hotkeyStatuses) {
      map.set(s.action, s);
    }
    return map;
  }, [hotkeyStatuses]);

  const handleAddVocabWords = async (rawText: string) => {
    const candidates = rawText
      .split(/[,;\n]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (candidates.length === 0) return;

    const existingLower = new Set(settings.custom_vocab.map((w) => w.toLowerCase()));
    const merged = [...settings.custom_vocab];
    for (const item of candidates) {
      if (merged.length >= 256) break;
      if (!existingLower.has(item.toLowerCase())) {
        existingLower.add(item.toLowerCase());
        merged.push(item);
      }
    }
    setVocabInput('');
    await onUpdateSettings({
      ...settings,
      vocab_enabled: true,
      custom_vocab: merged,
    });
  };

  const handleRemoveVocabWord = async (word: string) => {
    await onUpdateSettings({
      ...settings,
      custom_vocab: settings.custom_vocab.filter((w) => w !== word),
    });
  };

  const handleFillItPreset = async () => {
    const existingLower = new Set(settings.custom_vocab.map((w) => w.toLowerCase()));
    const merged = [...settings.custom_vocab];
    for (const term of DEFAULT_IT_VOCAB) {
      if (merged.length >= 256) break;
      if (!existingLower.has(term.toLowerCase())) {
        existingLower.add(term.toLowerCase());
        merged.push(term);
      }
    }
    await onUpdateSettings({
      ...settings,
      vocab_enabled: true,
      custom_vocab: merged,
    });
    onToast(t('IT-термины добавлены в личный словарь'));
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const info = await checkAppUpdate();
      setUpdateInfo(info);
      onToast(info.status_message);
    } catch (err) {
      onToast(extractErrorMessage(err, t('Ошибка проверки обновлений')));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    try {
      await installAppUpdate();
      onToast(t('Обновление установлено'));
    } catch (err) {
      setInstallingUpdate(false);
      onToast(extractErrorMessage(err, t('Не удалось установить обновление')));
    }
  };

  const handleDownload = async (packId: string) => {
    setBusyPackId(packId);
    try {
      await downloadModel(packId);
    } catch (err) {
      setBusyPackId(null);
      onToast(extractErrorMessage(err, t('Не удалось начать загрузку')));
    }
  };

  const handleCancelDownload = async () => {
    try {
      await cancelDownload();
      setBusyPackId(null);
      onToast(t('Загрузка отменена'));
    } catch {
      onToast(t('Не удалось отменить загрузку'));
    }
  };

  const handleDeleteModel = async (pack: ModelPackInfo) => {
    try {
      await deleteModel(pack.id);
      await onRefreshModels();
      onToast(t('{name} удалена', { name: pack.name }));
    } catch (err) {
      onToast(extractErrorMessage(err, t('Не удалось удалить пакет')));
    }
  };

  const scrollToRef = (el: HTMLElement | null) => {
    el?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  };

  return (
    <section className="tab-panel" aria-label={t('Модели и настройки')}>
      <div className="panel-header">
        <div>
          <h1 className="panel-title">{t('Модели и настройки')}</h1>
          <p className="panel-sub">{t('Устройства, горячие клавиши и локальные модели.')}</p>
        </div>
      </div>

      {/* Quick Jump Navigation */}
      <div className="settings-jump-bar" role="navigation" aria-label={t('Быстрый переход по настройкам')}>
        <button type="button" className="chip" onClick={() => scrollToRef(vocabSecRef.current)}>
          {t('Личный словарь')}
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(audioSecRef.current)}>
          {t('Звук и микрофон')}
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(hotkeysSecRef.current)}>
          {t('Горячие клавиши')}
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(modelsSecRef.current)}>
          {t('Языковые пакеты')}
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(systemSecRef.current)}>
          {t('Система и обновления')}
        </button>
      </div>

      {/* RAM Status Card */}
      <div className="setting-row ram-highlight">
        <div className="setting-info">
          <span className="setting-name tabular">
            {t('Основной процесс · {size} МБ ({state})', { size: Math.round(ramStatus.process_ram_mb), state: ramStatus.models_loaded ? t('модели загружены') : t('модели выгружены') })}
          </span>
          <span className="setting-desc">
            {settings.idle_unload_minutes > 0
              ? t('Модели выгружаются через {n} мин простоя', { n: settings.idle_unload_minutes })
              : t('Авто-выгрузка отключена — модели остаются в памяти')}
          </span>
        </div>
        <div className="setting-right">
          <button
            type="button"
            className="btn btn-sm"
            disabled={!ramStatus.models_loaded}
            onClick={() => void onUnloadRam()}
          >
            <BoltRamIcon size={13} />
            <span>{ramStatus.models_loaded ? t('Выгрузить сейчас') : t('Выгружено')}</span>
          </button>
        </div>
      </div>

      {/* Personal Dictionary / Context Biasing */}
      <div ref={vocabSecRef} className="section-label">
        <span>{t('Личный словарь и IT-термины')}</span>
        <span className="meta-count tabular">{t('Слов: {n}', { n: settings.custom_vocab.length })}</span>
      </div>

      <section className="vocab-card" aria-label={t('Личный словарь распознавания речи')}>
        <div
          className="setting-row"
          style={{ padding: 0, border: 'none', background: 'transparent', boxShadow: 'none' }}
        >
          <div className="setting-info">
            <span className="setting-name">
              {t('Учитывать личный словарь при диктовке и расшифровке файлов')}
            </span>
            <span className="setting-desc">
              {t('Направляет декодер речи на ваши термины, названия проектов и стек внутри русской речи')}
            </span>
          </div>
          <button
            type="button"
            className={`switch${settings.vocab_enabled ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.vocab_enabled}
            aria-label={t('Включить личный словарь')}
            onClick={() =>
              void onUpdateSettings({
                ...settings,
                vocab_enabled: !settings.vocab_enabled,
              })
            }
          />
        </div>

        <div className="vocab-input-row">
          <input
            type="text"
            className="search-input"
            placeholder={t('Добавьте термины через запятую (например: Tauri, Supabase, TON)…')}
            aria-label={t('Новый термин для личного словаря')}
            value={vocabInput}
            onChange={(e) => setVocabInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void handleAddVocabWords(vocabInput);
              }
            }}
          />
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={!vocabInput.trim()}
            onClick={() => void handleAddVocabWords(vocabInput)}
          >
            {t('Добавить')}
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => void handleFillItPreset()}
          >
            {t('+ IT-стек')}
          </button>
          {settings.custom_vocab.length > 0 && (
            <button
              type="button"
              className="btn btn-sm btn-danger-ghost"
              onClick={() =>
                void onUpdateSettings({
                  ...settings,
                  custom_vocab: [],
                })
              }
            >
              {t('Очистить')}
            </button>
          )}
        </div>

        {settings.custom_vocab.length > 0 && (
          <div className="vocab-chips" role="list" aria-label={t('Слова в личном словаре')}>
            {settings.custom_vocab.map((word) => (
              <span key={word} className="vocab-chip" role="listitem">
                <span>{word}</span>
                <button
                  type="button"
                  className="vocab-chip-remove"
                  aria-label={t('Удалить {word} из словаря', { word })}
                  title={t('Удалить {word}', { word })}
                  onClick={() => void handleRemoveVocabWord(word)}
                >
                  <CloseIcon size={11} />
                </button>
              </span>
            ))}
          </div>
        )}
      </section>

      {/* Audio, Live Mic Spectrum Tester & Tactile Earcons */}
      <div ref={audioSecRef} className="section-label">
        <span>{t('Звук, микрофон и тактильный отклик')}</span>
      </div>

      <div className={`mic-tester-card${testingMic ? ' testing' : ''}`}>
        <div className="setting-info">
          <span className="setting-name">{t('Микрофон (16-полосный спектр речи)')}</span>
          <span className="setting-desc">
            {t('Проверьте живой тембр микрофона без загрузки моделей ИИ в память')}
          </span>
        </div>
        <div className="mic-tester-controls">
          <TinySelect
            style={{ flex: '1 1 190px', minWidth: 'min(140px, 100%)' }}
            label={t('Устройство микрофона')}
            value={settings.mic_device ?? ''}
            onChange={(next) => {
              const nextMic = next || null;
              void onUpdateSettings({
                ...settings,
                mic_device: nextMic,
              });
            }}
            options={[
              { code: '', label: t('Системный по умолчанию') },
              ...devices.map(d => ({ code: d.name, label: d.name })),
            ]}
          />

          <div className="mic-tester-well">
            <VoiceSpectrumCanvas
              active={testingMic}
              level={testingMic ? audioLevel : 0}
              bands={testingMic ? audioBands : null}
              variant="meter"
              palette="voice"
            />
          </div>

          <button
            type="button"
            className={`btn btn-sm ${testingMic ? 'btn-rec recording' : ''}`}
            aria-pressed={testingMic}
            onClick={() => setTestingMic((value) => !value)}
          >
            {testingMic ? <StopSquareIcon size={12} /> : <MicIcon size={13.5} />}
            <span>{testingMic ? t('Стоп тест') : t('Проверить')}</span>
          </button>
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name" style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
            <VolumeCueIcon size={14} />
            <span>{t('Мягкий звуковой сигнал старта и вставки диктовки')}</span>
          </span>
          <span className="setting-desc">
            {t('Тихий стеклянный аккорд при вызове капсулы хоткеем, завершении и отмене (Web Audio, 0 КБ файлов)')}
          </span>
        </div>
        <div className="setting-right">
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => playEarcon('test', true)}
          >
            {t('Прослушать')}
          </button>
          <button
            type="button"
            className={`switch${settings.sound_cues ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.sound_cues}
            aria-label={t('Звуковой отклик диктовки')}
            onClick={() => {
              const nextVal = !settings.sound_cues;
              if (nextVal) playEarcon('start', true);
              void onUpdateSettings({
                ...settings,
                sound_cues: nextVal,
              });
            }}
          />
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">{t('Язык и режим диктовки')}</span>
          <span className="setting-desc">
            {t('По нажатию (Toggle) или Push-to-Talk (пока зажата клавиша)')}
          </span>
        </div>
        <div className="setting-right">
          <TinySelect
            label={t('Язык диктовки по умолчанию')}
            value={settings.dictation_lang}
            onChange={(next) =>
              void onUpdateSettings({ ...settings, dictation_lang: next })
            }
            compact
            options={DICTATION_LANGUAGES}
          />
          <SegmentedControl<DictationMode>
            ariaLabel={t('Режим диктовки по умолчанию')}
            size="sm"
            value={settings.dictation_mode}
            onChange={(mode) =>
              void onUpdateSettings({
                ...settings,
                dictation_mode: mode,
              })
            }
            options={[
              { value: 'toggle', label: t('Нажать') },
              { value: 'hold', label: t('Удерживать') },
            ]}
          />
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">{t('Пауза для конца фразы')}</span>
          <span className="setting-desc">{t('Сколько тишины ждать, прежде чем закрыть предложение')}</span>
        </div>
        <TinySelect
          label={t('Пауза для конца фразы')}
          value={String(settings.pause_ms)}
          onChange={(next) =>
            void onUpdateSettings({ ...settings, pause_ms: Number(next) })
          }
          options={[
            { code: '0', label: t('Только по кнопке стоп (не рвать фразы)') },
            { code: '1200', label: t('Быстро (1,2 сек)') },
            { code: '2000', label: t('Комфортно (2,0 сек)') },
            { code: '3500', label: t('Неспешная диктовка (3,5 сек)') },
            { code: '480', label: t('Как в Telegram (0,5 сек)') },
          ]}
        />
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">{t('Авто-точка на паузах')}</span>
          <span className="setting-desc">
            {t('Если выключено, знаки препинания ставит только сама модель по смыслу без принудительной точки')}
          </span>
        </div>
        <button
          type="button"
          className={`switch${settings.auto_period_on_pause ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.auto_period_on_pause}
          aria-label={t('Авто-точка на паузах')}
          onClick={() =>
            void onUpdateSettings({
              ...settings,
              auto_period_on_pause: !settings.auto_period_on_pause,
            })
          }
        />
      </div>

      {/* Hotkeys */}
      <div ref={hotkeysSecRef} className="section-label">
        <span>{t('Горячие клавиши (обновляют меню трея сразу, Esc — отмена)')}</span>
      </div>
      {hotkeyStatuses.some(st => st.conflict?.kind === 'pending') && (
        <p className="setting-desc" role="status">{t('Ожидаем подтверждения сочетаний в системном окне.')}</p>
      )}
      {HOTKEY_META.map((item) => {
        const st = statusById.get(item.id);
        const pending = st?.conflict?.kind === 'pending';
        const assigned = st?.registered && st.shortcut.replace(/\s/g, '').toLowerCase() !== settings.hotkeys[item.id].replace(/\s/g, '').toLowerCase();
        const hasConflict = st && !pending && (!st.registered || st.conflict_reason);
        const isCap = capturingHotkey === item.id;
        return (
          <div key={item.id} className="setting-row">
            <div className="setting-info">
              <span className="setting-name">{t(item.name)}</span>
              <span className="setting-desc">{t(item.desc)}</span>
              {assigned && <span className="setting-desc">{t('Назначено системой: {key}', { key: st.shortcut })}</span>}
              {hasConflict && (
                <span className="setting-err" role="alert">
                  {hotkeyError(st)}
                </span>
              )}
            </div>
            <div className="setting-right">
              <button
                type="button"
                className={`hotkey-btn${isCap ? ' recording' : ''}${hasConflict ? ' conflict' : ''}`}
                aria-label={t('Изменить горячую клавишу: {name}', { name: t(item.name) })}
                onClick={() => setCapturingHotkey(isCap ? null : item.id)}
              >
                {isCap ? t('Нажмите клавиши…') : formatShortcut(settings.hotkeys[item.id])}
              </button>
            </div>
          </div>
        );
      })}

      {/* Models List */}
      <div ref={modelsSecRef} className="section-label">
        <span>{t('Языковые пакеты — 82 языка перевода и 37 пакетов речи')}</span>
        <span className="meta-count tabular">
          {t('Установлено {n} из {total}', { n: models.filter((m) => m.installed).length, total: models.length })}
        </span>
      </div>

      <div className="history-toolbar">
        <SegmentedControl<ModelCategoryFilter>
          ariaLabel={t('Фильтр пакетов моделей')}
          size="sm"
          value={modelCat}
          onChange={(category) => { setModelCat(category); setModelLimit(12); }}
          options={[
            { value: 'all', label: t('Все ({n})', { n: models.length }) },
            { value: 'installed', label: t('Установленные') },
            { value: 'asr', label: t('Речь (ASR)') },
            { value: 'translate', label: t('Перевод (82 яз.)') },
          ]}
        />
      </div>

      <div className="search-input-wrap">
        <span className="search-input-icon" aria-hidden="true">
          <SearchIcon size={14} />
        </span>
        <input
          type="search"
          className="search-input"
          placeholder={t('Поиск по названию или коду языка…')}
          aria-label={t('Фильтр языковых пакетов')}
          value={modelFilter}
          onChange={(e) => { setModelFilter(e.target.value); setModelLimit(12); }}
        />
        {modelFilter && (
          <button
            type="button"
            className="search-clear-btn"
            aria-label={t('Очистить фильтр моделей')}
            title={t('Очистить фильтр')}
            onClick={() => { setModelFilter(''); setModelLimit(12); }}
          >
            <CloseIcon size={11.5} />
          </button>
        )}
      </div>

      <div className="model-grid">
        {filteredModels.slice(0, modelLimit).map((pack) => {
          const isActiveDl =
            (busyPackId === pack.id || downloadProgress?.pack_id === pack.id) &&
            (downloadProgress?.stage === 'downloading' ||
              downloadProgress?.stage === 'unpacking');
          const pct = isActiveDl ? Math.round(downloadProgress?.percent ?? 0) : 0;

          return (
            <div key={pack.id} className="setting-row">
              <div className="setting-info">
                <span className="setting-name">{pack.name}</span>
                <span className="setting-desc tabular">
                  {formatSizeMb(pack.size_mb)} •{' '}
                  {pack.installed ? t('Установлено') : t('Доступно к загрузке')} • {pack.description}
                </span>
              </div>
              <div className="setting-right">
                {pack.installed ? (
                  <>
                    <span className="badge ok">{t('Установлено')}</span>
                    {!pack.starter && (
                      <button
                        type="button"
                        className="btn btn-xs btn-danger-ghost"
                        aria-label={t('Удалить {name}', { name: pack.name })}
                        onClick={() => void handleDeleteModel(pack)}
                      >
                        {t('Удалить')}
                      </button>
                    )}
                  </>
                ) : isActiveDl ? (
                  <>
                    <div
                      className="progress-wrap-sm"
                      role="progressbar"
                      aria-label={t('Загрузка {name}', { name: pack.name })}
                      aria-valuenow={pct}
                      aria-valuemin={0}
                      aria-valuemax={100}
                    >
                      <div className="progress-fill" style={{ width: `${pct}%` }} />
                    </div>
                    <span className="meta-count tabular" style={{ width: 32, textAlign: 'right' }}>
                      {pct}%
                    </span>
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => void handleCancelDownload()}
                    >
                      {t('Отмена')}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    aria-label={t('Скачать {name}', { name: pack.name })}
                    disabled={busyPackId !== null}
                    onClick={() => void handleDownload(pack.id)}
                  >
                    {t('Скачать')}
                  </button>
                )}
              </div>
            </div>
          );
        })}
        {filteredModels.length === 0 && (
          <div className="card empty-state">{t('Модели по запросу не найдены')}</div>
        )}
      </div>

      {filteredModels.length > modelLimit && (
        <button type="button" className="btn" onClick={() => setModelLimit((n) => n + 12)}>
          {t('Показать ещё {n} · {shown} из {total}', {
            n: Math.min(12, filteredModels.length - modelLimit), shown: modelLimit, total: filteredModels.length,
          })}
        </button>
      )}

      {/* System & Auto-Updater */}
      <div ref={systemSecRef} className="section-label">
        <span>{t('Система, внешний вид и обновления')}</span>
      </div>

      <section className="updater-card" aria-label={t('Проверка обновлений TinyBar')}>
        <div
          className="setting-row"
          style={{ padding: 0, border: 'none', background: 'transparent', boxShadow: 'none' }}
        >
          <div className="setting-info">
            <span className="setting-name">
              {t('TinyBar v0.2.0 • Автообновление через GitHub Releases')}
            </span>
            <span className="setting-desc">
              {updateInfo
                ? locale() === 'ru'
                  ? updateInfo.status_message
                  : updateInfo.available && updateInfo.latest_version
                    ? t('Доступна версия {version}', { version: updateInfo.latest_version ?? "?" })
                    : updateInfo.latest_version
                      ? t('Установлена последняя версия {version}', { version: updateInfo.current_version })
                      : t('Установлена версия {version} · обновления недоступны', { version: updateInfo.current_version })
                : t('Проверяет криптографически подписанный манифест latest.json (Ed25519 minisign)')}
            </span>
          </div>
          <div className="setting-right">
            {updateInfo?.available ? (
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={installingUpdate}
                onClick={() => void handleInstallUpdate()}
              >
                {installingUpdate
                  ? t('Обновляю ({percent}%)…', { percent: Math.round(updateProgress?.percent ?? 0) })
                  : t('Установить v{version}', { version: updateInfo.latest_version ?? "?" })}
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                disabled={checkingUpdate}
                onClick={() => void handleCheckUpdate()}
              >
                {checkingUpdate ? t('Проверяю…') : t('Проверить обновления')}
              </button>
            )}
          </div>
        </div>
      </section>

      <div className="setting-group" role="group" aria-label={t('Оформление и производительность')}>
        <div className="setting-row">
          <div className="setting-info">
            <label className="setting-name" htmlFor="ui-language">{t('Язык интерфейса')}</label>
          </div>
          <TinySelect
            id="ui-language"
            label={t('Язык интерфейса')}
            value={settings.ui_language}
            onChange={(next) => void onUpdateSettings({ ...settings, ui_language: next })}
            options={[
              { code: 'system', label: t('Как в системе') },
              { code: 'en', label: 'English', lang: 'en' },
              { code: 'de', label: 'Deutsch', lang: 'de' },
              { code: 'es', label: 'Español', lang: 'es' },
              { code: 'ru', label: 'Русский', lang: 'ru' },
              { code: 'zh', label: '简体中文', lang: 'zh-Hans' },
            ]}
          />
        </div>

        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Тема оформления')}</span>
            <span className="setting-desc">
              {t('Автоматически подстраиваться под систему или выбрать тему')}
            </span>
          </div>
          <SegmentedControl<ThemeMode>
            ariaLabel={t('Тема оформления')}
            size="sm"
            value={settings.theme}
            onChange={(nextTheme) =>
              void onUpdateSettings({ ...settings, theme: nextTheme })
            }
            options={[
              { value: 'system', label: t('Системная') },
              { value: 'dark', label: t('Тёмная') },
              { value: 'light', label: t('Светлая') },
            ]}
          />
        </div>

        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Потоки CPU')}</span>
            <span className="setting-desc">
              {t('Ускоряет второй проход, расшифровку файлов и beam=4 перевод')}
            </span>
          </div>
          <div className="setting-right">
            <input
              type="range"
              className="slider"
              min={2}
              max={16}
              step={2}
              aria-label={t('Количество потоков CPU')}
              value={pendingThreads}
              onChange={(e) => setPendingThreads(Number(e.target.value))}
              onPointerUp={() => {
                if (pendingThreads !== settings.cpu_threads) {
                  void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
                }
              }}
              onKeyUp={() => {
                if (pendingThreads !== settings.cpu_threads) {
                  void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
                }
              }}
              onBlur={() => {
                if (pendingThreads !== settings.cpu_threads) {
                  void onUpdateSettings({ ...settings, cpu_threads: pendingThreads });
                }
              }}
            />
            <span className="tabular" style={{ width: 22, textAlign: 'right', fontWeight: 600 }}>
              {pendingThreads}
            </span>
          </div>
        </div>

        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Выгрузка моделей при простое')}</span>
            <span className="setting-desc">{t('Освобождает веса из оперативной памяти')}</span>
          </div>
          <TinySelect
            label={t('Таймер выгрузки моделей')}
            value={String(settings.idle_unload_minutes)}
            onChange={(next) =>
              void onUpdateSettings({
                ...settings,
                idle_unload_minutes: Number(next),
              })
            }
            options={[
              ...[1, 3, 5, 10, 15].map(n => ({ code: String(n), label: t('{n} мин', { n }) })),
              { code: '0', label: t('Не выгружать') },
            ]}
          />
        </div>
        {/Windows/i.test(navigator.userAgent) && (
          <div className="setting-row">
            <div className="setting-info">
              <span className="setting-name">{t('Экономия памяти WebView2')}</span>
              <span className="setting-desc" id="webview-memory-hint">
                {t('Отключает ускорение GPU. Нагрузка на CPU может вырасти. Требуется перезапуск TinyBar.')}
              </span>
            </div>
            <button
              type="button"
              role="switch"
              className={`switch${settings.low_memory_webview ? ' on' : ''}`}
              aria-label={t('Экономия памяти WebView2')}
              aria-describedby="webview-memory-hint"
              aria-checked={settings.low_memory_webview}
              onClick={() => void onUpdateSettings({
                ...settings,
                low_memory_webview: !settings.low_memory_webview,
              })}
            />
          </div>
        )}
      </div>

      <div className="setting-group" role="group" aria-label={t('Автовставка и запуск')}>
        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Автовставка после быстрой диктовки')}</span>
            <span className="setting-desc">
              {settings.quick_paste_policy === 'never'
                ? t('Текст остаётся в истории. Буфер обмена не меняется.')
                : settings.quick_paste_policy === 'ask'
                  ? t('Перед вставкой показывать текст и запрашивать подтверждение.')
                  : t('Сразу вставлять текст в окно, где началась диктовка.')}
            </span>
          </div>
          <SegmentedControl<AppSettings['quick_paste_policy']>
            ariaLabel={t('Автовставка после быстрой диктовки')}
            size="sm"
            value={settings.quick_paste_policy}
            onChange={(quick_paste_policy) => void onUpdateSettings({ ...settings, quick_paste_policy })}
            options={[
              { value: 'allow', label: t('Разрешать') },
              { value: 'ask', label: t('Спрашивать') },
              { value: 'never', label: t('Никогда') },
            ]}
          />
        </div>

        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Восстанавливать буфер обмена')}</span>
            <span className="setting-desc">
              {t('Возвращает исходный буфер через 650 мс после авто-вставки')}
            </span>
          </div>
          <button
            type="button"
            className={`switch${settings.restore_clipboard ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.restore_clipboard}
            aria-label={t('Восстанавливать буфер обмена')}
            onClick={() =>
              void onUpdateSettings({
                ...settings,
                restore_clipboard: !settings.restore_clipboard,
              })
            }
          />
        </div>

        <div className="setting-row">
          <div className="setting-info">
            <span className="setting-name">{t('Запускать при входе в систему')}</span>
            <span className="setting-desc">{t('При наличии системного трея запускается свёрнутым')}</span>
          </div>
          <button
            type="button"
            className={`switch${settings.autostart ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.autostart}
            aria-label={t('Автозапуск при входе в систему')}
            onClick={() =>
              void onUpdateSettings({
                ...settings,
                autostart: !settings.autostart,
              })
            }
          />
        </div>
      </div>

    </section>
  );
}
