use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::AppHandle;
use tracing::warn;

pub const TRAY_ID: &str = "tinybar-tray";
pub const MENU_DICTATE: &str = "dictate";
pub const MENU_DICTATE_EN: &str = "dictate_en";
pub const MENU_TRANSLATE: &str = "translate_sel";
pub const MENU_OPEN_STUDIO: &str = "open_studio";
pub const MENU_UNLOAD_RAM: &str = "unload_ram";
pub const MENU_QUIT: &str = "quit";

const ICON_IDLE_BYTES: &[u8] = include_bytes!("../icons/tray-idle.png");
const ICON_RECORDING_BYTES: &[u8] = include_bytes!("../icons/tray-recording.png");

const TOOLTIP_IDLE: &str = "TinyBar — готов к диктовке и переводу";
const TOOLTIP_RECORDING: &str = "TinyBar — идёт запись…";

/// Builds the system tray icon, Russian context menu, and click handlers.
pub fn build_tray<F>(app: &AppHandle, on_menu: F) -> tauri::Result<TrayIcon>
where
    F: Fn(&AppHandle, &str) + Send + Sync + 'static,
{
    let dictate = MenuItem::with_id(
        app,
        MENU_DICTATE,
        "Быстрая диктовка\tAlt+Space",
        true,
        None::<&str>,
    )?;
    let dictate_en = MenuItem::with_id(
        app,
        MENU_DICTATE_EN,
        "Диктовка EN\tAlt+Shift+D",
        true,
        None::<&str>,
    )?;
    let translate = MenuItem::with_id(
        app,
        MENU_TRANSLATE,
        "Перевести выделенное\tAlt+T",
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let open_studio = MenuItem::with_id(
        app,
        MENU_OPEN_STUDIO,
        "Открыть студию\tAlt+Shift+Space",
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
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Выход", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &dictate,
            &dictate_en,
            &translate,
            &sep1,
            &open_studio,
            &unload_ram,
            &sep2,
            &quit,
        ],
    )?;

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
