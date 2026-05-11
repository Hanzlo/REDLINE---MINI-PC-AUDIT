use super::wmi_util::wmi_query;
use super::{Category, Finding, Severity};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct GpuDriverRow {
    name: Option<String>,
    driver_version: Option<String>,
    driver_date: Option<wmi::WMIDateTime>,
}

// Use Option<String> for DriverDate here because some installed drivers report malformed
// CIM_DATETIME strings (placeholders like `00000000000000.000000+***`) which would crash
// the strict `WMIDateTime` deserializer and abort the entire query.
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct PnpSignedDriverLenient {
    device_name: Option<String>,
    driver_provider_name: Option<String>,
    driver_version: Option<String>,
    driver_date: Option<String>,
    manufacturer: Option<String>,
}

fn months_old(date: &wmi::WMIDateTime) -> i64 {
    let now = Utc::now();
    let dur = now.signed_duration_since(date.0);
    dur.num_days() / 30
}

/// Parse a CIM_DATETIME string (yyyymmddHHMMSS.mmmmmm±UUU) into a UTC datetime.
/// Returns None for any malformed input rather than panicking.
fn parse_cim_datetime(s: &str) -> Option<DateTime<Utc>> {
    if s.len() < 14 {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(4..6)?.parse().ok()?;
    let day: u32 = s.get(6..8)?.parse().ok()?;
    let hour: u32 = s.get(8..10)?.parse().ok()?;
    let minute: u32 = s.get(10..12)?.parse().ok()?;
    let second: u32 = s.get(12..14)?.parse().ok()?;
    if month == 0 || day == 0 || year < 1980 {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let dt = date.and_hms_opt(hour, minute, second)?;
    Some(NaiveDateTime::and_utc(&dt))
}

fn months_old_str(date_str: &str) -> Option<i64> {
    let dt = parse_cim_datetime(date_str)?;
    Some(Utc::now().signed_duration_since(dt).num_days() / 30)
}

/// GPU driver age. NVIDIA / AMD / Intel ship monthly to quarterly cadence.
/// Severity buckets are based on those release cadences:
///   < 4 months  → OK
///   4–9 months  → Info
///   9–18 months → Warning
///   > 18 months → Critical
pub fn check_gpu_driver_age() -> Finding {
    let gpus: Vec<GpuDriverRow> = match wmi_query(
        "SELECT Name, DriverVersion, DriverDate FROM Win32_VideoController",
    ) {
        Ok(v) => v,
        Err(e) => {
            return Finding::unknown("drivers.gpu", Category::Gpu, "GPU Driver", &e);
        }
    };

    // Pick the freshest physical-GPU driver
    let mut newest: Option<&GpuDriverRow> = None;
    for g in &gpus {
        let n = g.name.as_deref().unwrap_or("").to_lowercase();
        if n.contains("basic display") || n.contains("microsoft basic") || n.contains("idd") {
            continue;
        }
        match (newest, g.driver_date.as_ref()) {
            (None, Some(_)) => newest = Some(g),
            (Some(prev), Some(d)) => {
                if let Some(prev_d) = prev.driver_date.as_ref() {
                    if d.0 > prev_d.0 {
                        newest = Some(g);
                    }
                }
            }
            _ => {}
        }
    }

    let Some(gpu) = newest else {
        return Finding::unknown(
            "drivers.gpu",
            Category::Gpu,
            "GPU Driver",
            "No physical GPU driver found in WMI",
        );
    };
    let Some(date) = gpu.driver_date.as_ref() else {
        return Finding::unknown(
            "drivers.gpu",
            Category::Gpu,
            "GPU Driver",
            "WMI did not report a driver date",
        );
    };

    let months = months_old(date);
    let date_str = date.0.format("%Y-%m-%d").to_string();
    let version = gpu.driver_version.clone().unwrap_or_else(|| "?".into());
    let gpu_name = gpu.name.clone().unwrap_or_else(|| "GPU".into());

    let (severity, title, summary) = match months {
        m if m < 4 => (
            Severity::Ok,
            "GPU Driver Recent".to_string(),
            format!("{} ({} months old) — recent enough", date_str, m),
        ),
        m if m < 9 => (
            Severity::Info,
            "GPU Driver Getting Stale".to_string(),
            format!(
                "Driver from {} is {} months old. Newer game-ready drivers usually exist — quick to refresh.",
                date_str, m
            ),
        ),
        m if m < 18 => (
            Severity::Warning,
            "GPU Driver Outdated".to_string(),
            format!(
                "Driver is {} months old ({}). You're missing many months of game-specific fixes and perf optimizations.",
                m, date_str
            ),
        ),
        m => (
            Severity::Critical,
            "GPU Driver Very Outdated".to_string(),
            format!(
                "Driver is {} months old ({}). Strongly consider updating — old drivers can cause crashes and lose 5–20% performance in newer games.",
                m, date_str
            ),
        ),
    };

    if severity == Severity::Ok {
        let mut f = Finding::ok("drivers.gpu", Category::Gpu, &title, &summary);
        f.current_value = Some(format!("{} · v{} · {}", gpu_name, version, date_str));
        f
    } else {
        Finding {
            id: "drivers.gpu".into(),
            category: Category::Gpu,
            severity,
            title,
            summary,
            detail: "GPU vendor driver releases ship roughly monthly with game-ready optimizations, bug fixes, and security patches. Skipping a year of updates can mean significant performance loss in newer titles.".into(),
            fix_steps: vec![
                "NVIDIA: download from nvidia.com/Download/index.aspx (or use the NVIDIA App)".into(),
                "AMD: download from amd.com/en/support (or use AMD Software → Settings → System)".into(),
                "Intel: arc.intel.com / use Intel Driver & Support Assistant".into(),
                "Tip: 'Game Ready' / 'Adrenalin Optimized' drivers prioritize gaming, 'Studio' drivers prioritize creator app stability".into(),
            ],
            estimated_gain: Some("Up to 5–20% in newer games + bug fixes".into()),
            safety_note: Some("Safe — vendor drivers are well-tested. Use 'Custom install' → 'Clean install' if upgrading after a long gap.".into()),
            doc_url: None,
            current_value: Some(format!("{} · v{} · {}", gpu_name, version, date_str)),
            expected_value: Some("< 4 months old".into()),
            auto_fix: None,
        }
    }
}

/// Chipset / system driver age — checks AMD or Intel system-class drivers and reports the
/// freshest install date. If even the newest is old, the chipset INF likely needs updating.
pub fn check_chipset_driver_age() -> Finding {
    // ClassGuid for "System" class is {4d36e97d-e325-11ce-bfc1-08002be10318}.
    // We deserialize DriverDate as Option<String> because some installed drivers report
    // placeholder/malformed CIM_DATETIME strings, which would otherwise abort the query.
    let drivers: Vec<PnpSignedDriverLenient> = match wmi_query(
        "SELECT DeviceName, DriverProviderName, DriverVersion, DriverDate, Manufacturer FROM Win32_PnPSignedDriver WHERE ClassGuid='{4d36e97d-e325-11ce-bfc1-08002be10318}'",
    ) {
        Ok(v) => v,
        Err(e) => {
            return Finding::unknown("drivers.chipset", Category::Firmware, "Chipset Driver", &e)
        }
    };

    // Filter to AMD/Intel chipset components only (skip Microsoft-generic)
    let chipset_drivers: Vec<&PnpSignedDriverLenient> = drivers
        .iter()
        .filter(|d| {
            let mfg = d.manufacturer.as_deref().unwrap_or("").to_lowercase();
            mfg.contains("amd")
                || mfg.contains("advanced micro")
                || mfg.contains("intel")
                || mfg.contains("nvidia")
        })
        .collect();

    if chipset_drivers.is_empty() {
        return Finding::unknown(
            "drivers.chipset",
            Category::Firmware,
            "Chipset Driver",
            "No vendor chipset drivers detected",
        );
    }

    // Parse each driver's date leniently and find the newest
    let parsed: Vec<(&PnpSignedDriverLenient, DateTime<Utc>)> = chipset_drivers
        .iter()
        .filter_map(|d| {
            let s = d.driver_date.as_deref()?;
            parse_cim_datetime(s).map(|dt| (*d, dt))
        })
        .collect();

    let Some((driver, date)) = parsed.iter().max_by_key(|(_, d)| *d).copied() else {
        return Finding::unknown(
            "drivers.chipset",
            Category::Firmware,
            "Chipset Driver",
            "Found chipset drivers but none had a parseable date",
        );
    };

    let months = months_old_str(driver.driver_date.as_deref().unwrap_or("")).unwrap_or(0);
    let date_str = date.format("%Y-%m-%d").to_string();
    let mfg = driver
        .manufacturer
        .clone()
        .unwrap_or_else(|| "Unknown".into());

    let (severity, title, summary) = match months {
        m if m < 12 => (
            Severity::Ok,
            "Chipset Drivers Recent".to_string(),
            format!("Newest {} chipset INF: {} ({} months old)", mfg, date_str, m),
        ),
        m if m < 24 => (
            Severity::Info,
            "Chipset Drivers Aging".to_string(),
            format!(
                "Newest {} chipset driver from {} is {} months old. Chipset INF usually updates 2–4× per year — worth a refresh.",
                mfg, date_str, m
            ),
        ),
        m => (
            Severity::Warning,
            "Chipset Drivers Outdated".to_string(),
            format!(
                "Newest chipset driver is {} months old. Outdated chipset INF can cause USB issues, slow CPU power transitions, and missed power-management features.",
                m
            ),
        ),
    };

    if severity == Severity::Ok {
        let mut f = Finding::ok("drivers.chipset", Category::Firmware, &title, &summary);
        f.current_value = Some(format!("{} · {}", mfg, date_str));
        f
    } else {
        Finding {
            id: "drivers.chipset".into(),
            category: Category::Firmware,
            severity,
            title,
            summary,
            detail: "Motherboard chipset drivers (AMD Chipset Drivers / Intel Chipset Device Software) install INF files for many platform devices: SMBus, PCIe controllers, PSP, sensor hub, etc. Updates usually ship 2-4 times per year and include power-management improvements + bug fixes.".into(),
            fix_steps: vec![
                "AMD: download AMD Chipset Drivers from amd.com/en/support (pick your CPU socket: AM4 / AM5)".into(),
                "Intel: use Intel Driver & Support Assistant, or download Intel Chipset Device Software for your platform".into(),
                "Run the installer → it auto-detects which components apply to your system".into(),
                "Reboot when finished".into(),
            ],
            estimated_gain: Some("Power-management fixes, USB stability, latency improvements".into()),
            safety_note: Some("Safe — vendor-supported, INF-only updates rarely cause issues.".into()),
            doc_url: None,
            current_value: Some(format!("Newest: {} · {}", mfg, date_str)),
            expected_value: Some("< 12 months old".into()),
            auto_fix: None,
        }
    }
}
