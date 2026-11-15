//! Collectors that run for telemetry only.
//!
//! * `FastSampler` runs inside the shared one-second loop and reads CPU cores and clock, memory
//!   detail, GPU adapters, disk counters and network adapters.
//! * `SlowSampler` runs on its own thread so slow or blocking reads never delay that loop:
//!   temperatures every 4 s, battery every 5 s, drive capacity and layout every 30 s.
//!
//! The headline CPU, memory, GPU and network numbers are not read again here. They come from the
//! process analyzer's snapshot, which the widget also uses.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::collector::battery::{read_battery_status, BatteryStatus};
use crate::collector::cpu::{CpuDetailCollector, CpuDetailSample, CpuStaticInfo};
use crate::collector::disk::{
    enumerate_physical_disks, read_nvme_health, read_temperature, DiskCollector, DiskSample, DriveTemperature,
    PhysicalDiskInfo,
};
use crate::collector::gpu::{GpuAdapterSample, GpuDetailCollector, GpuEngineReading};
use crate::collector::memory::{MemoryDetail, MemoryDetailCollector};
use crate::collector::network::{read_adapters, AdapterInfo};
use crate::collector::storage::{collect_storage_drives, StorageDrive};
use crate::collector::thermal::{AcpiZone, ThermalZoneReader};

pub struct FastSampler {
    cpu: CpuDetailCollector,
    memory: MemoryDetailCollector,
    gpu: GpuDetailCollector,
    disk: DiskCollector,
}

pub struct FastReadings {
    pub cpu: CpuDetailSample,
    pub memory: MemoryDetail,
    pub gpu: Vec<GpuAdapterSample>,
    pub disk: Option<DiskSample>,
    pub adapters: Vec<AdapterInfo>,
}

impl FastSampler {
    pub fn new() -> Self {
        Self {
            cpu: CpuDetailCollector::new(),
            memory: MemoryDetailCollector::new(),
            gpu: GpuDetailCollector::new(),
            disk: DiskCollector::new(),
        }
    }

    pub fn cpu_info(&self) -> &CpuStaticInfo {
        &self.cpu.info
    }

    pub fn sample(&mut self, engines: &[GpuEngineReading]) -> FastReadings {
        FastReadings {
            cpu: self.cpu.sample(),
            memory: self.memory.sample(),
            gpu: self.gpu.sample(engines),
            disk: self.disk.sample(),
            adapters: read_adapters(),
        }
    }
}

/// Everything the slow thread keeps up to date.
#[derive(Default, Clone)]
pub struct SlowReadings {
    pub zones: Vec<AcpiZone>,
    pub disks: Vec<PhysicalDiskInfo>,
    pub drive_temps: HashMap<u32, DriveTemperature>,
    pub volumes: Vec<StorageDrive>,
    pub battery: Option<BatteryStatus>,
    /// False until the first pass has finished, so the page can show a loading state.
    pub ready: bool,
}

pub type SharedSlow = Arc<RwLock<SlowReadings>>;

const TEMPERATURE_EVERY: Duration = Duration::from_secs(4);
const BATTERY_EVERY: Duration = Duration::from_secs(5);
const STORAGE_EVERY: Duration = Duration::from_secs(30);

/// Starts the slow collection thread. It stops when `shutdown` is set.
pub fn spawn_slow_sampler(shared: SharedSlow, shutdown: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("asao-telemetry-slow".into()).spawn(move || {
        let zones = ThermalZoneReader::new();
        let mut last_temp: Option<Instant> = None;
        let mut last_battery: Option<Instant> = None;
        let mut last_storage: Option<Instant> = None;

        while !shutdown.load(Ordering::Relaxed) {
            let due = |last: &Option<Instant>, every: Duration| last.map_or(true, |t| t.elapsed() >= every);

            // Storage first: the temperature pass needs the list of disks.
            if due(&last_storage, STORAGE_EVERY) {
                last_storage = Some(Instant::now());
                let disks = enumerate_physical_disks();
                let volumes = collect_storage_drives();
                if let Ok(mut w) = shared.write() {
                    w.disks = disks;
                    w.volumes = volumes;
                }
            }
            if due(&last_temp, TEMPERATURE_EVERY) {
                last_temp = Some(Instant::now());
                let zone_readings = zones.read();
                let numbers: Vec<u32> = shared.read().map(|r| r.disks.iter().map(|d| d.number).collect()).unwrap_or_default();
                let mut temps = HashMap::new();
                for n in numbers {
                    // The NVMe log answers on more drives than the generic temperature property.
                    if let Some(t) = read_temperature(n) {
                        temps.insert(n, t);
                    } else if let Some(c) = read_nvme_health(n).and_then(|h| h.temperature_c) {
                        temps.insert(n, DriveTemperature { celsius: c, warning_c: None, critical_c: None });
                    }
                }
                if let Ok(mut w) = shared.write() {
                    w.zones = zone_readings;
                    w.drive_temps = temps;
                }
            }
            if due(&last_battery, BATTERY_EVERY) {
                last_battery = Some(Instant::now());
                let battery = read_battery_status();
                if let Ok(mut w) = shared.write() {
                    w.battery = Some(battery);
                    w.ready = true;
                }
            }
            // Short sleeps so shutdown is noticed quickly.
            for _ in 0..10 {
                if shutdown.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
}
