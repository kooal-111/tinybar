//! Screen region capture, small-caption preprocessing, and offline OCR recognition.
//!
//! - Windows 10/11: Win32 GDI `BitBlt` + `CreateDIBSection` monitor snapshot with RAII GDI guards,
//!   followed by offline WinRT `Windows::Media::Ocr::OcrEngine` recognition.
//! - macOS: `screencapture` snapshot + Apple `Vision` (`VNRecognizeTextRequest` via `/usr/bin/swift`)
//!   with `tesseract` fallback.
//! - Linux: `grim` / `gnome-screenshot` snapshot + `tesseract` offline OCR.

use std::io::Cursor;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

const MIN_SELECTION_PX: u32 = 6;
const SMALL_WIDTH_THRESHOLD_PX: u32 = 120;
const SMALL_HEIGHT_THRESHOLD_PX: u32 = 48;
const SMALL_CAPTION_PAD_PX: u32 = 12;

/// Full-monitor screenshot captured at the moment the user triggers Screen Region OCR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedScreen {
    pub bgra: Vec<u8>,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub png_data_url: String,
}

/// Logical CSS selection rectangle returned by the fullscreen OCR overlay window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrSelectionRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// Encodes a top-down 32-bit BGRA pixel buffer into fast RGBA PNG bytes (`Compression::Fast`).
pub fn encode_bgra_to_png(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("Некорректные размеры снимка экрана (0×0).".to_string());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Переполнение буфера при кодировании снимка экрана.".to_string())?;
    if bgra.len() < expected {
        return Err(format!(
            "Размер буфера BGRA ({}) меньше ожидаемого ({expected}).",
            bgra.len()
        ));
    }

    let mut rgba = Vec::with_capacity(expected);
    for px in bgra[..expected].chunks_exact(4) {
        rgba.push(px[2]);
        rgba.push(px[1]);
        rgba.push(px[0]);
        rgba.push(255);
    }

    let mut png_bytes = Vec::with_capacity(expected / 3);
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("Не удалось записать заголовок PNG: {e}"))?;
        writer
            .write_image_data(&rgba)
            .map_err(|e| format!("Не удалось закодировать снимок экрана в PNG: {e}"))?;
    }

    Ok(png_bytes)
}

/// Encodes a top-down BGRA buffer as a `"data:image/png;base64,..."` data URL.
pub fn encode_bgra_to_png_data_url(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<String, String> {
    let png_bytes = encode_bgra_to_png(bgra, width, height)?;
    let mut url = String::with_capacity(22 + (png_bytes.len() * 4 / 3) + 4);
    url.push_str("data:image/png;base64,");
    BASE64_STANDARD.encode_string(&png_bytes, &mut url);
    Ok(url)
}

/// Decodes raw PNG bytes into `(bgra_pixels, width, height)` in 32-bit top-down BGRA8 format.
pub fn decode_png_to_bgra(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("Не удалось прочитать PNG-снимок экрана: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("Не удалось декодировать кадр PNG: {e}"))?;

    let width = info.width;
    let height = info.height;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "Переполнение размеров PNG-изображения.".to_string())?;
    let frame = &buf[..info.buffer_size()];

    let mut bgra = Vec::with_capacity(pixel_count * 4);
    match info.color_type {
        png::ColorType::Rgba => {
            for px in frame.chunks_exact(4).take(pixel_count) {
                bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        png::ColorType::Rgb => {
            for px in frame.chunks_exact(3).take(pixel_count) {
                bgra.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in frame.chunks_exact(2).take(pixel_count) {
                bgra.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in frame.iter().take(pixel_count) {
                bgra.extend_from_slice(&[g, g, g, 255]);
            }
        }
        png::ColorType::Indexed => {
            return Err("Индексированный формат PNG не удалось развернуть в RGB.".to_string());
        }
    }

    if bgra.len() != pixel_count * 4 {
        return Err("Повреждённый буфер пикселей PNG-снимка.".to_string());
    }

    Ok((bgra, width, height))
}

/// Captures a frozen screenshot of the monitor currently containing the mouse cursor.
pub fn capture_cursor_monitor_snapshot() -> Result<CapturedScreen, String> {
    #[cfg(windows)]
    {
        capture_cursor_monitor_windows()
    }
    #[cfg(target_os = "macos")]
    {
        capture_cursor_monitor_macos()
    }
    #[cfg(target_os = "linux")]
    {
        capture_cursor_monitor_linux()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err("Захват экрана для OCR не поддерживается на данной платформе.".to_string())
    }
}

#[cfg(windows)]
mod win_gdi {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        DeleteDC, DeleteObject, ReleaseDC, SelectObject, HBITMAP, HDC, HGDIOBJ,
    };

    /// RAII guard releasing a screen `HDC` obtained via `GetDC`.
    pub(super) struct ScreenDcGuard {
        pub(super) hwnd: HWND,
        pub(super) hdc: HDC,
    }

    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.hdc.is_invalid() {
                // SAFETY: `self.hdc` was acquired from `GetDC(self.hwnd)` and is released once on drop.
                unsafe {
                    let _ = ReleaseDC(self.hwnd, self.hdc);
                }
            }
        }
    }

    /// RAII guard deleting an offscreen memory `HDC` created via `CreateCompatibleDC`.
    pub(super) struct MemoryDcGuard {
        pub(super) hdc: HDC,
    }

    impl Drop for MemoryDcGuard {
        fn drop(&mut self) {
            if !self.hdc.is_invalid() {
                // SAFETY: `self.hdc` was created by `CreateCompatibleDC` and is deleted once on drop.
                unsafe {
                    let _ = DeleteDC(self.hdc);
                }
            }
        }
    }

    /// RAII guard deleting a DIB `HBITMAP` created via `CreateDIBSection`.
    pub(super) struct DibBitmapGuard {
        pub(super) hbitmap: HBITMAP,
    }

    impl Drop for DibBitmapGuard {
        fn drop(&mut self) {
            if !self.hbitmap.is_invalid() {
                // SAFETY: `self.hbitmap` owns a valid GDI bitmap object and is deselected before drop.
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.hbitmap.0));
                }
            }
        }
    }

    /// RAII guard restoring the previously selected `HGDIOBJ` into `hdc` before the bitmap is deleted.
    pub(super) struct SelectedObjectGuard {
        pub(super) hdc: HDC,
        pub(super) prev_obj: HGDIOBJ,
    }

    impl Drop for SelectedObjectGuard {
        fn drop(&mut self) {
            if !self.hdc.is_invalid() && !self.prev_obj.is_invalid() {
                // SAFETY: `self.prev_obj` was returned by `SelectObject(self.hdc, ...)` and is valid for `self.hdc`.
                unsafe {
                    let _ = SelectObject(self.hdc, self.prev_obj);
                }
            }
        }
    }
}

#[cfg(windows)]
fn capture_cursor_monitor_windows() -> Result<CapturedScreen, String> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::{HANDLE, HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, GetDC, GetDeviceCaps, GetMonitorInfoW,
        MonitorFromPoint, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HGDIOBJ, LOGPIXELSX, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    use win_gdi::{DibBitmapGuard, MemoryDcGuard, ScreenDcGuard, SelectedObjectGuard};

    let mut cursor = POINT::default();
    // SAFETY: `cursor` is a valid writable stack `POINT`.
    unsafe {
        GetCursorPos(&mut cursor)
            .map_err(|e| format!("Не удалось определить координаты курсора мыши: {e}"))?;
    }

    // SAFETY: `MonitorFromPoint` accepts any `POINT` by value and returns the nearest HMONITOR.
    let hmon = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
    if hmon.0.is_null() {
        return Err("Не удалось определить активный монитор под курсором.".to_string());
    }

    let mut mon_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `mon_info.cbSize` is initialized to `size_of::<MONITORINFO>()` and `hmon` is non-null.
    let ok = unsafe { GetMonitorInfoW(hmon, &mut mon_info).as_bool() };
    if !ok {
        return Err("Не удалось получить геометрию монитора (GetMonitorInfoW).".to_string());
    }

    let rc = mon_info.rcMonitor;
    let origin_x = rc.left;
    let origin_y = rc.top;
    let width_i32 = rc.right - rc.left;
    let height_i32 = rc.bottom - rc.top;
    if width_i32 <= 0 || height_i32 <= 0 {
        return Err("Некорректные размеры области монитора.".to_string());
    }
    let width = width_i32 as u32;
    let height = height_i32 as u32;

    let desktop_hwnd = HWND(std::ptr::null_mut());
    // SAFETY: `GetDC(NULL)` acquires a read-only device context covering the virtual screen.
    let screen_hdc = unsafe { GetDC(desktop_hwnd) };
    if screen_hdc.is_invalid() {
        return Err("Не удалось получить контекст экрана (GetDC).".to_string());
    }
    let screen_dc = ScreenDcGuard {
        hwnd: desktop_hwnd,
        hdc: screen_hdc,
    };

    // SAFETY: `screen_dc.hdc` is a valid screen device context.
    let dpi_x = unsafe { GetDeviceCaps(screen_dc.hdc, LOGPIXELSX) };
    let scale_factor = if dpi_x > 0 {
        (dpi_x as f64 / 96.0).clamp(0.5, 4.0)
    } else {
        1.0
    };

    // SAFETY: `CreateCompatibleDC` creates an offscreen memory DC compatible with `screen_dc.hdc`.
    let mem_hdc = unsafe { CreateCompatibleDC(screen_dc.hdc) };
    if mem_hdc.is_invalid() {
        return Err("Не удалось создать буферный контекст GDI (CreateCompatibleDC).".to_string());
    }
    let mem_dc = MemoryDcGuard { hdc: mem_hdc };

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width_i32,
            // Negative height requests a top-down DIB without vertical flip.
            biHeight: -height_i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: Default::default(),
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    // SAFETY: `bmi` describes a valid 32-bit top-down RGB DIB and `bits_ptr` receives the GDI-allocated pixel buffer.
    let hbitmap = unsafe {
        CreateDIBSection(
            mem_dc.hdc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            HANDLE(std::ptr::null_mut()),
            0,
        )
        .map_err(|e| format!("Не удалось выделить DIB-буфер для снимка экрана: {e}"))?
    };
    let dib_guard = DibBitmapGuard { hbitmap };
    if bits_ptr.is_null() {
        return Err("Система не выделила память пикселей для DIB-секции.".to_string());
    }

    // SAFETY: Both `mem_dc.hdc` and `dib_guard.hbitmap` are valid GDI handles; `SelectedObjectGuard` restores `prev_obj` before `dib_guard` drops.
    let prev_obj = unsafe { SelectObject(mem_dc.hdc, HGDIOBJ(dib_guard.hbitmap.0)) };
    if prev_obj.is_invalid() {
        return Err("Не удалось выбрать DIB-секцию в контекст GDI (SelectObject).".to_string());
    }
    let _select_guard = SelectedObjectGuard {
        hdc: mem_dc.hdc,
        prev_obj,
    };

    // SAFETY: `mem_dc.hdc` has a `width × height` 32-bit DIB selected, and `screen_dc.hdc` is the virtual screen DC.
    unsafe {
        BitBlt(
            mem_dc.hdc,
            0,
            0,
            width_i32,
            height_i32,
            screen_dc.hdc,
            origin_x,
            origin_y,
            SRCCOPY,
        )
        .map_err(|e| format!("Не удалось скопировать пиксели экрана (BitBlt): {e}"))?;
    }

    let byte_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Переполнение размера кадра при захвате экрана.".to_string())?;

    // SAFETY: `CreateDIBSection` allocated at least `width * height * 4` contiguous bytes at `bits_ptr`,
    // and `BitBlt` completed synchronously before we copy the slice into owned `Vec<u8>`.
    let mut bgra = unsafe { std::slice::from_raw_parts(bits_ptr as *const u8, byte_len).to_vec() };
    // GDI `BitBlt(..., SRCCOPY)` can leave the alpha byte at 0; normalize alpha to 255.
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let png_data_url = encode_bgra_to_png_data_url(&bgra, width, height)?;

    Ok(CapturedScreen {
        bgra,
        origin_x,
        origin_y,
        width,
        height,
        scale_factor,
        png_data_url,
    })
}

#[cfg(target_os = "macos")]
fn capture_cursor_monitor_macos() -> Result<CapturedScreen, String> {
    use std::fs;
    use std::process::Command;

    let tmp_path = std::env::temp_dir().join(format!("tinybar-ocr-{}.png", uuid::Uuid::new_v4()));
    let status = Command::new("screencapture")
        .args(["-x", "-t", "png"])
        .arg(&tmp_path)
        .status()
        .map_err(|e| format!("Не удалось запустить утилиту screencapture: {e}"))?;

    if !status.success() || !tmp_path.is_file() {
        let _ = fs::remove_file(&tmp_path);
        return Err(
            "Не удалось сделать снимок экрана. Проверьте разрешение «Запись экрана» для TinyBar в Системных настройках."
                .to_string(),
        );
    }

    let png_bytes = fs::read(&tmp_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Не удалось прочитать временный файл снимка экрана: {e}")
    })?;
    let _ = fs::remove_file(&tmp_path);

    let (bgra, width, height) = decode_png_to_bgra(&png_bytes)?;
    let mut png_data_url = String::with_capacity(22 + (png_bytes.len() * 4 / 3) + 4);
    png_data_url.push_str("data:image/png;base64,");
    BASE64_STANDARD.encode_string(&png_bytes, &mut png_data_url);

    Ok(CapturedScreen {
        bgra,
        origin_x: 0,
        origin_y: 0,
        width,
        height,
        scale_factor: 1.0,
        png_data_url,
    })
}

#[cfg(target_os = "linux")]
fn capture_cursor_monitor_linux() -> Result<CapturedScreen, String> {
    use std::fs;
    use std::process::Command;

    let tmp_path = std::env::temp_dir().join(format!("tinybar-ocr-{}.png", uuid::Uuid::new_v4()));

    let grim_ok = Command::new("grim")
        .arg(&tmp_path)
        .status()
        .is_ok_and(|s| s.success())
        && tmp_path.is_file();

    let captured = if grim_ok {
        true
    } else {
        Command::new("gnome-screenshot")
            .arg("-f")
            .arg(&tmp_path)
            .status()
            .is_ok_and(|s| s.success())
            && tmp_path.is_file()
    };

    if !captured {
        let _ = fs::remove_file(&tmp_path);
        return Err(
            "Не удалось сделать снимок экрана: установите пакет «grim» (Wayland) или «gnome-screenshot» (X11/GNOME)."
                .to_string(),
        );
    }

    let png_bytes = fs::read(&tmp_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Не удалось прочитать временный снимок экрана: {e}")
    })?;
    let _ = fs::remove_file(&tmp_path);

    let (bgra, width, height) = decode_png_to_bgra(&png_bytes)?;
    let mut png_data_url = String::with_capacity(22 + (png_bytes.len() * 4 / 3) + 4);
    png_data_url.push_str("data:image/png;base64,");
    BASE64_STANDARD.encode_string(&png_bytes, &mut png_data_url);

    Ok(CapturedScreen {
        bgra,
        origin_x: 0,
        origin_y: 0,
        width,
        height,
        scale_factor: 1.0,
        png_data_url,
    })
}

/// Crops a physical region out of `src_bgra` (converting logical CSS coordinates via `rect.scale_factor`)
/// and upscales `2×` with a neutral `12 px` border pad when `width < 120` or `height < 48`.
pub fn crop_and_prepare_bgra(
    src_bgra: &[u8],
    src_w: u32,
    src_h: u32,
    rect: &OcrSelectionRect,
) -> Result<(Vec<u8>, u32, u32), String> {
    if src_w == 0 || src_h == 0 {
        return Err("Исходный снимок экрана пуст.".to_string());
    }
    let expected_src = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Переполнение буфера исходного изображения.".to_string())?;
    if src_bgra.len() < expected_src {
        return Err("Буфер снимка экрана повреждён или имеет недостаточный размер.".to_string());
    }

    if rect.width == 0 || rect.height == 0 {
        return Err(
            "Выделенная область слишком мала (минимум 6×6 пикс.). Выделите участок с текстом."
                .to_string(),
        );
    }

    let scale = if rect.scale_factor.is_finite() && rect.scale_factor > 0.0 {
        rect.scale_factor
    } else {
        1.0
    };

    let raw_x0 = (rect.x as f64 * scale).round() as i64;
    let raw_y0 = (rect.y as f64 * scale).round() as i64;
    let raw_x1 = ((rect.x as f64 + rect.width as f64) * scale).round() as i64;
    let raw_y1 = ((rect.y as f64 + rect.height as f64) * scale).round() as i64;

    let x0 = raw_x0.clamp(0, src_w as i64) as u32;
    let y0 = raw_y0.clamp(0, src_h as i64) as u32;
    let x1 = raw_x1.clamp(0, src_w as i64) as u32;
    let y1 = raw_y1.clamp(0, src_h as i64) as u32;

    if x1 <= x0 || y1 <= y0 {
        return Err("Выделенная область находится за пределами снимка экрана.".to_string());
    }

    let crop_w = x1 - x0;
    let crop_h = y1 - y0;
    if crop_w < MIN_SELECTION_PX || crop_h < MIN_SELECTION_PX {
        return Err(format!(
            "Выделенная область слишком мала ({crop_w}×{crop_h} пикс., минимум {MIN_SELECTION_PX}×{MIN_SELECTION_PX})."
        ));
    }

    let src_stride = (src_w as usize) * 4;
    let crop_row_bytes = (crop_w as usize) * 4;
    let mut cropped = Vec::with_capacity(crop_row_bytes * (crop_h as usize));
    for row in y0..y1 {
        let start = (row as usize) * src_stride + (x0 as usize) * 4;
        cropped.extend_from_slice(&src_bgra[start..start + crop_row_bytes]);
    }

    if crop_h < SMALL_HEIGHT_THRESHOLD_PX || crop_w < SMALL_WIDTH_THRESHOLD_PX {
        let (up_bgra, up_w, up_h) = upscale_bilinear_2x(&cropped, crop_w, crop_h);
        let pad_px = estimate_edge_neutral_bgra(&up_bgra, up_w, up_h);
        let (padded, pad_w, pad_h) =
            add_uniform_border_bgra(&up_bgra, up_w, up_h, SMALL_CAPTION_PAD_PX, pad_px);
        Ok((padded, pad_w, pad_h))
    } else {
        Ok((cropped, crop_w, crop_h))
    }
}

fn upscale_bilinear_2x(src: &[u8], src_w: u32, src_h: u32) -> (Vec<u8>, u32, u32) {
    let dst_w = src_w.saturating_mul(2);
    let dst_h = src_h.saturating_mul(2);
    let mut dst = vec![255u8; (dst_w as usize) * (dst_h as usize) * 4];

    let max_sx = (src_w.saturating_sub(1)) as f32;
    let max_sy = (src_h.saturating_sub(1)) as f32;

    for dy in 0..dst_h {
        let sy = ((dy as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, max_sy);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let wy = sy - y0 as f32;

        for dx in 0..dst_w {
            let sx = ((dx as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, max_sx);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let wx = sx - x0 as f32;

            let i00 = ((y0 * src_w + x0) as usize) * 4;
            let i10 = ((y0 * src_w + x1) as usize) * 4;
            let i01 = ((y1 * src_w + x0) as usize) * 4;
            let i11 = ((y1 * src_w + x1) as usize) * 4;

            let out_idx = ((dy * dst_w + dx) as usize) * 4;
            for c in 0..3 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                let val = top * (1.0 - wy) + bot * wy;
                dst[out_idx + c] = val.round().clamp(0.0, 255.0) as u8;
            }
            dst[out_idx + 3] = 255;
        }
    }

    (dst, dst_w, dst_h)
}

fn estimate_edge_neutral_bgra(bgra: &[u8], w: u32, h: u32) -> [u8; 4] {
    if w == 0 || h == 0 || bgra.len() < (w as usize) * (h as usize) * 4 {
        return [240, 240, 240, 255];
    }

    let mut luma_sum: u64 = 0;
    let mut count: u64 = 0;
    let mut sample_px = |x: u32, y: u32| {
        let idx = ((y * w + x) as usize) * 4;
        let b = bgra[idx] as u64;
        let g = bgra[idx + 1] as u64;
        let r = bgra[idx + 2] as u64;
        // ITU-R BT.601 integer luminance approximation
        let y_luma = (299 * r + 587 * g + 114 * b + 500) / 1000;
        luma_sum += y_luma;
        count += 1;
    };

    for x in 0..w {
        sample_px(x, 0);
        if h > 1 {
            sample_px(x, h - 1);
        }
    }
    if h > 2 {
        for y in 1..(h - 1) {
            sample_px(0, y);
            if w > 1 {
                sample_px(w - 1, y);
            }
        }
    }

    let avg_luma = if count > 0 {
        (luma_sum / count).min(255) as u8
    } else {
        240
    };
    [avg_luma, avg_luma, avg_luma, 255]
}

fn add_uniform_border_bgra(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    pad: u32,
    fill_bgra: [u8; 4],
) -> (Vec<u8>, u32, u32) {
    let dst_w = src_w + pad * 2;
    let dst_h = src_h + pad * 2;
    let total_px = (dst_w as usize) * (dst_h as usize);
    let mut dst = Vec::with_capacity(total_px * 4);
    for _ in 0..total_px {
        dst.extend_from_slice(&fill_bgra);
    }

    let src_row_bytes = (src_w as usize) * 4;
    let dst_stride = (dst_w as usize) * 4;
    for y in 0..src_h {
        let src_off = (y as usize) * src_row_bytes;
        let dst_off = ((y + pad) as usize) * dst_stride + (pad as usize) * 4;
        dst[dst_off..dst_off + src_row_bytes]
            .copy_from_slice(&src[src_off..src_off + src_row_bytes]);
    }

    (dst, dst_w, dst_h)
}

/// Crops `rect` out of `snapshot` and runs offline OS-native text recognition.
pub fn recognize_region_text(
    snapshot: &CapturedScreen,
    rect: &OcrSelectionRect,
) -> Result<String, String> {
    let (cropped_bgra, width, height) =
        crop_and_prepare_bgra(&snapshot.bgra, snapshot.width, snapshot.height, rect)?;

    #[cfg(windows)]
    {
        recognize_bgra_windows(&cropped_bgra, width, height)
    }
    #[cfg(target_os = "macos")]
    {
        recognize_bgra_macos(&cropped_bgra, width, height)
    }
    #[cfg(target_os = "linux")]
    {
        recognize_bgra_linux(&cropped_bgra, width, height)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (cropped_bgra, width, height);
        Err("Офлайн-OCR не поддерживается на данной платформе.".to_string())
    }
}

#[cfg(windows)]
fn recognize_bgra_windows(bgra: &[u8], width: u32, height: u32) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::{OcrEngine, OcrResult};
    use windows::Security::Cryptography::CryptographicBuffer;

    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    if width > max_dim || height > max_dim {
        return Err(format!(
            "Выделенная область ({width}×{height}) превышает максимальный размер WinRT OCR ({max_dim} пикс.). Выделите меньший участок."
        ));
    }

    let ibuf = CryptographicBuffer::CreateFromByteArray(bgra)
        .map_err(|e| format!("Не удалось подготовить буфер изображения для OCR: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &ibuf,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
        BitmapAlphaMode::Ignore,
    )
    .map_err(|e| format!("Не удалось создать SoftwareBitmap для WinRT OCR: {e}"))?;

    let extract_lines = |res: &OcrResult| -> String {
        if let Ok(lines) = res.Lines() {
            let count = lines.Size().unwrap_or(0);
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count {
                if let Ok(line) = lines.GetAt(i) {
                    if let Ok(txt) = line.Text() {
                        let s = txt.to_string();
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            out.push(trimmed.to_string());
                        }
                    }
                }
            }
            if !out.is_empty() {
                return out.join("\n");
            }
        }
        res.Text()
            .map(|h| h.to_string().trim().to_string())
            .unwrap_or_default()
    };

    let run_engine = |engine: &OcrEngine| -> Option<(String, String)> {
        let tag = engine
            .RecognizerLanguage()
            .and_then(|l| l.LanguageTag())
            .map(|t| t.to_string())
            .unwrap_or_default();
        let op = engine.RecognizeAsync(&bitmap).ok()?;
        let res = op.get().ok()?;
        Some((tag, extract_lines(&res)))
    };

    let mut available_tags: Vec<String> = Vec::new();
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        let count = langs.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(lang) = langs.GetAt(i) {
                if let Ok(tag) = lang.LanguageTag() {
                    available_tags.push(tag.to_string());
                }
            }
        }
    }

    let find_installed_tag = |prefix: &str| -> Option<String> {
        available_tags
            .iter()
            .find(|t| {
                let lower = t.to_ascii_lowercase();
                lower == prefix || lower.starts_with(&format!("{prefix}-"))
            })
            .cloned()
    };

    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut tried_prefixes: Vec<String> = Vec::new();

    if let Ok(profile_engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        if let Some((tag, text)) = run_engine(&profile_engine) {
            let prefix = tag
                .split('-')
                .next()
                .unwrap_or(&tag)
                .to_ascii_lowercase();
            if !prefix.is_empty() {
                tried_prefixes.push(prefix);
            }
            candidates.push((tag, text));
        }
    }

    let first_non_empty = candidates
        .first()
        .is_some_and(|(_, txt)| meaningful_char_score(txt) >= 8);
    let has_both_ru_and_en =
        find_installed_tag("ru").is_some() && find_installed_tag("en").is_some();

    // Evaluate installed `ru` and `en` recognizers whenever the first pass is empty/short
    // or when both RU & EN packs are installed (e.g. `ru` handles Cyrillic + mixed Latin,
    // while `en` excels on dense English UI/code without Cyrillic false-positives).
    if !first_non_empty || has_both_ru_and_en {
        for wanted in ["ru", "en"] {
            if tried_prefixes.iter().any(|p| p == wanted) {
                continue;
            }
            if let Some(tag) = find_installed_tag(wanted) {
                if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag.as_str())) {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                        if let Some( pair) = run_engine(&engine) {
                            tried_prefixes.push(wanted.to_string());
                            candidates.push(pair);
                        }
                    }
                }
            }
        }
    }

    // If still empty and another recognizer language is installed, try the first available pack.
    if candidates.iter().all(|(_, t)| t.trim().is_empty()) {
        for tag in &available_tags {
            let prefix = tag
                .split('-')
                .next()
                .unwrap_or(tag)
                .to_ascii_lowercase();
            if tried_prefixes.iter().any(|p| p == &prefix) {
                continue;
            }
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag.as_str())) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    if let Some(pair) = run_engine(&engine) {
                        tried_prefixes.push(prefix);
                        let got_text = !pair.1.trim().is_empty();
                        candidates.push(pair);
                        if got_text {
                            break;
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() && available_tags.is_empty() {
        return Err(
            "В Windows не установлено ни одного языкового пакета распознавания текста (WinRT OCR). Установите языковой пакет в Параметрах Windows → Время и язык → Язык и регион."
                .to_string(),
        );
    }

    let best = pick_best_ocr_candidate(&candidates);
    if best.is_empty() {
        return Err("Текст в выделенной области не обнаружен.".to_string());
    }

    Ok(best)
}

#[cfg(any(windows, test))]
fn meaningful_char_score(text: &str) -> usize {
    let mut score = 0usize;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            score += 3;
        } else if ch.is_numeric() {
            score += 2;
        } else if matches!(
            ch,
            '.' | ',' | ':' | ';' | '!' | '?' | '-' | '_' | '/' | '\\' | '(' | ')' | '[' | ']'
        ) {
            score += 1;
        }
    }
    score
}

#[cfg(any(windows, test))]
fn pick_best_ocr_candidate(candidates: &[(String, String)]) -> String {
    let mut best_text = String::new();
    let mut best_score = 0usize;

    for (tag, raw_text) in candidates {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut score = meaningful_char_score(trimmed);
        let is_ru_engine = tag.to_ascii_lowercase().starts_with("ru");
        let has_cyrillic = trimmed
            .chars()
            .any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
        // When actual Cyrillic characters are recognized by the Russian engine, give a slight
        // preference bonus over English-only homoglyph approximations of Cyrillic letters.
        if is_ru_engine && has_cyrillic {
            score = score.saturating_add(6);
        }

        if score > best_score || (best_text.is_empty() && !trimmed.is_empty()) {
            best_score = score;
            best_text = trimmed.to_string();
        }
    }

    best_text
}

#[cfg(target_os = "macos")]
fn recognize_bgra_macos(bgra: &[u8], width: u32, height: u32) -> Result<String, String> {
    use std::fs;
    use std::process::Command;

    let png_bytes = encode_bgra_to_png(bgra, width, height)?;
    let tmp_path =
        std::env::temp_dir().join(format!("tinybar-ocr-crop-{}.png", uuid::Uuid::new_v4()));
    fs::write(&tmp_path, &png_bytes)
        .map_err(|e| format!("Не удалось записать временный PNG для OCR: {e}"))?;

    let swift_script = r#"
import Foundation
import Vision
import AppKit

let path = CommandLine.arguments[1]
guard let img = NSImage(contentsOfFile: path),
      let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    exit(2)
}
let req = VNRecognizeTextRequest()
req.recognitionLevel = .accurate
req.usesLanguageCorrection = true
req.recognitionLanguages = ["ru-RU", "en-US"]
let handler = VNImageRequestHandler(cgImage: cg, options: [:])
try handler.perform([req])
let lines = (req.results ?? []).compactMap { $0.topCandidates(1).first?.string }
print(lines.joined(separator: "\n"))
"#;

    let swift_out = Command::new("/usr/bin/swift")
        .arg("-e")
        .arg(swift_script)
        .arg(&tmp_path)
        .output();

    if let Ok(out) = swift_out {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let _ = fs::remove_file(&tmp_path);
            if text.is_empty() {
                return Err("Текст в выделенной области не обнаружен.".to_string());
            }
            return Ok(text);
        }
    }

    let tess_out = Command::new("tesseract")
        .arg(&tmp_path)
        .arg("stdout")
        .args(["-l", "rus+eng"])
        .output()
        .or_else(|_| {
            Command::new("tesseract")
                .arg(&tmp_path)
                .arg("stdout")
                .args(["-l", "eng"])
                .output()
        });
    let _ = fs::remove_file(&tmp_path);

    match tess_out {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                Err("Текст в выделенной области не обнаружен.".to_string())
            } else {
                Ok(text)
            }
        }
        _ => Err(
            "Не удалось выполнить OCR через Apple Vision или tesseract на macOS.".to_string(),
        ),
    }
}

#[cfg(target_os = "linux")]
fn recognize_bgra_linux(bgra: &[u8], width: u32, height: u32) -> Result<String, String> {
    use std::fs;
    use std::process::Command;

    let png_bytes = encode_bgra_to_png(bgra, width, height)?;
    let tmp_path =
        std::env::temp_dir().join(format!("tinybar-ocr-crop-{}.png", uuid::Uuid::new_v4()));
    fs::write(&tmp_path, &png_bytes)
        .map_err(|e| format!("Не удалось записать временный PNG для OCR: {e}"))?;

    let mut out = Command::new("tesseract")
        .arg(&tmp_path)
        .arg("stdout")
        .args(["-l", "rus+eng"])
        .output();

    if out.as_ref().is_ok_and(|o| !o.status.success()) {
        out = Command::new("tesseract")
            .arg(&tmp_path)
            .arg("stdout")
            .args(["-l", "eng"])
            .output();
    }
    let _ = fs::remove_file(&tmp_path);

    match out {
        Ok(res) if res.status.success() => {
            let text = String::from_utf8_lossy(&res.stdout).trim().to_string();
            if text.is_empty() {
                Err("Текст в выделенной области не обнаружен.".to_string())
            } else {
                Ok(text)
            }
        }
        Ok(res) => Err(format!(
            "Ошибка tesseract OCR: {}",
            String::from_utf8_lossy(&res.stderr).trim()
        )),
        Err(_) => Err(
            "Для офлайн-OCR на Linux установите пакеты «tesseract-ocr», «tesseract-ocr-rus» и «tesseract-ocr-eng»."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_bgra(w: u32, h: u32, pixel: [u8; 4]) -> Vec<u8> {
        let mut buf = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&pixel);
        }
        buf
    }

    #[test]
    fn crop_upscales_2x_and_adds_12px_border_for_small_caption() {
        let src = make_solid_bgra(300, 200, [40, 50, 60, 255]);
        let rect = OcrSelectionRect {
            x: 10,
            y: 20,
            width: 80,  // < 120 -> triggers 2x upscale + 12px border
            height: 24, // < 48  -> triggers 2x upscale + 12px border
            scale_factor: 1.0,
        };
        let (out, out_w, out_h) =
            crop_and_prepare_bgra(&src, 300, 200, &rect).expect("small caption crop");
        assert_eq!(out_w, 80 * 2 + 12 * 2);
        assert_eq!(out_h, 24 * 2 + 12 * 2);
        assert_eq!(out.len(), (out_w * out_h * 4) as usize);

        // Top-left border pixel uses neutral luminance matching edge background.
        assert_eq!(out[0], out[1]);
        assert_eq!(out[1], out[2]);
        assert_eq!(out[3], 255);

        // Interior pixel preserves original BGRA color [40, 50, 60, 255].
        let center_idx = (((out_h / 2) * out_w + (out_w / 2)) as usize) * 4;
        assert_eq!(&out[center_idx..center_idx + 4], &[40, 50, 60, 255]);
    }

    #[test]
    fn crop_applies_dpi_scale_factor_and_keeps_large_region_unscaled() {
        let src = make_solid_bgra(600, 400, [180, 200, 220, 255]);
        let rect = OcrSelectionRect {
            x: 20,
            y: 10,
            width: 120, // * 1.5 = 180 (>= 120)
            height: 40, // * 1.5 = 60  (>= 48)
            scale_factor: 1.5,
        };
        let (out, out_w, out_h) =
            crop_and_prepare_bgra(&src, 600, 400, &rect).expect("scaled large crop");
        assert_eq!(out_w, 180);
        assert_eq!(out_h, 60);
        assert_eq!(out.len(), (180 * 60 * 4) as usize);
    }

    #[test]
    fn crop_clamps_partially_outside_and_rejects_tiny_or_out_of_bounds() {
        let src = make_solid_bgra(200, 150, [250, 250, 250, 255]);

        // Partially outside right/bottom edge, remaining clamped area is 140x60 -> valid!
        let clamped_rect = OcrSelectionRect {
            x: 60,
            y: 90,
            width: 200,
            height: 100,
            scale_factor: 1.0,
        };
        let (_buf, w, h) =
            crop_and_prepare_bgra(&src, 200, 150, &clamped_rect).expect("clamped valid crop");
        assert_eq!(w, 140);
        assert_eq!(h, 60);

        // Smaller than 6x6 px -> rejected in Russian
        let tiny_rect = OcrSelectionRect {
            x: 10,
            y: 10,
            width: 4,
            height: 5,
            scale_factor: 1.0,
        };
        let tiny_err = crop_and_prepare_bgra(&src, 200, 150, &tiny_rect).unwrap_err();
        assert!(tiny_err.contains("слишком мала"), "tiny_err={tiny_err}");

        // Completely outside bounds -> rejected in Russian
        let oob_rect = OcrSelectionRect {
            x: 250,
            y: 200,
            width: 50,
            height: 50,
            scale_factor: 1.0,
        };
        let oob_err = crop_and_prepare_bgra(&src, 200, 150, &oob_rect).unwrap_err();
        assert!(oob_err.contains("пределами"), "oob_err={oob_err}");
    }

    #[test]
    fn png_encode_and_decode_round_trip_preserves_bgra_channels() {
        let bgra = vec![
            10, 20, 200, 255, // pixel 0: B=10, G=20, R=200
            240, 128, 32, 255, // pixel 1: B=240, G=128, R=32
            0, 255, 64, 255, // pixel 2
            99, 99, 99, 255, // pixel 3
        ];
        let png_bytes = encode_bgra_to_png(&bgra, 2, 2).expect("encode png");
        let data_url = encode_bgra_to_png_data_url(&bgra, 2, 2).expect("encode data url");
        assert!(data_url.starts_with("data:image/png;base64,"));

        let (decoded, w, h) = decode_png_to_bgra(&png_bytes).expect("decode png");
        assert_eq!((w, h), (2, 2));
        assert_eq!(decoded, bgra);
    }

    #[test]
    fn pick_best_ocr_candidate_prefers_clean_cyrillic_and_longer_text() {
        let candidates = vec![
            ("en-US".to_string(), "Пpивeт".to_string()),
            ("ru-RU".to_string(), "Привет, мир!".to_string()),
        ];
        assert_eq!(pick_best_ocr_candidate(&candidates), "Привет, мир!");

        let empty_first = vec![
            ("ru-RU".to_string(), "   ".to_string()),
            ("en-US".to_string(), "cargo test --workspace".to_string()),
        ];
        assert_eq!(
            pick_best_ocr_candidate(&empty_first),
            "cargo test --workspace"
        );
    }

    #[test]
    #[ignore]
    #[cfg(windows)]
    fn real_windows_ocr_recognizes_rendered_text() {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::core::w;
        use windows::Win32::Foundation::{COLORREF, HWND};
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteObject, GetDC, SelectObject,
            SetBkColor, SetBkMode, SetTextColor, TextOutW, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
            DIB_RGB_COLORS, FF_DONTCARE, FW_SEMIBOLD, OPAQUE, OUT_DEFAULT_PRECIS,
        };

        let width: i32 = 520;
        let height: i32 = 120;

        // Render real black text onto a white 32-bit BGRA DIB section via Win32 GDI
        let bgra: Vec<u8> = unsafe {
            let screen_dc = GetDC(HWND(std::ptr::null_mut()));
            assert!(!screen_dc.0.is_null(), "GetDC failed");
            let _screen_guard = super::win_gdi::ScreenDcGuard {
                hwnd: HWND(std::ptr::null_mut()),
                hdc: screen_dc,
            };

            let mem_dc = CreateCompatibleDC(screen_dc);
            assert!(!mem_dc.0.is_null(), "CreateCompatibleDC failed");
            let _mem_guard = super::win_gdi::MemoryDcGuard { hdc: mem_dc };

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let dib =
                CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
                    .expect("CreateDIBSection");
            let _dib_guard = super::win_gdi::DibBitmapGuard { hbitmap: dib };
            let prev_bmp = SelectObject(mem_dc, dib);
            let _sel_bmp = super::win_gdi::SelectedObjectGuard {
                hdc: mem_dc,
                prev_obj: prev_bmp,
            };

            let byte_len = (width * height * 4) as usize;
            let slice = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, byte_len);
            slice.fill(255); // solid white background

            let font = CreateFontW(
                -36,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                w!("Segoe UI"),
            );
            assert!(!font.0.is_null(), "CreateFontW failed");
            let prev_font = SelectObject(mem_dc, font);

            let _ = SetBkMode(mem_dc, OPAQUE);
            let _ = SetBkColor(mem_dc, COLORREF(0x00FF_FFFF));
            let _ = SetTextColor(mem_dc, COLORREF(0x0000_0000));

            let sample: Vec<u16> = "TinyBar Offline OCR 2027".encode_utf16().collect();
            let ok = TextOutW(mem_dc, 24, 38, &sample);
            assert!(ok.as_bool(), "TextOutW failed");

            let _ = SelectObject(mem_dc, prev_font);
            let _ = DeleteObject(font);

            slice.to_vec()
        };

        let png_data_url =
            encode_bgra_to_png_data_url(&bgra, width as u32, height as u32).expect("png url");
        let snap = CapturedScreen {
            bgra,
            origin_x: 0,
            origin_y: 0,
            width: width as u32,
            height: height as u32,
            scale_factor: 1.0,
            png_data_url,
        };
        let rect = OcrSelectionRect {
            x: 0,
            y: 0,
            width: width as u32,
            height: height as u32,
            scale_factor: 1.0,
        };

        let recognized = recognize_region_text(&snap, &rect).expect("WinRT OcrEngine recognize");
        println!("WinRT OCR output: {recognized}");
        let lower = recognized.to_ascii_lowercase();
        assert!(
            lower.contains("tinybar") && lower.contains("ocr"),
            "unexpected WinRT OCR text: {recognized:?}"
        );
    }
}
