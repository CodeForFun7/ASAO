//! The telemetry engine.
//!
//! One engine serves the Telemetry page, and it is fed by the same one-second loop and the same
//! process snapshot as the companion widget and the System Strain score. The loop calls `ingest`
//! once per second. `ingest` then
//!
//! 1. reads the telemetry-only collectors (`FastSampler`) and the latest slow readings,
//! 2. assembles one `TelemetrySnapshot`,
//! 3. appends it to the in-memory history, the running statistics and the minute aggregator,
//! 4. runs the event rules, and
//! 5. hands finished minutes, events and session summaries to the persistence thread.
//!
//! SQLite is only touched by that persistence thread, once per minute for samples, so the loop is
//! never held up by the database.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::analyzer::{ProcessActivityState, ProcessSnapshotPayload};
use crate::collector::battery::read_battery_status;
use crate::collector::cpu::CpuStaticInfo;
use crate::collector::disk::{DiskSample, PhysicalDiskInfo};
use crate::collector::gpu::{GpuAdapterSample, GpuEngineReading};
use crate::collector::network::AdapterInfo;
use crate::collector::storage::StorageDrive;
use crate::db::telemetry::{AggregateRow, TelemetryStore};
use crate::db::Database;

use super::aggregator::MinuteAggregator;
use super::events::{EventAction, EventDetector};
use super::history::{extract_metrics, query, LiveHistory, Range};
use super::insights;
use super::model::*;
use super::sampler::{spawn_slow_sampler, FastReadings, FastSampler, SharedSlow, SlowReadings};
use super::statistics::{pearson, RunningStats};
use super::strain::{self, StrainAnalyzer, StrainInputs};

const TOP_PROCESSES: usize = 5;
const SESSION_SAVE_EVERY_MS: u64 = 30_000;
const EVENT_RING: usize = 300;
const PRUNE_EVERY: Duration = Duration::from_secs(3600);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

enum PersistMsg {
    Minutes(Vec<AggregateRow>),
    EventInsert(TelemetryEvent),
    EventEnd { id: i64, ended_ms: u64 },
    Session { id: i64, ended_ms: u64, summary: SessionSummary },
    Shutdown,
}

/// Network bookkeeping across seconds: which adapter carries the traffic and how much has moved
/// since ASAO started.
#[derive(Default)]
struct NetworkTracker {
    baselines: HashMap<u64, (u64, u64)>,
    /// Smoothed bytes per second per adapter, used to choose the active adapter.
    traffic: HashMap<u64, f64>,
    last_bytes: HashMap<u64, (u64, u64)>,
    active: Option<u64>,
}

struct State {
    live: LiveHistory,
    aggregator: MinuteAggregator,
    stats: HashMap<String, RunningStats>,
    strain: StrainAnalyzer,
    detector: EventDetector,
    events: VecDeque<TelemetryEvent>,
    event_revision: u64,
    latest: Option<Arc<TelemetrySnapshot>>,
    session_id: Option<i64>,
    network: NetworkTracker,
    last_session_save: u64,
    warning_events: u64,
    critical_events: u64,
    downloaded: u64,
    uploaded: u64,
}

struct Inner {
    fast: Mutex<Option<FastSampler>>,
    cpu_info: OnceLock<CpuStaticInfo>,
    state: Mutex<State>,
    slow: SharedSlow,
    store: OnceLock<TelemetryStore>,
    persist: Mutex<Option<Sender<PersistMsg>>>,
    persist_thread: Mutex<Option<JoinHandle<()>>>,
    shutdown: Arc<AtomicBool>,
    started_ms: u64,
    health: Mutex<Option<(Instant, Vec<DriveHealth>)>>,
}

#[derive(Clone)]
pub struct TelemetryEngine {
    inner: Arc<Inner>,
}

impl Default for TelemetryEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryEngine {
    /// Cheap to create. Collectors are set up by `start`, off the startup path.
    pub fn new() -> Self {
        let started = now_ms();
        Self {
            inner: Arc::new(Inner {
                fast: Mutex::new(None),
                cpu_info: OnceLock::new(),
                state: Mutex::new(State {
                    live: LiveHistory::new(),
                    aggregator: MinuteAggregator::new(),
                    stats: HashMap::new(),
                    strain: StrainAnalyzer::new(),
                    detector: EventDetector::new(0, None, EventThresholds::default()),
                    events: VecDeque::new(),
                    event_revision: 0,
                    latest: None,
                    session_id: None,
                    network: NetworkTracker::default(),
                    last_session_save: started,
                    warning_events: 0,
                    critical_events: 0,
                    downloaded: 0,
                    uploaded: 0,
                }),
                slow: Arc::new(RwLock::new(SlowReadings::default())),
                store: OnceLock::new(),
                persist: Mutex::new(None),
                persist_thread: Mutex::new(None),
                shutdown: Arc::new(AtomicBool::new(false)),
                started_ms: started,
                health: Mutex::new(None),
            }),
        }
    }

    /// Opens the history database (when there is one), starts the slow collectors and the
    /// persistence thread, and creates the fast collectors in the background.
    pub fn start(&self, database: Option<Database>) {
        if self.inner.shutdown.load(Ordering::Relaxed) || self.inner.store.get().is_some() {
            return;
        }

        if let Some(db) = database {
            let store = TelemetryStore::new(db);
            let thresholds = store.load_thresholds();
            let next_event_id = store.max_event_id();
            let session_id = store.start_session(self.inner.started_ms).ok();
            if let Ok(mut st) = self.inner.state.lock() {
                st.session_id = session_id;
                st.detector = EventDetector::new(next_event_id, session_id, thresholds);
            }
            let _ = self.inner.store.set(store.clone());
            self.spawn_persistence(store);
        }

        spawn_slow_sampler(self.inner.slow.clone(), self.inner.shutdown.clone());

        let inner = self.inner.clone();
        let _ = std::thread::Builder::new().name("asao-telemetry-init".into()).spawn(move || {
            let sampler = FastSampler::new();
            let _ = inner.cpu_info.set(sampler.cpu_info().clone());
            if let Ok(mut slot) = inner.fast.lock() {
                *slot = Some(sampler);
            }
        });
    }

    fn spawn_persistence(&self, store: TelemetryStore) {
        let (tx, rx) = mpsc::channel::<PersistMsg>();
        if let Ok(mut slot) = self.inner.persist.lock() {
            *slot = Some(tx);
        }
        let handle = std::thread::Builder::new().name("asao-telemetry-db".into()).spawn(move || {
            let _ = store.prune(now_ms());
            loop {
                match rx.recv_timeout(PRUNE_EVERY) {
                    Ok(PersistMsg::Minutes(rows)) => {
                        if let Err(e) = store.write_minutes(&rows) {
                            eprintln!("Telemetry history not saved: {}", e);
                        }
                    }
                    Ok(PersistMsg::EventInsert(e)) => {
                        let _ = store.insert_event(&e);
                    }
                    Ok(PersistMsg::EventEnd { id, ended_ms }) => {
                        let _ = store.end_event(id, ended_ms);
                    }
                    Ok(PersistMsg::Session { id, ended_ms, summary }) => {
                        let _ = store.update_session(id, ended_ms, &summary);
                    }
                    Ok(PersistMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        let _ = store.prune(now_ms());
                    }
                }
            }
        });
        if let Ok(h) = handle {
            if let Ok(mut slot) = self.inner.persist_thread.lock() {
                *slot = Some(h);
            }
        }
    }

    fn send(&self, msg: PersistMsg) {
        if let Ok(slot) = self.inner.persist.lock() {
            if let Some(tx) = slot.as_ref() {
                let _ = tx.send(msg);
            }
        }
    }

    /// Stops the background threads and saves the minute and session in progress. Safe to call
    /// more than once.
    pub fn shutdown(&self) {
        if self.inner.shutdown.swap(true, Ordering::SeqCst) {
            return;
        }
        let (rows, session) = match self.inner.state.lock() {
            Ok(mut st) => (st.aggregator.flush(), self.session_update(&st, now_ms())),
            Err(_) => (Vec::new(), None),
        };
        if !rows.is_empty() {
            self.send(PersistMsg::Minutes(rows));
        }
        if let Some((id, summary)) = session {
            self.send(PersistMsg::Session { id, ended_ms: now_ms(), summary });
        }
        self.send(PersistMsg::Shutdown);
        let handle = self.inner.persist_thread.lock().ok().and_then(|mut h| h.take());
        if let Some(h) = handle {
            // The queue is short. Wait briefly so the last minute reaches the disk.
            let deadline = Instant::now() + Duration::from_secs(3);
            while !h.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
        // Dropping the sampler also stops the nvidia-smi helper process.
        if let Ok(mut slot) = self.inner.fast.lock() {
            *slot = None;
        }
    }

    // -- Queries ----------------------------------------------------------------------------

    pub fn latest(&self) -> Option<Arc<TelemetrySnapshot>> {
        self.inner.state.lock().ok().and_then(|s| s.latest.clone())
    }

    pub fn history(&self, range: &str) -> Result<HistoryResponse, String> {
        let range = Range::parse(range).ok_or_else(|| format!("Unknown range '{}'", range))?;
        let st = self.inner.state.lock().map_err(|_| "Telemetry state unavailable".to_string())?;
        Ok(query(&st.live, self.inner.store.get(), range, now_ms(), self.inner.started_ms))
    }

    /// Newest first. Events of this session come from memory, older ones from the database.
    pub fn events(&self, limit: usize) -> Vec<TelemetryEvent> {
        let mut all: Vec<TelemetryEvent> = self
            .inner
            .store
            .get()
            .and_then(|s| s.recent_events(limit as u32, None).ok())
            .unwrap_or_default();
        if let Ok(st) = self.inner.state.lock() {
            for e in st.events.iter() {
                match all.iter_mut().find(|x| x.id == e.id) {
                    Some(existing) => *existing = e.clone(),
                    None => all.push(e.clone()),
                }
            }
        }
        all.sort_by(|a, b| b.timestamp_ms.cmp(&a.timestamp_ms).then(b.id.cmp(&a.id)));
        all.truncate(limit);
        all
    }

    pub fn sessions(&self, limit: u32) -> Vec<SessionRecord> {
        let (current_id, current_summary) = match self.inner.state.lock() {
            Ok(st) => (st.session_id, self.session_update(&st, now_ms()).map(|(_, s)| s)),
            Err(_) => (None, None),
        };
        let mut list = self
            .inner
            .store
            .get()
            .and_then(|s| s.sessions(limit, current_id).ok())
            .unwrap_or_default();
        // The stored summary of the running session is up to 30 s old. Use the live one.
        if let (Some(summary), Some(entry)) = (current_summary, list.iter_mut().find(|s| s.current)) {
            entry.summary = summary;
            entry.ended_ms = now_ms();
        }
        list
    }

    pub fn thresholds(&self) -> EventThresholds {
        self.inner.state.lock().map(|s| s.detector.thresholds.clone()).unwrap_or_default()
    }

    pub fn set_thresholds(&self, mut t: EventThresholds) -> Result<EventThresholds, String> {
        t.cpu_percent = t.cpu_percent.clamp(50.0, 100.0);
        t.memory_percent = t.memory_percent.clamp(50.0, 100.0);
        t.gpu_percent = t.gpu_percent.clamp(50.0, 100.0);
        t.gpu_temp_c = t.gpu_temp_c.clamp(50.0, 120.0);
        t.cpu_temp_c = t.cpu_temp_c.clamp(50.0, 120.0);
        t.drive_temp_c = t.drive_temp_c.clamp(40.0, 100.0);
        t.disk_response_ms = t.disk_response_ms.clamp(5.0, 2000.0);
        t.cpu_seconds = t.cpu_seconds.clamp(5, 600);
        t.memory_seconds = t.memory_seconds.clamp(5, 600);
        t.gpu_seconds = t.gpu_seconds.clamp(5, 600);
        t.disk_seconds = t.disk_seconds.clamp(5, 600);
        t.strain_critical_seconds = t.strain_critical_seconds.clamp(3, 600);
        t.battery_low_percent = t.battery_low_percent.clamp(5, 50);
        if let Some(store) = self.inner.store.get() {
            store.save_thresholds(&t)?;
        }
        if let Ok(mut st) = self.inner.state.lock() {
            st.detector.thresholds = t.clone();
        }
        Ok(t)
    }

    pub fn insights(&self) -> Vec<Insight> {
        let Some(snapshot) = self.latest() else { return Vec::new() };
        let events = self.events(50);
        insights::build(&snapshot, &events)
    }

    /// Pairs of metrics that moved together over the last 15 minutes. A correlation shows that two
    /// readings change at the same time, not that one causes the other.
    pub fn correlations(&self) -> Vec<Correlation> {
        const PAIRS: &[(&str, &str, &str, &str)] = &[
            ("cpu.usage", "cpu.power", "CPU use", "CPU package power"),
            ("cpu.usage", "cpu.clock", "CPU use", "CPU clock speed"),
            ("cpu.power", "cpu.clock", "CPU package power", "CPU clock speed"),
            ("cpu.usage", "temp.cpu", "CPU use", "CPU temperature"),
            ("gpu.usage", "gpu.power", "GPU use", "GPU power"),
            ("gpu.usage", "gpu.temp", "GPU use", "GPU temperature"),
            ("gpu.usage", "gpu.clock", "GPU use", "GPU clock speed"),
            ("mem.usage", "disk.active", "Memory use", "Disk activity"),
            ("disk.active", "disk.response", "Disk activity", "Disk response time"),
            ("disk.read", "temp.drive0", "Disk reads", "Drive temperature"),
            ("cpu.usage", "disk.active", "CPU use", "Disk activity"),
            ("net.down", "cpu.usage", "Download speed", "CPU use"),
            ("net.down", "disk.write", "Download speed", "Disk writes"),
            ("cpu.power", "battery.rate", "CPU package power", "Battery charge rate"),
            ("gpu.usage", "cpu.usage", "GPU use", "CPU use"),
        ];
        let Ok(st) = self.inner.state.lock() else { return Vec::new() };
        let mut keys: Vec<&str> = PAIRS.iter().flat_map(|p| [p.0, p.1]).collect();
        keys.sort_unstable();
        keys.dedup();
        let columns = st.live.recent(15 * 60_000, &keys);
        let column = |k: &str| keys.iter().position(|x| *x == k).map(|i| &columns[i]);
        let mut out = Vec::new();
        for (a, b, label_a, label_b) in PAIRS {
            let (Some(ca), Some(cb)) = (column(a), column(b)) else { continue };
            let Some((r, n)) = pearson(ca, cb) else { continue };
            if r.abs() < 0.6 {
                continue;
            }
            let strength = if r.abs() >= 0.85 { "strongly" } else { "clearly" };
            let description = if r > 0.0 {
                format!("{} and {} {} rise and fall together.", label_a, label_b, strength)
            } else {
                format!("When {} goes up, {} {} goes down.", label_a, label_b, strength)
            };
            out.push(Correlation { a: a.to_string(), b: b.to_string(), coefficient: r, samples: n, description });
        }
        out.sort_by(|x, y| y.coefficient.abs().total_cmp(&x.coefficient.abs()));
        out
    }

    /// Drive health from Windows storage and the NVMe log. Cached for five minutes because it
    /// starts a PowerShell process.
    pub fn drive_health(&self, force: bool) -> Vec<DriveHealth> {
        if !force {
            if let Ok(cache) = self.inner.health.lock() {
                if let Some((at, list)) = cache.as_ref() {
                    if at.elapsed() < Duration::from_secs(300) {
                        return list.clone();
                    }
                }
            }
        }
        let disks: Vec<PhysicalDiskInfo> = self.inner.slow.read().map(|s| s.disks.clone()).unwrap_or_default();
        let list = super::health::read(&disks);
        if let Ok(mut cache) = self.inner.health.lock() {
            *cache = Some((Instant::now(), list.clone()));
        }
        list
    }

    pub fn is_shut_down(&self) -> bool {
        self.inner.shutdown.load(Ordering::Relaxed)
    }

    pub fn session_start_ms(&self) -> u64 {
        self.inner.started_ms
    }

    pub fn store(&self) -> Option<TelemetryStore> {
        self.inner.store.get().cloned()
    }

    fn session_update(&self, st: &State, now: u64) -> Option<(i64, SessionSummary)> {
        let id = st.session_id?;
        let stat = |key: &str| st.stats.get(key);
        Some((
            id,
            SessionSummary {
                samples: stat("cpu.usage").map(|s| s.count()).unwrap_or(0),
                cpu_avg: stat("cpu.usage").and_then(|s| s.avg()),
                cpu_max: stat("cpu.usage").and_then(|s| s.max()),
                memory_avg: stat("mem.usage").and_then(|s| s.avg()),
                memory_max: stat("mem.usage").and_then(|s| s.max()),
                gpu_avg: stat("gpu.usage").and_then(|s| s.avg()),
                gpu_max: stat("gpu.usage").and_then(|s| s.max()),
                strain_avg: stat("strain.score").and_then(|s| s.avg()),
                strain_max: stat("strain.score").and_then(|s| s.max()),
                elevated_seconds: st.strain.elevated().0,
                disk_active_avg: stat("disk.active").and_then(|s| s.avg()),
                disk_response_max_ms: stat("disk.response").and_then(|s| s.max()),
                downloaded_bytes: st.downloaded,
                uploaded_bytes: st.uploaded,
                warning_events: st.warning_events,
                critical_events: st.critical_events,
            },
        ))
        .filter(|_| now >= self.inner.started_ms)
    }

    // -- Ingest -----------------------------------------------------------------------------

    /// Called once per second by the shared monitoring loop with the process snapshot it just
    /// produced. Returns the new telemetry snapshot, or `None` while collectors are still starting.
    pub fn ingest(
        &self,
        payload: &ProcessSnapshotPayload,
        engines: &[GpuEngineReading],
    ) -> Option<Arc<TelemetrySnapshot>> {
        if self.inner.shutdown.load(Ordering::Relaxed) {
            return None;
        }
        let readings = {
            let mut slot = self.inner.fast.lock().ok()?;
            slot.as_mut()?.sample(engines)
        };
        let cpu_info = self.inner.cpu_info.get()?.clone();
        let slow = self.inner.slow.read().ok()?.clone();
        let battery = slow.battery.clone().unwrap_or_else(read_battery_status);

        let mut st = self.inner.state.lock().ok()?;
        let now = payload.metrics.timestamp_ms.max(1);

        let cpu = cpu_telemetry(payload, &readings, &cpu_info, &slow);
        let memory = memory_telemetry(payload, &readings);
        let gpu = gpu_telemetry(payload, &readings.gpu);
        let disk = disk_telemetry(&readings.disk, &slow);
        let network = network_telemetry(payload, &readings.adapters, &mut st.network);
        let thermal = thermal_telemetry(&slow, &gpu, &disk, &cpu);
        let processes = process_distribution(payload, engines);

        let top_gpu_is_foreground = processes
            .gpu
            .as_ref()
            .and_then(|g| g.first())
            .and_then(|top| payload.processes.iter().find(|p| p.pid == top.pid))
            .map_or(false, |p| p.activity_state == ProcessActivityState::Foreground);

        let strain_state = st.strain.update(
            now,
            &StrainInputs {
                metrics: &payload.metrics,
                cpu: &cpu,
                memory: &memory,
                gpu: &gpu,
                disk: &disk,
                network: &network,
                thermal: &thermal,
                processes: &processes,
                top_gpu_is_foreground,
            },
        );

        // Adjust CPU temperature after thermal assembly: only a sensor that measures the CPU counts.
        let mut cpu = cpu;
        if let Some(sensor) = thermal.sensors.iter().find(|s| s.kind == "cpu" && s.celsius.is_some()) {
            cpu.temperature_c = sensor.celsius;
            cpu.temperature_source = Some(sensor.source.clone());
        }

        let mut snapshot = TelemetrySnapshot {
            timestamp_ms: now,
            session_id: st.session_id,
            session_started_ms: self.inner.started_ms,
            cpu,
            memory,
            gpu,
            disk,
            network,
            battery,
            thermal,
            strain: strain_state,
            processes,
            foreground_process: payload.metrics.foreground_process_name.clone(),
            event_revision: st.event_revision,
            ready: slow.ready,
            metrics: Default::default(),
            session_stats: Default::default(),
        };

        // History and statistics, from real readings only.
        let values = extract_metrics(&snapshot);
        st.live.push(now, &values);
        for (key, value) in &values {
            if let Some(v) = value {
                st.stats.entry(key.clone()).or_default().push(now, *v);
            }
        }
        let finished_minute = st.aggregator.add(now, &values);
        if !finished_minute.is_empty() {
            self.send(PersistMsg::Minutes(finished_minute));
        }
        st.downloaded = snapshot.network.session_downloaded_bytes;
        st.uploaded = snapshot.network.session_uploaded_bytes;

        // Events
        for action in st.detector.evaluate(&snapshot) {
            match action {
                EventAction::Raise(event) => {
                    match event.severity {
                        Severity::Warning => st.warning_events += 1,
                        Severity::Critical => st.critical_events += 1,
                        Severity::Info => {}
                    }
                    st.event_revision += 1;
                    self.send(PersistMsg::EventInsert(event.clone()));
                    st.events.push_back(event);
                    while st.events.len() > EVENT_RING {
                        st.events.pop_front();
                    }
                }
                EventAction::End { id, ended_ms } => {
                    st.event_revision += 1;
                    if let Some(e) = st.events.iter_mut().find(|e| e.id == id) {
                        e.ended_ms = Some(ended_ms);
                    }
                    self.send(PersistMsg::EventEnd { id, ended_ms });
                }
            }
        }
        snapshot.event_revision = st.event_revision;
        snapshot.metrics = values.into_iter().collect();
        snapshot.session_stats = st.stats.iter().map(|(k, v)| (k.clone(), v.to_stats())).collect();

        if now.saturating_sub(st.last_session_save) >= SESSION_SAVE_EVERY_MS {
            st.last_session_save = now;
            if let Some((id, summary)) = self.session_update(&st, now) {
                self.send(PersistMsg::Session { id, ended_ms: now, summary });
            }
        }

        let snapshot = Arc::new(snapshot);
        st.latest = Some(snapshot.clone());
        Some(snapshot)
    }
}

// -- Snapshot assembly ----------------------------------------------------------------------------

fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn cpu_telemetry(
    payload: &ProcessSnapshotPayload,
    r: &FastReadings,
    info: &CpuStaticInfo,
    _slow: &SlowReadings,
) -> CpuTelemetry {
    CpuTelemetry {
        name: info.name.clone(),
        logical_processors: info.logical_processors,
        usage: payload.metrics.cpu_usage_percent,
        per_core: r.cpu.per_core.clone(),
        frequency_mhz: r.cpu.frequency_mhz.map(|f| f.round()),
        base_mhz: info.base_mhz.map(|v| v as f32),
        max_mhz: info.max_mhz.map(|v| v as f32),
        power_w: r.cpu.package_power_w.map(round1),
        temperature_c: None,
        temperature_source: None,
        user_percent: round1(r.cpu.user_percent),
        kernel_percent: round1(r.cpu.kernel_percent),
        interrupt_percent: round1(r.cpu.interrupt_percent),
    }
}

fn memory_telemetry(payload: &ProcessSnapshotPayload, r: &FastReadings) -> MemoryTelemetry {
    let d = r.memory.clone();
    let commit_percent = match (d.committed_bytes, d.commit_limit_bytes) {
        (Some(c), Some(l)) if l > 0 => Some((c as f64 / l as f64 * 100.0) as f32),
        _ => None,
    };
    let page_file_percent = match (d.page_file_used_bytes, d.page_file_total_bytes) {
        (Some(u), Some(t)) if t > 0 => Some((u as f64 / t as f64 * 100.0) as f32),
        _ => None,
    };
    let usage = payload.metrics.memory_usage_percent;
    let score = strain::memory_pressure_score(usage, commit_percent, d.pages_input_per_sec.map(|v| v as f32));
    let level = strain::pressure_level(score);
    let reason = match level {
        "low" => "Plenty of memory is available.".to_string(),
        "moderate" => format!("{:.0}% of memory is in use. Windows is trimming caches as needed.", usage),
        "high" => format!("{:.0}% of memory is in use{}. Programs may slow down.", usage, commit_text(commit_percent)),
        _ => format!("{:.0}% of memory is in use{}. Windows is short of memory.", usage, commit_text(commit_percent)),
    };
    MemoryTelemetry {
        detail: d,
        usage_percent: usage,
        commit_percent,
        page_file_percent,
        pressure: Pressure { score, level: level.to_string(), reason },
    }
}

fn commit_text(commit: Option<f32>) -> String {
    commit.map(|c| format!(" and {:.0}% of the commit limit is committed", c)).unwrap_or_default()
}

fn gpu_telemetry(payload: &ProcessSnapshotPayload, adapters: &[GpuAdapterSample]) -> GpuTelemetry {
    let list: Vec<GpuAdapterTelemetry> = adapters
        .iter()
        .map(|a| GpuAdapterTelemetry {
            name: a.info.name.clone(),
            vendor: a.info.vendor.clone(),
            usage_percent: a.usage_percent.map(round1),
            usage_3d_percent: a.usage_3d_percent.map(round1),
            usage_compute_percent: a.usage_compute_percent.map(round1),
            usage_copy_percent: a.usage_copy_percent.map(round1),
            usage_video_percent: a.usage_video_percent.map(round1),
            vram_used_bytes: a.dedicated_used_bytes,
            vram_total_bytes: (a.info.dedicated_total_bytes > 0).then_some(a.info.dedicated_total_bytes),
            shared_used_bytes: a.shared_used_bytes,
            shared_total_bytes: (a.info.shared_total_bytes > 0).then_some(a.info.shared_total_bytes),
            temperature_c: a.temperature_c,
            hotspot_c: None,
            core_clock_mhz: a.core_clock_mhz,
            memory_clock_mhz: a.memory_clock_mhz,
            power_w: a.power_w,
            fan_percent: a.fan_percent,
            fan_rpm: None,
            thermal_throttling: a.thermal_throttling,
            sensor_source: a.sensor_source.clone(),
        })
        .collect();
    // The adapter with the most dedicated memory is the discrete card when there is one.
    let primary = list
        .iter()
        .enumerate()
        .max_by_key(|(i, a)| (a.vram_total_bytes.unwrap_or(0), std::cmp::Reverse(*i)))
        .map(|(i, _)| i);
    GpuTelemetry { usage: payload.metrics.gpu_usage_percent, primary, adapters: list }
}

fn disk_telemetry(sample: &Option<DiskSample>, slow: &SlowReadings) -> DiskTelemetry {
    let partition = |v: &StorageDrive| PartitionTelemetry {
        drive: v.drive.clone(),
        label: v.name.clone(),
        file_system: v.file_system.clone(),
        total_bytes: v.total_capacity,
        used_bytes: v.used_capacity,
        free_bytes: v.free_capacity,
    };
    let mut infos: Vec<PhysicalDiskInfo> = slow.disks.clone();
    if let Some(s) = sample {
        for a in &s.per_disk {
            if let Some(n) = a.number {
                if !infos.iter().any(|d| d.number == n) {
                    infos.push(PhysicalDiskInfo {
                        number: n,
                        model: format!("Disk {}", n),
                        media_type: "Unknown".into(),
                        bus_type: "Unknown".into(),
                        capacity_bytes: 0,
                        drive_letters: Vec::new(),
                    });
                }
            }
        }
    }
    infos.sort_by_key(|d| d.number);

    let mut claimed: Vec<String> = Vec::new();
    let disks: Vec<DiskEntry> = infos
        .into_iter()
        .map(|info| {
            let partitions: Vec<PartitionTelemetry> = slow
                .volumes
                .iter()
                .filter(|v| info.drive_letters.iter().any(|l| l.eq_ignore_ascii_case(&v.drive)))
                .map(&partition)
                .collect();
            claimed.extend(partitions.iter().map(|p| p.drive.clone()));
            let activity = sample.as_ref().and_then(|s| s.per_disk.iter().find(|a| a.number == Some(info.number)).cloned());
            DiskEntry {
                used_bytes: partitions.iter().map(|p| p.used_bytes).sum(),
                free_bytes: partitions.iter().map(|p| p.free_bytes).sum(),
                temperature_c: slow.drive_temps.get(&info.number).map(|t| t.celsius),
                activity,
                partitions,
                info,
            }
        })
        .collect();
    let other_volumes = slow
        .volumes
        .iter()
        .filter(|v| !claimed.iter().any(|c| c.eq_ignore_ascii_case(&v.drive)))
        .map(&partition)
        .collect();
    DiskTelemetry { total: sample.as_ref().map(|s| s.total.clone()), disks, other_volumes }
}

fn network_telemetry(payload: &ProcessSnapshotPayload, adapters: &[AdapterInfo], tracker: &mut NetworkTracker) -> NetworkTelemetry {
    // Traffic per adapter since the previous second, smoothed so the active adapter does not flip.
    for a in adapters {
        let total = (a.rx_bytes, a.tx_bytes);
        let delta = match tracker.last_bytes.get(&a.id) {
            Some((rx, tx)) => total.0.saturating_sub(*rx) + total.1.saturating_sub(*tx),
            None => 0,
        } as f64;
        tracker.last_bytes.insert(a.id, total);
        tracker.baselines.entry(a.id).or_insert(total);
        let ema = tracker.traffic.entry(a.id).or_insert(0.0);
        *ema = *ema * 0.8 + delta * 0.2;
    }
    let connected: Vec<&AdapterInfo> = adapters.iter().filter(|a| a.connected).collect();
    let current = tracker.active.and_then(|id| connected.iter().find(|a| a.id == id).copied());
    let busiest = connected
        .iter()
        .copied()
        .max_by(|a, b| tracker.traffic.get(&a.id).unwrap_or(&0.0).total_cmp(tracker.traffic.get(&b.id).unwrap_or(&0.0)));
    let chosen = match (current, busiest) {
        (Some(cur), Some(best)) if cur.id != best.id => {
            let cur_traffic = tracker.traffic.get(&cur.id).copied().unwrap_or(0.0);
            let best_traffic = tracker.traffic.get(&best.id).copied().unwrap_or(0.0);
            // Switch only when another adapter clearly carries the traffic.
            if best_traffic > 50_000.0 && best_traffic > cur_traffic * 3.0 { best } else { cur }
        }
        (Some(cur), _) => cur,
        (None, Some(best)) => best,
        (None, None) => {
            tracker.active = None;
            return NetworkTelemetry {
                download_bytes_per_sec: payload.metrics.network_download_bytes_per_sec,
                upload_bytes_per_sec: payload.metrics.network_upload_bytes_per_sec,
                active_adapter: None,
                adapters: adapters.to_vec(),
                session_downloaded_bytes: session_total(adapters, tracker, true),
                session_uploaded_bytes: session_total(adapters, tracker, false),
                link_utilization_percent: None,
            };
        }
    };
    tracker.active = Some(chosen.id);

    let down = payload.metrics.network_download_bytes_per_sec;
    let up = payload.metrics.network_upload_bytes_per_sec;
    let link_utilization_percent = chosen.link_speed_bps.filter(|s| *s > 0).map(|speed| {
        let busier = down.unwrap_or(0).max(up.unwrap_or(0)) as f64 * 8.0;
        ((busier / speed as f64) * 100.0).clamp(0.0, 100.0) as f32
    });
    NetworkTelemetry {
        download_bytes_per_sec: down,
        upload_bytes_per_sec: up,
        active_adapter: Some(chosen.clone()),
        adapters: adapters.to_vec(),
        session_downloaded_bytes: session_total(adapters, tracker, true),
        session_uploaded_bytes: session_total(adapters, tracker, false),
        link_utilization_percent,
    }
}

/// Bytes moved by the physical adapters since ASAO first saw each of them.
fn session_total(adapters: &[AdapterInfo], tracker: &NetworkTracker, received: bool) -> u64 {
    adapters
        .iter()
        .map(|a| {
            let base = tracker.baselines.get(&a.id).copied().unwrap_or((a.rx_bytes, a.tx_bytes));
            if received { a.rx_bytes.saturating_sub(base.0) } else { a.tx_bytes.saturating_sub(base.1) }
        })
        .sum()
}

fn sanitize_id(name: &str) -> String {
    let id: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    id.trim_matches('_').to_string()
}

/// Temperature sensors that exist on this PC, labelled by what they measure.
fn thermal_telemetry(slow: &SlowReadings, gpu: &GpuTelemetry, disk: &DiskTelemetry, _cpu: &CpuTelemetry) -> ThermalTelemetry {
    let mut sensors: Vec<SensorTelemetry> = Vec::new();
    let mut have_cpu = false;

    for z in &slow.zones {
        let is_cpu = z.name.to_ascii_lowercase().contains("cpu");
        have_cpu |= is_cpu;
        sensors.push(SensorTelemetry {
            id: if is_cpu { "cpu".to_string() } else { format!("acpi.{}", sanitize_id(&z.name)) },
            label: if is_cpu { "CPU thermal zone".to_string() } else { format!("ACPI thermal zone {}", z.name) },
            kind: if is_cpu { "cpu".into() } else { "acpi-zone".into() },
            source: format!("Windows ACPI thermal zone {}", z.name),
            note: (!is_cpu).then(|| {
                "Defined by the PC's firmware. On most laptops it is a board or chassis sensor, so it is not shown as the CPU temperature.".to_string()
            }),
            celsius: Some(z.celsius),
            warn_c: is_cpu.then_some(85.0),
            critical_c: is_cpu.then_some(95.0),
        });
    }

    for (i, g) in gpu.adapters.iter().enumerate() {
        if let Some(c) = g.temperature_c {
            sensors.push(SensorTelemetry {
                id: format!("gpu{}", i),
                label: format!("GPU temperature ({})", g.name),
                kind: "gpu".into(),
                source: g.sensor_source.clone().unwrap_or_else(|| "GPU driver".into()),
                note: Some("Edge or core temperature as reported by the driver. A hotspot reading is not available.".into()),
                celsius: Some(c),
                warn_c: Some(80.0),
                critical_c: Some(90.0),
            });
        }
    }

    for d in &disk.disks {
        if let Some(c) = d.temperature_c {
            let limits = slow.drive_temps.get(&d.info.number);
            let kind = if d.info.media_type == "SSD" { "SSD temperature" } else { "Drive temperature" };
            sensors.push(SensorTelemetry {
                id: format!("drive{}", d.info.number),
                label: format!("{} ({})", kind, d.info.model),
                kind: "storage".into(),
                source: format!("{} drive, Windows storage temperature interface", d.info.bus_type),
                note: Some("Composite temperature. Limits are the ones the drive itself reports.".into()),
                celsius: Some(c),
                warn_c: Some(limits.and_then(|t| t.warning_c).unwrap_or(70.0)),
                critical_c: Some(limits.and_then(|t| t.critical_c).unwrap_or(80.0)),
            });
        }
    }

    let mut unavailable = Vec::new();
    if !have_cpu {
        unavailable.push(UnavailableSensor {
            kind: "cpu".into(),
            label: "CPU temperature".into(),
            reason: "Windows does not expose a CPU temperature to normal programs on this PC. Reading it needs a kernel driver.".into(),
        });
    }
    if !gpu.adapters.iter().any(|g| g.temperature_c.is_some()) {
        unavailable.push(UnavailableSensor {
            kind: "gpu".into(),
            label: "GPU temperature".into(),
            reason: if gpu.adapters.is_empty() {
                "No graphics adapter was found.".into()
            } else {
                "Only NVIDIA drivers report temperature to normal programs. This GPU's vendor does not.".into()
            },
        });
    }
    unavailable.push(UnavailableSensor {
        kind: "gpu".into(),
        label: "GPU hotspot temperature".into(),
        reason: "Neither Windows nor NVIDIA's command-line tool reports a hotspot reading.".into(),
    });
    if !sensors.iter().any(|s| s.kind == "storage") {
        unavailable.push(UnavailableSensor {
            kind: "storage".into(),
            label: "SSD temperature".into(),
            reason: "The drive or its driver does not answer temperature queries without administrator rights.".into(),
        });
    }
    unavailable.push(UnavailableSensor {
        kind: "motherboard".into(),
        label: "Motherboard temperature".into(),
        reason: "Windows has no standard motherboard sensor. Vendor firmware sensors appear above as ACPI thermal zones when present.".into(),
    });

    ThermalTelemetry { sensors, unavailable, fans: Vec::new() }
}

fn process_distribution(payload: &ProcessSnapshotPayload, engines: &[GpuEngineReading]) -> ProcessDistribution {
    let m = &payload.metrics;
    let procs = &payload.processes;
    let share = |value: f64, total: f64| -> Option<f32> {
        (total > 0.0).then(|| ((value / total) * 100.0).clamp(0.0, 100.0) as f32)
    };

    let mut by_cpu: Vec<&crate::analyzer::ProcessInfo> = procs.iter().filter(|p| p.cpu_percent > 0.05).collect();
    by_cpu.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
    let cpu = by_cpu
        .iter()
        .take(TOP_PROCESSES)
        .map(|p| ProcessShare {
            pid: p.pid,
            name: p.name.clone(),
            value: p.cpu_percent as f64,
            share_percent: share(p.cpu_percent as f64, m.cpu_usage_percent.max(p.cpu_percent) as f64),
        })
        .collect();

    let mut by_mem: Vec<&crate::analyzer::ProcessInfo> = procs.iter().collect();
    by_mem.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    let memory = by_mem
        .iter()
        .take(TOP_PROCESSES)
        .map(|p| ProcessShare {
            pid: p.pid,
            name: p.name.clone(),
            value: p.memory_bytes as f64,
            share_percent: share(p.memory_bytes as f64, m.memory_total_bytes as f64),
        })
        .collect();

    let total_io: f64 = procs.iter().map(|p| p.disk_bytes_per_sec as f64).sum();
    let mut by_io: Vec<&crate::analyzer::ProcessInfo> = procs.iter().filter(|p| p.disk_bytes_per_sec > 0).collect();
    by_io.sort_by(|a, b| b.disk_bytes_per_sec.cmp(&a.disk_bytes_per_sec));
    let disk = by_io
        .iter()
        .take(TOP_PROCESSES)
        .map(|p| ProcessShare {
            pid: p.pid,
            name: p.name.clone(),
            value: p.disk_bytes_per_sec as f64,
            share_percent: share(p.disk_bytes_per_sec as f64, total_io),
        })
        .collect();

    // GPU: a process counts with its busiest engine type, as Task Manager does.
    let gpu = (m.gpu_usage_percent.is_some()).then(|| {
        let mut per_pid: HashMap<u32, HashMap<&str, f32>> = HashMap::new();
        for e in engines {
            *per_pid.entry(e.pid).or_default().entry(e.engine_type.as_str()).or_default() += e.percent;
        }
        let mut totals: Vec<(u32, f32)> = per_pid
            .into_iter()
            .map(|(pid, types)| (pid, types.values().copied().fold(0.0, f32::max).min(100.0)))
            .filter(|(_, v)| *v > 0.05)
            .collect();
        totals.sort_by(|a, b| b.1.total_cmp(&a.1));
        let sum: f64 = totals.iter().map(|t| t.1 as f64).sum();
        totals
            .into_iter()
            .take(TOP_PROCESSES)
            .map(|(pid, value)| ProcessShare {
                pid,
                name: procs.iter().find(|p| p.pid == pid).map(|p| p.name.clone()).unwrap_or_else(|| format!("PID {}", pid)),
                value: value as f64,
                share_percent: share(value as f64, sum),
            })
            .collect::<Vec<_>>()
    });

    ProcessDistribution { cpu, memory, gpu, disk, network: None }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::analyzer::process_analyzer::ProcessAnalyzerEngine;

    /// Read-only: runs the real collectors for a few seconds and prints what this PC reports.
    #[test]
    #[ignore]
    fn live_snapshot() {
        let mut analyzer = ProcessAnalyzerEngine::new();
        let engine = TelemetryEngine::new();
        engine.start(None);
        std::thread::sleep(Duration::from_secs(4));
        let mut last = None;
        let ticks: usize = std::env::var("ASAO_LIVE_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let mut dumped: Vec<serde_json::Value> = Vec::new();
        for _ in 0..ticks {
            std::thread::sleep(Duration::from_millis(1000));
            let payload = analyzer.collect_and_analyze().expect("snapshot");
            let engines = analyzer.gpu_engines();
            let started = Instant::now();
            last = engine.ingest(&payload, &engines);
            let took = started.elapsed();
            if let Some(s) = &last {
                dumped.push(serde_json::to_value(&**s).unwrap());
                println!(
                    "cpu {:.1}% {:?} MHz {:?} W | mem {:.1}% | gpu {:?} | disk {:?} | strain {:.1} {} | ingest {:?}",
                    s.cpu.usage,
                    s.cpu.frequency_mhz,
                    s.cpu.power_w,
                    s.memory.usage_percent,
                    s.gpu.usage,
                    s.disk.total.as_ref().map(|d| (d.read_bytes_per_sec as u64, d.write_bytes_per_sec as u64, d.active_percent)),
                    s.strain.score,
                    s.strain.classification,
                    took
                );
            }
        }
        let s = last.expect("a snapshot");
        println!("{}", serde_json::to_string_pretty(&*s).unwrap());
        println!("history 1m points: {}", engine.history("1m").unwrap().timestamps_ms.len());
        println!("insights: {:#?}", engine.insights());
        if let Ok(path) = std::env::var("ASAO_DUMP") {
            // Real readings from this PC, replayed by the UI check harness.
            let dump = serde_json::json!({
                "snapshots": dumped,
                "history": engine.history("15m").unwrap(),
                "insights": engine.insights(),
                "correlations": engine.correlations(),
            });
            std::fs::write(path, serde_json::to_string(&dump).unwrap()).unwrap();
        }
        engine.shutdown();
    }
}
