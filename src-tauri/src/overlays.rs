//! Windows only. Keep the editor alive, but allocate auxiliary renderers on demand.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener, Manager};

struct Overlay {
    label: &'static str,
    in_use: Mutex<()>,
    generation: AtomicU64,
}

impl Overlay {
    const fn new(label: &'static str) -> Self {
        Self {
            label,
            in_use: Mutex::new(()),
            generation: AtomicU64::new(0),
        }
    }
}

static OVERLAYS: [Overlay; 4] = [
    Overlay::new("capsule"),
    Overlay::new("subtitles"),
    Overlay::new("ocr"),
    Overlay::new("popover"),
];

pub fn configure(context: &mut tauri::Context<tauri::Wry>, low_memory: bool) {
    for config in &mut context.config_mut().app.windows {
        // All windows sharing a WebView2 profile must use identical browser options,
        // including overlays created later. Leave the default renderer untouched otherwise.
        if low_memory {
            // Trade JS heap headroom for lower idle memory only when explicitly selected.
            config.additional_browser_args =
                Some("--disable-gpu --js-flags=--optimize-for-size".into());
        }
        if OVERLAYS.iter().any(|o| o.label == config.label) {
            config.create = false;
        }
    }
}

// Worker threads only. The guard protects the gap between creation and show.
// Neither the GUI thread nor React's acknowledgement takes this lock.
pub fn prepare(app: &AppHandle, label: &str) -> Result<MutexGuard<'static, ()>, String> {
    let slot = OVERLAYS
        .iter()
        .find(|o| o.label == label)
        .ok_or("Неизвестное окно")?;
    let lease = slot.in_use.lock().map_err(|_| "Ошибка блокировки окна")?;
    // Also cover a failed startup that never gets as far as showing the window.
    schedule_release(app, slot);
    if app.get_webview_window(label).is_some() {
        return Ok(lease);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == label)
        .ok_or("Не найдена конфигурация окна")?;
    let builder =
        tauri::WebviewWindowBuilder::from_config(app, config).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::sync_channel(1);
    let id = app.once(format!("overlay-ready-{label}"), move |_| {
        let _ = tx.try_send(());
    });
    let result = builder.build();
    let ready = result.is_ok() && rx.recv_timeout(Duration::from_secs(10)).is_ok();
    app.unlisten(id);
    let win = result.map_err(|e| format!("Не удалось создать окно {label}: {e}"))?;
    if !ready {
        retire(&win);
        return Err(format!("Окно {label} не готово. Повторите попытку."));
    }
    // Keep the entire native surface transparent. Only CSS paints the rounded content.
    Ok(lease)
}

fn retire(win: &tauri::WebviewWindow) {
    if let Err(err) = win.destroy() {
        tracing::warn!(%err, "Cannot release hidden overlay");
        return;
    }
    // Tauri unregisters the label asynchronously on the event loop.
    let start = Instant::now();
    while win.app_handle().get_webview_window(win.label()).is_some()
        && start.elapsed() < Duration::from_secs(2)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
}

// Keep rapid repeat actions warm. No periodic WebView or visibility polling.
pub fn hidden(app: &AppHandle, label: &str) {
    if let Some(slot) = OVERLAYS.iter().find(|o| o.label == label) {
        schedule_release(app, slot);
    }
}

fn schedule_release(app: &AppHandle, slot: &'static Overlay) {
    let generation = slot.generation.fetch_add(1, Ordering::AcqRel) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let delay = if slot.label == "ocr" { 6 } else { 15 };
        tokio::time::sleep(Duration::from_secs(delay)).await;
        if slot.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let _ = tauri::async_runtime::spawn_blocking(move || {
            // Serialize with prepare(), including the gap before the first show.
            let Ok(_lease) = slot.in_use.lock() else {
                return;
            };
            if slot.generation.load(Ordering::Acquire) != generation {
                return;
            }
            if let Some(win) = app.get_webview_window(slot.label) {
                if !win.is_visible().unwrap_or(true) {
                    retire(&win);
                }
            }
        })
        .await;
    });
}
