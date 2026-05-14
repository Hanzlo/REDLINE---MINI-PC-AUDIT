use super::perf::read_cpu_mhz;
use super::wmi_util::wmi_query;
use super::{Category, Finding, Severity, SystemSummary};
use chrono::Datelike;
use serde::Deserialize;

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct Win32Bios {
    manufacturer: Option<String>,
    smbios_bios_version: Option<String>,
    release_date: Option<wmi::WMIDateTime>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32ComputerSystem {
    manufacturer: Option<String>,
    model: Option<String>,
    total_physical_memory: Option<u64>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32OperatingSystem {
    caption: Option<String>,
    version: Option<String>,
    total_visible_memory_size: Option<u64>,
    install_date: Option<wmi::WMIDateTime>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32Processor {
    name: Option<String>,
    max_clock_speed: Option<u32>,
    current_clock_speed: Option<u32>,
    number_of_cores: Option<u32>,
    number_of_logical_processors: Option<u32>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32BaseBoard {
    manufacturer: Option<String>,
    product: Option<String>,
    version: Option<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32VideoControllerBrief {
    name: Option<String>,
    driver_version: Option<String>,
    driver_date: Option<wmi::WMIDateTime>,
    #[serde(rename = "PNPDeviceID")]
    pnp_device_id: Option<String>,
}

/// Parse the PCI subsystem vendor ID from a PnPDeviceID string.
/// Format: `PCI\VEN_1002&DEV_747E&SUBSYS_5B161DA2&REV_C8\6&...`
/// — lower 16 bits of SUBSYS_ is the AIB partner / sub-vendor.
fn parse_aib_vendor(pnp_device_id: &str) -> Option<&'static str> {
    let idx = pnp_device_id.find("SUBSYS_")?;
    let after = &pnp_device_id[idx + 7..];
    if after.len() < 8 {
        return None;
    }
    let subsys = &after[..8];
    let subvendor = u16::from_str_radix(&subsys[4..8], 16).ok()?;
    aib_name(subvendor)
}

fn aib_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x1002 => "AMD reference",
        0x10DE => "NVIDIA reference",
        0x1043 => "ASUS",
        0x1462 => "MSI",
        0x1458 => "Gigabyte / AORUS",
        0x148C => "PowerColor",
        0x1849 => "ASRock",
        0x174B => "Sapphire",
        0x1DA2 => "Sapphire",
        0x1682 => "XFX",
        0x196E => "PNY",
        0x196D => "Club3D",
        0x10B0 => "Gainward",
        0x1B4C => "Galax / KFA2",
        0x3842 => "EVGA",
        0x1ED0 => "Manli",
        0x1545 => "VisionTek",
        0x1ACC => "Pegatron",
        0x7377 => "Colorful",
        0x1AC1 => "Yeston",
        0x172F => "GuanLi",
        0x8086 => "Intel reference",
        _ => return None,
    })
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
pub(super) struct Win32PhysicalMemoryBrief {
    pub(super) speed: Option<u32>,
    pub(super) configured_clock_speed: Option<u32>,
    #[serde(rename = "SMBIOSMemoryType")]
    pub(super) smbios_memory_type: Option<u32>,
    pub(super) bank_label: Option<String>,
    pub(super) device_locator: Option<String>,
}

fn ram_type_label(smbios_type: u32) -> &'static str {
    // SMBIOS Memory Device — Type field (DMTF SMBIOS spec § 7.18.2)
    match smbios_type {
        20 => "DDR",
        21 => "DDR2",
        22 => "DDR2 FB-DIMM",
        24 => "DDR3",
        26 => "DDR4",
        29 => "LPDDR3",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => "Unknown",
    }
}

/// Get a one-shot snapshot of the system used by the dashboard header.
pub fn get_system_summary() -> SystemSummary {
    let cpus: Vec<Win32Processor> = wmi_query(
        "SELECT Name, MaxClockSpeed, CurrentClockSpeed, NumberOfCores, NumberOfLogicalProcessors FROM Win32_Processor",
    )
    .unwrap_or_default();
    let cpu = cpus.first();
    let cpu_name = cpu
        .and_then(|c| c.name.clone())
        .unwrap_or_else(|| "Unknown CPU".into())
        .trim()
        .to_string();
    let cpu_cores = cpu.and_then(|c| c.number_of_cores);
    let cpu_threads = cpu.and_then(|c| c.number_of_logical_processors);
    let cpu_max_mhz = cpu.and_then(|c| c.max_clock_speed);
    // WMI's CurrentClockSpeed lies on AMD Ryzen (always returns base). Use a PDH counter that
    // exposes the real instantaneous frequency in MHz.
    let cpu_current_mhz =
        read_cpu_mhz(cpu_max_mhz).or_else(|| cpu.and_then(|c| c.current_clock_speed));

    let bioses: Vec<Win32Bios> =
        wmi_query("SELECT Manufacturer, SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS")
            .unwrap_or_default();
    let bios = bioses.into_iter().next();
    let bios_vendor = bios
        .as_ref()
        .and_then(|b| b.manufacturer.clone())
        .unwrap_or_else(|| "Unknown".into());
    let bios_version = bios
        .as_ref()
        .and_then(|b| b.smbios_bios_version.clone())
        .unwrap_or_else(|| "Unknown".into());
    let bios_release_date = bios
        .as_ref()
        .and_then(|b| b.release_date.as_ref())
        .map(|d| d.0.format("%Y-%m-%d").to_string());

    let oses: Vec<Win32OperatingSystem> = wmi_query(
        "SELECT Caption, Version, TotalVisibleMemorySize, InstallDate FROM Win32_OperatingSystem",
    )
    .unwrap_or_default();
    let os = oses.into_iter().next();
    let os_caption = os
        .as_ref()
        .and_then(|o| o.caption.clone())
        .unwrap_or_else(|| "Windows".into())
        .trim()
        .to_string();
    let os_install_date = os
        .as_ref()
        .and_then(|o| o.install_date.as_ref())
        .map(|d| d.0.format("%Y-%m-%d").to_string());

    let cs: Vec<Win32ComputerSystem> =
        wmi_query("SELECT Manufacturer, Model, TotalPhysicalMemory FROM Win32_ComputerSystem")
            .unwrap_or_default();
    let ram_bytes = cs
        .first()
        .and_then(|c| c.total_physical_memory)
        .unwrap_or(0);
    let ram_total_gb = ram_bytes as f32 / 1_073_741_824.0;

    let boards: Vec<Win32BaseBoard> =
        wmi_query("SELECT Manufacturer, Product, Version FROM Win32_BaseBoard")
            .unwrap_or_default();
    let board = boards.into_iter().next();
    let motherboard_vendor = board.as_ref().and_then(|b| b.manufacturer.clone());
    let motherboard_model = board.as_ref().and_then(|b| {
        let p = b.product.clone()?;
        match &b.version {
            Some(v) if !v.trim().is_empty() && !v.contains("To be filled") => {
                Some(format!("{} ({})", p, v.trim()))
            }
            _ => Some(p),
        }
    });

    let gpus: Vec<Win32VideoControllerBrief> = wmi_query(
        "SELECT Name, DriverVersion, DriverDate, PNPDeviceID FROM Win32_VideoController",
    )
    .unwrap_or_default();
    // Filter out non-physical adapters (basic display, RDP, virtual)
    let gpus_filtered: Vec<&Win32VideoControllerBrief> = gpus
        .iter()
        .filter(|g| {
            let n = g.name.as_deref().unwrap_or("").to_lowercase();
            !n.contains("basic display")
                && !n.contains("microsoft basic")
                && !n.contains("remote display")
                && !n.contains("idd")
        })
        .collect();
    let gpu_names: Vec<String> = gpus_filtered
        .iter()
        .filter_map(|g| g.name.clone())
        .collect();
    let gpu_vendor = gpus_filtered
        .first()
        .and_then(|g| g.pnp_device_id.as_deref())
        .and_then(parse_aib_vendor)
        .map(|s| s.to_string());
    let gpu_driver = gpus_filtered.first().and_then(|g| {
        let v = g.driver_version.clone()?;
        let d = g
            .driver_date
            .as_ref()
            .map(|d| d.0.format("%Y-%m-%d").to_string());
        Some(match d {
            Some(date) => format!("{} ({})", v, date),
            None => v,
        })
    });

    let mems: Vec<Win32PhysicalMemoryBrief> = wmi_query(
        "SELECT Speed, ConfiguredClockSpeed, SMBIOSMemoryType, BankLabel, DeviceLocator FROM Win32_PhysicalMemory",
    )
    .unwrap_or_default();
    let ram_slots_used = if mems.is_empty() {
        None
    } else {
        Some(mems.len() as u32)
    };
    let ram_speed_mhz = mems
        .iter()
        .filter_map(|m| m.configured_clock_speed)
        .filter(|&s| s > 0)
        .min();
    let ram_type = mems
        .iter()
        .find_map(|m| m.smbios_memory_type)
        .map(|t| ram_type_label(t).to_string());
    // Channel count = distinct channel letter (A/B/C/D) across all DeviceLocator/BankLabel
    // values. Uses the smarter extractor in memory.rs to avoid matching 'D' in "DIMM_".
    let ram_channels = if mems.is_empty() {
        None
    } else {
        let mut chans: std::collections::HashSet<char> = std::collections::HashSet::new();
        for m in &mems {
            let dev = m.device_locator.as_deref().unwrap_or("");
            let bank = m.bank_label.as_deref().unwrap_or("");
            // Try both fields — channel info can live in either depending on SMBIOS
            let ch = super::memory::extract_channel_letter(dev)
                .or_else(|| super::memory::extract_channel_letter(bank));
            if let Some(c) = ch {
                chans.insert(c);
            }
        }
        Some(chans.len().max(1) as u32)
    };

    let firmware_type = detect_firmware_type();

    SystemSummary {
        cpu_name,
        cpu_cores,
        cpu_threads,
        cpu_max_mhz,
        cpu_current_mhz,
        gpu_names,
        gpu_vendor,
        gpu_driver,
        ram_total_gb,
        ram_type,
        ram_speed_mhz,
        ram_slots_used,
        ram_channels,
        os_caption,
        os_install_date,
        motherboard_vendor,
        motherboard_model,
        bios_vendor,
        bios_version,
        bios_release_date,
        firmware_type,
    }
}


pub fn is_uefi() -> bool {
    detect_firmware_type().to_lowercase().contains("uefi")
}

/// Detect UEFI vs Legacy BIOS / CSM
fn detect_firmware_type() -> String {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    // Easiest approach: check if the system was booted from EFI partition.
    // PowerShell exposes this via Get-ComputerInfo or env:firmware_type.
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$env:firmware_type",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    match out {
        Ok(o) if o.status.success() => {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() {
                "Unknown".into()
            } else {
                s
            }
        }
        _ => "Unknown".into(),
    }
}

pub fn check_firmware_mode() -> Finding {
    let firmware = detect_firmware_type();
    let lower = firmware.to_lowercase();
    if lower.contains("uefi") {
        let mut f = Finding::ok(
            "firmware.mode",
            Category::Firmware,
            "Boot Mode",
            "UEFI — modern boot, supports Resizable BAR + Secure Boot",
        );
        f.current_value = Some(firmware);
        f
    } else if lower.contains("legacy") || lower.contains("bios") {
        Finding {
            id: "firmware.mode".into(),
            category: Category::Firmware,
            severity: Severity::Critical,
            title: "Legacy BIOS / CSM Boot Mode".into(),
            summary: "PC is booted in Legacy/CSM mode. This blocks Resizable BAR and several modern GPU performance features.".into(),
            detail: "Compatibility Support Module (CSM) lets older OS / hardware boot. On a modern Windows 10/11 system with a recent GPU, leaving CSM on costs you Resizable BAR (a free 5-15% in some titles), and prevents Secure Boot.".into(),
            fix_steps: vec![
                "⚠ THIS IS A BIG DEAL — read all steps before starting".into(),
                "Switching boot mode usually requires reinstalling Windows OR converting MBR→GPT first".into(),
                "Run mbr2gpt /validate /allowFullOS in Command Prompt (admin) to check if conversion is possible".into(),
                "If valid: mbr2gpt /convert /allowFullOS — then reboot, enter BIOS, disable CSM, enable UEFI".into(),
                "After this: enable Above 4G Decoding and Resizable BAR (Re-Size BAR Support) in BIOS".into(),
                "If unsure, ask someone experienced — backup first".into(),
            ],
            estimated_gain: Some("Unlocks ReBAR (5-15% in supported games), Secure Boot, modern features".into()),
            safety_note: Some(
                "⚠ Higher-risk fix: requires GPT disk + careful BIOS changes. Backup before attempting.".into(),
            ),
            doc_url: Some(
                "https://learn.microsoft.com/en-us/windows/deployment/mbr-to-gpt".into(),
            ),
            current_value: Some(firmware),
            expected_value: Some("UEFI".into()),
            auto_fix: None,
        }
    } else {
        Finding::unknown(
            "firmware.mode",
            Category::Firmware,
            "Boot Mode",
            &format!("Could not determine firmware type ({})", firmware),
        )
    }
}

pub fn check_bios_age() -> Finding {
    let bioses: Vec<Win32Bios> = match wmi_query(
        "SELECT Manufacturer, SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS",
    ) {
        Ok(v) => v,
        Err(e) => return Finding::unknown("firmware.bios_age", Category::Firmware, "BIOS Age", &e),
    };
    let Some(bios) = bioses.into_iter().next() else {
        return Finding::unknown(
            "firmware.bios_age",
            Category::Firmware,
            "BIOS Age",
            "WMI returned no BIOS info",
        );
    };

    let Some(date) = bios.release_date else {
        return Finding::unknown(
            "firmware.bios_age",
            Category::Firmware,
            "BIOS Age",
            "BIOS release date not reported",
        );
    };

    let now = chrono::Utc::now();
    let total_months = (now.year() - date.0.year()) * 12 + (now.month() as i32 - date.0.month() as i32);
    let years = total_months / 12;
    let date_str = date.0.format("%Y-%m-%d").to_string();
    let version = bios.smbios_bios_version.unwrap_or_else(|| "?".into());
    let vendor = bios.manufacturer.unwrap_or_else(|| "?".into());

    // Severity buckets:
    //   < 12 months → OK (current cycle)
    //   12-24 months → Info (vendor probably has a newer one with AGESA / microcode / Secure Boot key updates)
    //   24-36 months → Warning (definitely behind on important updates)
    //   > 36 months → Warning (very stale)
    if total_months >= 36 {
        Finding {
            id: "firmware.bios_age".into(),
            category: Category::Firmware,
            severity: Severity::Warning,
            title: format!("BIOS is {} years old — very stale", years),
            summary: format!("{} {} (released {}). Three+ years behind, almost certainly missing AGESA microcode, security patches, memory training updates, and Secure Boot keys.", vendor, version, date_str),
            detail: "Motherboard makers ship BIOS updates that improve memory compatibility (often unlocking faster XMP/EXPO profiles), patch microcode for CPU vulnerabilities, and refresh Secure Boot keys (Microsoft rotates them periodically). Three years is a long time to skip.".into(),
            fix_steps: vec![
                "Check your motherboard maker's website for latest BIOS for your exact model".into(),
                "Read the changelog — newer is not always better; only update if there are relevant fixes".into(),
                "Many modern boards have BIOS Flashback (USB) — safest way to flash".into(),
                "Never interrupt power during a BIOS flash".into(),
            ],
            estimated_gain: Some("Stability, sometimes faster RAM compatibility".into()),
            safety_note: Some("⚠ BIOS flashing carries small but real bricking risk. Only flash if there's a benefit you need.".into()),
            doc_url: None,
            current_value: Some(format!("{} (age {} yrs)", date_str, years)),
            expected_value: Some("Within last 2-3 years".into()),
            auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "firmware.bios_age",
            Category::Firmware,
            "BIOS Age",
            &format!("{} (released {}, {} years old) — recent enough", version, date_str, years),
        );
        f.current_value = Some(date_str);
        f
    }
}
