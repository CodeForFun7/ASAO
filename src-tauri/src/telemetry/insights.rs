//! Plain-language explanations and recommendations built from current telemetry.
//!
//! Every statement here is written from the readings in the snapshot, and each rule names the
//! numbers it used. Nothing is generated when the supporting readings are missing.

use super::model::*;

pub fn build(s: &TelemetrySnapshot, recent_events: &[TelemetryEvent]) -> Vec<Insight> {
    let mut out: Vec<Insight> = Vec::new();

    // System strain and its bottleneck
    if let Some(b) = &s.strain.bottleneck {
        if b.expected_workload {
            out.push(Insight {
                id: format!("workload-{}", b.resource),
                severity: Severity::Info,
                resource: b.resource.clone(),
                title: format!("{} is busy with what you are doing", b.label),
                explanation: format!("{} {}", b.summary, b.evidence.join(" ")),
                recommendation: None,
                action_route: None,
            });
        } else {
            out.push(Insight {
                id: format!("bottleneck-{}", b.resource),
                severity: b.severity,
                resource: b.resource.clone(),
                title: format!("{} is the current bottleneck", b.label),
                explanation: format!("{} {}", b.summary, b.evidence.join(" ")),
                recommendation: b.recommendation.clone(),
                action_route: Some("processes".into()),
            });
        }
    }

    // Memory
    let commit = s.memory.commit_percent;
    if s.memory.usage_percent >= 85.0 || commit.is_some_and(|c| c >= 85.0) {
        let page = s
            .memory
            .page_file_percent
            .map(|p| format!(" The page file is {:.0}% used.", p))
            .unwrap_or_default();
        out.push(Insight {
            id: "memory-tight".into(),
            severity: if s.memory.usage_percent >= 95.0 { Severity::Critical } else { Severity::Warning },
            resource: "memory".into(),
            title: "Memory is nearly full".into(),
            explanation: format!(
                "{:.0}% of installed memory is in use{}.{}",
                s.memory.usage_percent,
                commit.map(|c| format!(" and {:.0}% of the commit limit is committed", c)).unwrap_or_default(),
                page
            ),
            recommendation: Some("Close programs you are not using. Programs that start with Windows can be turned off in Startup.".into()),
            action_route: Some("startup".into()),
        });
    }

    // Disk
    if let Some(d) = &s.disk.total {
        if d.active_percent >= 80.0 && d.response_ms >= 30.0 {
            out.push(Insight {
                id: "disk-slow".into(),
                severity: Severity::Warning,
                resource: "disk".into(),
                title: "The disk is busy and slow to respond".into(),
                explanation: format!(
                    "The disk is {:.0}% active and each transfer takes {:.0} ms on average. Programs that need storage wait in a queue of {:.1}.",
                    d.active_percent, d.response_ms, d.queue_length
                ),
                recommendation: Some("Check which programs are reading or writing a lot, and leave enough free space on the system drive.".into()),
                action_route: Some("processes".into()),
            });
        }
    }
    for disk in &s.disk.disks {
        if let Some(c) = disk.temperature_c {
            if c >= 70.0 {
                out.push(Insight {
                    id: format!("drive-hot-{}", disk.info.number),
                    severity: Severity::Warning,
                    resource: "thermal".into(),
                    title: format!("{} is running hot", disk.info.model),
                    explanation: format!("The drive reads {:.0}\u{00B0}C. NVMe drives slow themselves down when they overheat.", c),
                    recommendation: Some("Improve airflow around the drive and avoid long sustained transfers on a hot PC.".into()),
                    action_route: None,
                });
            }
        }
        let fullest = disk
            .partitions
            .iter()
            .filter(|p| p.total_bytes > 0)
            .map(|p| (p, p.used_bytes as f64 / p.total_bytes as f64 * 100.0))
            .filter(|(_, pct)| *pct >= 90.0)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((p, pct)) = fullest {
            out.push(Insight {
                id: format!("volume-full-{}", p.drive),
                severity: if pct >= 95.0 { Severity::Warning } else { Severity::Info },
                resource: "disk".into(),
                title: format!("Drive {} is {:.0}% full", p.drive, pct),
                explanation: format!(
                    "Only {:.1} GB is free on {}. Windows and programs need free space for updates, temporary files and the page file.",
                    p.free_bytes as f64 / 1_073_741_824.0,
                    p.drive
                ),
                recommendation: Some("Open Storage to find large files, leftovers and unused apps.".into()),
                action_route: Some("storage".into()),
            });
        }
    }

    // Thermals
    for g in &s.gpu.adapters {
        if g.thermal_throttling == Some(true) {
            out.push(Insight {
                id: "gpu-throttling".into(),
                severity: Severity::Warning,
                resource: "thermal".into(),
                title: "The GPU is lowering its clocks because of heat".into(),
                explanation: format!(
                    "The graphics driver reports thermal slowdown{}.",
                    g.temperature_c.map(|c| format!(" at {:.0}\u{00B0}C", c)).unwrap_or_default()
                ),
                recommendation: Some("Clean dust from vents and fans, and raise the fan curve or lower graphics settings.".into()),
                action_route: None,
            });
        }
    }

    // Battery
    if s.battery.has_battery {
        if let Some(health) = s.battery.health_percent {
            if health < 80 {
                out.push(Insight {
                    id: "battery-wear".into(),
                    severity: if health < 60 { Severity::Warning } else { Severity::Info },
                    resource: "battery".into(),
                    title: format!("The battery holds {}% of its original charge", health),
                    explanation: format!(
                        "The battery now charges to {} mWh of its {} mWh design capacity ({}% wear).",
                        s.battery.full_charge_mwh.unwrap_or(0),
                        s.battery.design_mwh.unwrap_or(0),
                        100 - health
                    ),
                    recommendation: Some("Runtime on battery is shorter than when new. Replacement is worth considering if it no longer lasts long enough.".into()),
                    action_route: None,
                });
            }
        }
        if let (Some(rate), Some(pct)) = (s.battery.rate_watts, s.battery.percent) {
            if rate < -25.0 && pct < 50 && s.battery.ac_online == Some(false) {
                out.push(Insight {
                    id: "battery-drain".into(),
                    severity: Severity::Info,
                    resource: "battery".into(),
                    title: "The battery is draining quickly".into(),
                    explanation: format!(
                        "The PC draws {:.0} W from the battery while the CPU is at {:.0}% and the GPU at {:.0}%.",
                        -rate,
                        s.cpu.usage,
                        s.gpu.usage.unwrap_or(0.0)
                    ),
                    recommendation: Some("Close heavy programs or turn on battery saver to extend runtime.".into()),
                    action_route: Some("processes".into()),
                });
            }
        }
    }

    // Background load
    let cpu_bg = s.strain.components.iter().find(|c| c.id == "background");
    if let Some(bg) = cpu_bg {
        if bg.value_percent >= 25.0 {
            out.push(Insight {
                id: "background-load".into(),
                severity: Severity::Info,
                resource: "cpu".into(),
                title: "Background programs are adding load".into(),
                explanation: format!(
                    "Programs you are not working in account for a background load of {:.0}%, which adds {:.0} points to the strain score.",
                    bg.value_percent, bg.contribution
                ),
                recommendation: Some("Review the programs marked for attention in Processes, and turn off ones that start with Windows.".into()),
                action_route: Some("processes".into()),
            });
        }
    }

    // Repeated events in the last hour
    let hour_ago = s.timestamp_ms.saturating_sub(3_600_000);
    let mut counts: HashMap<&str, (usize, &str)> = HashMap::new();
    for e in recent_events.iter().filter(|e| e.timestamp_ms >= hour_ago && e.severity != Severity::Info) {
        counts.entry(e.kind.as_str()).and_modify(|c| c.0 += 1).or_insert((1, e.title.as_str()));
    }
    for (kind, (n, title)) in counts {
        if n >= 3 {
            out.push(Insight {
                id: format!("repeat-{}", kind),
                severity: Severity::Warning,
                resource: "system".into(),
                title: format!("Repeated: {}", title),
                explanation: format!("This happened {} times in the last hour, so it is a pattern and not a one-off.", n),
                recommendation: Some("Look at the event timeline to see what was running each time.".into()),
                action_route: None,
            });
        }
    }

    if out.is_empty() {
        out.push(Insight {
            id: "all-clear".into(),
            severity: Severity::Info,
            resource: "system".into(),
            title: "Nothing needs attention".into(),
            explanation: s.strain.explanation.clone(),
            recommendation: None,
            action_route: None,
        });
    }
    out.sort_by(|a, b| severity_rank(b.severity).cmp(&severity_rank(a.severity)));
    out
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Critical => 2,
        Severity::Warning => 1,
        Severity::Info => 0,
    }
}

use std::collections::HashMap;
