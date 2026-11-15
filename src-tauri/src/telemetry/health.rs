//! Drive health on demand.
//!
//! Windows reports a health status for every physical disk (Healthy, Warning, Unhealthy) without
//! administrator rights. NVMe drives also answer the SMART health log directly. Reliability
//! counters (wear, power-on hours, error totals) are filled in when Windows allows reading them.
//! A value the drive or Windows does not provide stays `None`.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::collector::disk::{read_nvme_health, PhysicalDiskInfo};

use super::model::DriveHealth;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(20);

const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$list = @(Get-PhysicalDisk | ForEach-Object {
  $r = $_ | Get-StorageReliabilityCounter
  [pscustomobject]@{
    DeviceId = "$($_.DeviceId)"
    Health = "$($_.HealthStatus)"
    Operational = "$($_.OperationalStatus -join ', ')"
    Temperature = $r.Temperature
    Wear = $r.Wear
    PowerOnHours = $r.PowerOnHours
    ReadErrors = $r.ReadErrorsTotal
    WriteErrors = $r.WriteErrorsTotal
  }
})
ConvertTo-Json -InputObject $list -Compress
"#;

pub fn read(disks: &[PhysicalDiskInfo]) -> Vec<DriveHealth> {
    let windows = windows_health();
    disks
        .iter()
        .map(|d| {
            let nvme = read_nvme_health(d.number);
            let win = windows
                .as_ref()
                .and_then(|rows| rows.iter().find(|r| r.get("DeviceId").and_then(|v| v.as_str()) == Some(&d.number.to_string())));
            let text = |key: &str| {
                win.and_then(|w| w.get(key))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let num = |key: &str| win.and_then(|w| w.get(key)).and_then(|v| v.as_f64());

            let mut sources = Vec::new();
            if win.is_some() {
                sources.push("Windows storage health");
            }
            if nvme.is_some() {
                sources.push("NVMe SMART log");
            }
            DriveHealth {
                number: d.number,
                model: d.model.clone(),
                health_status: text("Health"),
                operational_status: text("Operational"),
                temperature_c: nvme.as_ref().and_then(|n| n.temperature_c).or_else(|| num("Temperature").map(|v| v as f32)),
                wear_percent: nvme
                    .as_ref()
                    .map(|n| n.percentage_used as f32)
                    .or_else(|| num("Wear").map(|v| v as f32)),
                power_on_hours: nvme.as_ref().and_then(|n| n.power_on_hours).or_else(|| num("PowerOnHours").map(|v| v as u64)),
                read_errors: num("ReadErrors").map(|v| v as u64),
                write_errors: num("WriteErrors").map(|v| v as u64),
                nvme,
                source: if sources.is_empty() {
                    "This drive did not report health information without administrator rights.".to_string()
                } else {
                    sources.join(" and ")
                },
            }
        })
        .collect()
}

/// Rows from `Get-PhysicalDisk`, or `None` when PowerShell fails or times out.
fn windows_health() -> Option<Vec<serde_json::Value>> {
    let mut child = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < SCRIPT_TIMEOUT => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    parse_rows(&out)
}

fn parse_rows(json: &str) -> Option<Vec<serde_json::Value>> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    match value {
        serde_json::Value::Array(rows) => Some(rows),
        serde_json::Value::Object(_) => Some(vec![value]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_or_many_rows() {
        let one = parse_rows(r#"{"DeviceId":"0","Health":"Healthy"}"#).unwrap();
        assert_eq!(one.len(), 1);
        let many = parse_rows(r#"[{"DeviceId":"0"},{"DeviceId":"1"}]"#).unwrap();
        assert_eq!(many.len(), 2);
        assert!(parse_rows("").is_none());
    }

    /// Read-only: prints what this machine reports. Starts PowerShell.
    #[test]
    #[ignore]
    fn live_drive_health() {
        let disks = crate::collector::disk::enumerate_physical_disks();
        println!("{:#?}", read(&disks));
    }
}
