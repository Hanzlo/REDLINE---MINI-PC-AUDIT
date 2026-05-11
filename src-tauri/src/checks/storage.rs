use super::wmi_util::{wmi_query, wmi_query_namespace};
use super::{Category, Finding, Severity};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32LogicalDisk {
    device_id: Option<String>,
    size: Option<u64>,
    free_space: Option<u64>,
    drive_type: Option<u32>, // 3 = local
    file_system: Option<String>,
    volume_name: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
struct MsftPhysicalDisk {
    friendly_name: Option<String>,
    media_type: Option<u16>, // 3 = HDD, 4 = SSD, 5 = SCM
    bus_type: Option<u16>,   // 17 = NVMe, 11 = SATA, 7 = USB
    size: Option<u64>,
    health_status: Option<u16>, // 0 = healthy, 1 = warning, 2 = unhealthy
}

fn query_logical_disks() -> Result<Vec<Win32LogicalDisk>, String> {
    wmi_query::<Win32LogicalDisk>("SELECT DeviceID, Size, FreeSpace, DriveType, FileSystem, VolumeName FROM Win32_LogicalDisk WHERE DriveType = 3")
}

fn query_physical_disks() -> Result<Vec<MsftPhysicalDisk>, String> {
    wmi_query_namespace::<MsftPhysicalDisk>(
        r"root\Microsoft\Windows\Storage",
        "SELECT FriendlyName, MediaType, BusType, Size, HealthStatus FROM MSFT_PhysicalDisk",
    )
}

/// Drive >85% full check — SSD performance degrades, system gets sluggish
pub fn check_drive_full() -> Finding {
    let disks = match query_logical_disks() {
        Ok(d) => d,
        Err(e) => {
            return Finding::unknown("storage.full", Category::Storage, "Drive Free Space", &e)
        }
    };

    let mut worst_pct = 0.0f32;
    let mut worst_id = String::new();
    let mut details = Vec::new();
    for d in &disks {
        let (Some(size), Some(free), Some(id)) = (d.size, d.free_space, d.device_id.clone()) else {
            continue;
        };
        if size == 0 {
            continue;
        }
        let used_pct = ((size - free) as f32 / size as f32) * 100.0;
        details.push(format!(
            "{} {:.0}% full ({:.1}/{:.1} GB used)",
            id,
            used_pct,
            (size - free) as f32 / 1_073_741_824.0,
            size as f32 / 1_073_741_824.0
        ));
        if used_pct > worst_pct {
            worst_pct = used_pct;
            worst_id = id;
        }
    }

    if worst_pct >= 85.0 {
        let sev = if worst_pct >= 95.0 {
            Severity::Critical
        } else {
            Severity::Warning
        };
        Finding {
            id: "storage.full".into(),
            category: Category::Storage,
            severity: sev,
            title: format!("Drive {} is {:.0}% Full", worst_id, worst_pct),
            summary: "SSDs slow down significantly when nearly full — both reads and writes degrade as the drive struggles to find free blocks.".into(),
            detail: "Below ~15% free, SSD garbage collection can't keep up. Wear leveling burns through free space and write speeds can halve. HDDs slow even earlier as the head moves further to find free sectors.".into(),
            fix_steps: vec![
                "Open Settings → System → Storage → Cleanup recommendations".into(),
                "Uninstall games you haven't played in 6+ months (Steam → Library → right-click → Uninstall)".into(),
                "Move large game installs to a secondary drive".into(),
                "Run Disk Cleanup (cleanmgr.exe) and clear temp files".into(),
            ],
            estimated_gain: Some("Restored SSD performance, less stutter".into()),
            safety_note: Some("Safe — uninstalling games doesn't delete cloud saves.".into()),
            doc_url: None,
            current_value: Some(details.join(" · ")),
            expected_value: Some("<85% used per drive".into()),
            auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "storage.full",
            Category::Storage,
            "Drive Free Space",
            "All drives have healthy headroom",
        );
        f.current_value = Some(details.join(" · "));
        f
    }
}

/// Storage type audit — flag HDD use, suggest NVMe upgrade if SATA-only
pub fn check_storage_types() -> Finding {
    let disks = match query_physical_disks() {
        Ok(d) => d,
        Err(e) => {
            return Finding::unknown(
                "storage.types",
                Category::Storage,
                "Storage Hardware",
                &format!("WMI Storage namespace: {}", e),
            )
        }
    };

    if disks.is_empty() {
        return Finding::unknown(
            "storage.types",
            Category::Storage,
            "Storage Hardware",
            "No physical disks reported",
        );
    }

    let mut has_nvme = false;
    let mut has_ssd_sata = false;
    let mut has_hdd = false;
    let mut hdd_names = Vec::new();
    let mut details = Vec::new();
    let mut unhealthy: Vec<String> = Vec::new();

    for d in &disks {
        let media = d.media_type.unwrap_or(0);
        let bus = d.bus_type.unwrap_or(0);
        let name = d.friendly_name.clone().unwrap_or_else(|| "Unknown".into());
        let size_gb = d.size.unwrap_or(0) as f32 / 1_073_741_824.0;
        // BusType: 7 = USB, 8 = iSCSI, 9 = SAS, 11 = SATA, 17 = NVMe, 18 = SD, 19 = MMC
        let kind = match (media, bus) {
            (_, 7) => "External (USB)",
            (_, 18) | (_, 19) => "Removable",
            (4, 17) => {
                has_nvme = true;
                "NVMe SSD"
            }
            (4, _) => {
                has_ssd_sata = true;
                "SATA SSD"
            }
            (3, _) => {
                has_hdd = true;
                hdd_names.push(name.clone());
                "HDD"
            }
            _ => "Unknown",
        };
        details.push(format!("{} ({:.0} GB) — {}", name, size_gb, kind));

        // Skip health check on external/removable — those drives spend most of their life unplugged
        // and SMART can be unreliable through USB bridges.
        if bus != 7 && bus != 18 && bus != 19 && d.health_status.unwrap_or(0) > 0 {
            unhealthy.push(name);
        }
    }

    if !unhealthy.is_empty() {
        return Finding {
            id: "storage.types".into(),
            category: Category::Storage,
            severity: Severity::Critical,
            title: "Drive Health Warning".into(),
            summary: format!(
                "SMART reports issues on: {}. Back up important data NOW.",
                unhealthy.join(", ")
            ),
            detail: "Windows Storage subsystem flagged these drives. They may still work but failure is more likely. Backup priority: documents, photos, save games, then larger media.".into(),
            fix_steps: vec![
                "Back up important data immediately to a different drive or cloud".into(),
                "Run a full SMART check with CrystalDiskInfo".into(),
                "Plan replacement — drives can fail with no further warning".into(),
            ],
            estimated_gain: Some("Avoiding total data loss".into()),
            safety_note: None,
            doc_url: None,
            current_value: Some(format!("Unhealthy: {}", unhealthy.join(", "))),
            expected_value: Some("All drives healthy".into()),
            auto_fix: None,
        };
    }

    if has_hdd {
        Finding {
            id: "storage.types".into(),
            category: Category::Storage,
            severity: Severity::Warning,
            title: "HDD Detected — Move Games to SSD".into(),
            summary: format!(
                "Mechanical hard drive detected: {}. Anything installed there will load 5-20× slower than SSD.",
                hdd_names.join(", ")
            ),
            detail: "Modern games stream textures and assets continuously. On an HDD this causes texture pop-in, stutter when entering new areas, and very long load times. Move at least your most-played games to SSD.".into(),
            fix_steps: vec![
                "Steam: Library → right-click game → Properties → Local files → Move install folder".into(),
                "Epic: Library → game → ⋯ → Move".into(),
                "Xbox/MS Store: Apps & features → game → Move".into(),
                "If no SSD installed: prioritize a 1TB NVMe (cheap and easy upgrade)".into(),
            ],
            estimated_gain: Some("5–20× faster load times, no texture stutter".into()),
            safety_note: Some("Safe — built-in store features, no manual file moves needed.".into()),
            doc_url: None,
            current_value: Some(details.join(" · ")),
            expected_value: Some("All games on SSD/NVMe".into()),
            auto_fix: None,
        }
    } else if has_ssd_sata && !has_nvme {
        Finding {
            id: "storage.types".into(),
            category: Category::Storage,
            severity: Severity::Info,
            title: "SATA SSD Only — Consider NVMe".into(),
            summary: "All drives are SATA SSDs. NVMe is 5-7× faster sequential and is now nearly the same price.".into(),
            detail: "Most desktops 2018+ have at least one M.2 slot. NVMe gives faster boot, faster game loads, and is required for DirectStorage.".into(),
            fix_steps: vec![
                "Check motherboard manual for M.2 slot location".into(),
                "Buy a Gen4 NVMe (1TB ≈ $60-80, big quality jump)".into(),
                "Clone or fresh-install Windows to it for max benefit".into(),
            ],
            estimated_gain: Some("Faster boot + load times, DirectStorage support".into()),
            safety_note: None,
            doc_url: None,
            current_value: Some(details.join(" · ")),
            expected_value: Some("At least one NVMe".into()),
            auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "storage.types",
            Category::Storage,
            "Storage Hardware",
            "Modern NVMe storage detected",
        );
        f.current_value = Some(details.join(" · "));
        f
    }
}
