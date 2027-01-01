import { useEffect, useMemo, useRef, useState } from 'react';
import { playEarcon } from '../lib/earcons';
import {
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
    desc: 'Включает/выключает плавающую панель перевода звука с ПК (WASAPI Loopback)',
  },
  {
    id: 'open_studio',
    name: 'Открыть главное окно TinyBar',
    desc: 'Студия, переводчик на 82 языка, файлы и история',
  },
];

function keyEventToShortcut(e: KeyboardEvent): string | null {
  if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) {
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
  } else if (e.key.length === 1 && /^[a-zA-Z0-9]$/.test(e.key)) {
    key = e.key.toUpperCase();
  } else {
    key = e.code || e.key;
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
  const testingMicRef = useRef<boolean>(false);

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
      if (testingMicRef.current) {
        testingMicRef.current = false;
        void stopMicTest();
      }
    };
  }, []);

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
  }, [capturingHotkey, settings, onUpdateSettings]);

  useEffect(() => {
    if (
      downloadProgress?.stage === 'ready' ||
      downloadProgress?.stage === 'cancelled' ||
      downloadProgress?.stage === 'error'
    ) {
      setBusyPackId(null);
    }
  }, [downloadProgress]);

  const filteredModels = useMemo(() => {
    const q = modelFilter.trim().toLowerCase();
    return models.filter((m) => {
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
  }, [models, modelFilter, modelCat]);

  const statusById = useMemo(() => {
    const map = new Map<string, HotkeyStatus>();
    for (const s of hotkeyStatuses) {
      map.set(s.action, s);
    }
    return map;
  }, [hotkeyStatuses]);

  const handleToggleMicTest = async () => {
    if (testingMic) {
      testingMicRef.current = false;
      setTestingMic(false);
      await stopMicTest();
      return;
    }
    try {
      await startMicTest(settings.mic_device);
      testingMicRef.current = true;
      setTestingMic(true);
    } catch (err) {
      testingMicRef.current = false;
      setTestingMic(false);
      onToast(extractErrorMessage(err, 'Не удалось запустить проверку микрофона'));
    }
  };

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
    onToast('IT-термины добавлены в личный словарь');
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const info = await checkAppUpdate();
      setUpdateInfo(info);
      onToast(info.status_message);
    } catch (err) {
      onToast(extractErrorMessage(err, 'Ошибка проверки обновлений'));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    try {
      await installAppUpdate();
      onToast('Обновление установлено');
    } catch (err) {
      setInstallingUpdate(false);
      onToast(extractErrorMessage(err, 'Не удалось установить обновление'));
    }
  };

  const handleDownload = async (packId: string) => {
    setBusyPackId(packId);
    try {
      await downloadModel(packId);
    } catch (err) {
      setBusyPackId(null);
      onToast(extractErrorMessage(err, 'Не удалось начать загрузку'));
    }
  };

  const handleCancelDownload = async () => {
    try {
      await cancelDownload();
      setBusyPackId(null);
      onToast('Загрузка отменена');
    } catch {
      onToast('Не удалось отменить загрузку');
    }
  };

  const handleDeleteModel = async (pack: ModelPackInfo) => {
    try {
      await deleteModel(pack.id);
      await onRefreshModels();
      onToast(`${pack.name} удалена`);
    } catch (err) {
      onToast(extractErrorMessage(err, 'Не удалось удалить пакет'));
    }
  };

  const scrollToRef = (el: HTMLElement | null) => {
    el?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  };

  return (
    <section className="tab-panel" aria-label="Модели и настройки">
      <div className="panel-header">
        <div>
          <h1 className="panel-title">Модели и настройки</h1>
          <p className="panel-sub">
            Личный словарь, живой спектр микрофона, 123 пакета моделей (SHA-256), хоткеи и обновления
          </p>
        </div>
      </div>

      {/* Quick Jump Navigation */}
      <div className="settings-jump-bar" role="navigation" aria-label="Быстрый переход по настройкам">
        <button type="button" className="chip" onClick={() => scrollToRef(vocabSecRef.current)}>
          Личный словарь
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(audioSecRef.current)}>
          Звук и микрофон
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(hotkeysSecRef.current)}>
          Горячие клавиши
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(modelsSecRef.current)}>
          Языковые пакеты (123)
        </button>
        <button type="button" className="chip" onClick={() => scrollToRef(systemSecRef.current)}>
          Система и обновления
        </button>
      </div>

      {/* RAM Status Card */}
      <div className="setting-row ram-highlight">
        <div className="setting-info">
          <span className="setting-name tabular">
            {`Занято в RAM: ${Math.round(ramStatus.process_ram_mb)} МБ (${
              ramStatus.models_loaded ? 'модели загружены' : 'модели выгружены'
            })`}
          </span>
          <span className="setting-desc">
            {settings.idle_unload_minutes > 0
              ? `Авто-выгрузка после простоя ${settings.idle_unload_minutes} мин снижает расход в трее до ~31 МБ`
              : 'Авто-выгрузка отключена — модели остаются в памяти'}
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
            <span>{ramStatus.models_loaded ? 'Выгрузить сейчас' : 'Выгружено'}</span>
          </button>
        </div>
      </div>

      {/* Personal Dictionary / Context Biasing */}
      <div ref={vocabSecRef} className="section-label">
        <span>Личный словарь и IT-термины (Context Biasing)</span>
        <span className="meta-count tabular">{`${settings.custom_vocab.length} слов`}</span>
      </div>

      <section className="vocab-card" aria-label="Личный словарь распознавания речи">
        <div
          className="setting-row"
          style={{ padding: 0, border: 'none', background: 'transparent', boxShadow: 'none' }}
        >
          <div className="setting-info">
            <span className="setting-name">
              Учитывать личный словарь при диктовке и расшифровке файлов
            </span>
            <span className="setting-desc">
              Направляет декодер речи на ваши термины, названия проектов и стек внутри русской речи
            </span>
          </div>
          <button
            type="button"
            className={`switch${settings.vocab_enabled ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.vocab_enabled}
            aria-label="Включить личный словарь"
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
            placeholder="Добавьте термины через запятую (например: Tauri, Supabase, TON)…"
            aria-label="Новый термин для личного словаря"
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
            Добавить
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => void handleFillItPreset()}
          >
            + IT-стек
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
              Очистить
            </button>
          )}
        </div>

        {settings.custom_vocab.length > 0 && (
          <div className="vocab-chips" role="list" aria-label="Слова в личном словаре">
            {settings.custom_vocab.map((word) => (
              <span key={word} className="vocab-chip" role="listitem">
                <span>{word}</span>
                <button
                  type="button"
                  className="vocab-chip-remove"
                  aria-label={`Удалить ${word} из словаря`}
                  title={`Удалить ${word}`}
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
        <span>Звук, микрофон и тактильный отклик</span>
      </div>

      <div className={`mic-tester-card${testingMic ? ' testing' : ''}`}>
        <div className="setting-info">
          <span className="setting-name">Микрофон (WASAPI • 16-полосный спектр речи)</span>
          <span className="setting-desc">
            Проверьте живой тембр микрофона без загрузки моделей ИИ в память
          </span>
        </div>
        <div className="mic-tester-controls">
          <select
            className="select"
            style={{ flex: '1 1 190px', minWidth: 140 }}
            aria-label="Устройство микрофона"
            value={settings.mic_device ?? ''}
            onChange={(e) => {
              const nextMic = e.target.value || null;
              void onUpdateSettings({
                ...settings,
                mic_device: nextMic,
              });
              if (testingMic) {
                void startMicTest(nextMic).catch(() => {});
              }
            }}
          >
            <option value="">По умолчанию Windows</option>
            {devices.map((d) => (
              <option key={d.name} value={d.name}>
                {d.name}
              </option>
            ))}
          </select>

          <div className="mic-tester-well">
            <VoiceSpectrumCanvas
              active={testingMic || audioLevel > 0.01}
              level={audioLevel}
              bands={audioBands}
              variant="meter"
              palette="voice"
            />
          </div>

          <button
            type="button"
            className={`btn btn-sm ${testingMic ? 'btn-rec recording' : ''}`}
            aria-pressed={testingMic}
            onClick={() => void handleToggleMicTest()}
          >
            {testingMic ? <StopSquareIcon size={12} /> : <MicIcon size={13.5} />}
            <span>{testingMic ? 'Стоп тест' : 'Проверить'}</span>
          </button>
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name" style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
            <VolumeCueIcon size={14} />
            <span>Мягкий звуковой сигнал старта и вставки диктовки</span>
          </span>
          <span className="setting-desc">
            Тихий стеклянный аккорд при вызове капсулы хоткеем, завершении и отмене (Web Audio, 0 КБ файлов)
          </span>
        </div>
        <div className="setting-right">
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => playEarcon('test', true)}
          >
            Прослушать
          </button>
          <button
            type="button"
            className={`switch${settings.sound_cues ? ' on' : ''}`}
            role="switch"
            aria-checked={settings.sound_cues}
            aria-label="Звуковой отклик диктовки"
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
          <span className="setting-name">Язык и режим диктовки</span>
          <span className="setting-desc">
            По нажатию (Toggle) или Push-to-Talk (пока зажата клавиша)
          </span>
        </div>
        <div className="setting-right">
          <select
            className="select"
            aria-label="Язык диктовки по умолчанию"
            value={settings.dictation_lang}
            onChange={(e) =>
              void onUpdateSettings({ ...settings, dictation_lang: e.target.value })
            }
          >
            {DICTATION_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.short}
              </option>
            ))}
          </select>
          <SegmentedControl<DictationMode>
            ariaLabel="Режим диктовки по умолчанию"
            size="sm"
            value={settings.dictation_mode}
            onChange={(mode) =>
              void onUpdateSettings({
                ...settings,
                dictation_mode: mode,
              })
            }
            options={[
              { value: 'toggle', label: 'Toggle' },
              { value: 'hold', label: 'Push-to-Talk' },
            ]}
          />
        </div>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Пауза для конца фразы</span>
          <span className="setting-desc">Сколько тишины ждать, прежде чем закрыть предложение</span>
        </div>
        <select
          className="select"
          aria-label="Пауза для конца фразы"
          value={settings.pause_ms}
          onChange={(e) =>
            void onUpdateSettings({ ...settings, pause_ms: Number(e.target.value) })
          }
        >
          <option value={0}>Только по кнопке стоп (не рвать фразы)</option>
          <option value={1200}>Быстро (1,2 сек)</option>
          <option value={2000}>Комфортно (2,0 сек)</option>
          <option value={3500}>Неспешная диктовка (3,5 сек)</option>
          <option value={480}>Как в Telegram (0,5 сек)</option>
        </select>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Авто-точка на паузах</span>
          <span className="setting-desc">
            Если выключено, знаки препинания ставит только сама модель по смыслу без принудительной точки
          </span>
        </div>
        <button
          type="button"
          className={`switch${settings.auto_period_on_pause ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.auto_period_on_pause}
          aria-label="Авто-точка на паузах"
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
        <span>Горячие клавиши (обновляют меню трея сразу, Esc — отмена)</span>
      </div>
      {HOTKEY_META.map((item) => {
        const st = statusById.get(item.id);
        const hasConflict = Boolean(st && (!st.registered || st.conflict_reason));
        const isCap = capturingHotkey === item.id;
        return (
          <div key={item.id} className="setting-row">
            <div className="setting-info">
              <span className="setting-name">{item.name}</span>
              <span className="setting-desc">{item.desc}</span>
              {hasConflict && (
                <span className="setting-err" role="alert">
                  {st?.conflict_reason || 'Не удалось зарегистрировать сочетание'}
                </span>
              )}
            </div>
            <div className="setting-right">
              <button
                type="button"
                className={`hotkey-btn${isCap ? ' recording' : ''}${hasConflict ? ' conflict' : ''}`}
                aria-label={`Изменить горячую клавишу: ${item.name}`}
                onClick={() => setCapturingHotkey(isCap ? null : item.id)}
              >
                {isCap ? 'Нажмите клавиши…' : settings.hotkeys[item.id].replace(/\+/g, ' + ')}
              </button>
            </div>
          </div>
        );
      })}

      {/* Models List */}
      <div ref={modelsSecRef} className="section-label">
        <span>Языковые пакеты — 82 языка перевода и 37 пакетов речи</span>
        <span className="meta-count tabular">
          {models.filter((m) => m.installed).length} из {models.length}
        </span>
      </div>

      <div className="history-toolbar">
        <SegmentedControl<ModelCategoryFilter>
          ariaLabel="Фильтр пакетов моделей"
          size="sm"
          value={modelCat}
          onChange={setModelCat}
          options={[
            { value: 'all', label: 'Все (123)' },
            { value: 'installed', label: 'Установленные' },
            { value: 'asr', label: 'Речь (ASR)' },
            { value: 'translate', label: 'Перевод (82 яз.)' },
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
          placeholder="Фильтр 123 пакетов (например: DE, ZH, JA, KK, ASR, Перевод)…"
          aria-label="Фильтр языковых пакетов"
          value={modelFilter}
          onChange={(e) => setModelFilter(e.target.value)}
        />
        {modelFilter && (
          <button
            type="button"
            className="search-clear-btn"
            aria-label="Очистить фильтр моделей"
            title="Очистить фильтр"
            onClick={() => setModelFilter('')}
          >
            <CloseIcon size={11.5} />
          </button>
        )}
      </div>

      <div className="model-grid">
        {filteredModels.map((pack) => {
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
                  {pack.installed ? 'Установлено' : 'Доступно к загрузке'} • {pack.description}
                </span>
              </div>
              <div className="setting-right">
                {pack.installed ? (
                  <>
                    <span className="badge ok">Готово</span>
                    {!pack.starter && (
                      <button
                        type="button"
                        className="btn btn-xs btn-danger-ghost"
                        aria-label={`Удалить ${pack.name}`}
                        onClick={() => void handleDeleteModel(pack)}
                      >
                        Удалить
                      </button>
                    )}
                  </>
                ) : isActiveDl ? (
                  <>
                    <div
                      className="progress-wrap-sm"
                      role="progressbar"
                      aria-label={`Загрузка ${pack.name}`}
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
                      Отмена
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    aria-label={`Скачать ${pack.name}`}
                    disabled={busyPackId !== null}
                    onClick={() => void handleDownload(pack.id)}
                  >
                    Скачать
                  </button>
                )}
              </div>
            </div>
          );
        })}
        {filteredModels.length === 0 && (
          <div className="card empty-state">Модели по запросу не найдены</div>
        )}
      </div>

      {/* System & Auto-Updater */}
      <div ref={systemSecRef} className="section-label">
        <span>Система, внешний вид и обновления</span>
      </div>

      <section className="updater-card" aria-label="Проверка обновлений TinyBar">
        <div
          className="setting-row"
          style={{ padding: 0, border: 'none', background: 'transparent', boxShadow: 'none' }}
        >
          <div className="setting-info">
            <span className="setting-name">
              TinyBar v0.2.0 • Автообновление через GitHub Releases
            </span>
            <span className="setting-desc">
              {updateInfo
                ? updateInfo.status_message
                : 'Проверяет криптографически подписанный манифест latest.json (Ed25519 minisign)'}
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
                  ? `Обновляю (${Math.round(updateProgress?.percent ?? 0)}%)…`
                  : `Установить v${updateInfo.latest_version}`}
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                disabled={checkingUpdate}
                onClick={() => void handleCheckUpdate()}
              >
                {checkingUpdate ? 'Проверяю…' : 'Проверить обновления'}
              </button>
            )}
          </div>
        </div>
      </section>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Тема оформления</span>
          <span className="setting-desc">
            Obsidian Glass (тёмная) или Frosted Pearl (светлая), синхронизируется с Windows 11
          </span>
        </div>
        <SegmentedControl<ThemeMode>
          ariaLabel="Тема оформления"
          size="sm"
          value={settings.theme}
          onChange={(nextTheme) =>
            void onUpdateSettings({ ...settings, theme: nextTheme })
          }
          options={[
            { value: 'system', label: 'Системная' },
            { value: 'dark', label: 'Тёмная' },
            { value: 'light', label: 'Светлая' },
          ]}
        />
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Потоки CPU</span>
          <span className="setting-desc">
            Ускоряет второй проход, расшифровку файлов и beam=4 перевод
          </span>
        </div>
        <div className="setting-right">
          <input
            type="range"
            className="slider"
            min={2}
            max={16}
            step={2}
            aria-label="Количество потоков CPU"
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
          <span className="setting-name">Выгрузка моделей при простое</span>
          <span className="setting-desc">Освобождает веса из оперативной памяти</span>
        </div>
        <select
          className="select"
          aria-label="Таймер выгрузки моделей"
          value={settings.idle_unload_minutes}
          onChange={(e) =>
            void onUpdateSettings({
              ...settings,
              idle_unload_minutes: Number(e.target.value),
            })
          }
        >
          <option value={1}>1 мин</option>
          <option value={3}>3 мин</option>
          <option value={5}>5 мин</option>
          <option value={10}>10 мин</option>
          <option value={15}>15 мин</option>
          <option value={0}>Не выгружать</option>
        </select>
      </div>

      <div className="setting-row">
        <div className="setting-info">
          <span className="setting-name">Восстанавливать буфер обмена</span>
          <span className="setting-desc">
            Возвращает исходный буфер через 650 мс после авто-вставки
          </span>
        </div>
        <button
          type="button"
          className={`switch${settings.restore_clipboard ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.restore_clipboard}
          aria-label="Восстанавливать буфер обмена"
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
          <span className="setting-name">Запускать вместе с Windows 11</span>
          <span className="setting-desc">Стартует сразу в трее без всплывающего окна</span>
        </div>
        <button
          type="button"
          className={`switch${settings.autostart ? ' on' : ''}`}
          role="switch"
          aria-checked={settings.autostart}
          aria-label="Автозапуск с Windows 11"
          onClick={() =>
            void onUpdateSettings({
              ...settings,
              autostart: !settings.autostart,
            })
          }
        />
      </div>
    </section>
  );
}
