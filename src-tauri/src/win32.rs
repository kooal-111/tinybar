use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;
use tracing::warn;

/// Window backdrop vibrancy style supported on Windows 11.
#[derive(Debug, Clone, Copy)]
pub enum VibrancyKind {
    Mica,
    Acrylic,
}

#[cfg(windows)]
const MONITOR_MARGIN_PX: i32 = 12;
#[cfg(windows)]
const CAPSULE_BOTTOM_OFFSET_PX: i32 = 28;
const COPY_POLL_MAX_MS: u64 = 240;
const COPY_POLL_STEP_MS: u64 = 15;
const PASTE_FOCUS_WAIT_MS: u64 = 65;
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 650;

static PASTE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Captures the currently active external foreground window handle as `isize` (`0` if unavailable,
/// or if the foreground window belongs to TinyBar itself or the Windows taskbar/tray menu).
pub fn capture_foreground_window() -> isize {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
        };
        // SAFETY: GetForegroundWindow has no preconditions and returns null on failure.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return 0;
        }

        let mut pid: u32 = 0;
        // SAFETY: hwnd is non-null and &mut pid is a valid writable u32 pointer.
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == std::process::id() {
            return 0;
        }

        let mut class_buf = [0u16; 64];
        // SAFETY: class_buf is a valid writable UTF-16 stack buffer.
        let len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
        if len > 0 {
            let cls = String::from_utf16_lossy(&class_buf[..(len as usize).min(class_buf.len())]);
            if matches!(
                cls.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
            ) {
                return 0;
            }
        }

        hwnd.0 as isize
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        // Non-zero sentinel so paste/selection workflows proceed on macOS/Linux.
        1
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        0
    }
}

/// Reads the title text of `hwnd` using a bounded UTF-16 buffer (`""` if unavailable).
pub fn get_window_title(hwnd: isize) -> String {
    if hwnd == 0 {
        return String::new();
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowTextLengthW, GetWindowTextW, IsWindow,
        };

        const MAX_TITLE_CHARS: usize = 512;
        let handle = HWND(hwnd as *mut c_void);

        // SAFETY: IsWindow validates that handle refers to an existing window before querying text.
        unsafe {
            if !IsWindow(handle).as_bool() {
                return String::new();
            }

            let len = GetWindowTextLengthW(handle);
            if len <= 0 {
                return String::new();
            }

            let cap = (len as usize).saturating_add(1).min(MAX_TITLE_CHARS + 1);
            let mut buf = vec![0u16; cap];
            let copied = GetWindowTextW(handle, &mut buf);
            if copied <= 0 {
                return String::new();
            }

            let valid = (copied as usize).min(buf.len());
            String::from_utf16_lossy(&buf[..valid])
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        String::new()
    }
}

/// Restores focus to `hwnd` if it is a valid window; safe no-op for `0` or non-Windows.
pub fn restore_foreground_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsIconic, IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };

        let handle = HWND(hwnd as *mut c_void);
        // SAFETY: We verify the window exists with IsWindow before calling ShowWindow/SetForegroundWindow.
        unsafe {
            if !IsWindow(handle).as_bool() {
                return;
            }
            if IsIconic(handle).as_bool() {
                let _ = ShowWindow(handle, SW_RESTORE);
            }
            let _ = SetForegroundWindow(handle);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

/// Computes a window position near the cursor, clamped inside that monitor's work area
/// with a 12 px margin.
pub fn get_cursor_monitor_clamped_pos(win_w: i32, win_h: i32) -> (i32, i32) {
    #[cfg(windows)]
    {
        if let Some((cursor_x, cursor_y, work)) = cursor_and_work_area() {
            let min_x = work.left + MONITOR_MARGIN_PX;
            let min_y = work.top + MONITOR_MARGIN_PX;
            let max_x = (work.right - win_w - MONITOR_MARGIN_PX).max(min_x);
            let max_y = (work.bottom - win_h - MONITOR_MARGIN_PX).max(min_y);

            let desired_x = cursor_x + 12;
            let desired_y = cursor_y + 12;
            return (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y));
        }
    }
    let _ = (win_w, win_h);
    (64, 64)
}

/// Computes a bottom-centered capsule position on the monitor under the cursor,
/// 28 px above the taskbar (`rcWork.bottom`).
pub fn get_capsule_bottom_center_pos(win_w: i32, win_h: i32) -> (i32, i32) {
    #[cfg(windows)]
    {
        if let Some((_cx, _cy, work)) = cursor_and_work_area() {
            let work_w = work.right - work.left;
            let min_x = work.left + MONITOR_MARGIN_PX;
            let max_x = (work.right - win_w - MONITOR_MARGIN_PX).max(min_x);
            let x = (work.left + (work_w - win_w) / 2).clamp(min_x, max_x);

            let min_y = work.top + MONITOR_MARGIN_PX;
            let max_y = (work.bottom - win_h - MONITOR_MARGIN_PX).max(min_y);
            let y = (work.bottom - win_h - CAPSULE_BOTTOM_OFFSET_PX).clamp(min_y, max_y);
            return (x, y);
        }
    }
    let _ = (win_w, win_h);
    (320, 640)
}

/// Sends `KEYUP` events for any currently held Alt, Shift, Ctrl, or Win modifier keys
/// so synthetic `Ctrl+C` / `Ctrl+V` chords never inherit stuck hotkey modifiers.
/// Masks Alt release with a neutral unassigned VK tap so target apps do not focus their menu bar.
pub fn release_modifier_keys() {
    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
            KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU,
            VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
        };

        const MODIFIERS: [VIRTUAL_KEY; 11] = [
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
            VK_SHIFT,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_LWIN,
            VK_RWIN,
        ];

        let mut inputs = Vec::with_capacity(MODIFIERS.len() + 2);
        let mut alt_was_down = false;
        for vk in MODIFIERS {
            // SAFETY: GetAsyncKeyState takes a virtual key code and has no pointer arguments.
            let state = unsafe { GetAsyncKeyState(vk.0 as i32) };
            let is_down = (state as u16 & 0x8000) != 0;
            if is_down {
                if matches!(vk, VK_MENU | VK_LMENU | VK_RMENU) {
                    alt_was_down = true;
                }
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: vk,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }

        if alt_was_down {
            // Neutral unassigned VK (0xFF) masks a lone Alt tap from activating app menu bars.
            inputs.insert(
                0,
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0xFF),
                            wScan: 0,
                            dwFlags: KEYBD_EVENT_FLAGS(0),
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            );
            inputs.insert(
                1,
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0xFF),
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            );
        }

        if !inputs.is_empty() {
            // SAFETY: inputs is a valid contiguous slice of INPUT structs matching cbSize.
            let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
            if sent as usize != inputs.len() {
                warn!(
                    expected = inputs.len(),
                    sent,
                    "Не все KEYUP-события модификаторов были приняты SendInput"
                );
            }
        }
    }
}

#[cfg(windows)]
fn clipboard_seq_number() -> u32 {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    // SAFETY: GetClipboardSequenceNumber has no preconditions.
    unsafe { GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
fn clipboard_seq_number() -> u32 {
    0
}

/// Copies the currently selected text from `prev_hwnd` using `Ctrl+C` while preserving
/// the user's previous clipboard text.
pub fn copy_selected_text_from_foreground(prev_hwnd: isize) -> Result<String, String> {
    let prev_text = {
        let mut clip = arboard::Clipboard::new()
            .map_err(|e| format!("Не удалось открыть буфер обмена: {e}"))?;
        let existing = clip.get_text().ok();
        if existing.is_some() {
            let _ = clip.set_text(String::new());
        }
        existing
    };

    if prev_hwnd != 0 {
        restore_foreground_window(prev_hwnd);
        if capture_foreground_window() != prev_hwnd {
            thread::sleep(Duration::from_millis(25));
        }
    }

    release_modifier_keys();

    let seq_before = clipboard_seq_number();
    let send_res = send_ctrl_c();
    if send_res.is_ok() {
        let mut waited = 0u64;
        while waited < COPY_POLL_MAX_MS {
            thread::sleep(Duration::from_millis(COPY_POLL_STEP_MS));
            waited += COPY_POLL_STEP_MS;
            if clipboard_seq_number() != seq_before {
                break;
            }
        }
    }

    let captured = {
        let mut clip = arboard::Clipboard::new()
            .map_err(|e| format!("Не удалось прочитать буфер обмена: {e}"))?;
        let new_text = if send_res.is_ok() {
            clip.get_text().ok()
        } else {
            None
        };
        if let Some(prev) = prev_text {
            if let Err(err) = clip.set_text(prev) {
                warn!("Не удалось восстановить буфер обмена после копирования: {err}");
            }
        }
        new_text
    };

    send_res?;

    captured
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Не удалось получить выделенный текст. Выделите текст и повторите попытку.".to_string()
        })
}

/// Writes `text` to the clipboard, focuses `target_hwnd`, sends `Ctrl+V`, and optionally
/// restores the previous clipboard text after a short delay if the user hasn't overwritten it.
pub fn paste_text_into_window(
    target_hwnd: isize,
    text: &str,
    restore_clipboard: bool,
) -> Result<(), String> {
    if target_hwnd == 0 {
        return Err("Целевое окно не найдено. Текст не вставлен, скопируйте его вручную.".to_string());
    }
    let expected = text.to_string();
    let paste_gen = PASTE_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;

    let prev_text = {
        let mut clip = arboard::Clipboard::new()
            .map_err(|e| format!("Не удалось открыть буфер обмена: {e}"))?;
        let existing = if restore_clipboard {
            clip.get_text().ok()
        } else {
            None
        };
        clip.set_text(expected.clone())
            .map_err(|e| format!("Не удалось записать текст в буфер обмена: {e}"))?;
        existing
    };

    let seq_after_set = clipboard_seq_number();
    restore_foreground_window(target_hwnd);
    thread::sleep(Duration::from_millis(PASTE_FOCUS_WAIT_MS));
    release_modifier_keys();
    send_ctrl_v()?;

    if restore_clipboard {
        if let Some(prev) = prev_text {
            let _ = thread::Builder::new()
                .name("tinybar-clipboard-restore".to_string())
                .spawn(move || {
                    thread::sleep(Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS));
                    // Skip restore if a newer paste ran meanwhile so we don't clobber it.
                    if PASTE_GENERATION.load(Ordering::Acquire) != paste_gen {
                        return;
                    }
                    if seq_after_set != 0 && clipboard_seq_number() != seq_after_set {
                        return;
                    }
                    let Ok(mut clip) = arboard::Clipboard::new() else {
                        return;
                    };
                    if let Ok(current) = clip.get_text() {
                        if current == expected {
                            if let Err(err) = clip.set_text(prev) {
                                warn!("Не удалось восстановить исходный буфер обмена: {err}");
                            }
                        }
                    }
                });
        }
    }

    Ok(())
}

/// Returns the current process working-set RAM usage in megabytes (`0.0` off Windows).
pub fn current_process_ram_mb() -> f64 {
    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;

        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };

        // SAFETY: GetCurrentProcess returns a pseudo-handle valid for the current process,
        // and counters is properly sized via `cb`.
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        };

        if ok.is_ok() {
            counters.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
    #[cfg(target_os = "macos")]
    {
        let pid = std::process::id().to_string();
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
        {
            if let Ok(s) = std::str::from_utf8(&out.stdout) {
                if let Ok(kb) = s.trim().parse::<f64>() {
                    return kb / 1024.0;
                }
            }
        }
        0.0
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(statm) = std::fs::read_to_string("/proc/self/statm") {
            if let Some(rss_pages) = statm.split_whitespace().nth(1) {
                if let Ok(pages) = rss_pages.parse::<f64>() {
                    return (pages * 4096.0) / (1024.0 * 1024.0);
                }
            }
        }
        0.0
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        0.0
    }
}

/// Applies Windows 11 Mica or Acrylic backdrop vibrancy gracefully without panicking
/// on older OS builds or unsupported window states.
pub fn apply_window_vibrancy(
    window: &tauri::WebviewWindow,
    kind: VibrancyKind,
    is_dark: Option<bool>,
) {
    #[cfg(windows)]
    {
        let result = match kind {
            VibrancyKind::Mica => window_vibrancy::apply_mica(window, is_dark),
            VibrancyKind::Acrylic => {
                let tint = match is_dark {
                    Some(true) => Some((24, 24, 28, 175)),
                    Some(false) => Some((246, 246, 250, 190)),
                    None => Some((32, 32, 36, 160)),
                };
                window_vibrancy::apply_acrylic(window, tint)
            }
        };

        if let Err(err) = result {
            tracing::debug!("Не удалось применить эффект {kind:?}: {err}");
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = is_dark;
        let radius = match kind {
            VibrancyKind::Mica | VibrancyKind::Acrylic => Some(12.0),
        };
        let _ = window_vibrancy::apply_vibrancy(
            window,
            window_vibrancy::NSVisualEffectMaterial::HudWindow,
            None,
            radius,
        );
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (window, kind, is_dark);
    }
}

#[cfg(windows)]
fn cursor_and_work_area() -> Option<(i32, i32, windows::Win32::Foundation::RECT)> {
    use std::mem::size_of;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT::default();
    // SAFETY: pt is a valid writable POINT on the stack.
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if hmon.0.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return None;
        }
        Some((pt.x, pt.y, info.rcWork))
    }
}

#[cfg(windows)]
fn send_ctrl_c() -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_C;
    send_ctrl_chord(VK_C)
}

#[cfg(target_os = "macos")]
fn send_ctrl_c() -> Result<(), String> {
    let status = std::process::Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to keystroke \"c\" using command down",
        ])
        .status()
        .map_err(|e| format!("Failed to invoke osascript for Cmd+C: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Grant Accessibility permission to TinyBar in System Settings → Privacy & Security → Accessibility.".to_string())
    }
}

#[cfg(target_os = "linux")]
fn send_ctrl_c() -> Result<(), String> {
    if std::process::Command::new("xdotool")
        .args(["key", "--clearmodifiers", "ctrl+c"])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(());
    }
    if std::process::Command::new("wtype")
        .args(["-M", "ctrl", "c", "-m", "ctrl"])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(());
    }
    Err("Install xdotool (X11) or wtype (Wayland) for automatic selection capture.".to_string())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn send_ctrl_c() -> Result<(), String> {
    Err("Synthetic Ctrl+C is not supported on this platform.".to_string())
}

#[cfg(windows)]
fn send_ctrl_v() -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_V;
    send_ctrl_chord(VK_V)
}

#[cfg(target_os = "macos")]
fn send_ctrl_v() -> Result<(), String> {
    let status = std::process::Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to keystroke \"v\" using command down",
        ])
        .status()
        .map_err(|e| format!("Failed to invoke osascript for Cmd+V: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Text copied to clipboard. Grant Accessibility permission for auto-paste.".to_string())
    }
}

#[cfg(target_os = "linux")]
fn send_ctrl_v() -> Result<(), String> {
    if std::process::Command::new("xdotool")
        .args(["key", "--clearmodifiers", "ctrl+v"])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(());
    }
    if std::process::Command::new("wtype")
        .args(["-M", "ctrl", "v", "-m", "ctrl"])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(());
    }
    Err("Text copied to clipboard. Install xdotool (X11) or wtype (Wayland) for auto-paste.".to_string())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn send_ctrl_v() -> Result<(), String> {
    Err("Synthetic Ctrl+V is not supported on this platform.".to_string())
}

#[cfg(windows)]
fn send_ctrl_chord(key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> Result<(), String> {
    use std::mem::size_of;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    };

    let key_input = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    let inputs = [
        key_input(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        key_input(key, KEYBD_EVENT_FLAGS(0)),
        key_input(key, KEYEVENTF_KEYUP),
        key_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ];

    // SAFETY: inputs is a valid 4-element array of INPUT matching cbSize.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        // Ensure VK_CONTROL cannot remain stuck down after a partial SendInput.
        if sent > 0 {
            let ctrl_up = [key_input(VK_CONTROL, KEYEVENTF_KEYUP)];
            unsafe {
                SendInput(&ctrl_up, size_of::<INPUT>() as i32);
            }
        }
        return Err(
            "Windows отклонила ввод клавиатуры (возможно, целевое окно запущено от администратора)."
                .to_string(),
        );
    }
    Ok(())
}
