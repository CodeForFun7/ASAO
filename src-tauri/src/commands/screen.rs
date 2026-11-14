//! Screenshots for Cal's "look at my screen".
//!
//! Captures the whole monitor the user is working on (the one with the window they are
//! typing in, usually ASAO's widget), or optionally just the topmost window that is not
//! ASAO's own. The topmost such window is reported for context. ASAO's own windows (the widget the user is
//! typing in, the main window) are excluded from the capture with
//! `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` for the moment of the capture, so
//! the picture shows what is behind them. The image is scaled down and returned as a PNG
//! data URL; nothing is written to disk. Reached through the agent bridge only.

use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::AppHandle;

/// Longest side of the image sent to the model. Vision models scale larger images down anyway.
pub const MAX_SIDE: u32 = 1600;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptureArgs {
    /// "screen" (default): the whole monitor the user is working on. "window": only the
    /// topmost window that is not ASAO's own.
    pub scope: Option<String>,
}

/// Scale factor and output size so the longest side is at most `max_side` (never enlarges).
pub fn fit(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width, height);
    }
    let scale = f64::from(max_side) / f64::from(longest);
    (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    )
}

/// Top-down BGRA pixels to RGB, scaled to `out_w` x `out_h` by averaging each source area.
pub fn bgra_to_rgb_scaled(bgra: &[u8], width: u32, height: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let (ow, oh) = (out_w as usize, out_h as usize);
    let mut out = Vec::with_capacity(ow * oh * 3);
    for oy in 0..oh {
        let y0 = oy * h / oh;
        let y1 = ((oy + 1) * h / oh).max(y0 + 1).min(h);
        for ox in 0..ow {
            let x0 = ox * w / ow;
            let x1 = ((ox + 1) * w / ow).max(x0 + 1).min(w);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for y in y0..y1 {
                let row = y * w * 4;
                for x in x0..x1 {
                    let i = row + x * 4;
                    b += u32::from(bgra[i]);
                    g += u32::from(bgra[i + 1]);
                    r += u32::from(bgra[i + 2]);
                    n += 1;
                }
            }
            out.extend_from_slice(&[(r / n) as u8, (g / n) as u8, (b / n) as u8]);
        }
    }
    out
}

pub fn png_data_url(rgb: &[u8], width: u32, height: u32) -> Result<String, String> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgb).map_err(|e| e.to_string())?;
    }
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[cfg(windows)]
pub fn capture(app: &AppHandle, args: CaptureArgs) -> Result<Value, String> {
    win::capture(app, args)
}

#[cfg(not(windows))]
pub fn capture(_app: &AppHandle, _args: CaptureArgs) -> Result<Value, String> {
    Err("Looking at the screen is only available on Windows.".into())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::time::Duration;

    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
        MonitorFromWindow, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS,
        MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetWindowDisplayAffinity, GWL_EXSTYLE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_TOOLWINDOW,
    };

    /// Desktop, taskbar and other shell surfaces are never "the window the user is working in".
    const SHELL_CLASSES: [&str; 5] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "NotifyIconOverflowWindow"];
    /// Time for the compositor to drop ASAO's windows from captures after the affinity change.
    const AFFINITY_SETTLE: Duration = Duration::from_millis(120);

    struct Found {
        own: Vec<isize>,
        target: Option<isize>,
    }

    fn text(buf: &[u16], len: i32) -> String {
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }

    unsafe fn title(hwnd: HWND) -> String {
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        text(&buf, len)
    }

    unsafe fn class(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let len = GetClassNameW(hwnd, &mut buf);
        text(&buf, len)
    }

    unsafe fn frame(hwnd: HWND) -> Option<RECT> {
        let mut rect = RECT::default();
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .ok()?;
        Some(rect)
    }

    unsafe fn cloaked(hwnd: HWND) -> bool {
        let mut value: u32 = 0;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut value as *mut u32 as *mut c_void, 4).is_ok() && value != 0
    }

    unsafe fn process_name(hwnd: HWND) -> Option<String> {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(handle);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let found = &mut *(lparam.0 as *mut Found);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || cloaked(hwnd) {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            found.own.push(hwnd.0 as isize);
            return BOOL(1);
        }
        if found.target.is_some() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 || title(hwnd).trim().is_empty() {
            return BOOL(1);
        }
        if SHELL_CLASSES.contains(&class(hwnd).as_str()) {
            return BOOL(1);
        }
        match frame(hwnd) {
            Some(r) if r.right - r.left >= 120 && r.bottom - r.top >= 80 => found.target = Some(hwnd.0 as isize),
            _ => {}
        }
        BOOL(1)
    }

    unsafe fn monitor_rect(hwnd: Option<HWND>) -> RECT {
        let monitor = MonitorFromWindow(hwnd.unwrap_or_default(), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    }

    fn intersect(a: RECT, b: RECT) -> Option<RECT> {
        let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
        (r.right - r.left >= 16 && r.bottom - r.top >= 16).then_some(r)
    }

    /// Top-down BGRA pixels of a screen rectangle, as the user sees it.
    unsafe fn grab(rect: RECT) -> Result<(Vec<u8>, u32, u32), String> {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let screen = GetDC(HWND::default());
        if screen.is_invalid() {
            return Err("Could not access the screen.".into());
        }
        let mem = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(mem, bitmap);
        let copied = BitBlt(mem, 0, 0, w, h, screen, rect.left, rect.top, SRCCOPY | CAPTUREBLT);

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
        SelectObject(mem, previous);
        let lines = GetDIBits(mem, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS);

        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        copied.map_err(|e| format!("Could not copy the screen: {e}"))?;
        if lines != h {
            return Err("Could not read the screen pixels.".into());
        }
        Ok((pixels, w as u32, h as u32))
    }

    /// Sets the capture affinity of ASAO's own windows on the UI thread, which owns them.
    fn set_hidden_from_capture(app: &AppHandle, windows: &[isize], hidden: bool) {
        if windows.is_empty() {
            return;
        }
        let list = windows.to_vec();
        let (done, wait) = std::sync::mpsc::channel();
        let queued = app.run_on_main_thread(move || {
            for raw in list {
                let affinity = if hidden { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
                // Fails harmlessly on Windows versions before 10 2004 (the window then shows in the picture).
                let _ = unsafe { SetWindowDisplayAffinity(HWND(raw as *mut c_void), affinity) };
            }
            let _ = done.send(());
        });
        if queued.is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn capture(app: &AppHandle, args: CaptureArgs) -> Result<Value, String> {
        capture_with(args, |windows, hidden| set_hidden_from_capture(app, windows, hidden))
    }

    /// `hide_own(windows, hidden)` keeps ASAO's own windows out of the picture.
    pub fn capture_with(args: CaptureArgs, hide_own: impl Fn(&[isize], bool)) -> Result<Value, String> {
        let whole_screen = args.scope.as_deref() != Some("window");
        let mut found = Found { own: Vec::new(), target: None };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Found as isize));
        }
        let target = found.target.map(|raw| HWND(raw as *mut c_void));

        let (title, app_name, rect, scope) = unsafe {
            // The monitor the user is working on: where the window they are typing in is.
            let foreground = GetForegroundWindow();
            let monitor = if whole_screen && !foreground.is_invalid() { monitor_rect(Some(foreground)) } else { monitor_rect(target) };
            match target {
                Some(hwnd) if !whole_screen => {
                    let rect = frame(hwnd).and_then(|r| intersect(r, monitor)).unwrap_or(monitor);
                    (title(hwnd), process_name(hwnd), rect, "window")
                }
                Some(hwnd) => (title(hwnd), process_name(hwnd), monitor, "screen"),
                None => ("Desktop".to_string(), None, monitor, "screen"),
            }
        };

        if !found.own.is_empty() {
            hide_own(&found.own, true);
            std::thread::sleep(AFFINITY_SETTLE);
        }
        let grabbed = unsafe { grab(rect) };
        if !found.own.is_empty() {
            hide_own(&found.own, false);
        }
        let (pixels, width, height) = grabbed?;

        let (out_w, out_h) = fit(width, height, MAX_SIDE);
        let rgb = bgra_to_rgb_scaled(&pixels, width, height, out_w, out_h);
        let image = png_data_url(&rgb, out_w, out_h)?;
        Ok(json!({
            "scope": scope,
            "windowTitle": title,
            "app": app_name,
            "screenWidth": width,
            "screenHeight": height,
            "width": out_w,
            "height": out_h,
            "image": image,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_small_images_and_shrinks_large_ones() {
        assert_eq!(fit(800, 600, 1600), (800, 600));
        assert_eq!(fit(3840, 2160, 1600), (1600, 900));
        assert_eq!(fit(1080, 2400, 1600), (720, 1600));
    }

    #[test]
    fn scaling_averages_pixels_and_swaps_channels() {
        // 2x2 BGRA: blue, red / white, black -> one averaged pixel.
        let bgra = [255, 0, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255];
        assert_eq!(bgra_to_rgb_scaled(&bgra, 2, 2, 1, 1), vec![127, 63, 127]);
        // Same size: channel order only.
        assert_eq!(bgra_to_rgb_scaled(&bgra[..4], 1, 1, 1, 1), vec![0, 0, 255]);
    }

    /// Takes a real screenshot and checks it, without saving it:
    /// `cargo test --lib real_capture -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_capture() {
        for scope in ["window", "screen"] {
            let v = win::capture_with(CaptureArgs { scope: Some(scope.into()) }, |_, _| {}).unwrap();
            let data = v["image"].as_str().unwrap().trim_start_matches("data:image/png;base64,");
            let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
            assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
            println!("{scope}: {} {}x{}, {} KB", v["app"], v["width"], v["height"], bytes.len() / 1024);
        }
    }

    #[test]
    fn png_is_a_data_url() {
        let url = png_data_url(&[10, 20, 30, 40, 50, 60], 2, 1).unwrap();
        assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));
    }
}
