//! Compares two saved scans of the same kind and reports what changed between them.
//!
//! Inputs are the stored results of two runs (see `scan_cache`). The output is small enough
//! to hand to Cal: sizes are bytes in keys ending in `Bytes`, dates are epoch milliseconds in
//! keys ending in `At`, and every change carries an `effect` ("better", "worse" or "neutral")
//! for the health of the PC.
//!
//! Matching is by stable identity. Startup ids are normalised first, because Windows renames
//! some entries between sign-ins or updates (per-session service suffixes such as
//! `cbdhsvc_14965b`, version numbers such as `GoogleUpdaterService157.0.8089.0`, GUIDs and
//! per-profile hashes); without that, one entry would be reported as removed and added.
//!
//! Live load (RAM, CPU, running processes) is deliberately never compared: it depends on what
//! the user happens to be doing at the moment of each scan.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use super::scan_cache::ScanKind;

const MB: i64 = 1024 * 1024;
/// Folder, file, category and drive changes below this are treated as scan-to-scan noise.
const MIN_STORAGE_CHANGE: i64 = 200 * MB;
/// Size changes of a single app below this are not reported.
const MIN_APP_CHANGE: i64 = 100 * MB;

pub struct DiffContext<'a> {
    /// Whether a path exists now. Tells "deleted" or "uninstalled" apart from "no longer listed".
    pub path_exists: &'a dyn Fn(&str) -> bool,
    /// When the earlier scan was taken (epoch ms).
    pub baseline_at: i64,
    /// Longest list reported per change type.
    pub max_listed: usize,
}

/// What changed from `before` to `after`, plus a count of better and worse changes.
pub fn diff(kind: ScanKind, before: &Value, after: &Value, ctx: &DiffContext) -> Value {
    let mut out = match kind {
        ScanKind::Storage => storage(before, after, ctx),
        ScanKind::Startup => startup(before, after, ctx),
        ScanKind::UnusedApps => apps(before, after, ctx),
        ScanKind::Leftover => leftovers(before, after, ctx),
    };
    let (mut better, mut worse) = (0, 0);
    count_effects(&out, &mut better, &mut worse);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("verdict".into(), json!({ "betterChanges": better, "worseChanges": worse }));
    }
    out
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn opt_text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
}

fn num(v: &Value, key: &str) -> Option<i64> {
    let x = v.get(key)?;
    x.as_i64()
        .or_else(|| x.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX)))
        .or_else(|| x.as_f64().map(|f| f as i64))
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// "better" when the change goes the good way by at least `threshold`.
fn effect(change: i64, threshold: i64, lower_is_better: bool) -> &'static str {
    if change.abs() < threshold.max(1) {
        "neutral"
    } else if (change < 0) == lower_is_better {
        "better"
    } else {
        "worse"
    }
}

/// Sorted by weight (descending) and capped, with a note of how many were left out.
fn listed(mut items: Vec<(i64, Value)>, max: usize) -> Value {
    items.sort_by(|a, b| b.0.cmp(&a.0));
    let total = items.len();
    let mut out: Vec<Value> = items.into_iter().take(max).map(|(_, v)| v).collect();
    if total > max {
        out.push(Value::String(format!("… {} more not shown", total - max)));
    }
    Value::Array(out)
}

fn metric(label: &str, before: i64, after: i64, lower_is_better: bool, threshold: i64) -> Value {
    json!({
        "metric": label,
        "before": before,
        "after": after,
        "effect": effect(after - before, threshold, lower_is_better),
    })
}

fn size_metric(label: &str, before: i64, after: i64, lower_is_better: bool, threshold: i64) -> Value {
    json!({
        "metric": label,
        "beforeBytes": before,
        "afterBytes": after,
        "changeBytes": after - before,
        "effect": effect(after - before, threshold, lower_is_better),
    })
}

fn count_effects(v: &Value, better: &mut u32, worse: &mut u32) {
    match v {
        Value::Object(map) => {
            match map.get("effect").and_then(Value::as_str) {
                Some("better") => *better += 1,
                Some("worse") => *worse += 1,
                _ => {}
            }
            for child in map.values() {
                count_effects(child, better, worse);
            }
        }
        Value::Array(items) => items.iter().for_each(|c| count_effects(c, better, worse)),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

fn drive_of(scan: &Value) -> Option<&Value> {
    let selected = text(scan, "selectedDrive").trim_end_matches('\\').to_uppercase();
    arr(scan, "drives")
        .iter()
        .find(|d| text(d, "drive").trim_end_matches('\\').to_uppercase() == selected)
}

/// Path (lower-case) -> (path as shown, size). The first list that has a path wins.
fn sizes_by_path<'a>(lists: &[&'a [Value]], dirs_only: bool) -> HashMap<String, (&'a Value, i64)> {
    let mut map = HashMap::new();
    for list in lists {
        for item in list.iter() {
            if dirs_only && !flag(item, "isDir") {
                continue;
            }
            let path = text(item, "path");
            if path.is_empty() {
                continue;
            }
            map.entry(path.to_lowercase()).or_insert((item, num(item, "size").unwrap_or(0)));
        }
    }
    map
}

/// Folders or files that appeared, grew, shrank or were deleted.
fn path_changes(
    before: &HashMap<String, (&Value, i64)>,
    after: &HashMap<String, (&Value, i64)>,
    ctx: &DiffContext,
) -> Vec<(i64, Value)> {
    let mut out = Vec::new();
    for (key, (item, size_after)) in after {
        let path = text(item, "path");
        match before.get(key) {
            Some((_, size_before)) => {
                let change = size_after - size_before;
                if change.abs() < MIN_STORAGE_CHANGE {
                    continue;
                }
                out.push((
                    change.abs(),
                    json!({
                        "path": path,
                        "status": if change > 0 { "grew" } else { "shrank" },
                        "beforeBytes": size_before,
                        "afterBytes": size_after,
                        "changeBytes": change,
                        // Using space for your own things is not "worse"; freeing it is better.
                        "effect": if change < 0 { "better" } else { "neutral" },
                    }),
                ));
            }
            None if *size_after >= MIN_STORAGE_CHANGE => {
                let created_since = num(item, "createdMs").map_or(false, |t| t >= ctx.baseline_at);
                out.push((
                    *size_after,
                    json!({
                        "path": path,
                        "status": if created_since { "new" } else { "nowAmongLargest" },
                        "afterBytes": size_after,
                        "effect": "neutral",
                    }),
                ));
            }
            None => {}
        }
    }
    for (key, (item, size_before)) in before {
        if after.contains_key(key) || *size_before < MIN_STORAGE_CHANGE {
            continue;
        }
        let path = text(item, "path");
        // Still on disk: it only dropped out of the "largest" list, which says little.
        if (ctx.path_exists)(path) {
            continue;
        }
        out.push((
            *size_before,
            json!({
                "path": path,
                "status": "deleted",
                "beforeBytes": size_before,
                "changeBytes": -size_before,
                "effect": "better",
            }),
        ));
    }
    out
}

fn folder_prefix(path: &str) -> String {
    format!("{}\\", path.trim_end_matches('\\').to_lowercase())
}

/// New or grown files inside a folder that is itself reported as new or grown (for example
/// the 1 GB data files of a newly installed game) are counted on that folder instead of being
/// listed one by one. Top-level folders such as `C:\Program Files` do not absorb files.
fn fold_files_into_folders(files: Vec<(i64, Value)>, folders: &mut [(i64, Value)]) -> Vec<(i64, Value)> {
    let containers: Vec<(usize, String)> = folders
        .iter()
        .enumerate()
        .filter(|(_, (_, f))| matches!(text(f, "status"), "new" | "nowAmongLargest" | "grew"))
        .filter(|(_, (_, f))| text(f, "path").trim_end_matches('\\').matches('\\').count() >= 2)
        .map(|(i, (_, f))| (i, folder_prefix(text(f, "path"))))
        .collect();
    let mut counts: HashMap<usize, u64> = HashMap::new();
    let kept = files
        .into_iter()
        .filter(|(_, file)| {
            if !matches!(text(file, "status"), "new" | "nowAmongLargest" | "grew") {
                return true;
            }
            let path = text(file, "path").to_lowercase();
            // The deepest folder containing the file takes it.
            match containers.iter().filter(|(_, p)| path.starts_with(p.as_str())).max_by_key(|(_, p)| p.len()) {
                Some((i, _)) => {
                    *counts.entry(*i).or_default() += 1;
                    false
                }
                None => true,
            }
        })
        .collect();
    for (i, n) in counts {
        if let Some(obj) = folders[i].1.as_object_mut() {
            obj.insert("largeFilesInside".into(), json!(n));
        }
    }
    kept
}

/// Drops a folder when one of its subfolders accounts for at least 90% of its change in the
/// same direction (`C:\Users` shrank because `C:\Users\Me` did), so one change is told once.
fn drop_explained_parents(folders: Vec<(i64, Value)>) -> Vec<(i64, Value)> {
    let changes: Vec<(String, i64)> = folders
        .iter()
        .filter_map(|(_, f)| Some((text(f, "path").to_lowercase(), num(f, "changeBytes")?)))
        .collect();
    folders
        .into_iter()
        .filter(|(_, f)| {
            let Some(change) = num(f, "changeBytes") else { return true };
            let prefix = folder_prefix(text(f, "path"));
            !changes
                .iter()
                .any(|(p, c)| p.starts_with(&prefix) && c.signum() == change.signum() && c.abs() * 10 >= change.abs() * 9)
        })
        .collect()
}

fn storage(before: &Value, after: &Value, ctx: &DiffContext) -> Value {
    let mut notes: Vec<String> = Vec::new();

    let free_space = match (drive_of(before), drive_of(after)) {
        (Some(b), Some(a)) => {
            let (fb, fa) = (num(b, "freeCapacity").unwrap_or(0), num(a, "freeCapacity").unwrap_or(0));
            json!({
                "beforeBytes": fb,
                "afterBytes": fa,
                "changeBytes": fa - fb,
                "totalBytes": num(a, "totalCapacity"),
                "usedPercentBefore": b.get("usagePercentage"),
                "usedPercentAfter": a.get("usagePercentage"),
                "effect": effect(fa - fb, MIN_STORAGE_CHANGE, false),
            })
        }
        _ => Value::Null,
    };

    // Space by category. Only cache and temporary files are better when smaller.
    let categories_of = |scan: &Value| -> HashMap<String, (String, i64)> {
        arr(scan, "distribution")
            .iter()
            .map(|c| (text(c, "category").to_string(), (text(c, "label").to_string(), num(c, "bytes").unwrap_or(0))))
            .collect()
    };
    let (cb, ca) = (categories_of(before), categories_of(after));
    let mut categories = Vec::new();
    for key in cb.keys().chain(ca.keys()).collect::<BTreeSet<_>>() {
        let b = cb.get(key).map_or(0, |x| x.1);
        let a = ca.get(key).map_or(0, |x| x.1);
        let change = a - b;
        if change.abs() < MIN_STORAGE_CHANGE {
            continue;
        }
        let label = ca.get(key).or_else(|| cb.get(key)).map(|x| x.0.clone()).unwrap_or_else(|| key.clone());
        let lower_is_better = matches!(key.as_str(), "CACHE" | "TEMPORARY");
        categories.push((
            change.abs(),
            json!({
                "category": label,
                "beforeBytes": b,
                "afterBytes": a,
                "changeBytes": change,
                "effect": if lower_is_better { effect(change, MIN_STORAGE_CHANGE, true) } else { "neutral" },
            }),
        ));
    }

    // Folders: the largest-folders list plus the drive's top level.
    let top_level = |scan: &Value| -> Vec<Value> {
        scan.get("initialDirectory").map(|d| arr(d, "items").to_vec()).unwrap_or_default()
    };
    let (tb, ta) = (top_level(before), top_level(after));
    let folders_before = sizes_by_path(&[arr(before, "largestFolders"), tb.as_slice()], true);
    let folders_after = sizes_by_path(&[arr(after, "largestFolders"), ta.as_slice()], true);
    let folders = path_changes(&folders_before, &folders_after, ctx);

    let files_before = sizes_by_path(&[arr(before, "largestFiles")], false);
    let files_after = sizes_by_path(&[arr(after, "largestFiles")], false);
    let mut folders = folders;
    let files = fold_files_into_folders(path_changes(&files_before, &files_after, ctx), &mut folders);
    let folders = drop_explained_parents(folders);

    // Reclaimable space ASAO found (caches, temporary files, old downloads, large files).
    let insights_of = |scan: &Value| -> HashMap<String, (String, i64)> {
        arr(scan, "insights")
            .iter()
            .filter(|i| text(i, "insightType") != "storage_critically_full")
            .map(|i| (text(i, "insightType").to_string(), (text(i, "title").to_string(), num(i, "size").unwrap_or(0))))
            .collect()
    };
    let (ib, ia) = (insights_of(before), insights_of(after));
    let mut reclaimable = Vec::new();
    for key in ib.keys().chain(ia.keys()).collect::<BTreeSet<_>>() {
        let b = ib.get(key).map_or(0, |x| x.1);
        let a = ia.get(key).map_or(0, |x| x.1);
        if (a - b).abs() < MIN_STORAGE_CHANGE {
            continue;
        }
        let title = ia.get(key).or_else(|| ib.get(key)).map(|x| x.0.clone()).unwrap_or_default();
        reclaimable.push(((a - b).abs(), size_metric(&title, b, a, true, MIN_STORAGE_CHANGE)));
    }

    let (mb, ma) = (text(before, "scanMethod"), text(after, "scanMethod"));
    if !mb.is_empty() && !ma.is_empty() && mb != ma {
        notes.push(format!(
            "The two scans read the drive in different ways ({} then {}), so small size differences can be measurement differences.",
            mb, ma
        ));
    }
    notes.push(
        "Only folders and files big enough to be among the largest on the drive are tracked one by one; totals cover everything."
            .into(),
    );

    json!({
        "drive": text(after, "selectedDrive"),
        "freeSpace": free_space,
        "categories": listed(categories, ctx.max_listed),
        "folders": listed(folders, ctx.max_listed),
        "largeFiles": listed(files, ctx.max_listed),
        "reclaimable": listed(reclaimable, ctx.max_listed),
        "notes": notes,
    })
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

fn guid_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"(?i)\{?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\}?")
}

fn sid_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"(?i)(^|[-_ ])s-1-5-\d+(-\d+)*")
}

fn version_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"\d+([._-]\d+){2,}")
}

fn hash_suffix_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"(?i)_[0-9a-f]{16,}")
}

/// Per-user services get a new hex suffix per sign-in session: `cbdhsvc_14965b` -> `cbdhsvc`.
fn strip_session_suffix(s: &str) -> &str {
    if let Some(pos) = s.rfind('_') {
        let tail = &s[pos + 1..];
        if (4..=8).contains(&tail.len())
            && tail.chars().all(|c| c.is_ascii_hexdigit())
            && tail.chars().any(|c| c.is_ascii_digit())
        {
            return &s[..pos];
        }
    }
    s
}

/// Identity of a startup entry that survives renames Windows makes on its own.
pub fn startup_key(item: &Value) -> String {
    let id = text(item, "id").to_lowercase();
    let id = if text(item, "source") == "windows-service" { strip_session_suffix(&id).to_string() } else { id };
    let s = guid_re().replace_all(&id, "-");
    let s = sid_re().replace_all(&s, "-");
    let s = version_re().replace_all(&s, "-");
    let tokens: Vec<&str> = s
        .split(|c: char| c == '-' || c == '_' || c == '.' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        // Per-profile hashes (MicrosoftEdgeAutoLaunch_75373676D4CC…).
        .filter(|t| !(t.len() >= 16 && t.chars().all(|c| c.is_ascii_hexdigit())))
        // Install timestamps.
        .filter(|t| !(t.len() >= 9 && t.chars().all(|c| c.is_ascii_digit())))
        .collect();
    tokens.join("-")
}

/// The entry's name without session suffixes, GUIDs and hashes.
fn clean_name(item: &Value) -> String {
    let name = text(item, "name");
    let name = if text(item, "source") == "windows-service" { strip_session_suffix(name) } else { name };
    let name = guid_re().replace_all(name, "");
    let name = hash_suffix_re().replace_all(&name, "");
    let name = name.trim_matches(|c: char| c == '_' || c == '-' || c.is_whitespace());
    if name.is_empty() {
        text(item, "name").to_string()
    } else {
        name.to_string()
    }
}

fn is_run_once(item: &Value) -> bool {
    // Run-once entries delete themselves after one run, so they come and go by design.
    text(item, "source").starts_with("registry-run-once")
}

fn is_service(item: &Value) -> bool {
    text(item, "source") == "windows-service"
}

fn impact_rank(item: &Value) -> i64 {
    match text(item, "impact") {
        "high" => 2,
        "medium" => 1,
        _ => 0,
    }
}

fn startup_index(items: &[Value]) -> HashMap<String, &Value> {
    let mut map = HashMap::new();
    for item in items.iter().filter(|i| !is_run_once(i)) {
        let key = startup_key(item);
        if map.contains_key(&key) {
            // Two entries normalise alike: keep them apart by their exact ids.
            map.insert(format!("id:{}", text(item, "id")), item);
        } else {
            map.insert(key, item);
        }
    }
    map
}

fn startup_entry(item: &Value, name: String, effect: &str) -> Value {
    json!({
        "name": name,
        "type": text(item, "startupGroup"),
        "publisher": opt_text(item, "publisher"),
        "enabled": flag(item, "isEnabled"),
        "impact": opt_text(item, "impact"),
        "recommendation": opt_text(item, "recommendation"),
        "effect": effect,
    })
}

/// Ordering weight: programs and tasks before services, heavier first.
fn startup_weight(item: &Value) -> i64 {
    (if is_service(item) { 0 } else { 10 }) + impact_rank(item) * 2 + i64::from(flag(item, "isEnabled"))
}

struct StartupTotals {
    entries: i64,
    enabled_apps: i64,
    enabled_services: i64,
    high_impact_enabled: i64,
    recommended_to_disable: i64,
}

fn startup_totals(items: &[Value]) -> StartupTotals {
    let considered: Vec<&Value> = items.iter().filter(|i| !is_run_once(i)).collect();
    let enabled: Vec<&&Value> = considered.iter().filter(|i| flag(i, "isEnabled")).collect();
    StartupTotals {
        entries: considered.len() as i64,
        enabled_apps: enabled.iter().filter(|i| !is_service(i)).count() as i64,
        enabled_services: enabled.iter().filter(|i| is_service(i)).count() as i64,
        high_impact_enabled: enabled.iter().filter(|i| text(i, "impact") == "high").count() as i64,
        recommended_to_disable: enabled.iter().filter(|i| text(i, "recommendation") == "disable").count() as i64,
    }
}

fn startup(before: &Value, after: &Value, ctx: &DiffContext) -> Value {
    let (items_before, items_after) = (before.as_array().map(Vec::as_slice).unwrap_or(&[]), after.as_array().map(Vec::as_slice).unwrap_or(&[]));
    let (b, a) = (startup_index(items_before), startup_index(items_after));

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut turned_off = Vec::new();
    let mut turned_on = Vec::new();
    let mut impact_changed = Vec::new();

    for (key, item) in &a {
        match b.get(key) {
            None => {
                let heavy = flag(item, "isEnabled") && impact_rank(item) >= 1 && !is_service(item);
                added.push((startup_weight(item), startup_entry(item, clean_name(item), if heavy { "worse" } else { "neutral" })));
            }
            Some(old) => {
                // Windows sometimes fails to resolve a service's display name; keep the readable one.
                let (new_name, old_name) = (clean_name(item), clean_name(old));
                let name = if !new_name.contains(' ') && old_name.contains(' ') { old_name } else { new_name };
                let (was, now) = (flag(old, "isEnabled"), flag(item, "isEnabled"));
                if was && !now {
                    turned_off.push((startup_weight(old), startup_entry(item, name, "better")));
                } else if !was && now {
                    let heavy = impact_rank(item) >= 1 && !is_service(item);
                    turned_on.push((startup_weight(item), startup_entry(item, name, if heavy { "worse" } else { "neutral" })));
                } else if now && impact_rank(item) != impact_rank(old) {
                    let change = impact_rank(item) - impact_rank(old);
                    impact_changed.push((
                        startup_weight(item),
                        json!({
                            "name": name,
                            "type": text(item, "startupGroup"),
                            "impactBefore": text(old, "impact"),
                            "impactAfter": text(item, "impact"),
                            "effect": effect(change, 1, true),
                        }),
                    ));
                }
            }
        }
    }
    for (key, item) in &b {
        if !a.contains_key(key) {
            let heavy = flag(item, "isEnabled") && impact_rank(item) >= 1 && !is_service(item);
            removed.push((startup_weight(item), startup_entry(item, clean_name(item), if heavy { "better" } else { "neutral" })));
        }
    }

    let (tb, ta) = (startup_totals(items_before), startup_totals(items_after));
    json!({
        "totals": [
            metric("Programs and tasks that start with Windows (enabled)", tb.enabled_apps, ta.enabled_apps, true, 1),
            metric("High-impact entries enabled", tb.high_impact_enabled, ta.high_impact_enabled, true, 1),
            metric("Enabled entries ASAO recommends disabling", tb.recommended_to_disable, ta.recommended_to_disable, true, 1),
            json!({ "metric": "Windows services set to start automatically", "before": tb.enabled_services, "after": ta.enabled_services, "effect": "neutral" }),
            json!({ "metric": "All startup entries", "before": tb.entries, "after": ta.entries, "effect": "neutral" }),
        ],
        "added": listed(added, ctx.max_listed),
        "removed": listed(removed, ctx.max_listed),
        "turnedOff": listed(turned_off, ctx.max_listed),
        "turnedOn": listed(turned_on, ctx.max_listed),
        "impactChanged": listed(impact_changed, ctx.max_listed),
        "notes": [
            "Entries Windows renames on its own (per-sign-in service suffixes, version numbers, GUIDs) are matched as the same entry, and one-time RunOnce entries are ignored."
        ],
    })
}

// ---------------------------------------------------------------------------
// Unused apps
// ---------------------------------------------------------------------------

fn apps(before: &Value, after: &Value, ctx: &DiffContext) -> Value {
    let index = |scan: &Value| -> HashMap<String, Value> {
        arr(scan, "apps").iter().map(|a| (text(a, "id").to_string(), a.clone())).collect()
    };
    let (b, a) = (index(before), index(after));

    let mut newly_unused = Vec::new();
    let mut no_longer_unused = Vec::new();
    let mut size_changed = Vec::new();

    for (id, app) in &a {
        let size = num(app, "sizeBytes").unwrap_or(0);
        match b.get(id) {
            None => {
                let installed_since = num(app, "installedMs").map_or(false, |t| t >= ctx.baseline_at);
                newly_unused.push((
                    size,
                    json!({
                        "name": text(app, "name"),
                        "publisher": opt_text(app, "publisher"),
                        "sizeBytes": num(app, "sizeBytes"),
                        "lastUsedAt": num(app, "lastUsedMs"),
                        "status": if installed_since { "installedSinceThen" } else { "becameUnused" },
                        "effect": if installed_since { "neutral" } else { "worse" },
                    }),
                ));
            }
            Some(old) => {
                let old_size = num(old, "sizeBytes").unwrap_or(0);
                let change = size - old_size;
                if old_size > 0 && size > 0 && change.abs() >= MIN_APP_CHANGE {
                    size_changed.push((
                        change.abs(),
                        json!({
                            "name": text(app, "name"),
                            "beforeBytes": old_size,
                            "afterBytes": size,
                            "changeBytes": change,
                            "effect": effect(change, MIN_APP_CHANGE, true),
                        }),
                    ));
                }
            }
        }
    }
    for (id, app) in &b {
        if a.contains_key(id) {
            continue;
        }
        let dir = text(app, "installDir");
        // Store apps move to a new versioned folder on every update, so a missing folder
        // there does not prove an uninstall.
        let store_dir = dir.to_lowercase().contains("\\windowsapps\\");
        let status = if dir.is_empty() || store_dir {
            "noLongerListed"
        } else if (ctx.path_exists)(dir) {
            "usedAgain"
        } else {
            "uninstalled"
        };
        no_longer_unused.push((
            num(app, "sizeBytes").unwrap_or(0),
            json!({
                "name": text(app, "name"),
                "sizeBytes": num(app, "sizeBytes"),
                "status": status,
                "effect": if status == "uninstalled" { "better" } else { "neutral" },
            }),
        ));
    }

    let total = |m: &HashMap<String, Value>| m.values().map(|v| num(v, "sizeBytes").unwrap_or(0)).sum::<i64>();
    json!({
        "totals": [
            metric("Unused apps", b.len() as i64, a.len() as i64, true, 1),
            size_metric("Space taken by unused apps", total(&b), total(&a), true, MIN_APP_CHANGE),
        ],
        "newlyUnused": listed(newly_unused, ctx.max_listed),
        "noLongerUnused": listed(no_longer_unused, ctx.max_listed),
        "sizeChanged": listed(size_changed, ctx.max_listed),
        "notes": [
            "noLongerUnused: 'uninstalled' means the install folder is gone; 'usedAgain' means it is still installed and was opened; 'noLongerListed' means ASAO cannot tell which."
        ],
    })
}

// ---------------------------------------------------------------------------
// Leftovers
// ---------------------------------------------------------------------------

fn leftover_folders(scan: &Value) -> HashMap<String, (Value, String)> {
    let mut map = HashMap::new();
    for group in arr(scan, "groups") {
        let app = text(group, "appName").to_string();
        for folder in arr(group, "folders") {
            let path = text(folder, "path");
            if !path.is_empty() {
                map.insert(path.to_lowercase(), (folder.clone(), app.clone()));
            }
        }
    }
    map
}

fn leftovers(before: &Value, after: &Value, ctx: &DiffContext) -> Value {
    let (b, a) = (leftover_folders(before), leftover_folders(after));
    let mut new = Vec::new();
    let mut gone = Vec::new();

    for (key, (folder, app)) in &a {
        if b.contains_key(key) {
            continue;
        }
        new.push((
            num(folder, "sizeBytes").unwrap_or(0),
            json!({
                "path": text(folder, "path"),
                "app": app,
                "confidence": opt_text(folder, "confidence"),
                "sizeBytes": num(folder, "sizeBytes"),
                "effect": "worse",
            }),
        ));
    }
    for (key, (folder, app)) in &b {
        if a.contains_key(key) {
            continue;
        }
        let path = text(folder, "path");
        let cleaned = !(ctx.path_exists)(path);
        gone.push((
            num(folder, "sizeBytes").unwrap_or(0),
            json!({
                "path": path,
                "app": app,
                "sizeBytes": num(folder, "sizeBytes"),
                // Still there but no longer flagged: the app was reinstalled, or the folder was ignored.
                "status": if cleaned { "cleaned" } else { "noLongerFlagged" },
                "effect": if cleaned { "better" } else { "neutral" },
            }),
        ));
    }

    // Folder sizes are measured in the background after a scan; a run whose sizing never
    // finished has none, and comparing it would look like everything was cleaned.
    let sized = |m: &HashMap<String, (Value, String)>| m.values().filter_map(|(f, _)| num(f, "sizeBytes")).collect::<Vec<_>>();
    let (sb, sa) = (sized(&b), sized(&a));
    let high = |m: &HashMap<String, (Value, String)>| m.values().filter(|(f, _)| text(f, "confidence") == "high").count() as i64;
    let empty = |scan: &Value| arr(scan, "emptyFolders").len() as i64;
    let mut totals = vec![
        metric("Leftover folders", b.len() as i64, a.len() as i64, true, 1),
        metric("High-confidence leftovers", high(&b), high(&a), true, 1),
        metric("Empty leftover folders", empty(before), empty(after), true, 1),
    ];
    let mut notes = Vec::new();
    let fully_sized = |s: &[i64], m: &HashMap<String, (Value, String)>| m.is_empty() || !s.is_empty();
    if fully_sized(&sb, &b) && fully_sized(&sa, &a) {
        totals.push(size_metric("Space taken by leftovers", sb.iter().sum(), sa.iter().sum(), true, 50 * MB));
    } else {
        notes.push("Folder sizes were not measured in one of the two scans, so the total size is not compared.");
    }
    json!({
        "totals": totals,
        "newLeftovers": listed(new, ctx.max_listed),
        "goneLeftovers": listed(gone, ctx.max_listed),
        "notes": notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(exists: &'a dyn Fn(&str) -> bool) -> DiffContext<'a> {
        DiffContext { path_exists: exists, baseline_at: 1_000, max_listed: 15 }
    }

    fn svc(id: &str, name: &str, service: &str) -> Value {
        json!({ "id": id, "name": name, "source": "windows-service", "serviceName": service,
                "startupGroup": "Windows Services", "isEnabled": true, "impact": "low" })
    }

    #[test]
    fn startup_keys_survive_windows_renames() {
        let pairs = [
            (svc("svc-cbdhsvc_14965b", "Clipboard User Service_14965b", "cbdhsvc_14965b"), svc("svc-cbdhsvc_e9596", "cbdhsvc_e9596", "cbdhsvc_e9596")),
            (
                svc("svc-googleupdaterservice157-0-8089-0", "Google Updater Service (GoogleUpdaterService157.0.8089.0)", ""),
                svc("svc-googleupdaterservice159-0-8140-0", "Google Updater Service (GoogleUpdaterService159.0.8140.0)", ""),
            ),
            (
                json!({ "id": "reg-run-user-microsoftedgeautolaunch_75373676d4cc074635fa14d668ba7963", "source": "registry-run-user" }),
                json!({ "id": "reg-run-user-microsoftedgeautolaunch_0a1b2c3d4e5f60718293a4b5c6d7e8f9", "source": "registry-run-user" }),
            ),
            (
                json!({ "id": "task--onedrive-startup-task-s-1-5-21-1607726218-1545704613-1990789908-1001", "source": "scheduled-task" }),
                json!({ "id": "task--onedrive-startup-task-s-1-5-21-1607726218-1545704613-1990789908-1001", "source": "scheduled-task" }),
            ),
            (
                json!({ "id": "task-googleupdatertasksystem157-0-8089-0-3f2504e0-4f89-11d3-9a0c-0305e82c3301", "source": "scheduled-task" }),
                json!({ "id": "task-googleupdatertasksystem159-0-8140-0-9b2e1c44-1a2b-4c3d-8e9f-0123456789ab", "source": "scheduled-task" }),
            ),
        ];
        for (old, new) in &pairs {
            assert_eq!(startup_key(old), startup_key(new), "{} vs {}", old["id"], new["id"]);
        }
    }

    #[test]
    fn startup_keys_keep_different_entries_apart() {
        let a = svc("svc-bits", "Background Intelligent Transfer Service", "BITS");
        let b = svc("svc-everything", "Everything", "Everything");
        let c = json!({ "id": "task-microsoft-office-office-automatic-updates-2-0", "source": "scheduled-task" });
        let d = json!({ "id": "task-microsoft-office-office-feature-updates-logon", "source": "scheduled-task" });
        let keys: BTreeSet<String> = [&a, &b, &c, &d].iter().map(|v| startup_key(v)).collect();
        assert_eq!(keys.len(), 4);
        // A regular name with a short word after an underscore is not a session suffix.
        assert_eq!(strip_session_suffix("svc-my_service"), "svc-my_service");
    }

    #[test]
    fn startup_diff_reports_only_real_changes() {
        let heavy = json!({ "id": "reg-run-user-o-connect", "name": "O+Connect", "source": "registry-run-user",
                                "startupGroup": "Registry Startup", "isEnabled": true, "impact": "high" });
        let before = json!([
            svc("svc-cbdhsvc_14965b", "Clipboard User Service_14965b", "cbdhsvc_14965b"),
            { "id": "reg-runonce-machine-msedge_cleanup_-f3017226-fe2a-4295-8bdf-00c3a9a7e4c5", "source": "registry-run-once-machine", "isEnabled": true },
            { "id": "reg-run-user-steam", "name": "Steam", "source": "registry-run-user", "startupGroup": "Registry Startup", "isEnabled": true, "impact": "medium" },
        ]);
        let after = json!([
            svc("svc-cbdhsvc_e9596", "cbdhsvc_e9596", "cbdhsvc_e9596"),
            { "id": "reg-run-user-steam", "name": "Steam", "source": "registry-run-user", "startupGroup": "Registry Startup", "isEnabled": false, "impact": "medium" },
            heavy,
        ]);
        let exists = |_: &str| true;
        let d = diff(ScanKind::Startup, &before, &after, &ctx(&exists));
        assert_eq!(d["added"].as_array().unwrap().len(), 1);
        assert_eq!(d["added"][0]["name"], "O+Connect");
        assert_eq!(d["added"][0]["effect"], "worse");
        assert!(d["removed"].as_array().unwrap().is_empty());
        assert_eq!(d["turnedOff"][0]["name"], "Steam");
        assert_eq!(d["turnedOff"][0]["effect"], "better");
        assert!(d["verdict"]["betterChanges"].as_u64().unwrap() >= 1);
    }

    fn storage_scan(free: i64, cache: i64, folders: Value, files: Value) -> Value {
        json!({
            "selectedDrive": "C:",
            "drives": [{ "drive": "C:", "totalCapacity": 500 * 1024 * MB, "freeCapacity": free, "usagePercentage": 80.0 }],
            "distribution": [
                { "category": "CACHE", "label": "Cache", "bytes": cache },
                { "category": "USER", "label": "User", "bytes": 40 * 1024 * MB },
            ],
            "insights": [{ "insightType": "application_caches", "title": "Application cache", "size": cache }],
            "largestFolders": folders,
            "largestFiles": files,
            "scanMethod": "mft",
        })
    }

    #[test]
    fn storage_diff_tracks_space_and_paths() {
        let gb = 1024 * MB;
        let before = storage_scan(
            50 * gb,
            20 * gb,
            json!([{ "path": "C:\\Users", "isDir": true, "size": 100 * gb }, { "path": "C:\\Old", "isDir": true, "size": 5 * gb }]),
            json!([{ "path": "C:\\big.iso", "size": 4 * gb }, { "path": "C:\\keep.vhdx", "size": 3 * gb }]),
        );
        let after = storage_scan(
            60 * gb,
            12 * gb,
            json!([{ "path": "C:\\Users", "isDir": true, "size": 98 * gb }, { "path": "C:\\Games", "isDir": true, "size": 6 * gb, "createdMs": 5_000 }]),
            json!([{ "path": "C:\\keep.vhdx", "size": 3 * gb }]),
        );
        let exists = |p: &str| p != "C:\\Old" && p != "C:\\big.iso";
        let d = diff(ScanKind::Storage, &before, &after, &ctx(&exists));
        assert_eq!(d["freeSpace"]["changeBytes"], 10 * gb);
        assert_eq!(d["freeSpace"]["effect"], "better");
        assert_eq!(d["categories"][0]["category"], "Cache");
        assert_eq!(d["categories"][0]["effect"], "better");
        let folders = d["folders"].as_array().unwrap();
        let status = |p: &str| folders.iter().find(|f| f["path"] == p).map(|f| f["status"].clone());
        assert_eq!(status("C:\\Old"), Some(json!("deleted")));
        assert_eq!(status("C:\\Games"), Some(json!("new")));
        assert_eq!(status("C:\\Users"), Some(json!("shrank")));
        assert_eq!(d["largeFiles"][0]["status"], "deleted");
        assert_eq!(d["largeFiles"].as_array().unwrap().len(), 1, "unchanged files are not reported");
        assert_eq!(d["reclaimable"][0]["effect"], "better");
        assert_eq!(d["verdict"]["worseChanges"], 0);
    }

    #[test]
    fn storage_diff_tells_each_change_once() {
        let gb = 1024 * MB;
        let before = storage_scan(
            50 * gb,
            20 * gb,
            json!([
                { "path": "C:\\Users", "isDir": true, "size": 100 * gb },
                { "path": "C:\\Users\\Me", "isDir": true, "size": 90 * gb },
                { "path": "C:\\Program Files", "isDir": true, "size": 40 * gb },
            ]),
            json!([]),
        );
        let after = storage_scan(
            40 * gb,
            20 * gb,
            json!([
                { "path": "C:\\Users", "isDir": true, "size": 83 * gb },
                { "path": "C:\\Users\\Me", "isDir": true, "size": 73 * gb },
                { "path": "C:\\Program Files", "isDir": true, "size": 101 * gb },
                { "path": "C:\\Program Files\\EA Games", "isDir": true, "size": 60 * gb, "createdMs": 5_000 },
            ]),
            json!([
                { "path": "C:\\Program Files\\EA Games\\FC\\cas_01.cas", "size": gb },
                { "path": "C:\\Program Files\\EA Games\\FC\\cas_02.cas", "size": gb },
                { "path": "C:\\Users\\Me\\Videos\\clip.mp4", "size": 2 * gb, "createdMs": 5_000 },
            ]),
        );
        let exists = |_: &str| true;
        let d = diff(ScanKind::Storage, &before, &after, &ctx(&exists));
        let folders: Vec<&str> = d["folders"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert!(folders.contains(&"C:\\Users\\Me"));
        assert!(!folders.contains(&"C:\\Users"), "explained by C:\\Users\\Me: {:?}", folders);
        let ea = d["folders"].as_array().unwrap().iter().find(|f| f["path"] == "C:\\Program Files\\EA Games").unwrap();
        assert_eq!(ea["largeFilesInside"], 2);
        let files: Vec<&str> = d["largeFiles"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(files, vec!["C:\\Users\\Me\\Videos\\clip.mp4"], "C:\\Users\\Me shrank, so it does not absorb new files");
    }

    #[test]
    fn leftover_sizes_are_compared_only_when_both_scans_have_them() {
        let before = json!({ "groups": [{ "appName": "A", "folders": [{ "path": "C:\\A", "sizeBytes": 3 * 1024 * MB }] }] });
        let after = json!({ "groups": [{ "appName": "A", "folders": [{ "path": "C:\\A" }] }] });
        let exists = |_: &str| true;
        let d = diff(ScanKind::Leftover, &before, &after, &ctx(&exists));
        assert!(d["totals"].as_array().unwrap().iter().all(|t| t.get("changeBytes").is_none()));
        assert_eq!(d["verdict"]["betterChanges"], 0);
        assert_eq!(d["notes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn apps_diff_tells_uninstalled_from_used_again() {
        let gb = 1024 * MB;
        let before = json!({ "apps": [
            { "id": "a", "name": "Spotify", "installDir": "C:\\Spotify", "sizeBytes": gb },
            { "id": "b", "name": "Wingspan", "installDir": "D:\\Games\\Wingspan", "sizeBytes": 2 * gb },
            { "id": "c", "name": "Store app", "installDir": "C:\\Program Files\\WindowsApps\\X_1.0", "sizeBytes": gb },
            { "id": "d", "name": "Office", "installDir": "C:\\Office", "sizeBytes": 3 * gb },
        ]});
        let after = json!({ "apps": [
            { "id": "d", "name": "Office", "installDir": "C:\\Office", "sizeBytes": 2 * gb },
            { "id": "e", "name": "EA FC", "installDir": "C:\\EA", "sizeBytes": 50 * gb, "installedMs": 5_000 },
        ]});
        let exists = |p: &str| p == "D:\\Games\\Wingspan" || p == "C:\\Office";
        let d = diff(ScanKind::UnusedApps, &before, &after, &ctx(&exists));
        let gone = d["noLongerUnused"].as_array().unwrap();
        let status = |n: &str| gone.iter().find(|a| a["name"] == n).map(|a| a["status"].clone()).unwrap();
        assert_eq!(status("Spotify"), "uninstalled");
        assert_eq!(status("Wingspan"), "usedAgain");
        assert_eq!(status("Store app"), "noLongerListed");
        assert_eq!(d["newlyUnused"][0]["status"], "installedSinceThen");
        assert_eq!(d["sizeChanged"][0]["effect"], "better");
    }

    #[test]
    fn leftovers_diff_reports_new_and_cleaned() {
        let group = |app: &str, paths: &[&str]| json!({ "appName": app, "folders": paths.iter().map(|p| json!({ "path": p, "sizeBytes": 10 * MB, "confidence": "high" })).collect::<Vec<_>>() });
        let before = json!({ "groups": [group("EA", &["C:\\EADesktop"]), group("Docker", &["C:\\Program Files\\Docker"])] });
        let after = json!({ "groups": [group("Docker", &["c:\\program files\\docker"]), group("Zoom", &["C:\\Zoom"])] });
        let exists = |_: &str| false;
        let d = diff(ScanKind::Leftover, &before, &after, &ctx(&exists));
        assert_eq!(d["newLeftovers"][0]["app"], "Zoom");
        assert_eq!(d["goneLeftovers"][0]["status"], "cleaned");
        assert_eq!(d["goneLeftovers"].as_array().unwrap().len(), 1, "paths match case-insensitively");
    }

    #[test]
    fn long_lists_are_capped() {
        let items: Vec<(i64, Value)> = (0..20).map(|i| (i, json!(i))).collect();
        let v = listed(items, 5);
        let a = v.as_array().unwrap();
        assert_eq!(a.len(), 6);
        assert_eq!(a[0], json!(19));
        assert_eq!(a[5], json!("… 15 more not shown"));
    }
}
