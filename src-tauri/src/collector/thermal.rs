//! Real hardware temperatures, read without admin rights.
//!
//! * CPU: Windows "Thermal Zone Information" performance counters (ACPI thermal zones, in Kelvin).
//! * GPU: `nvidia-smi` when an NVIDIA driver is installed.
//! * RAM: Windows has no standard memory temperature sensor, so it is reported as unavailable.
//!
//! A sensor that cannot be read is `None`. Nothing here is estimated or hardcoded.

use crate::collector::pdh::PdhQuery;
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const KELVIN_OFFSET: f64 = 273.15;
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorReading {
    /// Degrees Celsius, or `None` when this machine does not expose the sensor.
    pub celsius: Option<f32>,
    /// Where the number came from, or why it is missing.
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemTemperatures {
    pub cpu: SensorReading,
    pub gpu: SensorReading,
    pub ram: SensorReading,
}

pub fn read_temperatures() -> SystemTemperatures {
    let cpu = match read_thermal_zones() {
        Some((celsius, zone)) => SensorReading {
            celsius: Some(round1(celsius)),
            source: format!("ACPI thermal zone {}", zone),
        },
        None => SensorReading {
            celsius: None,
            source: "No CPU thermal sensor exposed by Windows on this PC".into(),
        },
    };

    let gpu = match read_nvidia_temperature() {
        Some(celsius) => SensorReading {
            celsius: Some(celsius),
            source: "NVIDIA driver (nvidia-smi)".into(),
        },
        None => SensorReading {
            celsius: None,
            source: "GPU temperature needs an NVIDIA driver (nvidia-smi)".into(),
        },
    };

    let ram = SensorReading {
        celsius: None,
        source: "Windows does not expose a memory temperature sensor".into(),
    };

    SystemTemperatures { cpu, gpu, ram }
}

pub fn round1(v: f64) -> f32 {
    ((v * 10.0).round() / 10.0) as f32
}

/// One ACPI thermal zone as Windows exposes it.
#[derive(Debug, Clone)]
pub struct AcpiZone {
    /// Zone path such as `\_TZ.TZ00`.
    pub name: String,
    pub celsius: f32,
}

/// Reads the Windows "Thermal Zone Information" counters. Zones are defined by the PC's firmware.
/// Most laptops describe a chassis or skin sensor here, not the CPU die, so the name is kept
/// with the value and callers decide what the zone represents.
pub struct ThermalZoneReader {
    query: Option<PdhQuery>,
    counter: Option<usize>,
}

impl ThermalZoneReader {
    pub fn new() -> Self {
        let mut query = PdhQuery::open();
        let counter = query.as_mut().and_then(|q| q.add("\\Thermal Zone Information(*)\\Temperature"));
        Self { query, counter }
    }

    pub fn read(&self) -> Vec<AcpiZone> {
        let (Some(q), Some(counter)) = (self.query.as_ref(), self.counter) else {
            return Vec::new();
        };
        if !q.collect() {
            return Vec::new();
        }
        q.array(counter)
            .into_iter()
            .filter_map(|(name, kelvin)| {
                let celsius = kelvin - KELVIN_OFFSET;
                (1.0..=125.0)
                    .contains(&celsius)
                    .then(|| AcpiZone { name: name.trim_start_matches('\\').to_string(), celsius: round1(celsius) })
            })
            .collect()
    }
}

/// Hottest plausible thermal zone, preferring a zone whose name mentions the CPU.
fn read_thermal_zones() -> Option<(f64, String)> {
    let zones = ThermalZoneReader::new().read();
    let cpu_named = zones
        .iter()
        .filter(|z| z.name.to_ascii_lowercase().contains("cpu"))
        .max_by(|a, b| a.celsius.total_cmp(&b.celsius));
    let best = cpu_named.or_else(|| zones.iter().max_by(|a, b| a.celsius.total_cmp(&b.celsius)))?;
    Some((best.celsius as f64, best.name.clone()))
}
static NVIDIA_SMI_MISSING: AtomicBool = AtomicBool::new(false);

/// Hottest NVIDIA GPU in degrees Celsius, or `None` when no NVIDIA driver is present.
fn read_nvidia_temperature() -> Option<f32> {
    if NVIDIA_SMI_MISSING.load(Ordering::Relaxed) {
        return None;
    }

    let output = match Command::new("nvidia-smi")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "--query-gpu=temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        Ok(o) => o,
        Err(_) => {
            // The executable is not installed. Stop trying until the app restarts.
            NVIDIA_SMI_MISSING.store(true, Ordering::Relaxed);
            return None;
        }
    };

    if !output.status.success() {
        return None;
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<f32>().ok())
        .filter(|t| (1.0..=130.0).contains(t))
        .max_by(|a, b| a.total_cmp(b))
}
