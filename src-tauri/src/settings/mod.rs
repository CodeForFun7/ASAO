use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

fn default_theme() -> String {
    "dark".to_string()
}

fn default_residual_min_age_days() -> u32 {
    crate::residual::DEFAULT_MIN_AGE_DAYS
}

fn default_true() -> bool {
    true
}

/// Voices the Cal service accepts (src-python/chatbot/voice.py); "system" is the offline Windows voice.
const CAL_VOICES: &[&str] = &[
    "marin", "cedar", "coral", "sage", "ash", "verse", "ballad", "alloy", "echo", "shimmer", "system",
];

fn default_cal_voice() -> String {
    "marin".to_string()
}

pub fn sanitize_cal_voice(voice: &str) -> String {
    let voice = voice.trim().to_ascii_lowercase();
    if CAL_VOICES.contains(&voice.as_str()) {
        voice
    } else {
        default_cal_voice()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsaoSettings {
    pub start_with_windows: bool,
    pub widget_enabled: bool,
    pub launch_widget_on_startup: bool,
    pub always_on_top: bool,
    pub show_recommendations: bool,
    pub notifications: bool,
    /// "top-left" | "top-right" | "bottom-left" | "bottom-right" | "custom"
    pub widget_position: String,
    pub custom_x: Option<i32>,
    pub custom_y: Option<i32>,
    /// 60..=100
    pub widget_opacity: u8,
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Leftover cleanup skips folders with any file modified in the last N days.
    /// Zero is only accepted in developer mode.
    #[serde(default = "default_residual_min_age_days")]
    pub residual_min_age_days: u32,
    /// Forces dry run on the Debloat page, also in release builds.
    #[serde(default)]
    pub bloat_dry_run: bool,
    /// Listen for "Hey Cal" while ASAO is open.
    #[serde(default)]
    pub hey_cal_enabled: bool,
    /// Cal also answers out loud when the request was spoken.
    #[serde(default = "default_true")]
    pub voice_replies: bool,
    /// Voice for spoken answers: a Realtime voice name or "system".
    #[serde(default = "default_cal_voice")]
    pub cal_voice: String,
}

impl Default for AsaoSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            widget_enabled: true,
            launch_widget_on_startup: false,
            always_on_top: true,
            show_recommendations: true,
            notifications: true,
            widget_position: "bottom-right".to_string(),
            custom_x: None,
            custom_y: None,
            widget_opacity: 80,
            theme: "dark".to_string(),
            residual_min_age_days: crate::residual::DEFAULT_MIN_AGE_DAYS,
            bloat_dry_run: false,
            hey_cal_enabled: false,
            voice_replies: true,
            cal_voice: default_cal_voice(),
        }
    }
}

pub fn get_settings_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("asao_settings.json"))
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn SetWindowPos(
        hwnd: isize,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        u_flags: u32,
    ) -> i32;
}

/// Ensures the widget window stays pinned in the foreground Z-order as a non-activating
/// desktop overlay (`HWND_TOPMOST`) even when other applications are opened or focused.
pub fn enforce_widget_topmost(window: &WebviewWindow, always_on_top: bool) {
    let _ = window.set_always_on_top(always_on_top);

    #[cfg(target_os = "windows")]
    {
        const HWND_TOPMOST: isize = -1;
        const HWND_NOTOPMOST: isize = -2;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOACTIVATE: u32 = 0x0010;

        if let Ok(hwnd) = window.hwnd() {
            let insert_after = if always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            unsafe {
                let _ = SetWindowPos(
                    hwnd.0 as isize,
                    insert_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

pub fn load_settings(app: &AppHandle) -> AsaoSettings {
    if let Some(path) = get_settings_file_path(app) {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(mut parsed) = serde_json::from_str::<AsaoSettings>(&raw) {
                parsed.widget_opacity = parsed.widget_opacity.clamp(60, 100);
                parsed.always_on_top = true;
                parsed.residual_min_age_days =
                    crate::residual::sanitize_min_age_days(parsed.residual_min_age_days);
                parsed.cal_voice = sanitize_cal_voice(&parsed.cal_voice);
                return parsed;
            }
        }
    }
    AsaoSettings::default()
}

pub fn save_settings(app: &AppHandle, settings: &AsaoSettings) -> Result<(), String> {
    if let Some(path) = get_settings_file_path(app) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
        fs::write(path, json).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Positions the widget window according to the user's selected anchor or persisted
/// custom coordinates, safely clamped within the active monitor bounds.
pub fn apply_widget_window_geometry(window: &WebviewWindow, settings: &AsaoSettings) {
    let _ = window.set_maximizable(false);
    let _ = window.set_max_size(Some(LogicalSize::new(480.0, 760.0)));
    enforce_widget_topmost(window, settings.always_on_top);

    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());

    let (screen_x, screen_y, screen_w, screen_h) = if let Some(m) = monitor {
        let pos = m.position();
        let size = m.size();
        (
            pos.x,
            pos.y,
            size.width as i32,
            (size.height as i32).saturating_sub(48), // leave taskbar clearance
        )
    } else {
        (0, 0, 1920, 1032)
    };

    let win_size = window
        .outer_size()
        .unwrap_or(PhysicalSize::new(380, 600));
    let w = win_size.width as i32;
    let h = win_size.height as i32;
    let margin = 24;

    let (target_x, target_y) = match settings.widget_position.as_str() {
        "top-left" => (screen_x + margin, screen_y + margin),
        "top-right" => (screen_x + screen_w - w - margin, screen_y + margin),
        "bottom-left" => (screen_x + margin, screen_y + screen_h - h - margin),
        "custom" => {
            if let (Some(cx), Some(cy)) = (settings.custom_x, settings.custom_y) {
                (cx, cy)
            } else {
                (
                    screen_x + screen_w - w - margin,
                    screen_y + screen_h - h - margin,
                )
            }
        }
        _ => (
            screen_x + screen_w - w - margin,
            screen_y + screen_h - h - margin,
        ),
    };

    // Clamp strictly inside screen boundaries so widget is never lost off-screen
    let min_x = screen_x + 8;
    let max_x = (screen_x + screen_w - w - 8).max(min_x);
    let min_y = screen_y + 8;
    let max_y = (screen_y + screen_h - h - 8).max(min_y);

    let clamped_x = target_x.clamp(min_x, max_x);
    let clamped_y = target_y.clamp(min_y, max_y);

    let _ = window.set_position(PhysicalPosition::new(clamped_x, clamped_y));
}
