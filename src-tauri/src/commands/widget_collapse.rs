//! Collapsing the desktop widget into a small, draggable app icon and opening it again
//! wherever the icon was left on screen.

use std::sync::Mutex;

use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Side of the collapsed icon window, in logical pixels.
const ICON_SIZE: f64 = 64.0;
/// Panel size used when no earlier size is known, and its smallest allowed size.
const DEFAULT_PANEL: (f64, f64) = (380.0, 600.0);
const MIN_PANEL: (f64, f64) = (300.0, 420.0);
const EDGE_MARGIN: i32 = 8;

struct CollapseState {
    collapsed: bool,
    /// The panel size before collapsing, restored on expand.
    panel_size: Option<PhysicalSize<u32>>,
}

static STATE: Mutex<CollapseState> = Mutex::new(CollapseState { collapsed: false, panel_size: None });

fn widget(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window("widget").ok_or_else(|| "The widget window is not available.".to_string())
}

/// A screen rectangle in physical pixels: x, y, width, height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Where the opened panel goes: it grows away from the nearest screen edges, so an icon on
/// the right opens to the left and an icon near the bottom opens upwards. The result is
/// kept inside the work area.
pub fn panel_position(icon: Rect, panel_w: i32, panel_h: i32, area: Rect) -> (i32, i32) {
    let icon_cx = icon.x + icon.w / 2;
    let icon_cy = icon.y + icon.h / 2;
    let x = if icon_cx < area.x + area.w / 2 { icon.x } else { icon.x + icon.w - panel_w };
    let y = if icon_cy < area.y + area.h / 2 { icon.y } else { icon.y + icon.h - panel_h };
    clamp_into(x, y, panel_w, panel_h, area)
}

fn clamp_into(x: i32, y: i32, w: i32, h: i32, area: Rect) -> (i32, i32) {
    let min_x = area.x + EDGE_MARGIN;
    let min_y = area.y + EDGE_MARGIN;
    let max_x = (area.x + area.w - w - EDGE_MARGIN).max(min_x);
    let max_y = (area.y + area.h - h - EDGE_MARGIN).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// The work area (screen minus taskbar) of the monitor under the given point.
fn work_area_at(window: &WebviewWindow, x: i32, y: i32) -> Rect {
    let monitor = window
        .monitor_from_point(f64::from(x), f64::from(y))
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());
    match monitor {
        Some(m) => {
            let a = m.work_area();
            Rect { x: a.position.x, y: a.position.y, w: a.size.width as i32, h: a.size.height as i32 }
        }
        None => Rect { x: 0, y: 0, w: 1920, h: 1032 },
    }
}

fn collapse(window: &WebviewWindow, state: &mut CollapseState) -> Result<(), String> {
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let icon = (ICON_SIZE * scale).round() as i32;

    state.panel_size = Some(size);
    // The icon takes the place of the header's top-right corner, where the collapse button is.
    let area = work_area_at(window, pos.x + size.width as i32 - icon, pos.y);
    let (x, y) = clamp_into(pos.x + size.width as i32 - icon, pos.y, icon, icon, area);

    let _ = window.set_resizable(false);
    let _ = window.set_shadow(false);
    window.set_min_size(Some(LogicalSize::new(ICON_SIZE, ICON_SIZE))).map_err(|e| e.to_string())?;
    window.set_size(LogicalSize::new(ICON_SIZE, ICON_SIZE)).map_err(|e| e.to_string())?;
    window.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    state.collapsed = true;
    Ok(())
}

fn expand(window: &WebviewWindow, state: &mut CollapseState) -> Result<(), String> {
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let min = PhysicalSize::new((MIN_PANEL.0 * scale) as u32, (MIN_PANEL.1 * scale) as u32);
    let panel = state
        .panel_size
        .filter(|s| s.width >= min.width && s.height >= min.height)
        .unwrap_or_else(|| PhysicalSize::new((DEFAULT_PANEL.0 * scale) as u32, (DEFAULT_PANEL.1 * scale) as u32));

    let icon = Rect { x: pos.x, y: pos.y, w: size.width as i32, h: size.height as i32 };
    let area = work_area_at(window, icon.x + icon.w / 2, icon.y + icon.h / 2);
    // Never open larger than the screen it is on.
    let w = (panel.width as i32).min(area.w - 2 * EDGE_MARGIN).max(min.width as i32);
    let h = (panel.height as i32).min(area.h - 2 * EDGE_MARGIN).max(min.height as i32);
    let (x, y) = panel_position(icon, w, h, area);

    window.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    window.set_size(PhysicalSize::new(w as u32, h as u32)).map_err(|e| e.to_string())?;
    let _ = window.set_min_size(Some(LogicalSize::new(MIN_PANEL.0, MIN_PANEL.1)));
    let _ = window.set_resizable(true);
    let _ = window.set_shadow(true);
    state.collapsed = false;
    Ok(())
}

/// Collapses the widget into its icon (`true`) or opens it again (`false`). Returns the new state.
#[tauri::command]
pub fn set_widget_collapsed(app: AppHandle, collapsed: bool) -> Result<bool, String> {
    let window = widget(&app)?;
    let mut state = STATE.lock().map_err(|_| "Widget state is unavailable.".to_string())?;
    if state.collapsed != collapsed {
        if collapsed {
            collapse(&window, &mut state)?;
        } else {
            expand(&window, &mut state)?;
        }
    }
    Ok(state.collapsed)
}

/// Whether the widget is collapsed, so a reloaded widget page shows the right view.
#[tauri::command]
pub fn get_widget_collapsed() -> bool {
    STATE.lock().map(|s| s.collapsed).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, w: 1920, h: 1032 };

    #[test]
    fn panel_opens_away_from_the_nearest_edges() {
        let top_left = Rect { x: 100, y: 100, w: 64, h: 64 };
        assert_eq!(panel_position(top_left, 380, 600, AREA), (100, 100));

        let bottom_right = Rect { x: 1800, y: 900, w: 64, h: 64 };
        assert_eq!(panel_position(bottom_right, 380, 600, AREA), (1800 + 64 - 380, 900 + 64 - 600));
    }

    #[test]
    fn panel_stays_on_screen() {
        // Near the top edge, but in the lower half by centre would still fit; force an overflow.
        let edge = Rect { x: -30, y: 1000, w: 64, h: 64 };
        let (x, y) = panel_position(edge, 380, 600, AREA);
        assert_eq!(x, EDGE_MARGIN);
        assert!(y + 600 <= AREA.h - EDGE_MARGIN);

        let second_monitor = Rect { x: 1920, y: 0, w: 2560, h: 1400 };
        let icon = Rect { x: 1930, y: 10, w: 64, h: 64 };
        assert_eq!(panel_position(icon, 380, 600, second_monitor), (1930, 10));
    }
}
