use directories::ProjectDirs;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::warn;

const MAX_HISTORY_ENTRIES: usize = 500;
const SETTINGS_FILE: &str = "settings.json";
const HISTORY_FILE: &str = "history.json";

/// Global keyboard shortcuts configured by the user.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HotkeyConfig {
    pub quick_dictate: String,
    pub quick_dictate_en: String,
    pub translate_selection: String,
    pub open_studio: String,
    pub ocr_capture: String,
    pub live_subtitles: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            quick_dictate: "Alt+Space".to_string(),
            quick_dictate_en: "Alt+Shift+D".to_string(),
            translate_selection: "Alt+T".to_string(),
            open_studio: "Alt+Shift+Space".to_string(),
            ocr_capture: "Alt+Shift+T".to_string(),
            live_subtitles: "Alt+Shift+S".to_string(),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuickPastePolicy {
    Allow,
    Ask,
    Never,
}

/// Persistent application settings shared with the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    pub dictation_lang: String,
    pub dictation_mode: String,
    pub pause_ms: u32,
    pub auto_period_on_pause: bool,
    pub vocab_enabled: bool,
    pub custom_vocab: Vec<String>,
    pub mic_device: Option<String>,
    pub loopback_device: Option<String>,
    pub cpu_threads: usize,
    pub idle_unload_minutes: u32,
    pub ui_language: String,
    pub low_memory_webview: bool,
    pub restore_clipboard: bool,
    pub quick_paste_policy: QuickPastePolicy,
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub sound_cues: bool,
    pub default_src_lang: String,
    pub default_tgt_lang: String,
    pub translate_beam: usize,
    pub translate_is_html: bool,
    pub translate_auto: bool,
    pub subtitles_src_lang: String,
    pub subtitles_tgt_lang: String,
    pub hotkeys: HotkeyConfig,
}

impl Default for AppSettings {
    fn default() -> Self {
        let default_threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 16))
            .unwrap_or(4);

        Self {
            theme: "system".to_string(),
            dictation_lang: "auto".to_string(),
            dictation_mode: "toggle".to_string(),
            pause_ms: 2000,
            auto_period_on_pause: false,
            vocab_enabled: true,
            custom_vocab: Vec::new(),
            mic_device: None,
            loopback_device: None,
            cpu_threads: default_threads,
            idle_unload_minutes: 5,
            ui_language: "system".into(),
            low_memory_webview: false,
            restore_clipboard: true,
            quick_paste_policy: QuickPastePolicy::Allow,
            autostart: false,
            sound_cues: true,
            default_src_lang: "ru".to_string(),
            default_tgt_lang: "en".to_string(),
            translate_beam: 4,
            translate_is_html: true,
            translate_auto: true,
            subtitles_src_lang: "en".to_string(),
            subtitles_tgt_lang: "ru".to_string(),
            hotkeys: HotkeyConfig::default(),
        }
    }
}

/// Single persisted dictation or translation history entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub kind: String,
    pub created_at: String,
    pub src_lang: String,
    pub tgt_lang: String,
    pub source_text: String,
    pub result_text: String,
    pub pinned: bool,
}

/// Atomic JSON file storage for settings and history.
pub struct Storage {
    data_dir: PathBuf,
    settings_path: PathBuf,
    history_path: PathBuf,
}

impl Storage {
    /// Never read settings from an arbitrary launch directory.
    pub fn new_default() -> Result<Self, String> {
        let dir = ProjectDirs::from("dev", "tinybar", "TinyBar")
            .map(|p| p.data_local_dir().to_path_buf())
            .ok_or_else(|| "Не удалось определить каталог данных пользователя.".to_string())?;
        Self::new_at(dir)
    }

    /// Opens storage in a caller-specified directory (used by unit tests).
    pub fn new_at(dir: PathBuf) -> Result<Self, String> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)
            .map_err(|e| format!("Не удалось создать папку данных {}: {e}", dir.display()))?;

        let settings_path = dir.join(SETTINGS_FILE);
        let history_path = dir.join(HISTORY_FILE);
        Ok(Self {
            data_dir: dir,
            settings_path,
            history_path,
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn load_settings(&self) -> AppSettings {
        read_json_or_default(&self.settings_path, "настроек")
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        write_json_atomic(&self.settings_path, settings)
    }

    pub fn load_history(&self) -> Vec<HistoryEntry> {
        read_json_or_default(&self.history_path, "истории")
    }

    pub fn save_history(&self, entries: &[HistoryEntry]) -> Result<(), String> {
        write_json_atomic(&self.history_path, entries)
    }

    /// Prepends a new entry, drops oldest unpinned items beyond 500, and saves atomically.
    pub fn add_history_entry(
        &self,
        entries: &mut Vec<HistoryEntry>,
        entry: HistoryEntry,
    ) -> Result<(), String> {
        self.update_history(entries, |next| {
            Self::prepend_history_entry(next, entry);
        })
    }

    pub fn prepend_history_entry(entries: &mut Vec<HistoryEntry>, entry: HistoryEntry) {
        entries.insert(0, entry);
        enforce_history_cap(entries, MAX_HISTORY_ENTRIES);
    }

    pub fn update_history(
        &self,
        entries: &mut Vec<HistoryEntry>,
        change: impl FnOnce(&mut Vec<HistoryEntry>),
    ) -> Result<(), String> {
        let mut next = entries.clone();
        change(&mut next);
        self.save_history(&next)?;
        *entries = next;
        Ok(())
    }

    /// Case-insensitive substring filter across text, kind, and language codes (Unicode-aware).
    pub fn filter_history(entries: &[HistoryEntry], query: Option<&str>) -> Vec<HistoryEntry> {
        let Some(needle) = query.map(str::trim).filter(|s| !s.is_empty()) else {
            return entries.to_vec();
        };
        let q = needle.to_lowercase();

        entries
            .iter()
            .filter(|e| {
                e.source_text.to_lowercase().contains(&q)
                    || e.result_text.to_lowercase().contains(&q)
                    || e.kind.to_lowercase().contains(&q)
                    || e.src_lang.to_lowercase().contains(&q)
                    || e.tgt_lang.to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    pub fn toggle_pin(entries: &mut [HistoryEntry], id: &str) {
        if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
            entry.pinned = !entry.pinned;
        }
    }

    pub fn delete_entry(entries: &mut Vec<HistoryEntry>, id: &str) {
        entries.retain(|e| e.id != id);
    }

    pub fn clear_unpinned(entries: &mut Vec<HistoryEntry>) {
        entries.retain(|e| e.pinned);
    }
}

fn enforce_history_cap(entries: &mut Vec<HistoryEntry>, max_entries: usize) {
    if entries.len() <= max_entries {
        return;
    }

    let mut excess = entries.len() - max_entries;
    let mut idx = entries.len();
    // Keep the new result accessible even if every previous entry was pinned.
    while excess > 0 && idx > 1 {
        idx -= 1;
        if !entries[idx].pinned {
            entries.remove(idx);
            excess -= 1;
        }
    }
}

fn read_json_or_default<T: DeserializeOwned + Default>(path: &Path, label: &str) -> T {
    let Ok(raw) = fs::read_to_string(path) else {
        return T::default();
    };

    match serde_json::from_str::<T>(&raw) {
        Ok(value) => value,
        Err(err) => {
            warn!(
                path = %path.display(),
                "Не удалось прочитать файл {label}: {err}. Используются значения по умолчанию."
            );
            T::default()
        }
    }
}

fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
    }

    let payload = serde_json::to_vec_pretty(value)
        .map_err(|e| format!("Ошибка сериализации JSON для {}: {e}", path.display()))?;

    // Same filesystem for atomic replacement. Never truncate a pre-existing
    // sibling file, and keep the JSON private on Unix (0600).
    let parent = path.parent().ok_or("Не указан каталог для сохранения")?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Не удалось создать временный файл в {}: {e}", parent.display()))?;
    tmp.write_all(&payload)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|e| format!("Ошибка записи файла {}: {e}", path.display()))?;
    tmp.persist(path)
        .map_err(|e| format!("Не удалось атомарно сохранить файл {}: {e}", path.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_storage_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tinybar-test-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn make_entry(id: &str, source: &str, result: &str, pinned: bool) -> HistoryEntry {
        HistoryEntry {
            id: id.to_string(),
            kind: "translate".to_string(),
            created_at: "2026-12-31T15:00:00Z".to_string(),
            src_lang: "ru".to_string(),
            tgt_lang: "en".to_string(),
            source_text: source.to_string(),
            result_text: result.to_string(),
            pinned,
        }
    }

    #[test]
    fn settings_replacement_preserves_unrelated_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new_at(dir.path().join("profile")).unwrap();
        let sibling = storage.data_dir().join("settings.json.tmp");
        fs::write(&sibling, b"existing").unwrap();
        storage.save_settings(&AppSettings::default()).unwrap();
        storage.save_settings(&AppSettings::default()).unwrap();
        assert_eq!(fs::read(sibling).unwrap(), b"existing");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [storage.data_dir(), storage.settings_path.as_path()] {
                assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
            }
        }
    }

    #[test]
    fn failed_history_write_preserves_in_memory_entries() {
        let dir = temp_storage_dir("failed-history");
        let storage = Storage::new_at(dir.clone()).expect("storage");
        fs::create_dir(&storage.history_path).expect("block file replacement");
        let mut entries = vec![make_entry("1", "original", "result", false)];
        assert!(storage.update_history(&mut entries, Storage::clear_unpinned).is_err());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "1");
        fs::remove_dir(&storage.history_path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn quick_paste_policy_preserves_legacy_behavior() {
        let legacy: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.quick_paste_policy, QuickPastePolicy::Allow);
        for mode in ["allow", "ask", "never"] {
            let settings: AppSettings = serde_json::from_value(
                serde_json::json!({ "quick_paste_policy": mode }),
            ).unwrap();
            assert_eq!(serde_json::to_value(settings).unwrap()["quick_paste_policy"], mode);
        }
    }

    #[test]
    fn settings_round_trip() {
        let dir = temp_storage_dir("settings");
        let storage = Storage::new_at(dir.clone()).expect("init storage");

        let settings = AppSettings {
            theme: "dark".to_string(),
            cpu_threads: 6,
            ui_language: "es".into(),
            low_memory_webview: true,
            pause_ms: 3500,
            auto_period_on_pause: true,
            hotkeys: HotkeyConfig {
                translate_selection: "Ctrl+Alt+T".to_string(),
                ..Default::default()
            },
            ..Default::default()
        };

        storage.save_settings(&settings).expect("save settings");
        let loaded = storage.load_settings();

        assert_eq!(loaded.theme, "dark");
        assert_eq!(loaded.cpu_threads, 6);
        assert_eq!(loaded.ui_language, "es");
        assert!(loaded.low_memory_webview);
        assert_eq!(loaded.pause_ms, 3500);
        assert!(loaded.auto_period_on_pause);
        assert_eq!(loaded.hotkeys.translate_selection, "Ctrl+Alt+T");
        assert!(loaded.restore_clipboard);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_round_trip_and_filter_unicode() {
        let dir = temp_storage_dir("history");
        let storage = Storage::new_at(dir.clone()).expect("init storage");

        let mut entries = Vec::new();
        storage
            .add_history_entry(
                &mut entries,
                make_entry("1", "Привет, мир!", "Hello, world!", false),
            )
            .expect("add entry 1");
        storage
            .add_history_entry(
                &mut entries,
                make_entry("2", "Быстрая диктовка", "Fast dictation", true),
            )
            .expect("add entry 2");

        let loaded = storage.load_history();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "2");

        // Cyrillic case-insensitive match
        let cyr = Storage::filter_history(&loaded, Some("ДИКТОВКА"));
        assert_eq!(cyr.len(), 1);
        assert_eq!(cyr[0].id, "2");

        // Latin case-insensitive match
        let lat = Storage::filter_history(&loaded, Some("WORLD"));
        assert_eq!(lat.len(), 1);
        assert_eq!(lat[0].id, "1");

        // Empty query returns everything
        assert_eq!(Storage::filter_history(&loaded, Some("   ")).len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pin_survives_clear_and_delete() {
        let mut entries = vec![
            make_entry("a", "alpha", "альфа", false),
            make_entry("b", "beta", "бета", true),
            make_entry("c", "gamma", "гамма", false),
        ];

        Storage::toggle_pin(&mut entries, "a");
        assert!(entries[0].pinned);

        Storage::clear_unpinned(&mut entries);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.pinned));

        Storage::delete_entry(&mut entries, "b");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "a");
    }

    #[test]
    fn newest_result_survives_a_fully_pinned_history() {
        let mut entries = vec![make_entry("p", "a", "b", true); MAX_HISTORY_ENTRIES];
        for id in ["first", "latest"] {
            Storage::prepend_history_entry(&mut entries, make_entry(id, "a", "b", false));
        }
        assert_eq!(entries.len(), MAX_HISTORY_ENTRIES + 1);
        assert_eq!(entries[0].id, "latest");
        assert!(entries[1..].iter().all(|e| e.pinned));
    }

    #[test]
    fn history_cap_500_preserves_pinned_entries() {
        let dir = temp_storage_dir("cap");
        let storage = Storage::new_at(dir.clone()).expect("init storage");

        let mut entries = Vec::new();
        storage
            .add_history_entry(&mut entries, make_entry("pinned-oldest", "важное", "important", true))
            .expect("add pinned");

        for i in 0..520 {
            let id = format!("u-{i}");
            storage
                .add_history_entry(&mut entries, make_entry(&id, "текст", "text", false))
                .expect("add unpinned");
        }

        assert_eq!(entries.len(), MAX_HISTORY_ENTRIES);
        assert!(
            entries.iter().any(|e| e.id == "pinned-oldest"),
            "oldest pinned entry must survive cap pruning"
        );
        assert_eq!(entries[0].id, "u-519");

        let _ = fs::remove_dir_all(&dir);
    }
}
