// PCIe link state via Windows PnP device properties.
//
// AMD ADL's PMLOG_BUS_SPEED sensor is unreliable on RDNA3 (often returns wrong/cached value).
// Windows itself exposes the real-time link state through PnP device properties — these are
// what Device Manager and GPU-Z effectively read. Available since Windows 10.
//
// Properties we read:
//   DEVPKEY_PciDevice_CurrentLinkSpeed → 1..=5 (PCIe gen)
//   DEVPKEY_PciDevice_CurrentLinkWidth → 1, 2, 4, 8, 16 (lanes)
//   DEVPKEY_PciDevice_MaxLinkSpeed     → max supported gen
//   DEVPKEY_PciDevice_MaxLinkWidth     → max supported lanes

use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Default, Serialize)]
pub struct PcieInfo {
    pub current_gen: Option<u32>,
    pub current_width: Option<u32>,
    pub max_gen: Option<u32>,
    pub max_width: Option<u32>,
    pub gpu_friendly_name: Option<String>,
}

/// Query the primary GPU's PCIe link state via PowerShell + PnP device properties.
/// Returns None on PowerShell failure (e.g. PS not in PATH or query exception).
pub fn query_gpu_pcie() -> Option<PcieInfo> {
    let script = r#"
$ErrorActionPreference='Stop'
try {
    $gpu = Get-PnpDevice -Class Display -ErrorAction Stop |
        Where-Object { $_.Status -eq 'OK' -and $_.FriendlyName -notmatch 'Basic|Microsoft|Remote' } |
        Select-Object -First 1
    if (-not $gpu) { "ERROR|no-gpu"; exit }

    $cs = ($gpu | Get-PnpDeviceProperty -KeyName 'DEVPKEY_PciDevice_CurrentLinkSpeed' -ErrorAction SilentlyContinue).Data
    $cw = ($gpu | Get-PnpDeviceProperty -KeyName 'DEVPKEY_PciDevice_CurrentLinkWidth' -ErrorAction SilentlyContinue).Data
    $ms = ($gpu | Get-PnpDeviceProperty -KeyName 'DEVPKEY_PciDevice_MaxLinkSpeed' -ErrorAction SilentlyContinue).Data
    $mw = ($gpu | Get-PnpDeviceProperty -KeyName 'DEVPKEY_PciDevice_MaxLinkWidth' -ErrorAction SilentlyContinue).Data
    "$cs|$cw|$ms|$mw|$($gpu.FriendlyName)"
} catch {
    "ERROR|$($_.Exception.Message)"
}
"#;

    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;

    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.starts_with("ERROR|") || text.is_empty() {
        return None;
    }

    let parts: Vec<&str> = text.split('|').collect();
    if parts.len() < 5 {
        return None;
    }

    let current_gen = parts[0].trim().parse().ok();
    let current_width = parts[1].trim().parse().ok();
    let max_gen = parts[2].trim().parse().ok();
    let max_width = parts[3].trim().parse().ok();
    let gpu_friendly_name = if parts[4].trim().is_empty() {
        None
    } else {
        Some(parts[4].trim().to_string())
    };

    // If everything came back empty, treat as failure
    if current_gen.is_none() && current_width.is_none() && max_gen.is_none() {
        return None;
    }

    Some(PcieInfo {
        current_gen,
        current_width,
        max_gen,
        max_width,
        gpu_friendly_name,
    })
}
