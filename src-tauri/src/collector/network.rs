//! System-wide network throughput from the network adapters' own byte counters
//! (`GetIfTable2`). Only physical adapters that are up are counted, so traffic that passes
//! through a virtual adapter (VPN, Hyper-V, WSL) on its way to a real one is not counted twice.

use std::time::Instant;

#[derive(Debug, Clone, Copy, Default)]
pub struct NetworkSample {
    pub download_bytes_per_sec: u64,
    pub upload_bytes_per_sec: u64,
}

pub struct NetworkCollector {
    last: Option<(u64, u64, Instant)>,
}

impl NetworkCollector {
    pub fn new() -> Self {
        Self { last: None }
    }

    /// Bytes per second since the previous call. `None` when the adapters cannot be read;
    /// zero on the first call (there is nothing to compare with yet).
    pub fn sample(&mut self) -> Option<NetworkSample> {
        let (rx, tx) = read_totals()?;
        let now = Instant::now();
        let out = match self.last {
            Some((prev_rx, prev_tx, at)) => {
                let secs = now.duration_since(at).as_secs_f64().max(0.001);
                NetworkSample {
                    download_bytes_per_sec: (rx.saturating_sub(prev_rx) as f64 / secs) as u64,
                    upload_bytes_per_sec: (tx.saturating_sub(prev_tx) as f64 / secs) as u64,
                }
            }
            None => NetworkSample::default(),
        };
        self.last = Some((rx, tx, now));
        Some(out)
    }
}

/// Total bytes received and sent by physical adapters that are up.
#[cfg(target_os = "windows")]
fn read_totals() -> Option<(u64, u64)> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let (mut rx, mut tx) = (0u64, 0u64);
        for r in rows {
            // Bit 0 of the flags: HardwareInterface.
            let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            if !hardware || r.Type == IF_TYPE_SOFTWARE_LOOPBACK || r.OperStatus != IfOperStatusUp {
                continue;
            }
            rx = rx.saturating_add(r.InOctets);
            tx = tx.saturating_add(r.OutOctets);
        }
        FreeMibTable(table as *const core::ffi::c_void);
        Some((rx, tx))
    }
}

#[cfg(not(target_os = "windows"))]
fn read_totals() -> Option<(u64, u64)> {
    None
}

// ---------------------------------------------------------------------------------------------
// Adapter details for the Telemetry page. The throughput numbers still come from
// `NetworkCollector` above (shared with the widget).
// ---------------------------------------------------------------------------------------------

use serde::Serialize;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInfo {
    /// Windows interface LUID, stable while the adapter exists.
    pub id: u64,
    pub name: String,
    pub description: String,
    /// "Ethernet", "Wi-Fi" or "Other".
    pub kind: String,
    pub connected: bool,
    /// Negotiated link speed in bits per second (the slower of receive and transmit).
    pub link_speed_bps: Option<u64>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_errors: u64,
    pub tx_errors: u64,
    pub rx_discards: u64,
    pub tx_discards: u64,
}

/// Physical network adapters (virtual adapters such as VPN, Hyper-V and WSL are left out so their
/// traffic is not counted a second time).
#[cfg(target_os = "windows")]
pub fn read_adapters() -> Vec<AdapterInfo> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_ETHERNET: u32 = 6;
    const IF_TYPE_WIFI: u32 = 71;
    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }
    let mut out = Vec::new();
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return out;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for r in rows {
            let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            if !hardware || r.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let speeds: Vec<u64> = [r.ReceiveLinkSpeed, r.TransmitLinkSpeed]
                .into_iter()
                .filter(|s| *s > 0 && *s != u64::MAX)
                .collect();
            out.push(AdapterInfo {
                id: r.InterfaceLuid.Value,
                name: text(&r.Alias),
                description: text(&r.Description),
                kind: match r.Type {
                    IF_TYPE_ETHERNET => "Ethernet",
                    IF_TYPE_WIFI => "Wi-Fi",
                    _ => "Other",
                }
                .to_string(),
                connected: r.OperStatus == IfOperStatusUp,
                link_speed_bps: speeds.into_iter().min(),
                rx_bytes: r.InOctets,
                tx_bytes: r.OutOctets,
                rx_packets: r.InUcastPkts.saturating_add(r.InNUcastPkts),
                tx_packets: r.OutUcastPkts.saturating_add(r.OutNUcastPkts),
                rx_errors: r.InErrors,
                tx_errors: r.OutErrors,
                rx_discards: r.InDiscards,
                tx_discards: r.OutDiscards,
            });
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    out
}

#[cfg(not(target_os = "windows"))]
pub fn read_adapters() -> Vec<AdapterInfo> {
    Vec::new()
}
