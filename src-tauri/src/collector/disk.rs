//! Disk activity and physical drive details for the Telemetry page.
//!
//! * Activity (throughput, active time, response time, queue, IOPS) comes from the Windows
//!   "PhysicalDisk" performance counters, the same source as Task Manager.
//! * Drive details (model, SSD or HDD, size, which drive letters it holds) come from storage
//!   IOCTLs that need no administrator rights.
//! * Temperature and the NVMe health log use the same IOCTL interface. Drives that do not answer
//!   (many SATA drives need administrator rights for SMART) report `None`.
//!
//! Capacity of the drive letters (used and free space) is left to `collector::storage`.

use crate::collector::pdh::PdhQuery;
use serde::Serialize;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;

const PROPERTY_DEVICE: u32 = 0;
const PROPERTY_SEEK_PENALTY: u32 = 7;
const PROPERTY_PROTOCOL_SPECIFIC: u32 = 50;
const PROPERTY_TEMPERATURE: u32 = 52;
const QUERY_STANDARD: u32 = 0;

const BUS_TYPE_USB: u8 = 7;
const BUS_TYPE_SATA: u8 = 11;
const BUS_TYPE_NVME: u8 = 17;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskInfo {
    pub number: u32,
    pub model: String,
    /// "SSD", "HDD" or "Unknown".
    pub media_type: String,
    pub bus_type: String,
    pub capacity_bytes: u64,
    /// Drive letters on this disk, e.g. `["C:", "D:"]`.
    pub drive_letters: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskActivity {
    pub number: Option<u32>,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    /// Share of time the disk was busy, 0..100 (100 minus the idle-time counter, as Task Manager).
    pub active_percent: f64,
    /// Average time of one transfer in milliseconds. Zero while the disk is idle.
    pub response_ms: f64,
    pub read_response_ms: f64,
    pub write_response_ms: f64,
    pub queue_length: f64,
    pub read_iops: f64,
    pub write_iops: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DiskSample {
    pub per_disk: Vec<DiskActivity>,
    pub total: DiskActivity,
}

#[derive(Debug, Clone, Copy)]
pub struct DriveTemperature {
    pub celsius: f32,
    pub warning_c: Option<f32>,
    pub critical_c: Option<f32>,
}

/// Health data from the NVMe SMART log.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NvmeHealth {
    pub temperature_c: Option<f32>,
    pub critical_warning: u8,
    pub available_spare_percent: u8,
    pub percentage_used: u8,
    pub power_on_hours: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub data_read_bytes: Option<u64>,
    pub data_written_bytes: Option<u64>,
}

struct Counters {
    read_bytes: Option<usize>,
    write_bytes: Option<usize>,
    idle: Option<usize>,
    transfer_time: Option<usize>,
    read_time: Option<usize>,
    write_time: Option<usize>,
    queue: Option<usize>,
    reads: Option<usize>,
    writes: Option<usize>,
}

pub struct DiskCollector {
    pdh: Option<PdhQuery>,
    counters: Counters,
}

impl DiskCollector {
    pub fn new() -> Self {
        let mut pdh = PdhQuery::open();
        let mut counters = Counters {
            read_bytes: None,
            write_bytes: None,
            idle: None,
            transfer_time: None,
            read_time: None,
            write_time: None,
            queue: None,
            reads: None,
            writes: None,
        };
        if let Some(q) = pdh.as_mut() {
            counters.read_bytes = q.add("\\PhysicalDisk(*)\\Disk Read Bytes/sec");
            counters.write_bytes = q.add("\\PhysicalDisk(*)\\Disk Write Bytes/sec");
            counters.idle = q.add("\\PhysicalDisk(*)\\% Idle Time");
            counters.transfer_time = q.add("\\PhysicalDisk(*)\\Avg. Disk sec/Transfer");
            counters.read_time = q.add("\\PhysicalDisk(*)\\Avg. Disk sec/Read");
            counters.write_time = q.add("\\PhysicalDisk(*)\\Avg. Disk sec/Write");
            counters.queue = q.add("\\PhysicalDisk(*)\\Current Disk Queue Length");
            counters.reads = q.add("\\PhysicalDisk(*)\\Disk Reads/sec");
            counters.writes = q.add("\\PhysicalDisk(*)\\Disk Writes/sec");
            let _ = q.collect();
        }
        Self { pdh, counters }
    }

    /// Disk activity since the previous call. `None` when the counters are unavailable.
    pub fn sample(&mut self) -> Option<DiskSample> {
        let q = self.pdh.as_ref()?;
        if !q.collect() {
            return None;
        }
        let c = &self.counters;
        let read = |idx: Option<usize>| -> HashMap<u32, f64> {
            let mut map = HashMap::new();
            if let Some(i) = idx {
                for (name, value) in q.array(i) {
                    if let Some(n) = disk_number(&name) {
                        map.insert(n, value);
                    }
                }
            }
            map
        };
        let read_bytes = read(c.read_bytes);
        let write_bytes = read(c.write_bytes);
        let idle = read(c.idle);
        let transfer_time = read(c.transfer_time);
        let read_time = read(c.read_time);
        let write_time = read(c.write_time);
        let queue = read(c.queue);
        let reads = read(c.reads);
        let writes = read(c.writes);

        let mut numbers: Vec<u32> = read_bytes.keys().chain(write_bytes.keys()).copied().collect();
        numbers.sort_unstable();
        numbers.dedup();
        if numbers.is_empty() {
            return None;
        }

        let per_disk: Vec<DiskActivity> = numbers
            .iter()
            .map(|n| {
                let get = |m: &HashMap<u32, f64>| m.get(n).copied().unwrap_or(0.0);
                DiskActivity {
                    number: Some(*n),
                    read_bytes_per_sec: get(&read_bytes).max(0.0),
                    write_bytes_per_sec: get(&write_bytes).max(0.0),
                    active_percent: idle.get(n).map(|i| (100.0 - i).clamp(0.0, 100.0)).unwrap_or(0.0),
                    response_ms: get(&transfer_time).max(0.0) * 1000.0,
                    read_response_ms: get(&read_time).max(0.0) * 1000.0,
                    write_response_ms: get(&write_time).max(0.0) * 1000.0,
                    queue_length: get(&queue).max(0.0),
                    read_iops: get(&reads).max(0.0),
                    write_iops: get(&writes).max(0.0),
                }
            })
            .collect();

        // Across all disks: throughput and IOPS add up, active time is the busiest disk, and the
        // response time is weighted by how many transfers each disk served.
        let mut total = DiskActivity::default();
        let mut transfers = 0.0;
        for d in &per_disk {
            total.read_bytes_per_sec += d.read_bytes_per_sec;
            total.write_bytes_per_sec += d.write_bytes_per_sec;
            total.read_iops += d.read_iops;
            total.write_iops += d.write_iops;
            total.queue_length += d.queue_length;
            total.active_percent = total.active_percent.max(d.active_percent);
            let t = d.read_iops + d.write_iops;
            total.response_ms += d.response_ms * t;
            total.read_response_ms += d.read_response_ms * d.read_iops;
            total.write_response_ms += d.write_response_ms * d.write_iops;
            transfers += t;
        }
        if transfers > 0.0 {
            total.response_ms /= transfers;
        } else {
            total.response_ms = 0.0;
        }
        if total.read_iops > 0.0 {
            total.read_response_ms /= total.read_iops;
        } else {
            total.read_response_ms = 0.0;
        }
        if total.write_iops > 0.0 {
            total.write_response_ms /= total.write_iops;
        } else {
            total.write_response_ms = 0.0;
        }
        Some(DiskSample { per_disk, total })
    }

}

/// Drive temperature in Celsius from the storage temperature property.
pub fn read_temperature(number: u32) -> Option<DriveTemperature> {
    let handle = open_device(&format!("\\\\.\\PhysicalDrive{}", number))?;
    read_temperature_property(handle.0)
}

/// NVMe SMART health log. `None` for other drive types or when Windows needs more rights.
pub fn read_nvme_health(number: u32) -> Option<NvmeHealth> {
    let handle = open_device(&format!("\\\\.\\PhysicalDrive{}", number))?;
    read_nvme_log(handle.0)
}
/// "0 C:" -> 0, "1 D: E:" -> 1, "_Total" -> None.
fn disk_number(instance: &str) -> Option<u32> {
    instance.split_whitespace().next()?.parse::<u32>().ok()
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Opens a device for IOCTL queries only (no read or write access, so no administrator rights).
fn open_device(path: &str) -> Option<Handle> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?
    };
    Some(Handle(handle))
}

/// Runs an IOCTL and returns the bytes the driver wrote.
fn ioctl(handle: HANDLE, code: u32, input: &[u8], output_len: usize) -> Option<Vec<u8>> {
    // u64 storage keeps structures read out of the buffer aligned.
    let mut out = vec![0u64; output_len.div_ceil(8).max(1)];
    let mut returned = 0u32;
    unsafe {
        DeviceIoControl(
            handle,
            code,
            if input.is_empty() { None } else { Some(input.as_ptr() as *const core::ffi::c_void) },
            input.len() as u32,
            Some(out.as_mut_ptr() as *mut core::ffi::c_void),
            output_len as u32,
            Some(&mut returned),
            None,
        )
        .ok()?;
    }
    let bytes: Vec<u8> = out.iter().flat_map(|w| w.to_le_bytes()).take(returned as usize).collect();
    Some(bytes)
}

/// `STORAGE_PROPERTY_QUERY` with no additional parameters.
fn property_query(property_id: u32) -> Vec<u8> {
    let mut q = Vec::with_capacity(12);
    q.extend_from_slice(&property_id.to_le_bytes());
    q.extend_from_slice(&QUERY_STANDARD.to_le_bytes());
    q.extend_from_slice(&[0u8; 4]);
    q
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn ascii_at(b: &[u8], offset: u32) -> String {
    if offset == 0 {
        return String::new();
    }
    let start = offset as usize;
    let Some(rest) = b.get(start..) else { return String::new() };
    let end = rest.iter().position(|c| *c == 0).unwrap_or(rest.len());
    String::from_utf8_lossy(&rest[..end]).trim().to_string()
}

fn bus_type_name(bus: u8) -> &'static str {
    match bus {
        BUS_TYPE_NVME => "NVMe",
        BUS_TYPE_SATA => "SATA",
        BUS_TYPE_USB => "USB",
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        8 => "RAID",
        10 => "SAS",
        12 => "SD",
        13 => "MMC",
        15 => "File-backed virtual",
        16 => "Storage Spaces",
        _ => "Unknown",
    }
}

fn describe_disk(number: u32) -> Option<PhysicalDiskInfo> {
    let handle = open_device(&format!("\\\\.\\PhysicalDrive{}", number))?;

    // STORAGE_DEVICE_DESCRIPTOR: VendorIdOffset @12, ProductIdOffset @16, BusType @28.
    let desc = ioctl(handle.0, IOCTL_STORAGE_QUERY_PROPERTY, &property_query(PROPERTY_DEVICE), 1024)?;
    let vendor = ascii_at(&desc, u32_at(&desc, 12).unwrap_or(0));
    let product = ascii_at(&desc, u32_at(&desc, 16).unwrap_or(0));
    let bus = desc.get(28).copied().unwrap_or(0);
    let model = format!("{} {}", vendor, product).trim().to_string();

    // DEVICE_SEEK_PENALTY_DESCRIPTOR: IncursSeekPenalty @8. A drive with no seek penalty is an SSD.
    let media_type = match ioctl(handle.0, IOCTL_STORAGE_QUERY_PROPERTY, &property_query(PROPERTY_SEEK_PENALTY), 16) {
        Some(b) if b.len() > 8 => {
            if b[8] == 0 { "SSD" } else { "HDD" }
        }
        _ if bus == BUS_TYPE_NVME => "SSD",
        _ => "Unknown",
    };

    // DISK_GEOMETRY_EX: a 24-byte geometry, then DiskSize (i64). Unlike the length IOCTL it needs
    // no read access to the disk.
    let capacity = ioctl(handle.0, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256)
        .and_then(|b| u64_at(&b, 24))
        .unwrap_or(0);

    Some(PhysicalDiskInfo {
        number,
        model: if model.is_empty() { format!("Disk {}", number) } else { model },
        media_type: media_type.to_string(),
        bus_type: bus_type_name(bus).to_string(),
        capacity_bytes: capacity,
        drive_letters: Vec::new(),
    })
}

pub fn enumerate_physical_disks() -> Vec<PhysicalDiskInfo> {
    let mut disks: Vec<PhysicalDiskInfo> = (0..32u32).filter_map(describe_disk).collect();

    // Which disk holds each drive letter.
    for letter in 'A'..='Z' {
        let Some(handle) = open_device(&format!("\\\\.\\{}:", letter)) else { continue };
        // STORAGE_DEVICE_NUMBER: DeviceType (u32), DeviceNumber (u32), PartitionNumber (u32).
        let Some(out) = ioctl(handle.0, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12) else { continue };
        let (Some(device_type), Some(number)) = (u32_at(&out, 0), u32_at(&out, 4)) else { continue };
        // FILE_DEVICE_DISK = 7. Optical and virtual devices use other types.
        if device_type != 7 {
            continue;
        }
        if let Some(disk) = disks.iter_mut().find(|d| d.number == number) {
            disk.drive_letters.push(format!("{}:", letter));
        }
    }
    disks
}

/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`: header of 24 bytes, then one 16-byte entry per sensor.
/// The header holds the drive's own warning and critical temperatures.
fn read_temperature_property(handle: HANDLE) -> Option<DriveTemperature> {
    let out = ioctl(handle, IOCTL_STORAGE_QUERY_PROPERTY, &property_query(PROPERTY_TEMPERATURE), 512)?;
    let critical = u16_at(&out, 8)? as i16;
    let warning = u16_at(&out, 10)? as i16;
    let info_count = u16_at(&out, 12)? as usize;
    // Entry 0 is the composite temperature of the drive. Higher numbered entries are internal
    // sensors (controller, NAND) that run hotter and have their own limits.
    let entries: Vec<(u16, f32)> = (0..info_count)
        .filter_map(|i| {
            let at = 24 + i * 16;
            let index = u16_at(&out, at)?;
            let t = u16_at(&out, at + 2)? as i16;
            ((1..=125).contains(&t)).then_some((index, t as f32))
        })
        .collect();
    let celsius = entries.iter().find(|(i, _)| *i == 0).or_else(|| entries.first()).map(|(_, c)| *c)?;    Some(DriveTemperature {
        celsius,
        warning_c: (warning > 0).then_some(warning as f32),
        critical_c: (critical > 0).then_some(critical as f32),
    })
}
/// NVMe SMART / Health Information log page (page 2) through the protocol-specific property.
fn read_nvme_log(handle: HANDLE) -> Option<NvmeHealth> {
    const PROTOCOL_TYPE_NVME: u32 = 3;
    const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
    const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;
    const SPECIFIC_DATA_SIZE: u32 = 40;
    const LOG_LENGTH: u32 = 512;

    let mut query = Vec::new();
    query.extend_from_slice(&PROPERTY_PROTOCOL_SPECIFIC.to_le_bytes());
    query.extend_from_slice(&QUERY_STANDARD.to_le_bytes());
    // STORAGE_PROTOCOL_SPECIFIC_DATA
    for field in [
        PROTOCOL_TYPE_NVME,
        NVME_DATA_TYPE_LOG_PAGE,
        NVME_LOG_PAGE_HEALTH_INFO,
        0, // ProtocolDataRequestSubValue
        SPECIFIC_DATA_SIZE,
        LOG_LENGTH,
        0,
        0,
        0,
        0,
    ] {
        query.extend_from_slice(&field.to_le_bytes());
    }
    let out_len = 8 + SPECIFIC_DATA_SIZE as usize + LOG_LENGTH as usize;
    let out = ioctl(handle, IOCTL_STORAGE_QUERY_PROPERTY, &query, out_len)?;
    // STORAGE_PROTOCOL_DATA_DESCRIPTOR (8 bytes) + STORAGE_PROTOCOL_SPECIFIC_DATA, then the log.
    let log = out.get(8 + SPECIFIC_DATA_SIZE as usize..)?;
    if log.len() < 176 {
        return None;
    }
    // A 128-bit counter: only the low 64 bits are used.
    let counter = |at: usize| u64_at(log, at);
    let kelvin = u16_at(log, 1)? as i32;
    let temperature = (kelvin > 273).then(|| (kelvin - 273) as f32).filter(|t| (1.0..=125.0).contains(t));
    // One data unit is 1000 blocks of 512 bytes.
    let unit = 512_000u64;
    Some(NvmeHealth {
        temperature_c: temperature,
        critical_warning: log[0],
        available_spare_percent: log[3],
        percentage_used: log[5],
        data_read_bytes: counter(32).map(|v| v.saturating_mul(unit)),
        data_written_bytes: counter(48).map(|v| v.saturating_mul(unit)),
        power_on_hours: counter(128),
        unsafe_shutdowns: counter(144),
        media_errors: counter(160),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_disk_numbers_from_counter_instances() {
        assert_eq!(disk_number("0 C:"), Some(0));
        assert_eq!(disk_number("1 D: E:"), Some(1));
        assert_eq!(disk_number("_Total"), None);
    }

    /// Read-only: prints what this machine reports.
    #[test]
    #[ignore]
    fn live_disks() {
        let mut c = DiskCollector::new();
        let disks = enumerate_physical_disks();
        println!("{:#?}", disks);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        println!("{:#?}", c.sample());
        for d in &disks {
            println!("disk {} temp {:?}", d.number, read_temperature(d.number));
            println!("disk {} nvme {:#?}", d.number, read_nvme_health(d.number));
        }
    }
}
