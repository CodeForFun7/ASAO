//! Tauri commands for the Telemetry page. They only read from the shared `TelemetryEngine`, which
//! the monitoring loop feeds. Nothing here starts its own collection.

use tauri::{AppHandle, Manager, State};

use crate::commands::AppMonitoringState;
use crate::telemetry::model::*;

/// Event emitted once per second with the newest `TelemetrySnapshot`.
pub const EVENT_TELEMETRY_SNAPSHOT: &str = "telemetry:snapshot";

#[tauri::command]
pub fn telemetry_get_snapshot(state: State<'_, AppMonitoringState>) -> Option<TelemetrySnapshot> {
    state.telemetry.latest().map(|s| (*s).clone())
}

/// History of one range: `1m`, `5m`, `15m`, `1h`, `24h` or `session`.
#[tauri::command]
pub async fn telemetry_get_history(
    state: State<'_, AppMonitoringState>,
    range: String,
) -> Result<HistoryResponse, String> {
    let engine = state.telemetry.clone();
    tauri::async_runtime::spawn_blocking(move || engine.history(&range))
        .await
        .map_err(|e| format!("History thread error: {}", e))?
}

#[tauri::command]
pub async fn telemetry_get_events(
    state: State<'_, AppMonitoringState>,
    limit: Option<u32>,
) -> Result<Vec<TelemetryEvent>, String> {
    let engine = state.telemetry.clone();
    let limit = limit.unwrap_or(100).clamp(1, 1000) as usize;
    tauri::async_runtime::spawn_blocking(move || engine.events(limit))
        .await
        .map_err(|e| format!("Events thread error: {}", e))
}

#[tauri::command]
pub async fn telemetry_get_insights(state: State<'_, AppMonitoringState>) -> Result<Vec<Insight>, String> {
    let engine = state.telemetry.clone();
    tauri::async_runtime::spawn_blocking(move || engine.insights())
        .await
        .map_err(|e| format!("Insights thread error: {}", e))
}

#[tauri::command]
pub async fn telemetry_get_correlations(state: State<'_, AppMonitoringState>) -> Result<Vec<Correlation>, String> {
    let engine = state.telemetry.clone();
    tauri::async_runtime::spawn_blocking(move || engine.correlations())
        .await
        .map_err(|e| format!("Correlation thread error: {}", e))
}

#[tauri::command]
pub async fn telemetry_get_sessions(
    state: State<'_, AppMonitoringState>,
    limit: Option<u32>,
) -> Result<Vec<SessionRecord>, String> {
    let engine = state.telemetry.clone();
    let limit = limit.unwrap_or(20).clamp(1, 100);
    tauri::async_runtime::spawn_blocking(move || engine.sessions(limit))
        .await
        .map_err(|e| format!("Sessions thread error: {}", e))
}

#[tauri::command]
pub fn telemetry_get_thresholds(state: State<'_, AppMonitoringState>) -> EventThresholds {
    state.telemetry.thresholds()
}

#[tauri::command]
pub fn telemetry_set_thresholds(
    state: State<'_, AppMonitoringState>,
    thresholds: EventThresholds,
) -> Result<EventThresholds, String> {
    state.telemetry.set_thresholds(thresholds)
}

/// Drive health. Starts PowerShell the first time, then answers from a five-minute cache.
#[tauri::command]
pub async fn telemetry_get_drive_health(
    state: State<'_, AppMonitoringState>,
    force: Option<bool>,
) -> Result<Vec<DriveHealth>, String> {
    let engine = state.telemetry.clone();
    let force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || engine.drive_health(force))
        .await
        .map_err(|e| format!("Drive health thread error: {}", e))
}

/// Writes a report file and returns its full path. `format` is `json` or `csv`.
#[tauri::command]
pub async fn telemetry_export_report(
    app: AppHandle,
    state: State<'_, AppMonitoringState>,
    range: String,
    format: String,
) -> Result<String, String> {
    let engine = state.telemetry.clone();
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        crate::telemetry::report::export(&engine, &dir, &range, &format, now)
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Export thread error: {}", e))?
}
