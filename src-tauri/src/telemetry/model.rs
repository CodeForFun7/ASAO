//! Data model shared by the telemetry engine, the Tauri commands and the Telemetry page.
//! Everything is serialised as camelCase JSON. Anything a PC may not support is an `Option`, and
//! the page shows `None` as "N/A" or "Unsupported". Nothing here is estimated.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::collector::battery::BatteryStatus;
use crate::collector::disk::{DiskActivity, PhysicalDiskInfo};
use crate::collector::memory::MemoryDetail;
use crate::collector::network::AdapterInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

// -- CPU --------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuTelemetry {
    pub name: Option<String>,
    pub logical_processors: u32,
    /// Overall utilisation 0..100 (the same reading the widget and the Strain Index use).
    pub usage: f32,
    pub per_core: Vec<f32>,
    pub frequency_mhz: Option<f32>,
    pub base_mhz: Option<f32>,
    pub max_mhz: Option<f32>,
    /// Package power in watts, `None` when the CPU exposes no energy meter.
    pub power_w: Option<f32>,
    /// Temperature of a sensor that really measures the CPU. `None` when Windows exposes none.
    pub temperature_c: Option<f32>,
    pub temperature_source: Option<String>,
    pub user_percent: f32,
    pub kernel_percent: f32,
    pub interrupt_percent: f32,
}

// -- Memory -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTelemetry {
    #[serde(flatten)]
    pub detail: MemoryDetail,
    /// Used share of installed memory, 0..100.
    pub usage_percent: f32,
    pub commit_percent: Option<f32>,
    pub page_file_percent: Option<f32>,
    pub pressure: Pressure,
}

/// A 0..100 pressure score with a plain-language level.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pressure {
    pub score: f32,
    /// "low", "moderate", "high" or "critical".
    pub level: String,
    pub reason: String,
}

// -- GPU --------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuAdapterTelemetry {
    pub name: String,
    pub vendor: String,
    pub usage_percent: Option<f32>,
    pub usage_3d_percent: Option<f32>,
    pub usage_compute_percent: Option<f32>,
    pub usage_copy_percent: Option<f32>,
    pub usage_video_percent: Option<f32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub shared_used_bytes: Option<u64>,
    pub shared_total_bytes: Option<u64>,
    pub temperature_c: Option<f32>,
    /// Windows and vendor tools used here do not expose a hotspot reading, so this stays `None`.
    pub hotspot_c: Option<f32>,
    pub core_clock_mhz: Option<f32>,
    pub memory_clock_mhz: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_percent: Option<f32>,
    pub fan_rpm: Option<f32>,
    pub thermal_throttling: Option<bool>,
    pub sensor_source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    /// System-wide 3D utilisation, the same reading the widget and the Strain Index use.
    pub usage: Option<f32>,
    /// Adapter the headline numbers describe (index into `adapters`).
    pub primary: Option<usize>,
    pub adapters: Vec<GpuAdapterTelemetry>,
}

// -- Disk -------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionTelemetry {
    pub drive: String,
    pub label: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    #[serde(flatten)]
    pub info: PhysicalDiskInfo,
    pub activity: Option<DiskActivity>,
    pub partitions: Vec<PartitionTelemetry>,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub temperature_c: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskTelemetry {
    /// Activity across all disks. `None` when the performance counters are unavailable.
    pub total: Option<DiskActivity>,
    pub disks: Vec<DiskEntry>,
    /// Volumes without a physical disk (network drives, optical drives, virtual disks).
    pub other_volumes: Vec<PartitionTelemetry>,
}

// -- Network ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkTelemetry {
    /// Bytes per second over the physical adapters. `None` when they cannot be read.
    pub download_bytes_per_sec: Option<u64>,
    pub upload_bytes_per_sec: Option<u64>,
    pub active_adapter: Option<AdapterInfo>,
    pub adapters: Vec<AdapterInfo>,
    /// Received and sent since ASAO started, over the physical adapters.
    pub session_downloaded_bytes: u64,
    pub session_uploaded_bytes: u64,
    /// Share of the link speed in use by the busier direction, 0..100.
    pub link_utilization_percent: Option<f32>,
}

// -- Thermal ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorTelemetry {
    /// Stable id, also the history key (`temp.<id>`).
    pub id: String,
    pub label: String,
    /// "cpu", "gpu", "storage" or "acpi-zone".
    pub kind: String,
    /// Where the number comes from.
    pub source: String,
    /// What the sensor does and does not measure.
    pub note: Option<String>,
    pub celsius: Option<f32>,
    /// Warning and critical temperatures that apply to this sensor, if known.
    pub warn_c: Option<f32>,
    pub critical_c: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalTelemetry {
    pub sensors: Vec<SensorTelemetry>,
    /// Why a kind of sensor is missing, e.g. "Windows exposes no CPU package temperature".
    pub unavailable: Vec<UnavailableSensor>,
    /// Fan speeds. Windows has no unprivileged interface for them, so this list is empty.
    pub fans: Vec<FanTelemetry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnavailableSensor {
    pub kind: String,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanTelemetry {
    pub label: String,
    pub rpm: Option<f32>,
    pub percent: Option<f32>,
}

// -- Strain -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrainComponent {
    pub id: String,
    pub label: String,
    /// Weight of this term in the System Strain formula (the weights add up to 1).
    pub weight: f32,
    /// Reading of the resource, 0..100.
    pub value_percent: f32,
    /// Points this term adds to the score.
    pub contribution: f32,
    /// This term's share of the score, 0..100.
    pub share_percent: f32,
}

/// Pressure on a resource that is not part of the Strain formula, shown next to it for context.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPressure {
    pub id: String,
    pub label: String,
    /// 0..100, or `None` when the resource cannot be measured.
    pub score: Option<f32>,
    pub detail: String,
    pub in_strain_score: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bottleneck {
    /// "cpu", "memory", "gpu", "disk", "network" or "thermal".
    pub resource: String,
    pub label: String,
    pub pressure: f32,
    pub severity: Severity,
    /// True when one foreground workload explains the load and nothing else is under pressure.
    pub expected_workload: bool,
    pub summary: String,
    pub evidence: Vec<String>,
    pub recommendation: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrainTelemetry {
    /// System Strain Index, 0..100.
    pub score: f32,
    /// "healthy", "moderate", "high" or "critical".
    pub classification: String,
    pub components: Vec<StrainComponent>,
    pub context: Vec<ContextPressure>,
    pub primary_resource: Option<String>,
    pub secondary_resources: Vec<String>,
    pub bottleneck: Option<Bottleneck>,
    /// Time since ASAO started that the score was at or above the "high" threshold.
    pub elevated_seconds: u64,
    /// How long the score has been continuously at or above that threshold.
    pub elevated_streak_seconds: u64,
    pub explanation: String,
}

// -- Processes --------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessShare {
    pub pid: u32,
    pub name: String,
    /// Value in the unit of the list (percent, bytes or bytes per second).
    pub value: f64,
    /// Share of the system total for this resource, 0..100, when a total is known.
    pub share_percent: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDistribution {
    pub cpu: Vec<ProcessShare>,
    pub memory: Vec<ProcessShare>,
    /// `None` when Windows GPU counters are unavailable.
    pub gpu: Option<Vec<ProcessShare>>,
    /// Bytes per second of all I/O a process did (files, pipes, devices), not only disk.
    pub disk: Vec<ProcessShare>,
    /// Windows offers no per-process network counters without administrator rights.
    pub network: Option<Vec<ProcessShare>>,
}

// -- Statistics -------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MetricStats {
    pub current: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub avg: Option<f64>,
    pub peak_timestamp_ms: Option<u64>,
    pub samples: u64,
    /// "rising", "falling" or "steady", or `None` before there is enough data.
    pub trend: Option<String>,
}

// -- Snapshot ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetrySnapshot {
    pub timestamp_ms: u64,
    pub session_id: Option<i64>,
    pub session_started_ms: u64,
    pub cpu: CpuTelemetry,
    pub memory: MemoryTelemetry,
    pub gpu: GpuTelemetry,
    pub disk: DiskTelemetry,
    pub network: NetworkTelemetry,
    pub battery: BatteryStatus,
    pub thermal: ThermalTelemetry,
    pub strain: StrainTelemetry,
    pub processes: ProcessDistribution,
    pub foreground_process: Option<String>,
    /// Increases whenever an event is raised or closed, so the page knows when to reload them.
    pub event_revision: u64,
    /// False until the slower collectors (battery, temperatures, drive layout) have reported once.
    pub ready: bool,
/// Current value of every history metric, by key. The page appends these to its live charts.
    pub metrics: BTreeMap<String, Option<f64>>,
        /// Statistics since ASAO started, by metric key.
    pub session_stats: BTreeMap<String, MetricStats>,
}

// -- History ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryResponse {
    pub range: String,
    /// Seconds between points.
    pub resolution_secs: u64,
    pub timestamps_ms: Vec<u64>,
    /// One array per metric key, aligned with `timestamps_ms`. `null` means no reading.
    pub series: BTreeMap<String, Vec<Option<f64>>>,
    /// Statistics over exactly the returned window, by metric key.
    pub stats: BTreeMap<String, MetricStats>,
    /// Where the points came from: "memory", "database" or "memory+database".
    pub source: String,
}

// -- Events -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryEvent {
    pub id: i64,
    pub kind: String,
    pub severity: Severity,
    /// Metric key the event is about, e.g. `cpu.usage`.
    pub metric: String,
    pub title: String,
    pub detail: String,
    pub timestamp_ms: u64,
    /// Set when a sustained condition ended.
    pub ended_ms: Option<u64>,
    pub session_id: Option<i64>,
}

// -- Sessions ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub samples: u64,
    pub cpu_avg: Option<f64>,
    pub cpu_max: Option<f64>,
    pub memory_avg: Option<f64>,
    pub memory_max: Option<f64>,
    pub gpu_avg: Option<f64>,
    pub gpu_max: Option<f64>,
    pub strain_avg: Option<f64>,
    pub strain_max: Option<f64>,
    pub elevated_seconds: u64,
    pub disk_active_avg: Option<f64>,
    pub disk_response_max_ms: Option<f64>,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub warning_events: u64,
    pub critical_events: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: i64,
    pub started_ms: u64,
    pub ended_ms: u64,
    pub summary: SessionSummary,
    pub current: bool,
}

// -- Insights ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Insight {
    pub id: String,
    pub severity: Severity,
    pub resource: String,
    pub title: String,
    /// What the readings show and why it matters.
    pub explanation: String,
    pub recommendation: Option<String>,
    /// App route that helps with this, e.g. "processes" or "startup".
    pub action_route: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Correlation {
    pub a: String,
    pub b: String,
    /// Pearson coefficient, -1..1.
    pub coefficient: f64,
    pub samples: usize,
    pub description: String,
}

// -- Drive health -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DriveHealth {
    pub number: u32,
    pub model: String,
    /// Windows storage health: "Healthy", "Warning" or "Unhealthy".
    pub health_status: Option<String>,
    pub operational_status: Option<String>,
    pub temperature_c: Option<f32>,
    pub wear_percent: Option<f32>,
    pub power_on_hours: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
    pub nvme: Option<crate::collector::disk::NvmeHealth>,
    /// Which interfaces answered, or why nothing did.
    pub source: String,
}

// -- Thresholds -------------------------------------------------------------------------------

/// Limits that decide when an event is raised. Persisted, and editable from the page.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventThresholds {
    pub cpu_percent: f32,
    pub cpu_seconds: u32,
    pub memory_percent: f32,
    pub memory_seconds: u32,
    pub gpu_percent: f32,
    pub gpu_seconds: u32,
    pub gpu_temp_c: f32,
    pub cpu_temp_c: f32,
    pub drive_temp_c: f32,
    pub disk_response_ms: f32,
    pub disk_seconds: u32,
    pub strain_critical_seconds: u32,
    pub battery_low_percent: u8,
    /// When true, the temperature and battery rules fire on one reading instead of a sustained one.
    pub instant_thresholds: bool,
}

impl Default for EventThresholds {
    fn default() -> Self {
        Self {
            cpu_percent: 90.0,
            cpu_seconds: 30,
            memory_percent: 90.0,
            memory_seconds: 30,
            gpu_percent: 95.0,
            gpu_seconds: 60,
            gpu_temp_c: 85.0,
            cpu_temp_c: 95.0,
            drive_temp_c: 70.0,
            disk_response_ms: 50.0,
            disk_seconds: 15,
            strain_critical_seconds: 10,
            battery_low_percent: 20,
            instant_thresholds: false,
        }
    }
}
