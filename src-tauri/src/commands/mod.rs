pub mod agent;
pub mod apps;
pub mod audit;
pub mod bloat;
pub mod cache;
pub mod history;
pub mod process;
pub mod recycle_bin;
pub mod residual;
pub mod screen;
pub mod startup;
pub mod storage;
pub mod system;
pub mod telemetry;
pub mod widget_collapse;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

use crate::db::{ScanCache, ScanKind};
use crate::analyzer::process_analyzer::ProcessAnalyzerEngine;
use crate::analyzer::recommendation_engine::RecommendationEngine;
use crate::analyzer::storage_analyzer::StorageAnalyzerEngine;
use crate::analyzer::WidgetRecommendation;
use crate::commands::apps::AppsRuntime;
use crate::commands::bloat::BloatRuntime;
use crate::commands::residual::ResidualRuntime;
use crate::settings::AsaoSettings;
use crate::telemetry::TelemetryEngine;
use crate::startup::scanner::StartupScanner;
use crate::tray::TrayMenuHandles;

pub const EVENT_PROCESS_SNAPSHOT: &str = "PROCESS_SNAPSHOT";
pub const EVENT_SYSTEM_METRICS: &str = "SYSTEM_METRICS";
pub const EVENT_PROCESS_ERROR: &str = "PROCESS_ERROR";
pub const EVENT_SYSTEM_UPDATE: &str = "system:update";
pub use crate::commands::telemetry::EVENT_TELEMETRY_SNAPSHOT;

#[derive(Clone)]
pub struct AppMonitoringState {
    pub engine: Arc<Mutex<ProcessAnalyzerEngine>>,
    /// Feeds the Telemetry page from the same one-second loop and process snapshot as the widget.
    pub telemetry: TelemetryEngine,
    pub storage_engine: Arc<Mutex<StorageAnalyzerEngine>>,
    pub cached_startup_recs: Arc<Mutex<Vec<WidgetRecommendation>>>,
    pub cached_storage_recs: Arc<Mutex<Vec<WidgetRecommendation>>>,
    pub storage_cancel_flag: Arc<AtomicBool>,
    pub storage_scanning: Arc<AtomicBool>,
    pub is_monitoring: Arc<AtomicBool>,
    pub worker_started: Arc<AtomicBool>,
    pub settings: Arc<Mutex<AsaoSettings>>,
    pub tray_handles: Arc<Mutex<Option<TrayMenuHandles>>>,
    pub residual: Arc<Mutex<ResidualRuntime>>,
    pub residual_busy: Arc<AtomicBool>,
    pub residual_cancel: Arc<AtomicBool>,
    pub apps: Arc<Mutex<AppsRuntime>>,
    pub apps_busy: Arc<AtomicBool>,
    pub bloat: Arc<Mutex<BloatRuntime>>,
    pub bloat_busy: Arc<AtomicBool>,
    pub bloat_cancel: Arc<AtomicBool>,
    /// SQLite cache of scan runs. Set once at startup; empty if the database could not open.
    pub scan_cache: Arc<OnceLock<ScanCache>>,
}

impl AppMonitoringState {
    pub fn new() -> Self {
        Self {
            engine: Arc::new(Mutex::new(ProcessAnalyzerEngine::new())),
            telemetry: TelemetryEngine::new(),
            storage_engine: Arc::new(Mutex::new(StorageAnalyzerEngine::new())),
            cached_startup_recs: Arc::new(Mutex::new(Vec::new())),
            cached_storage_recs: Arc::new(Mutex::new(Vec::new())),
            storage_cancel_flag: Arc::new(AtomicBool::new(false)),
            storage_scanning: Arc::new(AtomicBool::new(false)),
            is_monitoring: Arc::new(AtomicBool::new(true)),
            worker_started: Arc::new(AtomicBool::new(false)),
            settings: Arc::new(Mutex::new(AsaoSettings::default())),
            tray_handles: Arc::new(Mutex::new(None)),
            residual: Arc::new(Mutex::new(ResidualRuntime::default())),
            residual_busy: Arc::new(AtomicBool::new(false)),
            residual_cancel: Arc::new(AtomicBool::new(false)),
            apps: Arc::new(Mutex::new(AppsRuntime::default())),
            apps_busy: Arc::new(AtomicBool::new(false)),
            bloat: Arc::new(Mutex::new(BloatRuntime::default())),
            bloat_busy: Arc::new(AtomicBool::new(false)),
            bloat_cancel: Arc::new(AtomicBool::new(false)),
            scan_cache: Arc::new(OnceLock::new()),
        }
    }

    /// Saves one scan run to the SQLite cache. Never fails the scan: problems are logged.
    pub fn cache_run<T: serde::Serialize>(
        &self,
        kind: ScanKind,
        scope: &str,
        started_at_ms: u64,
        duration_ms: u64,
        item_count: u64,
        result: &T,
    ) -> Option<i64> {
        let cache = self.scan_cache.get()?;
        match cache.record(kind, scope, started_at_ms, duration_ms, item_count, result) {
            Ok(id) => Some(id),
            Err(e) => {
                eprintln!("Could not cache {} run: {}", kind.as_str(), e);
                None
            }
        }
    }

    /// Updates a cached run with data that finished later (background sizing).
    pub fn cache_update<T: serde::Serialize>(&self, run_id: Option<i64>, item_count: u64, result: &T) {
        let (Some(cache), Some(id)) = (self.scan_cache.get(), run_id) else { return };
        if let Err(e) = cache.update_result(id, item_count, result) {
            eprintln!("Could not update cached run: {}", e);
        }
    }

    pub fn ensure_worker_loop(&self, app_handle: AppHandle) {
        if self
            .worker_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let engine_ref = self.engine.clone();
            let telemetry_ref = self.telemetry.clone();
            let is_monitoring_ref = self.is_monitoring.clone();
            let settings_ref = self.settings.clone();
            let startup_recs_ref = self.cached_startup_recs.clone();
            let storage_recs_ref = self.cached_storage_recs.clone();

            // Background thread to periodically refresh Startup & Storage recommendations
            let bg_engine_ref = self.engine.clone();
            let bg_startup_recs = self.cached_startup_recs.clone();
            let bg_state = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1200));
                loop {
                    let procs = bg_engine_ref
                        .lock()
                        .ok()
                        .and_then(|mut g| g.get_latest_or_collect().ok())
                        .map(|s| s.processes)
                        .unwrap_or_default();

                    let startup_items = StartupScanner::scan(&procs);
                    // Mark processes as "startup" only when Windows really starts them.
                    let exes = crate::startup::scanner::startup_executables(&startup_items);
                    if let Ok(mut engine) = bg_engine_ref.lock() {
                        engine.set_startup_exes(exes);
                    }
                    let s_recs = RecommendationEngine::evaluate_startup_recommendations(&startup_items);
                    if let Ok(mut guard) = bg_startup_recs.lock() {
                        *guard = s_recs;
                    }

                    // Storage suggestions, including the leftover summary from the latest scan
                    crate::commands::residual::refresh_storage_recommendations(&bg_state);

                    std::thread::sleep(Duration::from_secs(30));
                }
            });

            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(1000));

                if telemetry_ref.is_shut_down() {
                    break;
                }

                // Ensure the widget stays in the foreground Z-order as an overlay
                let always_top = settings_ref
                    .lock()
                    .map(|g| g.always_on_top && g.widget_enabled)
                    .unwrap_or(true);
                if always_top {
                    use tauri::Manager;
                    if let Some(widget_win) = app_handle.get_webview_window("widget") {
                        if widget_win.is_visible().unwrap_or(false) {
                            crate::settings::enforce_widget_topmost(&widget_win, true);
                        }
                    }
                }

                if !is_monitoring_ref.load(Ordering::SeqCst) {
                    continue;
                }

                let (result, gpu_engines) = {
                    let Ok(mut guard) = engine_ref.lock() else {
                        continue;
                    };
                    let result = guard.collect_and_analyze();
                    let engines = guard.gpu_engines();
                    (result, engines)
                };

                match result {
                    Ok(snapshot) => {
                        let s_recs = startup_recs_ref
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let st_recs = storage_recs_ref
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();

                        let widget_update = RecommendationEngine::evaluate_snapshot_with_extras(
                            &snapshot, &s_recs, &st_recs,
                        );
                        let _ = app_handle.emit(EVENT_PROCESS_SNAPSHOT, &snapshot.processes);
                        let _ = app_handle.emit(EVENT_SYSTEM_METRICS, &snapshot.metrics);
                        let _ = app_handle.emit(EVENT_SYSTEM_UPDATE, &widget_update);
                        if let Some(telemetry) = telemetry_ref.ingest(&snapshot, &gpu_engines) {
                            let _ = app_handle.emit(EVENT_TELEMETRY_SNAPSHOT, &*telemetry);
                        }
                    }
                    Err(err_msg) => {
                        let _ = app_handle.emit(EVENT_PROCESS_ERROR, err_msg);
                    }
                }
            });
        }
    }
}
