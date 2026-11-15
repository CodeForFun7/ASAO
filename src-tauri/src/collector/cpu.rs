use std::collections::VecDeque;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::GetSystemTimes;

#[inline]
pub fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn get_logical_cpu_count() -> u32 {
    unsafe {
        let mut sys_info = SYSTEM_INFO::default();
        GetSystemInfo(&mut sys_info);
        sys_info.dwNumberOfProcessors.max(1)
    }
}

pub struct CpuCollector {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    history: VecDeque<f32>,
}

impl CpuCollector {
    pub fn new() -> Self {
        let (idle, kernel, user) = Self::read_system_times().unwrap_or((0, 0, 0));
        Self {
            prev_idle: idle,
            prev_kernel: kernel,
            prev_user: user,
            history: VecDeque::with_capacity(20),
        }
    }

    fn read_system_times() -> Option<(u64, u64, u64)> {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                Some((
                    filetime_to_u64(idle),
                    filetime_to_u64(kernel),
                    filetime_to_u64(user),
                ))
            } else {
                None
            }
        }
    }

    /// Returns `(current_cpu_percent, delta_from_recent_average, total_system_delta_100ns)`
    pub fn sample(&mut self) -> (f32, f32, u64) {
        let Some((idle, kernel, user)) = Self::read_system_times() else {
            return (0.0, 0.0, 10_000_000);
        };

        let idle_delta = idle.saturating_sub(self.prev_idle);
        let kernel_delta = kernel.saturating_sub(self.prev_kernel);
        let user_delta = user.saturating_sub(self.prev_user);

        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;

        let total_sys_delta = kernel_delta.saturating_add(user_delta);
        let active_delta = total_sys_delta.saturating_sub(idle_delta);

        let usage = if total_sys_delta > 0 {
            ((active_delta as f64 / total_sys_delta as f64) * 100.0)
                .clamp(0.0, 100.0) as f32
        } else {
            0.0
        };

        let avg = if self.history.is_empty() {
            usage
        } else {
            self.history.iter().sum::<f32>() / (self.history.len() as f32)
        };

        if self.history.len() >= 15 {
            self.history.pop_front();
        }
        self.history.push_back(usage);

        let delta = ((usage - avg) * 10.0).round() / 10.0;
        let rounded_usage = (usage * 10.0).round() / 10.0;

        (rounded_usage, delta, total_sys_delta.max(1))
    }
}

// ---------------------------------------------------------------------------------------------
// Detail collector used by the Telemetry page: per-core load, clock speed and package power.
// The overall CPU percentage stays with `CpuCollector` above (shared with the widget); nothing
// here recomputes it.
// ---------------------------------------------------------------------------------------------

use crate::collector::pdh::PdhQuery;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        info: *mut core::ffi::c_void,
        length: u32,
        return_length: *mut u32,
    ) -> i32;
}

const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;

/// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`: times are in 100 ns units and `kernel` includes idle.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupt_count: u32,
    _pad: u32,
}

#[derive(Debug, Clone, Default)]
pub struct CpuStaticInfo {
    pub name: Option<String>,
    pub logical_processors: u32,
    /// Nominal (base) clock in MHz from the "Processor Frequency" counter.
    pub base_mhz: Option<f64>,
    /// Maximum clock reported by the power manager. `None` when it only reports the base clock.
    pub max_mhz: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct CpuDetailSample {
    /// Utilisation of each logical processor, 0..100.
    pub per_core: Vec<f32>,
    /// Current clock in MHz: nominal clock scaled by "% Processor Performance".
    pub frequency_mhz: Option<f32>,
    /// Package power in watts from the Windows Energy Meter (Intel RAPL). `None` when unsupported.
    pub package_power_w: Option<f32>,
    /// Share of all CPU time spent in user-mode code, kernel-mode work and interrupt/DPC handling
    /// (interrupts are part of kernel time). These do not depend on which process caused them.
    pub user_percent: f32,
    pub kernel_percent: f32,
    pub interrupt_percent: f32,
}

pub struct CpuDetailCollector {
    previous: Vec<ProcessorTimes>,
    pdh: Option<PdhQuery>,
    performance: Option<usize>,
    frequency: Option<usize>,
    power: Option<usize>,
    pub info: CpuStaticInfo,
}

impl CpuDetailCollector {
    pub fn new() -> Self {
        let mut pdh = PdhQuery::open();
        let (mut performance, mut frequency, mut power) = (None, None, None);
        if let Some(q) = pdh.as_mut() {
            performance = q.add("\\Processor Information(_Total)\\% Processor Performance");
            frequency = q.add("\\Processor Information(_Total)\\Processor Frequency");
            power = q.add("\\Energy Meter(*)\\Power");
            let _ = q.collect();
        }
        let mut collector = Self {
            previous: Vec::new(),
            pdh,
            performance,
            frequency,
            power,
            info: CpuStaticInfo { logical_processors: get_logical_cpu_count(), ..Default::default() },
        };
        collector.previous = collector.read_times();
        collector.info.name = cpu_brand_string();
        collector.info.base_mhz = collector.read_nominal_mhz();
        collector.info.max_mhz = read_max_mhz().filter(|max| collector.info.base_mhz.map_or(true, |b| *max > b + 1.0));
        collector
    }

    fn read_times(&self) -> Vec<ProcessorTimes> {
        let count = (self.info.logical_processors.max(1) as usize).min(256);
        let mut buffer = vec![ProcessorTimes::default(); count];
        let mut returned = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                buffer.as_mut_ptr() as *mut core::ffi::c_void,
                (count * std::mem::size_of::<ProcessorTimes>()) as u32,
                &mut returned,
            )
        };
        if status < 0 {
            return Vec::new();
        }
        buffer.truncate(returned as usize / std::mem::size_of::<ProcessorTimes>());
        buffer
    }

    fn read_nominal_mhz(&self) -> Option<f64> {
        let q = self.pdh.as_ref()?;
        let _ = q.collect();
        q.value(self.frequency?).filter(|v| *v > 100.0)
    }

    /// One reading. Per-core usage covers the time since the previous call.
    pub fn sample(&mut self) -> CpuDetailSample {
        let now = self.read_times();
        let mut per_core = Vec::with_capacity(now.len());
        let (mut sum_total, mut sum_idle, mut sum_user, mut sum_interrupt) = (0i64, 0i64, 0i64, 0i64);
        for (i, cur) in now.iter().enumerate() {
            let Some(prev) = self.previous.get(i) else {
                per_core.push(0.0);
                continue;
            };
            let idle = (cur.idle - prev.idle).max(0);
            let kernel = (cur.kernel - prev.kernel).max(0);
            let user = (cur.user - prev.user).max(0);
            let total = kernel + user;
            sum_total += total;
            sum_idle += idle;
            sum_user += user;
            sum_interrupt += (cur.dpc - prev.dpc).max(0) + (cur.interrupt - prev.interrupt).max(0);
            per_core.push(if total > 0 {
                let busy = (total - idle).max(0) as f64;
                (((busy / total as f64) * 100.0).clamp(0.0, 100.0) * 10.0).round() as f32 / 10.0
            } else {
                0.0
            });
        }
        let share = |part: i64| -> f32 {
            if sum_total > 0 {
                ((part as f64 / sum_total as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            }
        };
        let user_percent = share(sum_user);
        // Kernel time includes idle, so the work done in kernel mode is what is left of it.
        let kernel_percent = share((sum_total - sum_user - sum_idle).max(0));
        let interrupt_percent = share(sum_interrupt);        self.previous = now;

        let mut frequency_mhz = None;
        let mut package_power_w = None;
        if let Some(q) = self.pdh.as_ref() {
            if q.collect() {
                if let (Some(perf), Some(nominal)) = (self.performance, self.info.base_mhz) {
                    frequency_mhz = q
                        .value(perf)
                        .filter(|p| *p > 0.0)
                        .map(|p| (nominal * p / 100.0) as f32);
                }
                if let Some(idx) = self.power {
                    let packages: Vec<f64> = q
                        .array(idx)
                        .into_iter()
                        .filter(|(name, _)| {
                            let n = name.to_ascii_uppercase();
                            n.starts_with("RAPL_PACKAGE") && n.ends_with("_PKG")
                        })
                        .map(|(_, mw)| mw)
                        .collect();
                    if !packages.is_empty() {
                        // The Energy Meter reports milliwatts.
                        package_power_w = Some((packages.iter().sum::<f64>() / 1000.0) as f32);
                    }
                }
            }
        }
        CpuDetailSample {
            per_core,
            frequency_mhz,
            package_power_w,
            user_percent,
            kernel_percent,
            interrupt_percent,
        }
    }
}

/// Marketing name of the processor from the CPUID brand string.
#[cfg(target_arch = "x86_64")]
fn cpu_brand_string() -> Option<String> {
    use core::arch::x86_64::__cpuid;
    {
        if __cpuid(0x8000_0000).eax < 0x8000_0004 {
            return None;
        }
        let mut bytes = Vec::with_capacity(48);
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = __cpuid(leaf);
            for reg in [r.eax, r.ebx, r.ecx, r.edx] {
                bytes.extend_from_slice(&reg.to_le_bytes());
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        let name = text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
        (!name.is_empty()).then_some(name)
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu_brand_string() -> Option<String> {
    None
}

/// Highest `MaxMhz` that the power manager reports for any logical processor.
fn read_max_mhz() -> Option<f64> {
    use windows::Win32::System::Power::{
        CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION,
    };
    let count = get_logical_cpu_count() as usize;
    let mut buffer = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
            (count * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()) as u32,
        )
    };
    if status.0 != 0 {
        return None;
    }
    buffer.iter().map(|p| p.MaxMhz).max().filter(|m| *m > 0).map(|m| m as f64)
}
