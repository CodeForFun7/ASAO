//! Scan history for Cal: lists saved runs and compares the newest run of an area with an
//! earlier one (see `db::scan_diff`). Reached through the agent bridge only.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::commands::AppMonitoringState;
use crate::db::scan_diff::{self, DiffContext};
use crate::db::{audit_log, RunSummary, ScanCache, ScanKind};

/// Scans closer together than this count as one check when the baseline is picked
/// automatically: pages rescan often, and comparing with a scan from two minutes ago
/// would almost always say "nothing changed".
const MIN_BASELINE_GAP_MS: i64 = 30 * 60_000;
const DAY_MS: i64 = 86_400_000;
const MAX_LISTED: usize = 15;
const MAX_ACTIONS: u32 = 20;

fn cache(state: &AppMonitoringState) -> Result<&ScanCache, String> {
    state
        .scan_cache
        .get()
        .ok_or_else(|| "The scan history is not available.".to_string())
}

fn area(kind: ScanKind) -> &'static str {
    match kind {
        ScanKind::Storage => "storage",
        ScanKind::Startup => "startup",
        ScanKind::UnusedApps => "unused apps",
        ScanKind::Leftover => "leftovers",
    }
}

/// Storage runs are stored per drive as `C:`; other kinds have no scope.
pub fn scope_for(kind: ScanKind, drive: Option<&str>) -> String {
    if kind != ScanKind::Storage {
        return String::new();
    }
    let drive = drive
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(String::from)
        .or_else(|| std::env::var("SystemDrive").ok())
        .unwrap_or_else(|| "C:".into());
    let drive = drive.trim_end_matches(['\\', '/']).to_uppercase();
    if drive.len() == 1 {
        format!("{}:", drive)
    } else {
        drive
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ListArgs {
    pub kind: Option<ScanKind>,
    pub drive: Option<String>,
    pub limit: Option<u32>,
}

/// Saved runs, newest first.
pub fn list(state: &AppMonitoringState, args: ListArgs) -> Result<Vec<RunSummary>, String> {
    let limit = args.limit.unwrap_or(40).clamp(1, 200) as usize;
    let mut runs = cache(state)?.list(args.kind, 200)?;
    if let (Some(kind), Some(drive)) = (args.kind, args.drive.as_deref()) {
        let scope = scope_for(kind, Some(drive));
        runs.retain(|r| r.scope == scope);
    }
    runs.truncate(limit);
    Ok(runs)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareArgs {
    pub kind: ScanKind,
    #[serde(default)]
    pub drive: Option<String>,
    /// Compare with this saved run.
    #[serde(default)]
    pub baseline_run_id: Option<i64>,
    /// Compare with the newest run at least this many days old (or the oldest one kept).
    #[serde(default)]
    pub days_ago: Option<u32>,
    /// Longest list per change type (default 15).
    #[serde(default)]
    pub max_listed: Option<usize>,
}

/// The run to compare the newest one (`runs[0]`) with. `runs` is newest first.
pub fn pick_baseline(
    runs: &[RunSummary],
    baseline_run_id: Option<i64>,
    days_ago: Option<u32>,
    now_ms: i64,
) -> Result<Option<&RunSummary>, String> {
    let Some(current) = runs.first() else { return Ok(None) };
    let earlier = &runs[1..];
    if let Some(id) = baseline_run_id {
        return earlier
            .iter()
            .find(|r| r.id == id)
            .map(Some)
            .ok_or_else(|| format!("Run {} is not an earlier saved scan of this area. Use get_scan_history for valid run ids.", id));
    }
    if let Some(days) = days_ago {
        let cutoff = now_ms - i64::from(days) * DAY_MS;
        return Ok(earlier.iter().find(|r| r.started_at <= cutoff).or(earlier.last()));
    }
    let cutoff = current.started_at - MIN_BASELINE_GAP_MS;
    Ok(earlier.iter().find(|r| r.started_at <= cutoff).or(earlier.first()))
}

/// Changes ASAO made that can explain a difference in this area.
fn relevant_action(kind: ScanKind, category: &str) -> bool {
    match kind {
        ScanKind::Startup => matches!(category, "startup" | "debloat" | "restore"),
        ScanKind::Storage => !matches!(category, "processes" | "startup" | "ignore-list"),
        ScanKind::UnusedApps => matches!(category, "apps" | "ignore-list"),
        ScanKind::Leftover => matches!(category, "leftovers" | "apps" | "ignore-list"),
    }
}

fn run_info(r: &RunSummary) -> Value {
    json!({ "runId": r.id, "scannedAt": r.started_at, "items": r.item_count })
}

/// Compares the newest saved scan of an area with an earlier one.
pub fn compare(state: &AppMonitoringState, args: CompareArgs) -> Result<Value, String> {
    let cache = cache(state)?;
    let scope = scope_for(args.kind, args.drive.as_deref());
    let drive = (args.kind == ScanKind::Storage).then(|| scope.clone());
    let runs = cache.runs(args.kind, &scope)?;

    let Some(current_meta) = runs.first() else {
        return Ok(json!({
            "area": area(args.kind),
            "drive": drive,
            "hasBaseline": false,
            "message": "There is no saved scan of this area yet. Scan it first.",
        }));
    };
    let now = i64::try_from(crate::residual::now_ms()).unwrap_or(i64::MAX);
    let Some(baseline_meta) = pick_baseline(&runs, args.baseline_run_id, args.days_ago, now)? else {
        return Ok(json!({
            "area": area(args.kind),
            "drive": drive,
            "hasBaseline": false,
            "current": run_info(current_meta),
            "message": "This is the only saved scan of this area, so there is nothing earlier to compare with yet. The next scan will be compared with this one.",
        }));
    };

    let current = cache.get(current_meta.id)?.ok_or("The newest scan was removed while comparing.")?;
    let baseline = cache.get(baseline_meta.id)?.ok_or("The earlier scan was removed while comparing.")?;
    let exists = |p: &str| std::path::Path::new(p).exists();
    let ctx = DiffContext {
        path_exists: &exists,
        baseline_at: baseline_meta.started_at,
        max_listed: args.max_listed.unwrap_or(MAX_LISTED).clamp(3, 30),
    };
    let changes = scan_diff::diff(args.kind, &baseline.payload, &current.payload, &ctx);

    let actions: Vec<Value> = audit_log::global()
        .and_then(|log| log.between(baseline_meta.started_at, current_meta.started_at, 200).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|e| relevant_action(args.kind, &e.category))
        .take(MAX_ACTIONS as usize)
        .map(|e| json!({ "at": e.created_at, "what": e.title, "detail": e.detail }))
        .collect();

    let gap_days = (current_meta.started_at - baseline_meta.started_at) as f64 / DAY_MS as f64;
    Ok(json!({
        "area": area(args.kind),
        "drive": drive,
        "hasBaseline": true,
        "current": run_info(current_meta),
        "baseline": run_info(baseline_meta),
        "daysBetween": (gap_days * 10.0).round() / 10.0,
        "changes": changes,
        "changesMadeWithAsaoInBetween": actions,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: i64, started_at: i64) -> RunSummary {
        RunSummary { id, kind: "startup".into(), scope: String::new(), started_at, duration_ms: 1, item_count: 1 }
    }

    const MIN: i64 = 60_000;

    #[test]
    fn auto_baseline_skips_scans_from_the_same_check() {
        // Newest first: a scan now, two from a few minutes ago, one from yesterday.
        let runs = vec![run(9, 2 * DAY_MS), run(8, 2 * DAY_MS - 3 * MIN), run(7, 2 * DAY_MS - 5 * MIN), run(4, DAY_MS)];
        assert_eq!(pick_baseline(&runs, None, None, 0).unwrap().unwrap().id, 4);
    }

    #[test]
    fn auto_baseline_falls_back_to_the_previous_scan() {
        let runs = vec![run(9, DAY_MS), run(8, DAY_MS - 3 * MIN)];
        assert_eq!(pick_baseline(&runs, None, None, 0).unwrap().unwrap().id, 8);
        assert!(pick_baseline(&runs[..1], None, None, 0).unwrap().is_none());
        assert!(pick_baseline(&[], None, None, 0).unwrap().is_none());
    }

    #[test]
    fn days_ago_and_explicit_runs() {
        let now = 30 * DAY_MS;
        let runs = vec![run(9, now), run(8, now - 3 * DAY_MS), run(7, now - 10 * DAY_MS), run(6, now - 20 * DAY_MS)];
        assert_eq!(pick_baseline(&runs, None, Some(7), now).unwrap().unwrap().id, 7);
        assert_eq!(pick_baseline(&runs, None, Some(90), now).unwrap().unwrap().id, 6, "oldest kept when none is that old");
        assert_eq!(pick_baseline(&runs, Some(8), None, now).unwrap().unwrap().id, 8);
        assert!(pick_baseline(&runs, Some(9), None, now).is_err(), "the current run is not a baseline");
    }

    #[test]
    fn storage_scope_is_normalised() {
        assert_eq!(scope_for(ScanKind::Storage, Some("d")), "D:");
        assert_eq!(scope_for(ScanKind::Storage, Some("d:\\")), "D:");
        assert_eq!(scope_for(ScanKind::Startup, Some("D:")), "");
    }
}
