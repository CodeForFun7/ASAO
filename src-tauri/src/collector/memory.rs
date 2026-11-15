use std::collections::VecDeque;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Debug, Clone, Copy)]
pub struct MemorySample {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub usage_percent: f32,
    pub delta_percent: f32,
}

pub struct MemoryCollector {
    history: VecDeque<f32>,
}

impl MemoryCollector {
    pub fn new() -> Self {
        Self {
            history: VecDeque::with_capacity(20),
        }
    }

    pub fn sample(&mut self) -> MemorySample {
        unsafe {
            let mut mem_info = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };

            if GlobalMemoryStatusEx(&mut mem_info).is_ok() {
                let total = mem_info.ullTotalPhys;
                let avail = mem_info.ullAvailPhys;
                let used = total.saturating_sub(avail);
                let percent = if total > 0 {
                    ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    mem_info.dwMemoryLoad as f32
                };

                let avg = if self.history.is_empty() {
                    percent
                } else {
                    self.history.iter().sum::<f32>() / (self.history.len() as f32)
                };

                if self.history.len() >= 15 {
                    self.history.pop_front();
                }
                self.history.push_back(percent);

                let delta = ((percent - avg) * 10.0).round() / 10.0;
                let rounded_percent = (percent * 10.0).round() / 10.0;

                MemorySample {
                    total_bytes: total,
                    used_bytes: used,
                    usage_percent: rounded_percent,
                    delta_percent: delta,
                }
            } else {
                MemorySample {
                    total_bytes: 0,
                    used_bytes: 0,
                    usage_percent: 0.0,
                    delta_percent: 0.0,
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Detail collector used by the Telemetry page. The headline used/total/percent stay with
// `MemoryCollector` above (shared with the widget).
//
// Categories follow Task Manager and never overlap, so they add up to the installed memory:
//   total = active + modified + standby + free        available = standby + free
//   used (Task Manager "In use") = total - available = active + modified
//   cached (Task Manager "Cached") = standby + modified
// `cached` therefore overlaps `used` by the modified pages, which is why the breakdown below is
// shown as four non-overlapping parts.
// ---------------------------------------------------------------------------------------------

use crate::collector::pdh::PdhQuery;
use serde::Serialize;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        info: *mut core::ffi::c_void,
        length: u32,
        return_length: *mut u32,
    ) -> i32;
}

const SYSTEM_PAGEFILE_INFORMATION: u32 = 18;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDetail {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    /// Pages used by running programs and the system, excluding modified pages.
    pub active_bytes: u64,
    /// Changed pages not yet written to disk.
    pub modified_bytes: Option<u64>,
    /// Cached pages that can be reused or dropped.
    pub standby_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// Standby plus modified, as in Task Manager. Overlaps `used_bytes` by `modified_bytes`.
    pub cached_bytes: Option<u64>,
    pub committed_bytes: Option<u64>,
    pub commit_limit_bytes: Option<u64>,
    pub commit_peak_bytes: Option<u64>,
    pub page_file_used_bytes: Option<u64>,
    pub page_file_total_bytes: Option<u64>,
    /// Pages read from disk per second (hard faults plus file reads).
    pub pages_input_per_sec: Option<f64>,
}

pub struct MemoryDetailCollector {
    pdh: Option<PdhQuery>,
    free: Option<usize>,
    modified: Option<usize>,
    pages_input: Option<usize>,
}

impl MemoryDetailCollector {
    pub fn new() -> Self {
        let mut pdh = PdhQuery::open();
        let (mut free, mut modified, mut pages_input) = (None, None, None);
        if let Some(q) = pdh.as_mut() {
            free = q.add("\\Memory\\Free & Zero Page List Bytes");
            modified = q.add("\\Memory\\Modified Page List Bytes");
            pages_input = q.add("\\Memory\\Pages Input/sec");
            let _ = q.collect();
        }
        Self { pdh, free, modified, pages_input }
    }

    pub fn sample(&mut self) -> MemoryDetail {
        let mut detail = MemoryDetail::default();
        unsafe {
            let mut status = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut status).is_ok() {
                detail.total_bytes = status.ullTotalPhys;
                detail.available_bytes = status.ullAvailPhys.min(status.ullTotalPhys);
            }
        }
        detail.used_bytes = detail.total_bytes.saturating_sub(detail.available_bytes);

        if let Some(q) = self.pdh.as_ref() {
            if q.collect() {
                detail.free_bytes = self
                    .free
                    .and_then(|i| q.value(i))
                    .map(|v| (v.max(0.0) as u64).min(detail.available_bytes));
                detail.modified_bytes = self
                    .modified
                    .and_then(|i| q.value(i))
                    .map(|v| (v.max(0.0) as u64).min(detail.used_bytes));
                detail.pages_input_per_sec = self.pages_input.and_then(|i| q.value(i));
            }
        }
        detail.active_bytes = detail.used_bytes.saturating_sub(detail.modified_bytes.unwrap_or(0));
        if let Some(free) = detail.free_bytes {
            // Defined by subtraction so the four parts always add up to the installed memory.
            let standby = detail.available_bytes.saturating_sub(free);
            detail.standby_bytes = Some(standby);
            detail.cached_bytes = Some(standby + detail.modified_bytes.unwrap_or(0));
        }

        read_commit(&mut detail);
        read_page_files(&mut detail);
        detail
    }
}

fn read_commit(detail: &mut MemoryDetail) {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    unsafe {
        let mut info = PERFORMANCE_INFORMATION {
            cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        if GetPerformanceInfo(&mut info, info.cb).is_ok() {
            let page = info.PageSize as u64;
            detail.committed_bytes = Some(info.CommitTotal as u64 * page);
            detail.commit_limit_bytes = Some(info.CommitLimit as u64 * page);
            detail.commit_peak_bytes = Some(info.CommitPeak as u64 * page);
        }
    }
}

/// Sum of every page file: size and amount in use.
fn read_page_files(detail: &mut MemoryDetail) {
    let page_size = windows_page_size();
    let mut buffer = vec![0u8; 16 * 1024];
    let mut returned = 0u32;
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_PAGEFILE_INFORMATION,
            buffer.as_mut_ptr() as *mut core::ffi::c_void,
            buffer.len() as u32,
            &mut returned,
        )
    };
    if status < 0 {
        return;
    }
    let (mut total_pages, mut used_pages) = (0u64, 0u64);
    let mut offset = 0usize;
    let mut found = false;
    loop {
        if offset + 16 > buffer.len() {
            break;
        }
        let read_u32 = |at: usize| u32::from_le_bytes(buffer[at..at + 4].try_into().unwrap_or([0; 4]));
        let next = read_u32(offset) as usize;
        total_pages += read_u32(offset + 4) as u64;
        used_pages += read_u32(offset + 8) as u64;
        found = true;
        if next == 0 {
            break;
        }
        offset += next;
    }
    if found {
        detail.page_file_total_bytes = Some(total_pages * page_size);
        detail.page_file_used_bytes = Some(used_pages * page_size);
    }
}

fn windows_page_size() -> u64 {
    use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    unsafe {
        let mut info = SYSTEM_INFO::default();
        GetSystemInfo(&mut info);
        (info.dwPageSize as u64).max(4096)
    }
}
