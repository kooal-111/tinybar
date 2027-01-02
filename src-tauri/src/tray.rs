use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use tracing::warn;

use crate::hotkeys::normalize_shortcut;
use crate::storage::HotkeyConfig;

pub const TRAY_ID: &str = "tinybar-tray";
pub const MENU_DICTATE: &str = "dictate";
pub const MENU_DICTATE_EN: &str = "dictate_en";
pub const MENU_TRANSLATE: &str = "translate_sel";
pub const MENU_OCR: &str = "ocr_capture";
pub const MENU_SUBTITLES: &str = "live_subtitles";
pub const MENU_MEDIA_FILE: &str = "media_file";
pub const MENU_OPEN_STUDIO: &str = "open_studio";
pub const MENU_UNLOAD_RAM: &str = "unload_ram";
pub const MENU_QUIT: &str = "quit";

const ICON_IDLE_BYTES: &[u8] = include_bytes!("../icons/tray-idle.png");
const ICON_RECORDING_BYTES: &[u8] = include_bytes!("../icons/tray-recording.png");

const DICTATE_LABEL: [&str; 5] = [
    "Быстрая диктовка",
    "Quick dictation",
    "Schnelldiktat",
    "Dictado rápido",
    "快速听写",
];
const DICTATE_EN_LABEL: [&str; 5] = [
    "Диктовка EN",
    "Dictate in English",
    "Diktat auf Englisch",
    "Dictado en inglés",
    "英语听写",
];
const TRANSLATE_LABEL: [&str; 5] = [
    "Перевести выделенное",
    "Translate selection",
    "Auswahl übersetzen",
    "Traducir selección",
    "翻译选中内容",
];
const OCR_LABEL: [&str; 5] = [
    "OCR-перевод экрана",
    "Translate screen region",
    "Bildschirmbereich übersetzen",
    "Traducir área de pantalla",
    "屏幕翻译",
];
const SUBTITLES_LABEL: [&str; 5] = [
    "Живые субтитры ПК",
    "Live captions",
    "Live-Untertitel",
    "Subtítulos en vivo",
    "实时字幕",
];
const MEDIA_LABEL: [&str; 5] = [
    "Расшифровать файл…",
    "Transcribe file…",
    "Datei transkribieren…",
    "Transcribir archivo…",
    "转录文件…",
];
const STUDIO_LABEL: [&str; 5] = [
    "Открыть студию",
    "Open studio",
    "Studio öffnen",
    "Abrir estudio",
    "打开工作室",
];
const UNLOAD_LABEL: [&str; 5] = [
    "Выгрузить модели из ОЗУ",
    "Unload models",
    "Modelle entladen",
    "Liberar modelos",
    "卸载模型",
];
const QUIT_LABEL: [&str; 5] = ["Выход", "Quit", "Beenden", "Salir", "退出"];
const IDLE_LABEL: [&str; 5] = [
    "TinyBar — готов к диктовке, OCR и переводу",
    "TinyBar — ready",
    "TinyBar — bereit",
    "TinyBar — listo",
    "TinyBar — 就绪",
];
const RECORDING_LABEL: [&str; 5] = [
    "TinyBar — идёт запись…",
    "TinyBar — recording…",
    "TinyBar — Aufnahme läuft…",
    "TinyBar — grabando…",
    "TinyBar — 正在录音…",
];

fn tooltip(state: &Language) -> &'static str {
    let labels = if state.recording.load(Ordering::Relaxed) {
        RECORDING_LABEL
    } else {
        IDLE_LABEL
    };
    labels[state.index.load(Ordering::Relaxed)]
}

pub struct Language {
    index: AtomicUsize,
    recording: AtomicBool,
}

impl Default for Language {
    fn default() -> Self {
        Self {
            index: AtomicUsize::new(language_index("en")),
            recording: AtomicBool::new(false),
        }
    }
}

impl Language {
    fn switch_to(&self, language: &str) -> bool {
        let next = language_index(language);
        self.index.swap(next, Ordering::Relaxed) != next
    }
}

pub fn paste_prompt(
    app: &AppHandle,
    title: &str,
) -> (String, &'static str, &'static str, &'static str) {
    let lang = app.state::<Language>().index.load(Ordering::Relaxed);
    localized_prompt(lang, title)
}

fn localized_prompt(
    lang: usize,
    title: &str,
) -> (String, &'static str, &'static str, &'static str) {
    let fallback = [
        "активное окно",
        "the active window",
        "das aktive Fenster",
        "la ventana activa",
        "活动窗口",
    ];
    let target = if title.is_empty() {
        fallback[lang].to_owned()
    } else {
        format!("«{title}»")
    };
    let question = match lang {
        0 => format!("Вставить текст в {target}?"),
        2 => format!("Text in {target} einfügen?"),
        3 => format!("¿Pegar el texto en {target}?"),
        4 => format!("将文本粘贴到{target}吗？"),
        _ => format!("Paste text into {target}?"),
    };
    (
        question,
        DICTATE_LABEL[lang],
        ["Вставить", "Paste", "Einfügen", "Pegar", "粘贴"][lang],
        ["Отмена", "Cancel", "Abbrechen", "Cancelar", "取消"][lang],
    )
}

fn language_index(language: &str) -> usize {
    match language {
        "ru" => 0,
        "de" => 2,
        "es" => 3,
        "zh" | "zh-CN" | "zh-Hans" => 4,
        _ => 1,
    }
}

#[tauri::command]
pub fn set_tray_language(window: tauri::WebviewWindow, language: String) {
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    let state = app.state::<Language>();
    if !state.switch_to(&language) {
        return;
    }
    let settings = app.state::<crate::commands::AppState>();
    let hotkeys = settings.settings.lock().ok().map(|s| s.hotkeys.clone());
    if let Some(keys) = hotkeys {
        refresh_tray_hotkeys(app, &keys);
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Err(err) = tray.set_tooltip(Some(tooltip(&state))) {
            warn!(%err, "Cannot update tray tooltip");
        }
    }
}

pub fn format_menu_label(title: &str, shortcut: &str) -> String {
    let normalized = normalize_shortcut(shortcut);
    #[cfg(target_os = "macos")]
    let normalized = normalized
        .replace("Alt+", "Option+")
        .replace("Super+", "Cmd+");
    menu_label(title, &normalized)
}

fn menu_label(title: &str, shortcut: &str) -> String {
    if shortcut.is_empty() {
        title.to_string()
    } else {
        format!("{title}\t{shortcut}")
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn shortcut_label(app: &AppHandle, action: &str) -> &'static str {
    use crate::hotkeys::*;
    let lang = app.state::<Language>().index.load(Ordering::Relaxed);
    match action {
        ACTION_QUICK_DICTATE => DICTATE_LABEL[lang],
        ACTION_QUICK_DICTATE_EN => DICTATE_EN_LABEL[lang],
        ACTION_TRANSLATE_SELECTION => TRANSLATE_LABEL[lang],
        ACTION_OPEN_STUDIO => STUDIO_LABEL[lang],
        ACTION_OCR_CAPTURE => OCR_LABEL[lang],
        ACTION_LIVE_SUBTITLES => SUBTITLES_LABEL[lang],
        _ => "TinyBar",
    }
}

fn create_tray_menu(app: &AppHandle, hotkeys: &HotkeyConfig) -> tauri::Result<Menu<Wry>> {
    #[cfg(any(target_os = "linux", test))]
    let portal_keys = crate::hotkeys::wayland::tray_keys(app);
    #[cfg(not(any(target_os = "linux", test)))]
    let portal_keys: Option<HotkeyConfig> = None;
    let hotkeys = portal_keys.as_ref().unwrap_or(hotkeys);
    // The portal's trigger_description is localized display text, not an accelerator.
    let label = if portal_keys.is_some() { menu_label } else { format_menu_label };
    let lang = app.state::<Language>().index.load(Ordering::Relaxed);
    let dictate = MenuItem::with_id(
        app,
        MENU_DICTATE,
        label(DICTATE_LABEL[lang], &hotkeys.quick_dictate),
        true,
        None::<&str>,
    )?;
    let dictate_en = MenuItem::with_id(
        app,
        MENU_DICTATE_EN,
        label(DICTATE_EN_LABEL[lang], &hotkeys.quick_dictate_en),
        true,
        None::<&str>,
    )?;
    let translate = MenuItem::with_id(
        app,
        MENU_TRANSLATE,
        label(TRANSLATE_LABEL[lang], &hotkeys.translate_selection),
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let ocr = MenuItem::with_id(
        app,
        MENU_OCR,
        label(OCR_LABEL[lang], &hotkeys.ocr_capture),
        true,
        None::<&str>,
    )?;
    let subtitles = MenuItem::with_id(
        app,
        MENU_SUBTITLES,
        label(SUBTITLES_LABEL[lang], &hotkeys.live_subtitles),
        true,
        None::<&str>,
    )?;
    let media_file =
        MenuItem::with_id(app, MENU_MEDIA_FILE, MEDIA_LABEL[lang], true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let open_studio = MenuItem::with_id(
        app,
        MENU_OPEN_STUDIO,
        label(STUDIO_LABEL[lang], &hotkeys.open_studio),
        true,
        None::<&str>,
    )?;
    let unload_ram =
        MenuItem::with_id(app, MENU_UNLOAD_RAM, UNLOAD_LABEL[lang], true, None::<&str>)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, QUIT_LABEL[lang], true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &dictate,
            &dictate_en,
            &translate,
            &sep1,
            &ocr,
            &subtitles,
            &media_file,
            &sep2,
            &open_studio,
            &unload_ram,
            &sep3,
            &quit,
        ],
    )
}

/// Builds the system tray icon, localized context menu with live configured shortcuts, and click handlers.
pub fn build_tray<F>(app: &AppHandle, hotkeys: &HotkeyConfig, on_menu: F) -> tauri::Result<TrayIcon>
where
    F: Fn(&AppHandle, &str) + Send + Sync + 'static,
{
    let menu = create_tray_menu(app, hotkeys)?;

    let icon = Image::from_bytes(ICON_IDLE_BYTES)?;
    let cb = Arc::new(on_menu);
    let cb_menu = Arc::clone(&cb);
    let cb_click = Arc::clone(&cb);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(tooltip(&app.state::<Language>()))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            cb_menu(app, event.id().as_ref());
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                cb_click(tray.app_handle(), MENU_OPEN_STUDIO);
            }
        })
        .build(app)
}

/// Rebuilds and replaces the system tray context menu live whenever hotkeys change in Settings.
pub fn refresh_tray_hotkeys(app: &AppHandle, hotkeys: &HotkeyConfig) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    match create_tray_menu(app, hotkeys) {
        Ok(menu) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                warn!("Не удалось обновить контекстное меню в трее: {err}");
            }
        }
        Err(err) => {
            warn!("Не удалось пересобрать меню трея с новыми горячими клавишами: {err}");
        }
    }
}

/// Switches the tray icon and tooltip between idle and active recording states.
pub fn set_tray_recording(app: &AppHandle, recording: bool) {
    app.state::<Language>()
        .recording
        .store(recording, Ordering::Relaxed);
    let handle = app.clone();
    // Recording callbacks run on workers. Read the latest state on the same thread
    // as language changes so an older tooltip cannot overwrite the new language.
    if let Err(err) = app.run_on_main_thread(move || update_indicator(&handle)) {
        warn!(%err, "Cannot schedule tray indicator update");
    }
}

fn update_indicator(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let state = app.state::<Language>();
    let bytes = if state.recording.load(Ordering::Relaxed) {
        ICON_RECORDING_BYTES
    } else {
        ICON_IDLE_BYTES
    };
    let tooltip = tooltip(&state);

    match Image::from_bytes(bytes) {
        Ok(icon) => {
            if let Err(err) = tray.set_icon(Some(icon)) {
                warn!("Не удалось обновить иконку в трее: {err}");
            }
        }
        Err(err) => {
            warn!("Не удалось декодировать иконку трея: {err}");
        }
    }

    if let Err(err) = tray.set_tooltip(Some(tooltip)) {
        warn!("Не удалось обновить подсказку трея: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_preserves_recording_across_language_changes() {
        let state = Language::default();
        assert_eq!(tooltip(&state), "TinyBar — ready");
        for (index, tag) in ["ru", "en", "de", "es", "zh"].into_iter().enumerate() {
            state.recording.store(true, Ordering::Relaxed);
            assert!(state.switch_to(tag));
            assert!(!state.switch_to(tag));
            assert_eq!(tooltip(&state), RECORDING_LABEL[index]);
            state.recording.store(false, Ordering::Relaxed);
            assert_eq!(tooltip(&state), IDLE_LABEL[index]);
            assert_ne!(IDLE_LABEL[index], RECORDING_LABEL[index]);
        }
        assert!(!state.switch_to("zh-CN"));
        assert!(state.switch_to("zh-TW"));
        assert_eq!(tooltip(&state), "TinyBar — ready");
        for tag in ["", "fr-FR", "uk-UA"] {
            assert!(!state.switch_to(tag));
        }
    }

    #[test]
    fn localized_menu_and_confirmation_cover_every_language() {
        for lang in 0..5 {
            let labels = [
                DICTATE_LABEL,
                DICTATE_EN_LABEL,
                TRANSLATE_LABEL,
                OCR_LABEL,
                SUBTITLES_LABEL,
                MEDIA_LABEL,
                STUDIO_LABEL,
                UNLOAD_LABEL,
                QUIT_LABEL,
            ];
            let mut seen = std::collections::HashSet::new();
            for label in labels {
                assert!(!label[lang].trim().is_empty());
                assert!(seen.insert(label[lang]));
                assert_eq!(
                    format_menu_label(label[lang], "ctrl + keyt"),
                    format!("{}\tCtrl+T", label[lang])
                );
            }
            let (prompt, title, accept, cancel) = localized_prompt(lang, "TinyBar");
            assert!(prompt.contains("«TinyBar»"));
            assert_eq!(title, DICTATE_LABEL[lang]);
            assert!(!accept.is_empty() && !cancel.is_empty() && accept != cancel);
            let (fallback, ..) = localized_prompt(lang, "");
            assert!(!fallback.contains("«»"));
            assert_ne!(fallback, prompt);
        }
    }

    #[test]
    fn format_menu_label_normalizes_and_handles_empty_shortcut() {
        assert_eq!(menu_label("TinyBar", "Strg + Umschalt + T"), "TinyBar\tStrg + Umschalt + T");
        let lang = language_index("ru");
        assert_eq!(
            format_menu_label(OCR_LABEL[lang], "alt + shift + t"),
            if cfg!(target_os = "macos") {
                "OCR-перевод экрана\tOption+Shift+T"
            } else {
                "OCR-перевод экрана\tAlt+Shift+T"
            }
        );
        assert_eq!(
            format_menu_label(SUBTITLES_LABEL[lang], "  "),
            SUBTITLES_LABEL[lang]
        );
    }
}
