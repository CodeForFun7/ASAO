//! Event timeline: sustained pressure, temperatures, disk response, network and battery changes.
//!
//! A condition must hold for its configured time before an event is raised, so an isolated spike
//! never produces one. Once raised, an event stays open until the condition has been clear for
//! 10 seconds, then it gets an end time. The same kind of event is not raised again within a
//! minute. Network and battery changes are single readings by nature and fire immediately, and
//! temperature rules can be switched to instant in the thresholds.

use std::collections::HashMap;

use super::model::*;

/// Seconds a condition must stay clear before its event is closed.
const CLEAR_SECS: u64 = 10;
/// Minimum time between two events of the same kind.
const COOLDOWN_MS: u64 = 60_000;
/// A gap this long between readings means the app was paused; timers start over.
const GAP_RESET_MS: u64 = 5_000;

#[derive(Debug, Clone)]
pub enum EventAction {
    Raise(TelemetryEvent),
    End { id: i64, ended_ms: u64 },
}

#[derive(Default)]
struct Sustained {
    since: Option<u64>,
    clear_since: Option<u64>,
    active: Option<i64>,
}

enum Step {
    Nothing,
    /// The condition has held long enough. The caller raises the event and calls `activate`.
    Start,
    End(i64),
}

impl Sustained {
    fn step(&mut self, condition: bool, required_secs: u64, now: u64) -> Step {
        if condition {
            self.clear_since = None;
            let since = *self.since.get_or_insert(now);
            if self.active.is_none() && now.saturating_sub(since) >= required_secs.saturating_sub(1) * 1000 {
                return Step::Start;
            }
            Step::Nothing
        } else {
            self.since = None;
            match self.active {
                Some(id) => {
                    let clear_since = *self.clear_since.get_or_insert(now);
                    if now.saturating_sub(clear_since) >= CLEAR_SECS * 1000 {
                        self.active = None;
                        self.clear_since = None;
                        return Step::End(id);
                    }
                    Step::Nothing
                }
                None => Step::Nothing,
            }
        }
    }

    fn reset_timers(&mut self) {
        self.since = None;
        self.clear_since = None;
    }
}

#[derive(Clone, PartialEq)]
struct AdapterState {
    id: u64,
    name: String,
    kind: String,
}

pub struct EventDetector {
    pub thresholds: EventThresholds,
    rules: HashMap<String, Sustained>,
    last_raise: HashMap<String, u64>,
    next_id: i64,
    session_id: Option<i64>,
    last_tick: Option<u64>,
    last_adapter: Option<Option<AdapterState>>,
    last_ac: Option<bool>,
    last_saver: Option<bool>,
    battery_low_armed: bool,
    battery_critical_armed: bool,
}

impl EventDetector {
    pub fn new(next_id: i64, session_id: Option<i64>, thresholds: EventThresholds) -> Self {
        Self {
            thresholds,
            rules: HashMap::new(),
            last_raise: HashMap::new(),
            next_id,
            session_id,
            last_tick: None,
            last_adapter: None,
            last_ac: None,
            last_saver: None,
            battery_low_armed: true,
            battery_critical_armed: true,
        }
    }

    fn make(&mut self, kind: &str, severity: Severity, metric: &str, title: String, detail: String, now: u64) -> TelemetryEvent {
        self.next_id += 1;
        self.last_raise.insert(kind.to_string(), now);
        TelemetryEvent {
            id: self.next_id,
            kind: kind.to_string(),
            severity,
            metric: metric.to_string(),
            title,
            detail,
            timestamp_ms: now,
            ended_ms: None,
            session_id: self.session_id,
        }
    }

    fn cooled_down(&self, kind: &str, now: u64) -> bool {
        self.last_raise.get(kind).map_or(true, |t| now.saturating_sub(*t) >= COOLDOWN_MS)
    }

    /// Runs one sustained rule. `describe` is only called when an event is raised and returns the
    /// severity, title and detail.
    #[allow(clippy::too_many_arguments)]
    fn sustained_rule(
        &mut self,
        out: &mut Vec<EventAction>,
        kind: &str,
        metric: &str,
        condition: bool,
        required_secs: u64,
        now: u64,
        describe: impl FnOnce() -> (Severity, String, String),
    ) {
        let step = self.rules.entry(kind.to_string()).or_default().step(condition, required_secs, now);
        match step {
            Step::Nothing => {}
            Step::End(id) => out.push(EventAction::End { id, ended_ms: now }),
            Step::Start => {
                if !self.cooled_down(kind, now) {
                    return;
                }
                let (severity, title, detail) = describe();
                let event = self.make(kind, severity, metric, title, detail, now);
                if let Some(rule) = self.rules.get_mut(kind) {
                    rule.active = Some(event.id);
                }
                out.push(EventAction::Raise(event));
            }
        }
    }

    fn instant(&mut self, out: &mut Vec<EventAction>, kind: &str, severity: Severity, metric: &str, title: String, detail: String, now: u64) {
        let event = self.make(kind, severity, metric, title, detail, now);
        out.push(EventAction::Raise(event));
    }

    pub fn evaluate(&mut self, s: &TelemetrySnapshot) -> Vec<EventAction> {
        let now = s.timestamp_ms;
        let mut out = Vec::new();

        if self.last_tick.map_or(false, |t| now.saturating_sub(t) > GAP_RESET_MS) {
            for rule in self.rules.values_mut() {
                rule.reset_timers();
            }
        }
        self.last_tick = Some(now);

        let t = self.thresholds.clone();
        let temp_secs = if t.instant_thresholds { 1 } else { 10 };
        let top = |list: &[ProcessShare], unit: &str| -> String {
            let items: Vec<String> = list
                .iter()
                .take(3)
                .map(|p| format!("{} {:.0}{}", p.name, p.value, unit))
                .collect();
            if items.is_empty() {
                String::new()
            } else {
                format!("Highest: {}.", items.join(", "))
            }
        };

        // CPU
        let cpu_high = s.cpu.usage >= t.cpu_percent;
        let cpu_detail = format!(
            "CPU use was {:.0}% or more for {} seconds. {}",
            t.cpu_percent,
            t.cpu_seconds,
            top(&s.processes.cpu, "%")
        );
        let cpu_usage = s.cpu.usage;
        self.sustained_rule(&mut out, "cpu-sustained", "cpu.usage", cpu_high, t.cpu_seconds as u64, now, || {
            (
                if cpu_usage >= 98.0 { Severity::Critical } else { Severity::Warning },
                format!("CPU stayed above {:.0}% for {} s", t.cpu_percent, t.cpu_seconds),
                cpu_detail,
            )
        });

        // Memory
        let commit = s.memory.commit_percent.unwrap_or(0.0);
        let mem_high = s.memory.usage_percent >= t.memory_percent || commit >= 95.0;
        let mem_detail = format!(
            "Memory use is {:.0}% and {:.0}% of the commit limit is committed. {}",
            s.memory.usage_percent,
            commit,
            top(
                &s.processes
                    .memory
                    .iter()
                    .map(|p| ProcessShare { value: p.value / (1024.0 * 1024.0), ..p.clone() })
                    .collect::<Vec<_>>(),
                " MB"
            )
        );
        let mem_usage = s.memory.usage_percent;
        self.sustained_rule(&mut out, "memory-pressure", "mem.usage", mem_high, t.memory_seconds as u64, now, || {
            (
                if mem_usage >= 95.0 || commit >= 98.0 { Severity::Critical } else { Severity::Warning },
                "Memory pressure became high".to_string(),
                mem_detail,
            )
        });

        // GPU load. High use alone is normal for games and rendering, so this is informational.
        let primary = s.gpu.primary.and_then(|i| s.gpu.adapters.get(i));
        let gpu_high = s.gpu.usage.map_or(false, |u| u >= t.gpu_percent);
        let gpu_detail = format!(
            "GPU use was {:.0}% or more for {} seconds. This is normal during games, video work and rendering. {}",
            t.gpu_percent,
            t.gpu_seconds,
            s.processes.gpu.as_ref().map(|g| top(g, "%")).unwrap_or_default()
        );
        self.sustained_rule(&mut out, "gpu-sustained", "gpu.usage", gpu_high, t.gpu_seconds as u64, now, || {
            (Severity::Info, format!("GPU stayed above {:.0}% for {} s", t.gpu_percent, t.gpu_seconds), gpu_detail)
        });

        // GPU temperature
        let gpu_temp = primary.and_then(|g| g.temperature_c);
        let gpu_hot = gpu_temp.map_or(false, |c| c >= t.gpu_temp_c);
        self.sustained_rule(&mut out, "gpu-temperature", "gpu.temp", gpu_hot, temp_secs, now, || {
            let c = gpu_temp.unwrap_or(0.0);
            (
                if c >= t.gpu_temp_c + 5.0 { Severity::Critical } else { Severity::Warning },
                format!("GPU temperature crossed {:.0}\u{00B0}C", t.gpu_temp_c),
                format!(
                    "The GPU reads {:.0}\u{00B0}C ({}).",
                    c,
                    primary.and_then(|g| g.sensor_source.clone()).unwrap_or_else(|| "driver sensor".into())
                ),
            )
        });

        // CPU temperature, only from a sensor that really measures the CPU
        let cpu_temp = s.cpu.temperature_c;
        let cpu_hot = cpu_temp.map_or(false, |c| c >= t.cpu_temp_c);
        self.sustained_rule(&mut out, "cpu-temperature", "cpu.temp", cpu_hot, temp_secs, now, || {
            let c = cpu_temp.unwrap_or(0.0);
            (
                Severity::Critical,
                format!("CPU temperature crossed {:.0}\u{00B0}C", t.cpu_temp_c),
                format!("The CPU sensor reads {:.0}\u{00B0}C ({}).", c, s.cpu.temperature_source.clone().unwrap_or_default()),
            )
        });

        // Drive temperature
        let hottest_drive = s
            .disk
            .disks
            .iter()
            .filter_map(|d| d.temperature_c.map(|c| (d.info.model.clone(), c)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let drive_hot = hottest_drive.as_ref().map_or(false, |(_, c)| *c >= t.drive_temp_c);
        self.sustained_rule(&mut out, "drive-temperature", "temp.storage", drive_hot, if t.instant_thresholds { 1 } else { 30 }, now, || {
            let (model, c) = hottest_drive.clone().unwrap_or_default();
            (
                Severity::Warning,
                format!("Drive temperature crossed {:.0}\u{00B0}C", t.drive_temp_c),
                format!("{} reads {:.0}\u{00B0}C. Sustained heat shortens drive life and can slow transfers.", model, c),
            )
        });

        // Disk response time, only while the disk is actually working
        let disk_slow = s
            .disk
            .total
            .as_ref()
            .map_or(false, |d| d.response_ms >= t.disk_response_ms as f64 && d.active_percent >= 10.0);
        let disk_detail = s.disk.total.as_ref().map(|d| {
            format!(
                "Average response was {:.0} ms with the disk {:.0}% active and a queue of {:.1}.",
                d.response_ms, d.active_percent, d.queue_length
            )
        });
        self.sustained_rule(&mut out, "disk-response", "disk.response", disk_slow, t.disk_seconds as u64, now, || {
            let critical = s.disk.total.as_ref().map_or(false, |d| d.response_ms >= 200.0);
            (
                if critical { Severity::Critical } else { Severity::Warning },
                format!("Disk response time stayed above {:.0} ms", t.disk_response_ms),
                disk_detail.unwrap_or_default(),
            )
        });

        // System Strain
        let strain_critical = s.strain.classification == "critical";
        let strain_detail = s.strain.explanation.clone();
        self.sustained_rule(&mut out, "strain-critical", "strain.score", strain_critical, t.strain_critical_seconds as u64, now, || {
            (Severity::Critical, "System strain entered a critical state".to_string(), strain_detail)
        });

        // Bottleneck, only when it is real pressure and not an expected workload
        let bottleneck = s
            .strain
            .bottleneck
            .as_ref()
            .filter(|b| !b.expected_workload && b.pressure >= 70.0)
            .cloned();
        let active_resource = bottleneck.as_ref().map(|b| b.resource.clone());
        // Memory and temperatures have their own rules, so a second event for them would repeat it.
        for resource in ["cpu", "gpu", "disk"] {
            let is_this = active_resource.as_deref() == Some(resource);
            let kind = format!("bottleneck-{}", resource);
            let info = bottleneck.clone().filter(|_| is_this);
            self.sustained_rule(&mut out, &kind, &format!("bottleneck.{}", resource), is_this, 20, now, || {
                let b = info.unwrap_or_else(|| s.strain.bottleneck.clone().unwrap());
                (
                    if b.severity == Severity::Info { Severity::Warning } else { b.severity },
                    format!("{} is the bottleneck", b.label),
                    format!("{} {}", b.summary, b.evidence.join(" ")),
                )
            });
        }

        // Thermal throttling, only with evidence
        let gpu_throttled = s.gpu.adapters.iter().any(|g| g.thermal_throttling == Some(true));
        self.sustained_rule(&mut out, "gpu-throttling", "gpu.clock", gpu_throttled, 5, now, || {
            (
                Severity::Warning,
                "GPU thermal throttling".to_string(),
                "The graphics driver reports it is lowering clocks because of temperature.".to_string(),
            )
        });
        let cpu_throttled = match (cpu_temp, s.cpu.frequency_mhz, s.cpu.base_mhz) {
            (Some(c), Some(f), Some(base)) => c >= t.cpu_temp_c - 10.0 && s.cpu.usage >= 60.0 && f < base * 0.85,
            _ => false,
        };
        self.sustained_rule(&mut out, "cpu-throttling", "cpu.clock", cpu_throttled, 20, now, || {
            (
                Severity::Warning,
                "CPU may be thermally throttled".to_string(),
                format!(
                    "Under {:.0}% load the CPU runs at {:.0} MHz, below its {:.0} MHz base clock, while the CPU sensor reads {:.0}\u{00B0}C.",
                    s.cpu.usage,
                    s.cpu.frequency_mhz.unwrap_or(0.0),
                    s.cpu.base_mhz.unwrap_or(0.0),
                    cpu_temp.unwrap_or(0.0)
                ),
            )
        });

        // Network change
        let adapter = s.network.active_adapter.as_ref().filter(|a| a.connected).map(|a| AdapterState {
            id: a.id,
            name: a.name.clone(),
            kind: a.kind.clone(),
        });
        match self.last_adapter.clone() {
            None => {}
            Some(previous) if previous == adapter => {}
            Some(previous) => {
                let (severity, title, detail) = match (&previous, &adapter) {
                    (Some(p), None) => (
                        Severity::Warning,
                        "Network disconnected".to_string(),
                        format!("{} ({}) lost its connection and no other adapter is connected.", p.name, p.kind),
                    ),
                    (None, Some(a)) => (Severity::Info, "Network connected".to_string(), format!("{} ({}) is connected.", a.name, a.kind)),
                    (Some(p), Some(a)) => (
                        Severity::Info,
                        "Active network changed".to_string(),
                        format!("Traffic moved from {} ({}) to {} ({}).", p.name, p.kind, a.name, a.kind),
                    ),
                    (None, None) => (Severity::Info, String::new(), String::new()),
                };
                if !title.is_empty() {
                    self.instant(&mut out, "network-change", severity, "net.down", title, detail, now);
                }
            }
        }
        self.last_adapter = Some(adapter);

        // Battery
        if s.battery.has_battery {
            if let Some(ac) = s.battery.ac_online {
                if self.last_ac.is_some_and(|prev| prev != ac) {
                    let (title, detail) = if ac {
                        ("Power adapter connected", "The PC is running on mains power.")
                    } else {
                        ("Running on battery", "The power adapter was disconnected.")
                    };
                    self.instant(&mut out, "battery-power-source", Severity::Info, "battery.percent", title.to_string(), detail.to_string(), now);
                }
                self.last_ac = Some(ac);
            }
            if self.last_saver.is_some_and(|prev| prev != s.battery.battery_saver) {
                let title = if s.battery.battery_saver { "Battery saver turned on" } else { "Battery saver turned off" };
                self.instant(&mut out, "battery-saver", Severity::Info, "battery.percent", title.to_string(), "Windows changes background activity and brightness in battery saver.".to_string(), now);
            }
            self.last_saver = Some(s.battery.battery_saver);

            if let Some(pct) = s.battery.percent {
                let discharging = s.battery.ac_online == Some(false);
                if discharging && pct <= t.battery_low_percent && self.battery_low_armed {
                    self.battery_low_armed = false;
                    self.instant(&mut out, "battery-low", Severity::Warning, "battery.percent", format!("Battery low ({}%)", pct), "Windows reduces performance and may dim the display to save power.".to_string(), now);
                }
                if discharging && pct <= 10 && self.battery_critical_armed {
                    self.battery_critical_armed = false;
                    self.instant(&mut out, "battery-critical", Severity::Critical, "battery.percent", format!("Battery critically low ({}%)", pct), "The PC will hibernate or shut down soon unless it is plugged in.".to_string(), now);
                }
                if !discharging || pct > t.battery_low_percent.saturating_add(5) {
                    self.battery_low_armed = true;
                }
                if !discharging || pct > 15 {
                    self.battery_critical_armed = true;
                }
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_spike_never_raises_an_event() {
        let mut state = Sustained::default();
        assert!(matches!(state.step(true, 30, 0), Step::Nothing));
        assert!(matches!(state.step(false, 30, 1_000), Step::Nothing));
        // Restarting the timer: 29 s of load is not 30 s.
        assert!(matches!(state.step(true, 30, 2_000), Step::Nothing));
        assert!(matches!(state.step(true, 30, 30_000), Step::Nothing));
    }

    #[test]
    fn sustained_condition_raises_once_then_closes_after_it_clears() {
        let mut state = Sustained::default();
        let mut raised = 0;
        for s in 0..=30u64 {
            if matches!(state.step(true, 30, s * 1000), Step::Start) {
                raised += 1;
                state.active = Some(1);
            }
        }
        assert_eq!(raised, 1);
        // Clear for 9 s: still open. Clear for 10 s: closed.
        assert!(matches!(state.step(false, 30, 40_000), Step::Nothing));
        assert!(matches!(state.step(false, 30, 49_000), Step::Nothing));
        assert!(matches!(state.step(false, 30, 50_000), Step::End(1)));
        assert!(state.active.is_none());
    }

    #[test]
    fn brief_dips_do_not_close_an_open_event() {
        let mut state = Sustained::default();
        state.active = Some(5);
        assert!(matches!(state.step(false, 30, 0), Step::Nothing));
        assert!(matches!(state.step(true, 30, 3_000), Step::Nothing));
        assert!(matches!(state.step(false, 30, 4_000), Step::Nothing));
        assert!(matches!(state.step(false, 30, 13_000), Step::Nothing));
    }
}
