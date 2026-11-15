//! Rolling in-memory history for live graphs, and range queries that combine it with the SQLite
//! aggregates.
//!
//! * The live buffer keeps the last hour at one sample per second (about 0.5 MB).
//! * Ranges that reach back further than the buffer read per-minute rows from SQLite.
//! * Charts get averages per bucket, while statistics use the true minimum and maximum of the
//!   samples inside each bucket, so a short spike still shows up as the peak.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::db::telemetry::{AggregateRow, TelemetryStore};

use super::aggregator::{Acc, MINUTE_MS};
use super::model::{HistoryResponse, MetricStats, TelemetrySnapshot};
use super::statistics;

/// One hour of one-second samples.
pub const LIVE_CAPACITY: usize = 3600;

#[derive(Default)]
pub struct LiveHistory {
    times: VecDeque<u64>,
    cols: HashMap<String, VecDeque<f32>>,
    pushes: u64,
}

impl LiveHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn first_ts(&self) -> Option<u64> {
        self.times.front().copied()
    }

    pub fn push(&mut self, ts_ms: u64, values: &[(String, Option<f64>)]) {
        self.pushes += 1;
        let len_before = self.times.len();
        self.times.push_back(ts_ms);
        let mut seen: Vec<&str> = Vec::with_capacity(values.len());
        for (key, value) in values {
            let reading = value.map(|v| v as f32).unwrap_or(f32::NAN);
            if let Some(col) = self.cols.get_mut(key) {
                col.push_back(reading);
            } else if value.is_some() {
                // A metric that appears later (a sensor that was plugged in) starts with gaps.
                let mut col = VecDeque::with_capacity(LIVE_CAPACITY + 1);
                col.extend(std::iter::repeat(f32::NAN).take(len_before));
                col.push_back(reading);
                self.cols.insert(key.clone(), col);
            }
            // A metric this PC has never reported gets no column at all.
            seen.push(key);
        }        for (key, col) in self.cols.iter_mut() {
            if !seen.contains(&key.as_str()) {
                col.push_back(f32::NAN);
            }
        }
        while self.times.len() > LIVE_CAPACITY {
            self.times.pop_front();
            for col in self.cols.values_mut() {
                col.pop_front();
            }
        }
        // Drop a column that has been empty for the whole window (an unplugged device).
        if self.times.len() == LIVE_CAPACITY && self.pushes % 120 == 0 {
            self.cols.retain(|_, c| c.iter().any(|v| !v.is_nan()));
        }
    }

    /// Aligned values of the given metrics over the last `window_ms`, oldest first.
    pub fn recent(&self, window_ms: u64, keys: &[&str]) -> Vec<Vec<Option<f64>>> {
        let Some(&last) = self.times.back() else {
            return keys.iter().map(|_| Vec::new()).collect();
        };
        let from = last.saturating_sub(window_ms);
        let start = self.times.partition_point(|t| *t < from);
        keys.iter()
            .map(|k| match self.cols.get(*k) {
                Some(col) => col
                    .iter()
                    .skip(start)
                    .map(|v| (!v.is_nan()).then_some(*v as f64))
                    .collect(),
                None => vec![None; self.times.len() - start],
            })
            .collect()
    }
}

/// The metrics that go into the history, as `(key, value)`. `None` is a reading that is not
/// available on this PC right now.
pub fn extract_metrics(s: &TelemetrySnapshot) -> Vec<(String, Option<f64>)> {
    let mut out: Vec<(String, Option<f64>)> = Vec::with_capacity(32);
    let mut put = |key: &str, value: Option<f64>| out.push((key.to_string(), value));

    put("cpu.usage", Some(s.cpu.usage as f64));
    put("cpu.clock", s.cpu.frequency_mhz.map(|v| v as f64));
    put("cpu.power", s.cpu.power_w.map(|v| v as f64));
    put("cpu.temp", s.cpu.temperature_c.map(|v| v as f64));

    put("mem.usage", Some(s.memory.usage_percent as f64));
    put("mem.used", Some(s.memory.detail.used_bytes as f64));
    put("mem.commit", s.memory.commit_percent.map(|v| v as f64));

    let gpu = s.gpu.primary.and_then(|i| s.gpu.adapters.get(i));
    put("gpu.usage", s.gpu.usage.map(|v| v as f64));
    put("gpu.vram", gpu.and_then(|g| g.vram_used_bytes).map(|v| v as f64));
    put("gpu.temp", gpu.and_then(|g| g.temperature_c).map(|v| v as f64));
    put("gpu.clock", gpu.and_then(|g| g.core_clock_mhz).map(|v| v as f64));
    put("gpu.power", gpu.and_then(|g| g.power_w).map(|v| v as f64));

    let d = s.disk.total.as_ref();
    put("disk.read", d.map(|d| d.read_bytes_per_sec));
    put("disk.write", d.map(|d| d.write_bytes_per_sec));
    put("disk.active", d.map(|d| d.active_percent));
    put("disk.response", d.map(|d| d.response_ms));
    put("disk.queue", d.map(|d| d.queue_length));
    put("disk.iops", d.map(|d| d.read_iops + d.write_iops));

    put("net.down", s.network.download_bytes_per_sec.map(|v| v as f64));
    put("net.up", s.network.upload_bytes_per_sec.map(|v| v as f64));

    put("strain.score", Some(s.strain.score as f64));

    put("battery.percent", s.battery.percent.map(|v| v as f64));
    put("battery.rate", s.battery.rate_watts);

    for sensor in &s.thermal.sensors {
        put(&format!("temp.{}", sensor.id), sensor.celsius.map(|v| v as f64));
    }
    out
}

/// A requested time range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
    OneHour,
    TwentyFourHours,
    Session,
}

impl Range {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "1m" => Self::OneMinute,
            "5m" => Self::FiveMinutes,
            "15m" => Self::FifteenMinutes,
            "1h" => Self::OneHour,
            "24h" => Self::TwentyFourHours,
            "session" => Self::Session,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OneMinute => "1m",
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
            Self::OneHour => "1h",
            Self::TwentyFourHours => "24h",
            Self::Session => "session",
        }
    }

    /// Length of the window in milliseconds. `None` for the whole session.
    fn window_ms(self) -> Option<u64> {
        Some(match self {
            Self::OneMinute => 60_000,
            Self::FiveMinutes => 5 * 60_000,
            Self::FifteenMinutes => 15 * 60_000,
            Self::OneHour => 60 * 60_000,
            Self::TwentyFourHours => 24 * 60 * 60_000,
            Self::Session => return None,
        })
    }

    /// Bucket length that keeps a chart at a readable number of points.
    fn bucket_ms(self, window_ms: u64) -> u64 {
        match self {
            Self::OneMinute | Self::FiveMinutes => 1_000,
            Self::FifteenMinutes => 3_000,
            Self::OneHour => 15_000,
            Self::TwentyFourHours => 120_000,
            Self::Session => (window_ms / 300 / 1000 * 1000).max(1_000),
        }
    }
}

/// Builds the response for a range from the live buffer and, when the range reaches back further,
/// the stored per-minute aggregates.
pub fn query(
    live: &LiveHistory,
    store: Option<&TelemetryStore>,
    range: Range,
    now_ms: u64,
    session_start_ms: u64,
) -> HistoryResponse {
    let window = range.window_ms().unwrap_or_else(|| now_ms.saturating_sub(session_start_ms).max(1_000));
    let from = match range {
        Range::Session => session_start_ms,
        _ => now_ms.saturating_sub(window),
    };
    let live_first = live.first_ts();
    let memory_reaches = live_first.map_or(false, |f| from + 2_000 >= f);
    let mut bucket_ms = range.bucket_ms(window);

    let mut db_rows: Vec<AggregateRow> = Vec::new();
    if !memory_reaches {
        if let Some(store) = store {
            // Whole minutes only, so the minute where the live buffer starts is not counted twice.
            let to = live_first.unwrap_or(now_ms) / MINUTE_MS * MINUTE_MS;
            db_rows = store.read_aggregates(from, to).unwrap_or_default();
        }
    }
    let used_db = !db_rows.is_empty();
    if used_db {
        bucket_ms = bucket_ms.max(MINUTE_MS);
    }

    let mut buckets: BTreeMap<u64, HashMap<String, Acc>> = BTreeMap::new();
    for r in &db_rows {
        let b = r.ts / bucket_ms * bucket_ms;
        buckets
            .entry(b)
            .or_default()
            .entry(r.key.clone())
            .and_modify(|a| a.merge(r.avg, r.min, r.max, r.n))
            .or_insert_with(|| Acc::from_aggregate(r.avg, r.min, r.max, r.n));
    }

    let start = live.times.partition_point(|t| *t < from);
    let used_live = start < live.times.len();
    for (key, col) in &live.cols {
        for (offset, v) in col.iter().skip(start).enumerate() {
            if v.is_nan() {
                continue;
            }
            let ts = live.times[start + offset];
            let b = ts / bucket_ms * bucket_ms;
            buckets
                .entry(b)
                .or_default()
                .entry(key.clone())
                .and_modify(|a| a.add(*v as f64))
                .or_insert_with(|| Acc::new(*v as f64));
        }
    }

    let timestamps_ms: Vec<u64> = buckets.keys().copied().collect();
    let mut keys: Vec<&String> = buckets.values().flat_map(|m| m.keys()).collect();
    keys.sort();
    keys.dedup();

    let mut series: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    let mut stats: BTreeMap<String, MetricStats> = BTreeMap::new();
    for key in keys {
        let mut values = Vec::with_capacity(timestamps_ms.len());
        let mut total = Acc { sum: 0.0, n: 0, min: f64::MAX, max: f64::MIN };
        let mut peak_ts = None;
        let mut current = None;
        for ts in &timestamps_ms {
            match buckets[ts].get(key) {
                Some(a) => {
                    values.push(Some(a.avg()));
                    current = Some(a.avg());
                    if total.n == 0 || a.max > total.max {
                        peak_ts = Some(*ts);
                    }
                    total.sum += a.sum;
                    total.n += a.n;
                    total.min = total.min.min(a.min);
                    total.max = total.max.max(a.max);
                }
                None => values.push(None),
            }
        }
        if total.n > 0 {
            let present: Vec<f64> = values.iter().flatten().copied().collect();
            stats.insert(
                key.clone(),
                MetricStats {
                    current,
                    min: Some(total.min),
                    max: Some(total.max),
                    avg: Some(total.avg()),
                    peak_timestamp_ms: peak_ts,
                    samples: total.n as u64,
                    trend: statistics::trend(&present).map(str::to_string),
                },
            );
        }
        series.insert(key.clone(), values);
    }

    HistoryResponse {
        range: range.label().to_string(),
        resolution_secs: bucket_ms / 1000,
        timestamps_ms,
        series,
        stats,
        source: match (used_db, used_live) {
            (true, true) => "memory+database",
            (true, false) => "database",
            _ => "memory",
        }
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    fn feed(live: &mut LiveHistory, start: u64, seconds: u64, f: impl Fn(u64) -> f64) {
        for s in 0..seconds {
            let ts = start + s * 1000;
            live.push(ts, &[("cpu.usage".to_string(), Some(f(s))), ("gpu.usage".to_string(), None)]);
        }
    }

    #[test]
    fn live_buffer_is_bounded() {
        let mut live = LiveHistory::new();
        feed(&mut live, 0, LIVE_CAPACITY as u64 + 500, |s| s as f64 % 100.0);
        assert_eq!(live.len(), LIVE_CAPACITY);
        // A metric that never had a reading does not stay in the buffer.
        assert!(!live.cols.contains_key("gpu.usage"));
    }

    #[test]
    fn short_ranges_come_from_memory_with_true_extremes() {
        let mut live = LiveHistory::new();
        feed(&mut live, 1_000_000, 120, |s| if s == 90 { 99.0 } else { 10.0 });
        let now = 1_000_000 + 119 * 1000;
        let r = query(&live, None, Range::OneMinute, now, 1_000_000);
        assert_eq!(r.source, "memory");
        let cpu = &r.stats["cpu.usage"];
        assert_eq!(cpu.max, Some(99.0));
        assert_eq!(cpu.min, Some(10.0));
        assert_eq!(cpu.peak_timestamp_ms, Some(1_000_000 + 90_000));
        assert!(r.series["cpu.usage"].len() <= 61);
    }

    #[test]
    fn longer_ranges_combine_database_minutes_with_the_live_buffer() {
        let store = TelemetryStore::new(Database::open_in_memory().unwrap());
        let hour = 3_600_000u64;
        let now = 100 * hour;
        // Two hours ago: stored minute rows.
        let rows: Vec<AggregateRow> = (0..60)
            .map(|m| AggregateRow { ts: now - 2 * hour + m * 60_000, key: "cpu.usage".into(), avg: 40.0, min: 30.0, max: 80.0, n: 60 })
            .collect();
        store.write_minutes(&rows).unwrap();
        let mut live = LiveHistory::new();
        feed(&mut live, now - 600_000, 600, |_| 10.0);
        let r = query(&live, Some(&store), Range::TwentyFourHours, now, now - 3 * hour);
        assert_eq!(r.source, "memory+database");
        let cpu = &r.stats["cpu.usage"];
        assert_eq!(cpu.max, Some(80.0));
        assert_eq!(cpu.min, Some(10.0));
        assert!(cpu.samples > 600);
    }

    #[test]
    fn recent_returns_aligned_columns() {
        let mut live = LiveHistory::new();
        feed(&mut live, 0, 30, |s| s as f64);
        let cols = live.recent(10_000, &["cpu.usage", "missing"]);
        assert_eq!(cols[0].len(), cols[1].len());
        assert_eq!(cols[0].last().copied().flatten(), Some(29.0));
        assert!(cols[1].iter().all(|v| v.is_none()));
    }
}
