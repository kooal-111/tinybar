use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;
use tracing::warn;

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

/// X11 and Wayland serve selections lazily. Keep one connection alive while the
/// application runs, including across command boundaries and delayed clipboard restore.
pub fn open_clipboard() -> Result<arboard::Clipboard, arboard::Error> {
    #[cfg(target_os = "linux")]
    {
        static OWNER: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut owner = OWNER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if owner.is_none() {
            *owner = Some(arboard::Clipboard::new()?);
        }
    }
    arboard::Clipboard::new()
}

/// Copies the currently selected text from `prev_hwnd` using `Ctrl+C` while preserving
/// the user's previous clipboard text.
pub fn copy_selected_text_from_foreground(prev_hwnd: isize) -> Result<String, String> {
    #[cfg(windows)]
    if prev_hwnd == 0 {
        return Err("Не удалось определить окно с выделенным текстом.".to_string());
    }
    let prev_text = {
        let mut clip = open_clipboard()
            .map_err(|e| format!("Не удалось открыть буфер обмена: {e}"))?;
        let existing = clip.get_text().ok();
        if existing.is_some() {
            clip.set_text(String::new())
                .map_err(|e| format!("Не удалось подготовить буфер обмена: {e}"))?;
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
    let send_res = if cfg!(windows) && capture_foreground_window() != prev_hwnd {
        Err("Не удалось вернуть фокус в окно с выделенным текстом.".to_string())
    } else {
        send_ctrl_c()
    };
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
        let mut clip = open_clipboard()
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
        let mut clip = open_clipboard()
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
    // Never inject into another window or paste unrelated clipboard contents.
    let result = if cfg!(windows) && capture_foreground_window() != target_hwnd {
        Err("Не удалось вернуть фокус в целевое окно. Вставка отменена.".to_string())
    } else if PASTE_GENERATION.load(Ordering::Acquire) != paste_gen
        || !clipboard_matches(seq_after_set, &expected)
    {
        Err("Буфер обмена изменился. Вставка отменена.".to_string())
    } else {
        release_modifier_keys();
        send_ctrl_v()
    };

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
                    let Ok(mut clip) = open_clipboard() else {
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

    result
}

fn clipboard_matches(sequence: u32, expected: &str) -> bool {
    if sequence != 0 {
        return clipboard_seq_number() == sequence;
    }
    // macOS and Linux have no Win32 clipboard sequence. Check the actual
    // contents after focus changes, before asking another app to paste.
    open_clipboard()
        .and_then(|mut clip| clip.get_text())
        .is_ok_and(|text| text == expected)
}

/// Returns current working-set or resident RAM in MiB, or zero when unavailable.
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
        run_helper(
            std::process::Command::new("/bin/ps").args(["-o", "rss=", "-p", &pid]),
            Duration::from_secs(1),
        )
        .ok()
        .and_then(|rss| rss.parse::<f64>().ok())
        .unwrap_or_default() / 1024.0
    }
    #[cfg(target_os = "linux")]
    {
        // VmRSS is in KiB even when the kernel uses non-4K pages.
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status.lines().find_map(|line| {
                    line.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse::<f64>().ok()
                })
            })
            .unwrap_or_default() / 1024.0
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        0.0
    }
}

/// Auxiliary windows must keep transparent pixels outside their CSS shapes.
pub fn apply_window_vibrancy(window: &tauri::WebviewWindow, is_dark: Option<bool>) {
    #[cfg(windows)]
    if let Err(err) = window_vibrancy::apply_mica(window, is_dark) {
        tracing::debug!("Mica unavailable: {err}");
    }
    #[cfg(target_os = "macos")]
    {
        let _ = is_dark;
        let _ = window_vibrancy::apply_vibrancy(
            window,
            window_vibrancy::NSVisualEffectMaterial::HudWindow,
            None,
            Some(12.0),
        );
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (window, is_dark);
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

/// Capture stdout in an anonymous file so a full pipe or an inherited writer cannot
/// prevent the parent from checking its deadline. Never log potentially sensitive output.
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
pub(crate) fn run_helper(
    cmd: &mut std::process::Command,
    timeout: Duration,
) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read, Seek};
    use std::process::Stdio;
    use std::time::Instant;

    let mut output = tempfile::tempfile()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        let failure = match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => return Err(Error::other(status.to_string())),
            Ok(None) if started.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(15));
                continue;
            }
            Ok(None) => Error::new(ErrorKind::TimedOut, "Превышено время ожидания"),
            Err(err) => err,
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(failure);
    }
    const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(MAX_TEXT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err(Error::new(ErrorKind::InvalidData, "Слишком большой объём текста"));
    }
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}

#[cfg(target_os = "macos")]
fn send_platform_chord(key: char) -> Result<(), String> {
    let script = format!(
        r#"tell application "System Events" to keystroke "{key}" using command down"#
    );
    run_helper(
        std::process::Command::new("/usr/bin/osascript").args(["-e", &script]),
        Duration::from_secs(8),
    )
    .map(|_| ())
    .map_err(|err| format!(
        "Не удалось отправить Cmd+{key}. Разрешите TinyBar «Универсальный доступ» и управление System Events в настройках «Конфиденциальность и безопасность», затем повторите действие. ({err})"
    ))
}

#[cfg(target_os = "linux")]
fn send_platform_chord(key: char) -> Result<(), String> {
    let (mut command, hint) = if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
    {
        let mut command = std::process::Command::new("wtype");
        command.args(["-M", "ctrl", "-k", &key.to_string(), "-m", "ctrl"]);
        (command, "Для Wayland установите wtype. Если композитор не поддерживает виртуальную клавиатуру, используйте ручное копирование и вставку.")
    } else {
        let mut command = std::process::Command::new("xdotool");
        command.args(["key", "--clearmodifiers", &format!("ctrl+{key}")]);
        (command, "Для X11 установите xdotool и проверьте доступ к дисплею.")
    };
    run_helper(&mut command, Duration::from_secs(3))
        .map(|_| ())
        .map_err(|err| format!("Не удалось отправить Ctrl+{key}. {hint} ({err})"))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn send_ctrl_c() -> Result<(), String> {
    send_platform_chord('c')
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn send_ctrl_v() -> Result<(), String> {
    send_platform_chord('v')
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn helper_collects_output_and_reports_missing_program() {
        let output = run_helper(
            Command::new(std::env::current_exe().unwrap()).arg("--list"),
            Duration::from_secs(10),
        ).unwrap();
        assert!(output.contains("helper_collects_output_and_reports_missing_program"));
        let missing = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        assert_eq!(
            run_helper(&mut Command::new(missing), Duration::from_secs(1)).unwrap_err().kind(),
            std::io::ErrorKind::NotFound,
        );
    }

    #[test]
    fn helper_timeout_reaps_child() {
        const CHILD_FLAG: &str = "TINYBAR_HELPER_TIMEOUT_CHILD";
        if std::env::var_os(CHILD_FLAG).is_some() {
            thread::sleep(Duration::from_secs(5));
            return;
        }
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.arg("helper_timeout_reaps_child").env(CHILD_FLAG, "1");
        assert_eq!(
            run_helper(&mut cmd, Duration::from_millis(100)).unwrap_err().kind(),
            std::io::ErrorKind::TimedOut,
        );
    }
}
