use crate::analyzer::{ProcessInfo, SystemMetrics};

/// Reserved schema and repository contract for per-process telemetry. It is not applied by
/// `db::migrations`. Per-process metrics stay in bounded memory and are streamed over Tauri events.
/// System telemetry history (aggregates, events, sessions) is stored by `TelemetryStore` below.
pub const SQLITE_SCHEMA_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS applications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    executable_name TEXT NOT NULL,
    executable_path TEXT UNIQUE,
    publisher TEXT,
    product_name TEXT,
    category TEXT NOT NULL,
    is_system_critical INTEGER NOT NULL DEFAULT 0,
    first_seen_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS process_samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    application_id INTEGER NOT NULL,
    pid INTEGER NOT NULL,
    cpu_percent REAL NOT NULL,
    memory_bytes INTEGER NOT NULL,
    disk_bytes_per_sec INTEGER NOT NULL,
    network_bytes_per_sec INTEGER NOT NULL,
    status TEXT NOT NULL,
    sampled_at INTEGER NOT NULL,
    FOREIGN KEY(application_id) REFERENCES applications(id)
);

CREATE TABLE IF NOT EXISTS application_usage (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    application_id INTEGER NOT NULL,
    date_bucket TEXT NOT NULL,
    avg_cpu_percent REAL NOT NULL,
    peak_memory_bytes INTEGER NOT NULL,
    active_seconds INTEGER NOT NULL,
    FOREIGN KEY(application_id) REFERENCES applications(id)
);

CREATE TABLE IF NOT EXISTS recommendations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    application_id INTEGER NOT NULL,
    summary TEXT NOT NULL,
    reason TEXT NOT NULL,
    recommendation TEXT,
    impact_level TEXT,
    confidence REAL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY(application_id) REFERENCES applications(id)
);

CREATE TABLE IF NOT EXISTS optimization_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    recommendation_id INTEGER,
    action_type TEXT NOT NULL,
    backup_payload TEXT NOT NULL,
    applied_at INTEGER NOT NULL,
    rolled_back_at INTEGER
);

CREATE TABLE IF NOT EXISTS widget_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    start_with_windows INTEGER NOT NULL DEFAULT 0,
    widget_enabled INTEGER NOT NULL DEFAULT 1,
    launch_widget_on_startup INTEGER NOT NULL DEFAULT 0,
    always_on_top INTEGER NOT NULL DEFAULT 1,
    show_recommendations INTEGER NOT NULL DEFAULT 1,
    notifications INTEGER NOT NULL DEFAULT 1,
    widget_position TEXT NOT NULL DEFAULT 'bottom-right',
    custom_x INTEGER,
    custom_y INTEGER,
    widget_opacity INTEGER NOT NULL DEFAULT 80,
    updated_at INTEGER NOT NULL
);
"#;

pub trait TelemetryRepository: Send + Sync {
    fn record_batch_summary(&mut self, metrics: &SystemMetrics, top_processes: &[ProcessInfo]);
}

#[derive(Default)]
pub struct InMemoryTelemetryBuffer {
    pub recent_system_samples: usize,
}

impl TelemetryRepository for InMemoryTelemetryBuffer {
    fn record_batch_summary(&mut self, _metrics: &SystemMetrics, _top_processes: &[ProcessInfo]) {
        self.recent_system_samples = self.recent_system_samples.saturating_add(1);
    }
}

// ---------------------------------------------------------------------------------------------
// System telemetry history
// ---------------------------------------------------------------------------------------------

use crate::db::Database;
use crate::telemetry::model::{EventThresholds, Severity, SessionRecord, SessionSummary, TelemetryEvent};
use rusqlite::params;

const HOUR_MS: u64 = 3_600_000;
/// Per-minute rows older than this are folded into per-hour rows.
const MINUTE_RETENTION_MS: u64 = 48 * HOUR_MS;
/// Per-hour rows, events and sessions older than this are deleted.
const LONG_RETENTION_MS: u64 = 90 * 24 * HOUR_MS;
const MAX_SESSIONS: i64 = 200;

/// One metric over one minute (or hour): the average, the extremes and how many samples it holds.
#[derive(Debug, Clone)]
pub struct AggregateRow {
    pub ts: u64,
    pub key: String,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub n: u32,
}

/// Reads and writes the telemetry tables. Cheap to clone.
#[derive(Clone)]
pub struct TelemetryStore {
    db: Database,
}

fn severity_text(s: Severity) -> &'static str {
    match s {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Critical => "critical",
    }
}

fn severity_from(s: &str) -> Severity {
    match s {
        "critical" => Severity::Critical,
        "warning" => Severity::Warning,
        _ => Severity::Info,
    }
}

impl TelemetryStore {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    /// Writes finished one-minute aggregates in a single transaction.
    pub fn write_minutes(&self, rows: &[AggregateRow]) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.db.lock()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO telemetry_minute (ts, key, avg, min, max, n) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| e.to_string())?;
            for r in rows {
                stmt.execute(params![r.ts as i64, r.key, r.avg, r.min, r.max, r.n])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Aggregates between `from_ms` and `to_ms` (exclusive). Minute rows are used where they
    /// exist; older periods come from the hourly rows, which are returned as-is (one row per hour).
    pub fn read_aggregates(&self, from_ms: u64, to_ms: u64) -> Result<Vec<AggregateRow>, String> {
        let conn = self.db.lock()?;
        let mut out = Vec::new();
        let oldest_minute: Option<i64> = conn
            .query_row("SELECT MIN(ts) FROM telemetry_minute", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let minute_from = from_ms.max(oldest_minute.map(|v| v as u64).unwrap_or(u64::MAX));
        if from_ms < minute_from {
            let hour_to = to_ms.min(minute_from);
            let mut stmt = conn
                .prepare_cached("SELECT ts, key, avg, min, max, n FROM telemetry_hour WHERE ts >= ?1 AND ts < ?2 ORDER BY ts")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![from_ms as i64, hour_to as i64], row_to_aggregate)
                .map_err(|e| e.to_string())?;
            for r in rows {
                out.push(r.map_err(|e| e.to_string())?);
            }
        }
        let mut stmt = conn
            .prepare_cached("SELECT ts, key, avg, min, max, n FROM telemetry_minute WHERE ts >= ?1 AND ts < ?2 ORDER BY ts")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![minute_from as i64, to_ms as i64], row_to_aggregate)
            .map_err(|e| e.to_string())?;
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn insert_event(&self, e: &TelemetryEvent) -> Result<(), String> {
        let conn = self.db.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO telemetry_events (id, ts, ended_ts, kind, severity, metric, title, detail, session_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                e.id,
                e.timestamp_ms as i64,
                e.ended_ms.map(|v| v as i64),
                e.kind,
                severity_text(e.severity),
                e.metric,
                e.title,
                e.detail,
                e.session_id
            ],
        )
        .map_err(|err| err.to_string())?;
        Ok(())
    }

    pub fn end_event(&self, id: i64, ended_ms: u64) -> Result<(), String> {
        let conn = self.db.lock()?;
        conn.execute("UPDATE telemetry_events SET ended_ts = ?2 WHERE id = ?1", params![id, ended_ms as i64])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Newest events first.
    pub fn recent_events(&self, limit: u32, since_ms: Option<u64>) -> Result<Vec<TelemetryEvent>, String> {
        let conn = self.db.lock()?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT id, ts, ended_ts, kind, severity, metric, title, detail, session_id
                 FROM telemetry_events WHERE ts >= ?1 ORDER BY ts DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since_ms.unwrap_or(0) as i64, limit], |r| {
                Ok(TelemetryEvent {
                    id: r.get(0)?,
                    timestamp_ms: r.get::<_, i64>(1)? as u64,
                    ended_ms: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                    kind: r.get(3)?,
                    severity: severity_from(&r.get::<_, String>(4)?),
                    metric: r.get(5)?,
                    title: r.get(6)?,
                    detail: r.get(7)?,
                    session_id: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }

    pub fn max_event_id(&self) -> i64 {
        self.db
            .lock()
            .ok()
            .and_then(|c| c.query_row("SELECT COALESCE(MAX(id), 0) FROM telemetry_events", [], |r| r.get(0)).ok())
            .unwrap_or(0)
    }

    pub fn start_session(&self, started_ms: u64) -> Result<i64, String> {
        let conn = self.db.lock()?;
        conn.execute(
            "INSERT INTO telemetry_sessions (started_at, ended_at, summary) VALUES (?1, ?1, '{}')",
            params![started_ms as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_session(&self, id: i64, ended_ms: u64, summary: &SessionSummary) -> Result<(), String> {
        let json = serde_json::to_string(summary).map_err(|e| e.to_string())?;
        let conn = self.db.lock()?;
        conn.execute(
            "UPDATE telemetry_sessions SET ended_at = ?2, summary = ?3 WHERE id = ?1",
            params![id, ended_ms as i64, json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Newest sessions first. `current_id` is flagged so the page can label it.
    pub fn sessions(&self, limit: u32, current_id: Option<i64>) -> Result<Vec<SessionRecord>, String> {
        let conn = self.db.lock()?;
        let mut stmt = conn
            .prepare_cached("SELECT id, started_at, ended_at, summary FROM telemetry_sessions ORDER BY id DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit], |r| {
                let summary: String = r.get(3)?;
                Ok(SessionRecord {
                    id: r.get(0)?,
                    started_ms: r.get::<_, i64>(1)? as u64,
                    ended_ms: r.get::<_, i64>(2)? as u64,
                    summary: serde_json::from_str(&summary).unwrap_or_default(),
                    current: Some(r.get::<_, i64>(0)?) == current_id,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }

    pub fn load_thresholds(&self) -> EventThresholds {
        let value: Option<String> = self.db.lock().ok().and_then(|c| {
            c.query_row("SELECT value FROM telemetry_config WHERE key = 'thresholds'", [], |r| r.get(0)).ok()
        });
        value.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    pub fn save_thresholds(&self, thresholds: &EventThresholds) -> Result<(), String> {
        let json = serde_json::to_string(thresholds).map_err(|e| e.to_string())?;
        let conn = self.db.lock()?;
        conn.execute(
            "INSERT INTO telemetry_config (key, value) VALUES ('thresholds', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Folds old minute rows into hourly rows and deletes data past its retention. Safe to run
    /// repeatedly.
    pub fn prune(&self, now_ms: u64) -> Result<(), String> {
        let mut conn = self.db.lock()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let minute_cutoff = (now_ms.saturating_sub(MINUTE_RETENTION_MS) / HOUR_MS * HOUR_MS) as i64;
        tx.execute(
            "INSERT OR REPLACE INTO telemetry_hour (ts, key, avg, min, max, n)
             SELECT (ts / 3600000) * 3600000 AS hour_ts, key,
                    SUM(avg * n) / SUM(n), MIN(min), MAX(max), SUM(n)
             FROM telemetry_minute WHERE ts < ?1 GROUP BY hour_ts, key",
            params![minute_cutoff],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM telemetry_minute WHERE ts < ?1", params![minute_cutoff])
            .map_err(|e| e.to_string())?;
        let long_cutoff = now_ms.saturating_sub(LONG_RETENTION_MS) as i64;
        tx.execute("DELETE FROM telemetry_hour WHERE ts < ?1", params![long_cutoff])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM telemetry_events WHERE ts < ?1", params![long_cutoff])
            .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM telemetry_sessions WHERE id NOT IN (SELECT id FROM telemetry_sessions ORDER BY id DESC LIMIT ?1)",
            params![MAX_SESSIONS],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }
}

fn row_to_aggregate(r: &rusqlite::Row) -> rusqlite::Result<AggregateRow> {
    Ok(AggregateRow {
        ts: r.get::<_, i64>(0)? as u64,
        key: r.get(1)?,
        avg: r.get(2)?,
        min: r.get(3)?,
        max: r.get(4)?,
        n: r.get::<_, i64>(5)? as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> TelemetryStore {
        TelemetryStore::new(Database::open_in_memory().expect("in-memory database"))
    }

    fn row(ts: u64, key: &str, avg: f64) -> AggregateRow {
        AggregateRow { ts, key: key.into(), avg, min: avg - 1.0, max: avg + 1.0, n: 60 }
    }

    #[test]
    fn minutes_round_trip() {
        let s = store();
        s.write_minutes(&[row(60_000, "cpu.usage", 10.0), row(120_000, "cpu.usage", 20.0)]).unwrap();
        let rows = s.read_aggregates(0, 200_000).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].avg, 20.0);
        assert_eq!(s.read_aggregates(100_000, 200_000).unwrap().len(), 1);
    }

    #[test]
    fn pruning_folds_old_minutes_into_hours_without_losing_extremes() {
        let s = store();
        let hour = 3_600_000u64;
        let old = 10 * hour;
        let now = old + 100 * hour;
        s.write_minutes(&[
            AggregateRow { ts: old, key: "cpu.usage".into(), avg: 10.0, min: 2.0, max: 30.0, n: 60 },
            AggregateRow { ts: old + 60_000, key: "cpu.usage".into(), avg: 30.0, min: 5.0, max: 90.0, n: 60 },
        ])
        .unwrap();
        s.prune(now).unwrap();
        let rows = s.read_aggregates(old, old + hour).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].avg, 20.0);
        assert_eq!(rows[0].min, 2.0);
        assert_eq!(rows[0].max, 90.0);
        assert_eq!(rows[0].n, 120);
    }

    #[test]
    fn events_sessions_and_thresholds_persist() {
        let s = store();
        let id = s.start_session(1_000).unwrap();
        s.update_session(id, 5_000, &SessionSummary { samples: 4, elevated_seconds: 3, ..Default::default() }).unwrap();
        let sessions = s.sessions(10, Some(id)).unwrap();
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].current);
        assert_eq!(sessions[0].summary.elevated_seconds, 3);

        s.insert_event(&TelemetryEvent {
            id: 7,
            kind: "cpu-sustained".into(),
            severity: Severity::Warning,
            metric: "cpu.usage".into(),
            title: "CPU high".into(),
            detail: "x".into(),
            timestamp_ms: 2_000,
            ended_ms: None,
            session_id: Some(id),
        })
        .unwrap();
        s.end_event(7, 9_000).unwrap();
        let events = s.recent_events(10, None).unwrap();
        assert_eq!(events[0].ended_ms, Some(9_000));
        assert_eq!(s.max_event_id(), 7);

        let mut t = EventThresholds::default();
        t.cpu_percent = 77.0;
        s.save_thresholds(&t).unwrap();
        assert_eq!(s.load_thresholds().cpu_percent, 77.0);
    }
}