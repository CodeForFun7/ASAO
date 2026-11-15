//! Exportable telemetry reports (JSON and CSV).
//!
//! A report is written to a folder under ASAO's data directory and the page then reveals the file.
//! JSON holds everything the page shows: the history of the chosen range with its statistics, the
//! events, the insights, correlations, sessions and the latest snapshot. CSV holds the history
//! series, one column per metric.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::engine::TelemetryEngine;
use super::model::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    generated_at: String,
    range: &'a str,
    session_started: String,
    history: &'a HistoryResponse,
    events: &'a [TelemetryEvent],
    insights: &'a [Insight],
    correlations: &'a [Correlation],
    sessions: &'a [SessionRecord],
    thresholds: &'a EventThresholds,
    latest_snapshot: Option<&'a TelemetrySnapshot>,
}

/// Writes a report and returns its path.
pub fn export(engine: &TelemetryEngine, dir: &Path, range: &str, format: &str, now_ms: u64) -> Result<PathBuf, String> {
    let history = engine.history(range)?;
    let folder = dir.join("telemetry-reports");
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create the reports folder: {}", e))?;
    let stamp = file_stamp(now_ms);

    match format {
        "json" => {
            let events = engine.events(500);
            let insights = engine.insights();
            let correlations = engine.correlations();
            let sessions = engine.sessions(50);
            let thresholds = engine.thresholds();
            let latest = engine.latest();
            let report = Report {
                generated_at: iso(now_ms),
                range: &history.range,
                session_started: iso(engine.session_start_ms()),
                history: &history,
                events: &events,
                insights: &insights,
                correlations: &correlations,
                sessions: &sessions,
                thresholds: &thresholds,
                latest_snapshot: latest.as_deref(),
            };
            let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            let path = folder.join(format!("asao-telemetry-{}.json", stamp));
            std::fs::write(&path, text).map_err(|e| format!("Could not write the report: {}", e))?;
            Ok(path)
        }
        "csv" => {
            let path = folder.join(format!("asao-telemetry-{}.csv", stamp));
            std::fs::write(&path, history_csv(&history)).map_err(|e| format!("Could not write the report: {}", e))?;
            Ok(path)
        }
        other => Err(format!("Unknown report format '{}'", other)),
    }
}

/// One row per point, one column per metric. A missing reading is an empty cell.
pub fn history_csv(history: &HistoryResponse) -> String {
    let keys: Vec<&String> = history.series.keys().collect();
    let mut out = String::from("timestamp_utc,timestamp_ms");
    for k in &keys {
        let _ = write!(out, ",{}", k);
    }
    out.push('\n');
    for (i, ts) in history.timestamps_ms.iter().enumerate() {
        let _ = write!(out, "{},{}", iso(*ts), ts);
        for k in &keys {
            match history.series[*k].get(i).copied().flatten() {
                Some(v) => {
                    let _ = write!(out, ",{}", trim_float(v));
                }
                None => out.push(','),
            }
        }
        out.push('\n');
    }
    out
}

fn trim_float(v: f64) -> String {
    let s = format!("{:.3}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Days since 1970-01-01 to a calendar date (proleptic Gregorian, UTC).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parts(ms: u64) -> (i64, u32, u32, u64, u64, u64) {
    let secs = ms / 1000;
    let (y, m, d) = civil((secs / 86_400) as i64);
    let rem = secs % 86_400;
    (y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

pub fn iso(ms: u64) -> String {
    let (y, m, d, h, mi, s) = parts(ms);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, h, mi, s)
}

fn file_stamp(ms: u64) -> String {
    let (y, m, d, h, mi, s) = parts(ms);
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", y, m, d, h, mi, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_700_000_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(file_stamp(1_700_000_000_000), "20231114-221320");
        // A leap day.
        assert_eq!(iso(1_709_164_800_000), "2024-02-29T00:00:00Z");
    }

    #[test]
    fn csv_has_one_column_per_metric_and_empty_cells_for_gaps() {
        let mut series = BTreeMap::new();
        series.insert("cpu.usage".to_string(), vec![Some(10.5), Some(20.0)]);
        series.insert("gpu.usage".to_string(), vec![None, Some(3.0)]);
        let h = HistoryResponse {
            range: "1m".into(),
            resolution_secs: 1,
            timestamps_ms: vec![0, 1000],
            series,
            stats: BTreeMap::new(),
            source: "memory".into(),
        };
        let csv = history_csv(&h);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "timestamp_utc,timestamp_ms,cpu.usage,gpu.usage");
        assert_eq!(lines[1], "1970-01-01T00:00:00Z,0,10.5,");
        assert_eq!(lines[2], "1970-01-01T00:00:01Z,1000,20,3");
    }
}
