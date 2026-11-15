//! GPU readings.
//!
//! * `GpuCollector` is the long-standing system-wide 3D utilisation reading used by the process
//!   analyzer (and therefore by the System Strain Index and the companion widget). It now keeps
//!   every GPU engine instance it read, so the telemetry page can break the load down by engine,
//!   adapter and process without a second set of counters.
//! * `GpuDetailCollector` adds what Windows exposes for every vendor: adapter name and memory
//!   sizes (DXGI) and memory use (PDH "GPU Adapter Memory"). Clocks, power, fan speed and
//!   temperature come from the NVIDIA driver (`nvidia-smi`) when one is installed. Other vendors
//!   have no unprivileged Windows interface for those, so they stay `None` (shown as unsupported).

use crate::collector::pdh::PdhQuery;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy)]
pub struct GpuSample {
    pub usage_percent: f32,
    pub delta_percent: f32,
}

/// One GPU engine instance, e.g. `pid_1234_luid_0x00000000_0x0001060B_phys_0_eng_0_engtype_3D`.
#[derive(Debug, Clone)]
pub struct GpuEngineReading {
    pub pid: u32,
    /// Lower-case `luid_0x........_0x........`, the key shared with DXGI and the memory counters.
    pub luid: String,
    pub engine_type: String,
    pub percent: f32,
}

pub struct GpuCollector {
    query: Option<PdhQuery>,
    counter: Option<usize>,
    history: VecDeque<f32>,
    engines: Vec<GpuEngineReading>,
}

impl GpuCollector {
    pub fn new() -> Self {
        let mut query = PdhQuery::open();
        let mut counter = None;
        if let Some(q) = query.as_mut() {
            counter = q.add("\\GPU Engine(*)\\Utilization Percentage");
            if counter.is_some() {
                let _ = q.collect();
            }
        }
        Self { query, counter, history: VecDeque::with_capacity(20), engines: Vec::new() }
    }

    /// Every engine instance read by the latest `sample()`.
    pub fn engines(&self) -> &[GpuEngineReading] {
        &self.engines
    }

    /// GPU use from Windows' "GPU Engine" 3D counters. `None` when the counters are not
    /// available on this PC. An idle GPU reads 0%, which is a real value.
    pub fn sample(&mut self) -> Option<GpuSample> {
        let (query, counter) = (self.query.as_ref()?, self.counter?);
        if !query.collect() {
            return None;
        }
        self.engines = query
            .array(counter)
            .into_iter()
            .filter_map(|(name, value)| parse_engine_instance(&name, value))
            .collect();

        let total_3d: f64 = self
            .engines
            .iter()
            .filter(|e| e.engine_type.eq_ignore_ascii_case("3D"))
            .map(|e| e.percent as f64)
            .sum();
        let rounded = ((total_3d.clamp(0.0, 100.0) as f32) * 10.0).round() / 10.0;
        let avg = if self.history.is_empty() {
            rounded
        } else {
            self.history.iter().sum::<f32>() / (self.history.len() as f32)
        };
        if self.history.len() >= 15 {
            self.history.pop_front();
        }
        self.history.push_back(rounded);
        Some(GpuSample {
            usage_percent: rounded,
            delta_percent: ((rounded - avg) * 10.0).round() / 10.0,
        })
    }
}

fn parse_engine_instance(name: &str, value: f64) -> Option<GpuEngineReading> {
    let tokens: Vec<&str> = name.split('_').collect();
    let pid_at = tokens.iter().position(|t| t.eq_ignore_ascii_case("pid"))?;
    let luid_at = tokens.iter().position(|t| t.eq_ignore_ascii_case("luid"))?;
    let type_at = tokens.iter().position(|t| t.eq_ignore_ascii_case("engtype"))?;
    let pid = tokens.get(pid_at + 1)?.parse::<u32>().ok()?;
    let luid = format!("luid_{}_{}", tokens.get(luid_at + 1)?, tokens.get(luid_at + 2)?).to_ascii_lowercase();
    let engine_type = tokens.get(type_at + 1..)?.join("_");
    Some(GpuEngineReading { pid, luid, engine_type, percent: value.clamp(0.0, 100.0) as f32 })
}

// ---------------------------------------------------------------------------------------------
// Adapter details
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub vendor: String,
    pub vendor_id: u32,
    pub luid: String,
    pub dedicated_total_bytes: u64,
    pub shared_total_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct GpuAdapterSample {
    pub info: GpuAdapterInfo,
    /// Highest utilisation of any engine type, as Task Manager shows it.
    pub usage_percent: Option<f32>,
    pub usage_3d_percent: Option<f32>,
    pub usage_compute_percent: Option<f32>,
    pub usage_copy_percent: Option<f32>,
    pub usage_video_percent: Option<f32>,
    pub dedicated_used_bytes: Option<u64>,
    pub shared_used_bytes: Option<u64>,
    pub temperature_c: Option<f32>,
    pub core_clock_mhz: Option<f32>,
    pub memory_clock_mhz: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_percent: Option<f32>,
    /// `Some(true)` only when the driver itself reports a thermal slowdown.
    pub thermal_throttling: Option<bool>,
    /// Where temperature, clocks and power came from, or `None` when no source exists.
    pub sensor_source: Option<String>,
}

pub struct GpuDetailCollector {
    adapters: Vec<GpuAdapterInfo>,
    pdh: Option<PdhQuery>,
    dedicated: Option<usize>,
    shared: Option<usize>,
    nvidia: Option<NvidiaStream>,
}

impl GpuDetailCollector {
    pub fn new() -> Self {
        let adapters = enumerate_adapters();
        let mut pdh = PdhQuery::open();
        let (mut dedicated, mut shared) = (None, None);
        if let Some(q) = pdh.as_mut() {
            dedicated = q.add("\\GPU Adapter Memory(*)\\Dedicated Usage");
            shared = q.add("\\GPU Adapter Memory(*)\\Shared Usage");
            let _ = q.collect();
        }
        let nvidia = adapters
            .iter()
            .any(|a| a.vendor_id == 0x10DE)
            .then(NvidiaStream::start)
            .flatten();
        Self { adapters, pdh, dedicated, shared, nvidia }
    }

    pub fn adapters(&self) -> &[GpuAdapterInfo] {
        &self.adapters
    }

    /// One reading per physical adapter. `engines` comes from `GpuCollector::engines()`.
    pub fn sample(&mut self, engines: &[GpuEngineReading]) -> Vec<GpuAdapterSample> {
        let mut dedicated: HashMap<String, f64> = HashMap::new();
        let mut shared: HashMap<String, f64> = HashMap::new();
        if let Some(q) = self.pdh.as_ref() {
            if q.collect() {
                if let Some(i) = self.dedicated {
                    for (name, v) in q.array(i) {
                        if let Some(key) = luid_from_adapter_instance(&name) {
                            dedicated.insert(key, v);
                        }
                    }
                }
                if let Some(i) = self.shared {
                    for (name, v) in q.array(i) {
                        if let Some(key) = luid_from_adapter_instance(&name) {
                            shared.insert(key, v);
                        }
                    }
                }
            }
        }

        let nvidia = self.nvidia.as_ref().map(|n| n.readings()).unwrap_or_default();
        let mut nvidia_index = 0usize;

        self.adapters
            .iter()
            .map(|info| {
                let mut sample = GpuAdapterSample { info: info.clone(), ..Default::default() };

                let mut by_type: HashMap<String, f32> = HashMap::new();
                for e in engines.iter().filter(|e| e.luid == info.luid) {
                    *by_type.entry(e.engine_type.to_ascii_lowercase()).or_default() += e.percent;
                }
                if !engines.is_empty() {
                    let pick = |prefix: &str| -> f32 {
                        by_type
                            .iter()
                            .filter(|(k, _)| k.starts_with(prefix))
                            .map(|(_, v)| *v)
                            .fold(0.0, |a, b| a + b)
                            .min(100.0)
                    };
                    sample.usage_3d_percent = Some(pick("3d"));
                    sample.usage_compute_percent = Some(pick("compute"));
                    sample.usage_copy_percent = Some(pick("copy"));
                    sample.usage_video_percent = Some(pick("video"));
                    sample.usage_percent = Some(by_type.values().map(|v| v.min(100.0)).fold(0.0, f32::max));
                }
                sample.dedicated_used_bytes = dedicated.get(&info.luid).map(|v| *v as u64);
                sample.shared_used_bytes = shared.get(&info.luid).map(|v| *v as u64);

                if info.vendor_id == 0x10DE {
                    if let Some(r) = nvidia.get(nvidia_index) {
                        sample.temperature_c = r.temperature_c;
                        sample.core_clock_mhz = r.core_clock_mhz;
                        sample.memory_clock_mhz = r.memory_clock_mhz;
                        sample.power_w = r.power_w;
                        sample.fan_percent = r.fan_percent;
                        sample.thermal_throttling = r.thermal_throttling;
                        sample.sensor_source = Some("NVIDIA driver (nvidia-smi)".to_string());
                        // nvidia-smi reports memory exactly. Prefer it for dedicated memory use.
                        if let Some(used) = r.memory_used_bytes {
                            sample.dedicated_used_bytes = Some(used);
                        }
                    }
                    nvidia_index += 1;
                }
                sample
            })
            .collect()
    }
}

fn luid_from_adapter_instance(name: &str) -> Option<String> {
    let tokens: Vec<&str> = name.split('_').collect();
    let at = tokens.iter().position(|t| t.eq_ignore_ascii_case("luid"))?;
    Some(format!("luid_{}_{}", tokens.get(at + 1)?, tokens.get(at + 2)?).to_ascii_lowercase())
}

/// Hardware display adapters known to DXGI. Software adapters (Microsoft Basic Render Driver)
/// are left out.
fn enumerate_adapters() -> Vec<GpuAdapterInfo> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return out;
        };
        let mut index = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let end = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
            let vendor = match desc.VendorId {
                0x10DE => "NVIDIA",
                0x1002 | 0x1022 => "AMD",
                0x8086 => "Intel",
                0x1414 => "Microsoft",
                _ => "Unknown",
            }
            .to_string();
            out.push(GpuAdapterInfo {
                name,
                vendor,
                vendor_id: desc.VendorId,
                luid: format!(
                    "luid_0x{:08x}_0x{:08x}",
                    desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
                ),
                dedicated_total_bytes: desc.DedicatedVideoMemory as u64,
                shared_total_bytes: desc.SharedSystemMemory as u64,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// NVIDIA driver readings
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct NvidiaReading {
    temperature_c: Option<f32>,
    core_clock_mhz: Option<f32>,
    memory_clock_mhz: Option<f32>,
    power_w: Option<f32>,
    fan_percent: Option<f32>,
    memory_used_bytes: Option<u64>,
    thermal_throttling: Option<bool>,
    at: Option<Instant>,
}

/// One long-running `nvidia-smi` process that prints a line per GPU every second. Far cheaper than
/// starting the tool once per reading. It is killed when this value is dropped.
struct NvidiaStream {
    child: Arc<Mutex<Option<Child>>>,
    latest: Arc<Mutex<HashMap<u32, NvidiaReading>>>,
    stop: Arc<AtomicBool>,
}

const NVIDIA_FIELDS_FULL: &str = "index,utilization.gpu,memory.used,temperature.gpu,clocks.gr,clocks.mem,power.draw,fan.speed,clocks_throttle_reasons.hw_thermal_slowdown,clocks_throttle_reasons.sw_thermal_slowdown";
const NVIDIA_FIELDS_BASIC: &str =
    "index,utilization.gpu,memory.used,temperature.gpu,clocks.gr,clocks.mem,power.draw,fan.speed";

impl NvidiaStream {
    fn start() -> Option<Self> {
        let exe = nvidia_smi_path()?;
        let latest = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));
        let stream = Self { child: child.clone(), latest: latest.clone(), stop: stop.clone() };

        let thread_exe = exe;
        std::thread::Builder::new()
            .name("asao-nvidia-smi".into())
            .spawn(move || {
                // Older drivers do not know the throttle-reason fields; fall back to the basic set.
                for fields in [NVIDIA_FIELDS_FULL, NVIDIA_FIELDS_BASIC] {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let spawned = Command::new(&thread_exe)
                        .creation_flags(CREATE_NO_WINDOW)
                        .args([
                            &format!("--query-gpu={}", fields),
                            "--format=csv,noheader,nounits",
                            "-lms",
                            "1000",
                        ])
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn();
                    let Ok(mut proc) = spawned else { return };
                    let Some(stdout) = proc.stdout.take() else { return };
                    if let Ok(mut slot) = child.lock() {
                        *slot = Some(proc);
                    }
                    let with_throttle = fields == NVIDIA_FIELDS_FULL;
                    let mut produced = false;
                    for line in BufReader::new(stdout).lines() {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let Ok(line) = line else { break };
                        if let Some((index, reading)) = parse_nvidia_line(&line, with_throttle) {
                            produced = true;
                            if let Ok(mut map) = latest.lock() {
                                map.insert(index, reading);
                            }
                        }
                    }
                    if produced {
                        return;
                    }
                }
            })
            .ok()?;
        Some(stream)
    }

    /// Latest reading per GPU in index order. Readings older than 5 seconds are dropped.
    fn readings(&self) -> Vec<NvidiaReading> {
        let Ok(map) = self.latest.lock() else { return Vec::new() };
        let mut keys: Vec<u32> = map.keys().copied().collect();
        keys.sort_unstable();
        keys.iter()
            .filter_map(|k| map.get(k))
            .map(|r| {
                if r.at.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                    r.clone()
                } else {
                    NvidiaReading::default()
                }
            })
            .collect()
    }
}

impl Drop for NvidiaStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut slot) = self.child.lock() {
            if let Some(mut c) = slot.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

fn nvidia_smi_path() -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = vec!["nvidia-smi.exe".into()];
    if let Ok(root) = std::env::var("SystemRoot") {
        candidates.push(std::path::Path::new(&root).join("System32").join("nvidia-smi.exe"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(std::path::Path::new(&pf).join("NVIDIA Corporation").join("NVSMI").join("nvidia-smi.exe"));
    }
    for c in candidates {
        let probe = Command::new(&c)
            .creation_flags(CREATE_NO_WINDOW)
            .arg("-L")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if matches!(probe, Ok(s) if s.success()) {
            return Some(c);
        }
    }
    None
}

fn parse_nvidia_line(line: &str, with_throttle: bool) -> Option<(u32, NvidiaReading)> {
    let cells: Vec<&str> = line.split(',').map(|c| c.trim()).collect();
    let expected = if with_throttle { 10 } else { 8 };
    if cells.len() < expected {
        return None;
    }
    // "[N/A]" and "[Not Supported]" fail to parse and stay None.
    let num = |i: usize| cells.get(i).and_then(|c| c.parse::<f32>().ok());
    let flag = |i: usize| match cells.get(i).map(|c| c.to_ascii_lowercase()) {
        Some(v) if v == "active" => Some(true),
        Some(v) if v == "not active" => Some(false),
        _ => None,
    };
    let index = cells[0].parse::<u32>().ok()?;
    let thermal = if with_throttle {
        match (flag(8), flag(9)) {
            (Some(a), Some(b)) => Some(a || b),
            (Some(a), None) | (None, Some(a)) => Some(a),
            _ => None,
        }
    } else {
        None
    };
    Some((
        index,
        NvidiaReading {
            memory_used_bytes: num(2).map(|mib| (mib as f64 * 1024.0 * 1024.0) as u64),
            temperature_c: num(3).filter(|t| (1.0..=130.0).contains(t)),
            core_clock_mhz: num(4),
            memory_clock_mhz: num(5),
            power_w: num(6),
            fan_percent: num(7),
            thermal_throttling: thermal,
            at: Some(Instant::now()),
        },
    ))
}
