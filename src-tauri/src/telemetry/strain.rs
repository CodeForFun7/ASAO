//! System Strain on the Telemetry page.
//!
//! The score itself is the one ASAO already computes for the companion widget and Cal, in
//! `analyzer::process_analyzer`:
//!
//! ```text
//! strain = 0.40 * CPU% + 0.35 * RAM% + 0.10 * GPU% + 0.15 * background load%     (1..100)
//! ```
//!
//! This module does not change that formula. It explains it and adds context:
//!
//! * **Breakdown.** Each term's points and share of the score.
//! * **Classification.** Healthy below 35, Moderate below 58, High below 82, Critical above,
//!   judged on the 10-second average so one busy second does not change the label. 58 and 82 are
//!   the existing "warning" and "critical" thresholds of the analyzer.
//! * **Context pressures.** Disk, network and thermal pressure on a 0..100 scale, shown next to the
//!   score but not added to it, so the widget and Cal keep reading the same number.
//! * **Bottleneck.** The resource with the highest pressure over the last 30 seconds, when it is
//!   high enough to limit performance. One foreground workload that explains the load while
//!   everything else is calm is marked as an expected workload, not as a problem.
//!
//! Pressure curves are piecewise linear: at the listed reading the pressure has the listed value.

use std::collections::VecDeque;

use crate::analyzer::resource_analyzer::strain as w;
use crate::analyzer::SystemMetrics;

use super::model::*;

/// Seconds of readings used to judge pressure (sustained load, not one busy second).
const PRESSURE_WINDOW: usize = 30;
/// Seconds of score readings used for the classification.
const SCORE_WINDOW: usize = 10;
/// Pressure from which a resource counts as a bottleneck.
const BOTTLENECK_PRESSURE: f32 = 55.0;

// -- Curves ------------------------------------------------------------------------------------

pub fn piecewise(x: f32, points: &[(f32, f32)]) -> f32 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    if !x.is_finite() || x <= first.0 {
        return first.1;
    }
    if x >= last.0 {
        return last.1;
    }
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if x <= x1 {
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
        }
    }
    last.1
}

const CPU_CURVE: &[(f32, f32)] =
    &[(0.0, 0.0), (15.0, 5.0), (35.0, 20.0), (55.0, 42.0), (75.0, 70.0), (90.0, 92.0), (100.0, 100.0)];
const MEMORY_USED_CURVE: &[(f32, f32)] =
    &[(0.0, 0.0), (50.0, 0.0), (65.0, 15.0), (80.0, 45.0), (90.0, 75.0), (97.0, 100.0)];
const COMMIT_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (60.0, 0.0), (80.0, 45.0), (95.0, 100.0)];
const PAGING_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (50.0, 5.0), (200.0, 40.0), (800.0, 80.0), (2000.0, 100.0)];
const GPU_CURVE: &[(f32, f32)] =
    &[(0.0, 0.0), (30.0, 10.0), (60.0, 35.0), (80.0, 65.0), (95.0, 95.0), (100.0, 100.0)];
const VRAM_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (50.0, 10.0), (75.0, 40.0), (90.0, 75.0), (98.0, 100.0)];
const DISK_ACTIVE_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (20.0, 10.0), (50.0, 35.0), (80.0, 70.0), (100.0, 95.0)];
const DISK_LATENCY_CURVE: &[(f32, f32)] =
    &[(0.0, 0.0), (5.0, 10.0), (15.0, 35.0), (30.0, 60.0), (60.0, 85.0), (120.0, 100.0)];
const DISK_QUEUE_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (1.0, 20.0), (2.0, 50.0), (4.0, 100.0)];
const LINK_CURVE: &[(f32, f32)] = &[(0.0, 0.0), (50.0, 0.0), (70.0, 25.0), (85.0, 55.0), (95.0, 85.0), (100.0, 100.0)];

pub fn cpu_pressure(sustained: f32, p90: f32) -> f32 {
    (piecewise(sustained, CPU_CURVE) * 0.7 + piecewise(p90, CPU_CURVE) * 0.3).clamp(0.0, 100.0)
}

/// Memory pressure from how little physical memory is left, how close committed memory is to its
/// limit and how often pages are read back from disk. Missing inputs are left out and the weights
/// of the others are scaled up.
pub fn memory_pressure_score(used_percent: f32, commit_percent: Option<f32>, pages_input_per_sec: Option<f32>) -> f32 {
    let mut weights = 0.65;
    let mut total = piecewise(used_percent, MEMORY_USED_CURVE) * 0.65;
    if let Some(c) = commit_percent {
        total += piecewise(c, COMMIT_CURVE) * 0.20;
        weights += 0.20;
    }
    if let Some(p) = pages_input_per_sec {
        total += piecewise(p, PAGING_CURVE) * 0.15;
        weights += 0.15;
    }
    (total / weights).clamp(0.0, 100.0)
}

pub fn gpu_pressure(util: f32, vram_percent: Option<f32>) -> f32 {
    let u = piecewise(util, GPU_CURVE);
    match vram_percent {
        Some(v) => (u * 0.7 + piecewise(v, VRAM_CURVE) * 0.3).clamp(0.0, 100.0),
        None => u.clamp(0.0, 100.0),
    }
}

/// Latency and queue length of an idle disk are noise, so they count only while it is busy.
pub fn disk_pressure(active: f32, latency_ms: f32, queue: f32) -> f32 {
    let busy = active >= 5.0;
    let mut total = piecewise(active, DISK_ACTIVE_CURVE) * 0.4;
    let mut weights = 0.4;
    if busy {
        total += piecewise(latency_ms, DISK_LATENCY_CURVE) * 0.4 + piecewise(queue, DISK_QUEUE_CURVE) * 0.2;
        weights += 0.6;
    }
    (total / weights).clamp(0.0, 100.0)
}

fn thermal_pressure(celsius: f32, warn: f32, critical: f32) -> f32 {
    piecewise(
        celsius,
        &[(warn - 30.0, 0.0), (warn - 10.0, 15.0), (warn, 45.0), (critical, 80.0), (critical + 10.0, 100.0)],
    )
    .clamp(0.0, 100.0)
}

pub fn pressure_level(score: f32) -> &'static str {
    if score >= 75.0 {
        "critical"
    } else if score >= 55.0 {
        "high"
    } else if score >= 30.0 {
        "moderate"
    } else {
        "low"
    }
}

pub fn classify(score: f32) -> &'static str {
    if score >= w::CRITICAL_SCORE {
        "critical"
    } else if score >= w::HIGH_SCORE {
        "high"
    } else if score >= w::MODERATE_SCORE {
        "moderate"
    } else {
        "healthy"
    }
}

/// The four terms of the strain formula for the given readings.
pub fn components(m: &SystemMetrics) -> Vec<StrainComponent> {
    let gpu = m.gpu_usage_percent.unwrap_or(0.0);
    let terms = [
        ("cpu", "CPU load", w::CPU_WEIGHT, m.cpu_usage_percent),
        ("memory", "Memory use", w::MEMORY_WEIGHT, m.memory_usage_percent),
        ("gpu", "GPU load", w::GPU_WEIGHT, gpu),
        ("background", "Background processes", w::BACKGROUND_WEIGHT, m.background_load_percent),
    ];
    let total: f32 = terms.iter().map(|t| t.2 * t.3).sum();
    terms
        .iter()
        .map(|(id, label, weight, value)| {
            let contribution = weight * value;
            StrainComponent {
                id: id.to_string(),
                label: label.to_string(),
                weight: *weight,
                value_percent: *value,
                contribution,
                share_percent: if total > 0.0 { contribution / total * 100.0 } else { 0.0 },
            }
        })
        .collect()
}

// -- Analyzer ----------------------------------------------------------------------------------

pub struct StrainInputs<'a> {
    pub metrics: &'a SystemMetrics,
    pub cpu: &'a CpuTelemetry,
    pub memory: &'a MemoryTelemetry,
    pub gpu: &'a GpuTelemetry,
    pub disk: &'a DiskTelemetry,
    pub network: &'a NetworkTelemetry,
    pub thermal: &'a ThermalTelemetry,
    pub processes: &'a ProcessDistribution,
    /// True when the process using the most GPU is the program the user is working in.
    pub top_gpu_is_foreground: bool,
}

#[derive(Default)]
pub struct StrainAnalyzer {
    cpu: VecDeque<f32>,
    memory: VecDeque<f32>,
    commit: VecDeque<f32>,
    paging: VecDeque<f32>,
    gpu: VecDeque<f32>,
    vram: VecDeque<f32>,
    disk_active: VecDeque<f32>,
    disk_latency: VecDeque<f32>,
    disk_queue: VecDeque<f32>,
    link: VecDeque<f32>,
    score: VecDeque<f32>,
    elevated_seconds: u64,
    streak_seconds: u64,
    last_ts: Option<u64>,
}

fn push(window: &mut VecDeque<f32>, value: f32, size: usize) {
    window.push_back(value);
    while window.len() > size {
        window.pop_front();
    }
}

fn mean(window: &VecDeque<f32>) -> f32 {
    if window.is_empty() {
        0.0
    } else {
        window.iter().sum::<f32>() / window.len() as f32
    }
}

fn percentile90(window: &VecDeque<f32>) -> f32 {
    if window.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f32> = window.iter().copied().collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    sorted[((sorted.len() - 1) as f32 * 0.9).round() as usize]
}

impl StrainAnalyzer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seconds of the session at or above the High class, and how long the current run is.
    pub fn elevated(&self) -> (u64, u64) {
        (self.elevated_seconds, self.streak_seconds)
    }

    pub fn update(&mut self, ts_ms: u64, input: &StrainInputs) -> StrainTelemetry {
        let m = input.metrics;
        let score = m.system_strain_percent;

        push(&mut self.cpu, m.cpu_usage_percent, PRESSURE_WINDOW);
        push(&mut self.memory, m.memory_usage_percent, PRESSURE_WINDOW);
        push(&mut self.commit, input.memory.commit_percent.unwrap_or(0.0), PRESSURE_WINDOW);
        push(&mut self.paging, input.memory.detail.pages_input_per_sec.unwrap_or(0.0) as f32, PRESSURE_WINDOW);
        push(&mut self.gpu, m.gpu_usage_percent.unwrap_or(0.0), PRESSURE_WINDOW);
        let primary_gpu = input.gpu.primary.and_then(|i| input.gpu.adapters.get(i));
        // Dedicated video memory only means something on a card with its own memory.
        let vram_percent = primary_gpu.and_then(|a| match (a.vram_used_bytes, a.vram_total_bytes) {
            (Some(used), Some(total)) if total >= 1 << 30 => Some(used as f32 / total as f32 * 100.0),
            _ => None,
        });
        push(&mut self.vram, vram_percent.unwrap_or(0.0), PRESSURE_WINDOW);
        let disk = input.disk.total.as_ref();
        push(&mut self.disk_active, disk.map(|d| d.active_percent as f32).unwrap_or(0.0), PRESSURE_WINDOW);
        push(&mut self.disk_latency, disk.map(|d| d.response_ms as f32).unwrap_or(0.0), PRESSURE_WINDOW);
        push(&mut self.disk_queue, disk.map(|d| d.queue_length as f32).unwrap_or(0.0), PRESSURE_WINDOW);
        push(&mut self.link, input.network.link_utilization_percent.unwrap_or(0.0), PRESSURE_WINDOW);
        push(&mut self.score, score, SCORE_WINDOW);

        // Elapsed time between samples, so a paused app does not credit time it did not observe.
        let elapsed = self.last_ts.map(|t| (ts_ms.saturating_sub(t) / 1000).clamp(1, 5)).unwrap_or(1);
        self.last_ts = Some(ts_ms);

        let smoothed = mean(&self.score);
        let classification = classify(smoothed);
        if smoothed >= w::HIGH_SCORE {
            self.elevated_seconds += elapsed;
            self.streak_seconds += elapsed;
        } else {
            self.streak_seconds = 0;
        }

        let components = components(m);
        let mut by_contribution: Vec<&StrainComponent> = components.iter().filter(|c| c.contribution > 0.5).collect();
        by_contribution.sort_by(|a, b| b.contribution.total_cmp(&a.contribution));
        let primary_resource = by_contribution.first().map(|c| c.label.clone());
        let secondary_resources: Vec<String> = by_contribution
            .iter()
            .skip(1)
            .filter(|c| c.share_percent >= 15.0)
            .map(|c| c.label.clone())
            .collect();

        // Pressure per resource over the sustained window.
        let cpu_p = cpu_pressure(mean(&self.cpu), percentile90(&self.cpu));
        let mem_p = memory_pressure_score(
            mean(&self.memory),
            input.memory.commit_percent.map(|_| mean(&self.commit)),
            input.memory.detail.pages_input_per_sec.map(|_| mean(&self.paging)),
        );
        let gpu_p = m.gpu_usage_percent.map(|_| gpu_pressure(mean(&self.gpu), vram_percent.map(|_| mean(&self.vram))));
        let disk_p = disk.map(|_| disk_pressure(mean(&self.disk_active), mean(&self.disk_latency), mean(&self.disk_queue)));
        let net_p = input.network.link_utilization_percent.map(|_| piecewise(mean(&self.link), LINK_CURVE));
        let (thermal_p, thermal_detail) = thermal_pressure_of(input.thermal);

        let context = vec![
            ContextPressure {
                id: "disk".into(),
                label: "Disk pressure".into(),
                score: disk_p,
                detail: match disk {
                    Some(_) => format!(
                        "{:.0}% active, {:.1} ms response, queue {:.1}",
                        mean(&self.disk_active),
                        mean(&self.disk_latency),
                        mean(&self.disk_queue)
                    ),
                    None => "Disk counters unavailable".into(),
                },
                in_strain_score: false,
            },
            ContextPressure {
                id: "thermal".into(),
                label: "Thermal pressure".into(),
                score: thermal_p,
                detail: thermal_detail,
                in_strain_score: false,
            },
            ContextPressure {
                id: "network".into(),
                label: "Network saturation".into(),
                score: net_p,
                detail: match input.network.link_utilization_percent {
                    Some(_) => format!("{:.0}% of the link speed in use", mean(&self.link)),
                    None => "Link speed unknown".into(),
                },
                in_strain_score: false,
            },
        ];

        let bottleneck = self.find_bottleneck(input, cpu_p, mem_p, gpu_p, disk_p, net_p, thermal_p, vram_percent);
        let explanation = explain(score, classification, &components, bottleneck.as_ref());

        StrainTelemetry {
            score,
            classification: classification.to_string(),
            components,
            context,
            primary_resource,
            secondary_resources,
            bottleneck,
            elevated_seconds: self.elevated_seconds,
            elevated_streak_seconds: self.streak_seconds,
            explanation,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn find_bottleneck(
        &self,
        input: &StrainInputs,
        cpu_p: f32,
        mem_p: f32,
        gpu_p: Option<f32>,
        disk_p: Option<f32>,
        net_p: Option<f32>,
        thermal_p: Option<f32>,
        vram_percent: Option<f32>,
    ) -> Option<Bottleneck> {
        let mut ranked: Vec<(&str, f32)> = vec![("cpu", cpu_p), ("memory", mem_p)];
        for (id, p) in [("gpu", gpu_p), ("disk", disk_p), ("network", net_p), ("thermal", thermal_p)] {
            if let Some(p) = p {
                ranked.push((id, p));
            }
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (resource, pressure) = *ranked.first()?;
        if pressure < BOTTLENECK_PRESSURE {
            return None;
        }

        let others_calm = |skip: &str| {
            ranked
                .iter()
                .filter(|(id, _)| *id != skip && *id != "network")
                .all(|(_, p)| *p < 40.0)
        };
        let m = input.metrics;
        let top_cpu = input.processes.cpu.first();
        let top_mem = input.processes.memory.first();
        let top_gpu = input.processes.gpu.as_ref().and_then(|g| g.first());

        let (label, expected, summary, evidence, recommendation, severity_cap): (
            &str,
            bool,
            String,
            Vec<String>,
            Option<String>,
            Severity,
        ) = match resource {
            "cpu" => {
                let foreground_share = if m.cpu_usage_percent > 1.0 {
                    m.foreground_load_percent / m.cpu_usage_percent
                } else {
                    0.0
                };
                let expected = m.user_active && foreground_share >= 0.6 && others_calm("cpu");
                let mut ev = vec![format!(
                    "CPU averaged {:.0}% over the last {} s (busiest moments {:.0}%).",
                    mean(&self.cpu),
                    self.cpu.len(),
                    percentile90(&self.cpu)
                )];
                if let Some(p) = top_cpu {
                    ev.push(format!("Highest CPU use: {} at {:.0}%.", p.name, p.value));
                }
                ev.push(format!("{:.0}% of the CPU load comes from the program in the foreground.", foreground_share * 100.0));
                (
                    "CPU",
                    expected,
                    if expected {
                        "The CPU is busy with the program you are using. Nothing else is under pressure, so this is an expected workload.".to_string()
                    } else {
                        "The processor is the busiest resource and is limiting how quickly work finishes.".to_string()
                    },
                    ev,
                    (!expected).then(|| "Open Processes to see what is using the CPU, and close or pause programs you do not need.".to_string()),
                    Severity::Critical,
                )
            }
            "memory" => {
                let mut ev = vec![format!(
                    "{:.0}% of installed memory is in use (averaged over {} s).",
                    mean(&self.memory),
                    self.memory.len()
                )];
                if let Some(c) = input.memory.commit_percent {
                    ev.push(format!("{:.0}% of the commit limit is committed.", c));
                }
                if let Some(p) = top_mem {
                    ev.push(format!("Largest memory user: {} ({}).", p.name, format_bytes(p.value))); 
                }
                (
                    "Memory",
                    false,
                    "Little free memory is left. Windows must shrink caches or use the page file, which slows everything down.".to_string(),
                    ev,
                    Some("Close programs you are not using, or restart the largest memory users. Check Startup for programs that load on sign-in.".to_string()),
                    Severity::Critical,
                )
            }
            "gpu" => {
                let hot = thermal_p.is_some_and(|t| t >= 55.0);
                let vram_tight = vram_percent.is_some_and(|v| v >= 90.0);
                let expected = input.top_gpu_is_foreground && !hot && !vram_tight && others_calm("gpu");
                let mut ev = vec![format!("GPU averaged {:.0}% over the last {} s.", mean(&self.gpu), self.gpu.len())];
                if let Some(v) = vram_percent {
                    ev.push(format!("Video memory is {:.0}% full.", v));
                }
                if let Some(p) = top_gpu {
                    ev.push(format!("Highest GPU use: {} at {:.0}%.", p.name, p.value));
                }
                (
                    "GPU",
                    expected,
                    if expected {
                        "The GPU is working hard for the program you are using, as expected for games and rendering. No other resource is under pressure.".to_string()
                    } else {
                        "The GPU is the busiest resource and may be limiting graphics performance.".to_string()
                    },
                    ev,
                    (!expected).then(|| "Lower graphics settings or close programs that use the GPU in the background.".to_string()),
                    Severity::Warning,
                )
            }
            "disk" => {
                let mut ev = vec![format!(
                    "Disk was {:.0}% active with {:.1} ms average response over the last {} s.",
                    mean(&self.disk_active),
                    mean(&self.disk_latency),
                    self.disk_active.len()
                )];
                ev.push(format!("Average queue length {:.1}.", mean(&self.disk_queue)));
                (
                    "Disk",
                    false,
                    "The disk is saturated or slow to respond, so programs wait on storage.".to_string(),
                    ev,
                    Some("Check Processes for programs with heavy disk activity, and Storage for a nearly full drive.".to_string()),
                    Severity::Warning,
                )
            }
            "network" => (
                "Network",
                true,
                "The network link is close to full. This is usually a large download or upload.".to_string(),
                vec![format!("{:.0}% of the link speed was in use.", mean(&self.link))],
                None,
                Severity::Info,
            ),
            _ => (
                "Thermal",
                false,
                "A temperature sensor is close to its limit. Hot hardware may slow itself down.".to_string(),
                vec![thermal_pressure_of(input.thermal).1],
                Some("Make sure vents are clear and the PC is on a hard surface. Lower the load if the temperature keeps climbing.".to_string()),
                Severity::Critical,
            ),
        };

        let severity = if expected {
            Severity::Info
        } else if pressure >= 80.0 {
            severity_cap
        } else if pressure >= 65.0 && severity_cap != Severity::Info {
            Severity::Warning
        } else {
            Severity::Info
        };

        Some(Bottleneck {
            resource: resource.to_string(),
            label: label.to_string(),
            pressure,
            severity,
            expected_workload: expected,
            summary,
            evidence,
            recommendation,
        })
    }
}

/// Highest thermal pressure over the sensors that measure a known part, and a sentence about it.
/// ACPI zones are skipped: their meaning is defined by the PC's firmware.
fn thermal_pressure_of(thermal: &ThermalTelemetry) -> (Option<f32>, String) {
    let mut best: Option<(f32, String)> = None;
    for s in &thermal.sensors {
        let (Some(c), Some(warn), Some(crit)) = (s.celsius, s.warn_c, s.critical_c) else { continue };
        let p = thermal_pressure(c, warn, crit);
        if best.as_ref().map_or(true, |(bp, _)| p > *bp) {
            best = Some((p, format!("{} is {:.0}\u{00B0}C (warns at {:.0}\u{00B0}C).", s.label, c, warn)));
        }
    }
    match best {
        Some((p, text)) => (Some(p), text),
        None => (None, "No sensor with known limits is available".to_string()),
    }
}

fn format_bytes(bytes: f64) -> String {
    let gb = bytes / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{:.1} GB", gb)
    } else {
        format!("{:.0} MB", bytes / (1024.0 * 1024.0))
    }
}

fn explain(score: f32, class: &str, components: &[StrainComponent], bottleneck: Option<&Bottleneck>) -> String {
    let mut top: Vec<&StrainComponent> = components.iter().collect();
    top.sort_by(|a, b| b.contribution.total_cmp(&a.contribution));
    let lead = match top.first() {
        Some(c) if c.contribution >= 1.0 => format!(
            "{} adds {:.0} of the {:.0} points ({:.0}% reading at weight {:.0}%).",
            c.label,
            c.contribution,
            score,
            c.value_percent,
            c.weight * 100.0
        ),
        _ => format!("Little load on any resource ({:.0} points).", score),
    };
    let tail = match bottleneck {
        Some(b) if b.expected_workload => format!(" {} load is expected for what you are doing.", b.label),
        Some(b) => format!(" Bottleneck: {}.", b.label.to_lowercase()),
        None => " No bottleneck detected.".to_string(),
    };
    let class_text = match class {
        "healthy" => "The system has plenty of headroom.",
        "moderate" => "The system is working but has headroom.",
        "high" => "The system is under heavy load.",
        _ => "The system is close to its limits.",
    };
    format!("{} {}{}", class_text, lead, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_uses_documented_thresholds() {
        assert_eq!(classify(0.0), "healthy");
        assert_eq!(classify(34.9), "healthy");
        assert_eq!(classify(35.0), "moderate");
        assert_eq!(classify(57.9), "moderate");
        assert_eq!(classify(58.0), "high");
        assert_eq!(classify(81.9), "high");
        assert_eq!(classify(82.0), "critical");
    }

    #[test]
    fn curves_interpolate_between_breakpoints() {
        assert_eq!(piecewise(0.0, CPU_CURVE), 0.0);
        assert_eq!(piecewise(100.0, CPU_CURVE), 100.0);
        assert!((piecewise(25.0, CPU_CURVE) - 12.5).abs() < 1e-4);
    }

    #[test]
    fn idle_disk_latency_is_ignored() {
        // A 200 ms reading on a disk that is doing nothing must not count as pressure.
        assert!(disk_pressure(1.0, 200.0, 5.0) < 10.0);
        assert!(disk_pressure(90.0, 100.0, 4.0) > 80.0);
    }

    #[test]
    fn memory_pressure_rises_with_commit_and_paging() {
        let calm = memory_pressure_score(60.0, Some(50.0), Some(10.0));
        let tight = memory_pressure_score(92.0, Some(90.0), Some(900.0));
        assert!(calm < 20.0);
        assert!(tight > 75.0);
    }

    #[test]
    fn components_add_up_to_the_formula() {
        let m = SystemMetrics {
            cpu_usage_percent: 50.0,
            cpu_delta_percent: 0.0,
            memory_usage_percent: 60.0,
            memory_used_bytes: 0,
            memory_total_bytes: 0,
            memory_delta_percent: 0.0,
            gpu_usage_percent: Some(20.0),
            gpu_delta_percent: None,
            disk_bytes_per_sec: 0,
            network_bytes_per_sec: None,
            network_download_bytes_per_sec: None,
            network_upload_bytes_per_sec: None,
            foreground_load_percent: 0.0,
            background_load_percent: 10.0,
            system_strain_percent: 0.0,
            user_active: true,
            foreground_process_name: None,
            total_processes: 0,
            attention_processes: 0,
            protected_processes: 0,
            high_resource_processes: 0,
            system_status: "healthy".into(),
            timestamp_ms: 0,
        };
        let parts = components(&m);
        let sum: f32 = parts.iter().map(|c| c.contribution).sum();
        // 0.40*50 + 0.35*60 + 0.10*20 + 0.15*10 = 44.5
        assert!((sum - 44.5).abs() < 1e-3);
        let shares: f32 = parts.iter().map(|c| c.share_percent).sum();
        assert!((shares - 100.0).abs() < 1e-3);
    }
}
