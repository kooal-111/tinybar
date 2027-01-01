use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};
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

const TOOLTIP_IDLE: &str = "TinyBar — готов к диктовке, OCR и переводу";
const TOOLTIP_RECORDING: &str = "TinyBar — идёт запись…";

/// Formats a Russian tray menu label with an optional right-aligned shortcut hint (`Title\tShortcut`).
pub fn format_menu_label(title: &str, shortcut: &str) -> String {
    let normalized = normalize_shortcut(shortcut);
    if normalized.is_empty() {
        title.to_string()
    } else {
        format!("{title}\t{normalized}")
    }
}

fn create_tray_menu(app: &AppHandle, hotkeys: &HotkeyConfig) -> tauri::Result<Menu<Wry>> {
    let dictate = MenuItem::with_id(
        app,
        MENU_DICTATE,
        format_menu_label("Быстрая диктовка", &hotkeys.quick_dictate),
        true,
        None::<&str>,
    )?;
    let dictate_en = MenuItem::with_id(
        app,
        MENU_DICTATE_EN,
        format_menu_label("Диктовка EN", &hotkeys.quick_dictate_en),
        true,
        None::<&str>,
    )?;
    let translate = MenuItem::with_id(
        app,
        MENU_TRANSLATE,
        format_menu_label("Перевести выделенное", &hotkeys.translate_selection),
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let ocr = MenuItem::with_id(
        app,
        MENU_OCR,
        format_menu_label("OCR-перевод экрана", &hotkeys.ocr_capture),
        true,
        None::<&str>,
    )?;
    let subtitles = MenuItem::with_id(
        app,
        MENU_SUBTITLES,
        format_menu_label("Живые субтитры ПК", &hotkeys.live_subtitles),
        true,
        None::<&str>,
    )?;
    let media_file = MenuItem::with_id(
        app,
        MENU_MEDIA_FILE,
        "Расшифровать файл…",
        true,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let open_studio = MenuItem::with_id(
        app,
        MENU_OPEN_STUDIO,
        format_menu_label("Открыть студию", &hotkeys.open_studio),
        true,
        None::<&str>,
    )?;
    let unload_ram = MenuItem::with_id(
        app,
        MENU_UNLOAD_RAM,
        "Выгрузить модели из ОЗУ",
        true,
        None::<&str>,
    )?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Выход", true, None::<&str>)?;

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

/// Builds the system tray icon, Russian context menu with live configured shortcuts, and click handlers.
pub fn build_tray<F>(
    app: &AppHandle,
    hotkeys: &HotkeyConfig,
    on_menu: F,
) -> tauri::Result<TrayIcon>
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
        .tooltip(TOOLTIP_IDLE)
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
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let bytes = if recording {
        ICON_RECORDING_BYTES
    } else {
        ICON_IDLE_BYTES
    };
    let tooltip = if recording {
        TOOLTIP_RECORDING
    } else {
        TOOLTIP_IDLE
    };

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
    fn format_menu_label_normalizes_and_handles_empty_shortcut() {
        assert_eq!(
            format_menu_label("OCR-перевод экрана", "alt + shift + t"),
            "OCR-перевод экрана\tAlt+Shift+T"
        );
        assert_eq!(
            format_menu_label("Живые субтитры ПК", "  "),
            "Живые субтитры ПК"
        );
    }
}
