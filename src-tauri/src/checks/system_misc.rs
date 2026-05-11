// Small standalone checks that didn't merit their own module: pending reboot, mouse pointer
// precision, Game Bar background recording, Storage Sense aggressiveness, TPM status.

use super::{AutoFix, Category, Finding, Severity};
use winreg::enums::*;
use winreg::RegKey;

/// True if any of the standard Windows pending-reboot indicator keys exist.
fn reboot_pending_reasons() -> Vec<&'static str> {
    let mut reasons = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    if hklm
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
        .is_ok()
    {
        reasons.push("Component Based Servicing (Windows Update package staged)");
    }
    if hklm
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired")
        .is_ok()
    {
        reasons.push("Windows Update reboot required");
    }
    // PendingFileRenameOperations is a value, not a key
    if let Ok(sm) = hklm.open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager") {
        if sm.get_raw_value("PendingFileRenameOperations").is_ok() {
            reasons.push("Files queued to be renamed/replaced at next boot");
        }
    }
    // Domain-joined machines: ActiveComputerName != ComputerName means rename pending
    let active: Result<String, _> = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\ComputerName\ActiveComputerName")
        .and_then(|k| k.get_value("ComputerName"));
    let stored: Result<String, _> = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName")
        .and_then(|k| k.get_value("ComputerName"));
    if let (Ok(a), Ok(s)) = (active, stored) {
        if a != s {
            reasons.push("Computer rename pending");
        }
    }

    reasons
}

pub fn check_reboot_pending() -> Finding {
    let reasons = reboot_pending_reasons();
    if reasons.is_empty() {
        let mut f = Finding::ok(
            "system.reboot",
            Category::Windows,
            "Reboot Status",
            "No reboot pending",
        );
        f.current_value = Some("Clean".into());
        return f;
    }

    Finding {
        id: "system.reboot".into(),
        category: Category::Windows,
        severity: Severity::Warning,
        title: "Reboot Pending".into(),
        summary: format!(
            "Windows has {} pending change(s) waiting on a restart. Until you reboot, those changes are in limbo.",
            reasons.len()
        ),
        detail: format!(
            "Pending reasons:\n{}",
            reasons.iter().map(|r| format!("• {}", r)).collect::<Vec<_>>().join("\n")
        ),
        fix_steps: vec![
            "Save your work".into(),
            "Start → Power → Restart (NOT Shut down — Win11 fast-startup makes shutdown skip a real boot)".into(),
            "After restart, run REDLINE again — many findings can shift after pending updates apply".into(),
        ],
        estimated_gain: Some("Stability + applies any pending fixes".into()),
        safety_note: Some("Safe — just a restart.".into()),
        doc_url: None,
        current_value: Some(format!("{} pending change(s)", reasons.len())),
        expected_value: Some("None".into()),
        auto_fix: None,
    }
}

/// "Enhance pointer precision" — Windows mouse acceleration. ON by default. For competitive
/// FPS, disabling gives consistent muscle memory (mouse movement always covers same cm-on-mat
/// → same pixel distance on screen). Other use cases: doesn't matter.
pub fn check_mouse_precision() -> Finding {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // MouseSpeed: 0 = no acceleration, 1 = 2x, 2 = 4x. 0 = "Enhance pointer precision" off.
    let mouse_speed: u32 = hkcu
        .open_subkey(r"Control Panel\Mouse")
        .and_then(|k| k.get_value::<String, _>("MouseSpeed"))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);

    if mouse_speed == 0 {
        let mut f = Finding::ok(
            "system.mouse_precision",
            Category::Windows,
            "Mouse Pointer Precision",
            "Off — consistent mouse movement (good for FPS gaming)",
        );
        f.current_value = Some("Off (MouseSpeed=0)".into());
        f
    } else {
        Finding {
            id: "system.mouse_precision".into(),
            category: Category::Windows,
            severity: Severity::Info,
            title: "Mouse Pointer Precision Enabled".into(),
            summary: "Windows is applying mouse acceleration — same physical movement covers different screen distances depending on speed. Bad for competitive FPS, fine for everything else.".into(),
            detail: "If you don't play competitive shooters (Valorant, CS2, Apex, Overwatch), ignore this. If you do, every pro disables it for consistent aim.".into(),
            fix_steps: vec![
                "Settings → Bluetooth & devices → Mouse → Additional mouse settings".into(),
                "Pointer Options tab → uncheck 'Enhance pointer precision'".into(),
                "Apply".into(),
            ],
            estimated_gain: Some("Consistent aim in FPS games".into()),
            safety_note: Some("Safe — toggleable any time.".into()),
            doc_url: None,
            current_value: Some(format!("On (MouseSpeed={})", mouse_speed)),
            expected_value: Some("Off (MouseSpeed=0) for FPS".into()),
            auto_fix: Some(AutoFix {
                label: "Disable acceleration".into(),
                requires_admin: false,
                restart_required: false,
            }),
        }
    }
}

/// Game Bar background recording (the "Record what just happened" feature). When on, Windows
/// is constantly recording the last N seconds of the focused game — measurable CPU/disk cost.
pub fn check_gamedvr_recording() -> Finding {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let dvr_enabled: u32 = hkcu
        .open_subkey(r"System\GameConfigStore")
        .and_then(|k| k.get_value("GameDVR_Enabled"))
        .unwrap_or(1); // Default is enabled
    let bg_recording: u32 = hkcu
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\GameDVR")
        .and_then(|k| k.get_value("HistoricalCaptureEnabled"))
        .unwrap_or(0);

    if dvr_enabled == 0 || bg_recording == 0 {
        let mut f = Finding::ok(
            "system.gamedvr",
            Category::Windows,
            "Game DVR Background Recording",
            "Off — no constant background capture",
        );
        f.current_value = Some(format!("DVR={}, Background={}", dvr_enabled, bg_recording));
        f
    } else {
        Finding {
            id: "system.gamedvr".into(),
            category: Category::Windows,
            severity: Severity::Info,
            title: "Game DVR Background Recording On".into(),
            summary: "Windows Game Bar is constantly recording the last few minutes of gameplay so you can save clips after the fact. Costs CPU + disk continuously.".into(),
            detail: "If you actively use the 'Record that' / clip-saving feature, leave it on. If you've never used it, turn off background recording to recover the cycles.".into(),
            fix_steps: vec![
                "Settings → Gaming → Captures → 'Record what happened'".into(),
                "Toggle 'Record what happened' OFF".into(),
                "(You can still manually start a recording with Win+G if needed)".into(),
            ],
            estimated_gain: Some("1–3% CPU + reduced disk writes".into()),
            safety_note: Some("Safe — only disables passive recording, not on-demand capture.".into()),
            doc_url: None,
            current_value: Some("Background recording on".into()),
            expected_value: Some("Off if you don't use clip-saving".into()),
            auto_fix: Some(AutoFix {
                label: "Disable background recording".into(),
                requires_admin: false,
                restart_required: false,
            }),
        }
    }
}

/// Storage Sense — Windows' built-in cleanup. Default is fine, but if set to delete temp
/// files aggressively (every day, including DirectX shader caches), games stutter on launch
/// while shaders re-compile.
pub fn check_storage_sense() -> Finding {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let policy = hkcu.open_subkey(
        r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy",
    );
    let Ok(policy) = policy else {
        // No Storage Sense policy = not configured = off
        let mut f = Finding::ok(
            "system.storage_sense",
            Category::Storage,
            "Storage Sense",
            "Not configured (default off)",
        );
        f.current_value = Some("Off".into());
        return f;
    };

    let enabled: u32 = policy.get_value("01").unwrap_or(0);
    if enabled != 1 {
        let mut f = Finding::ok(
            "system.storage_sense",
            Category::Storage,
            "Storage Sense",
            "Off",
        );
        f.current_value = Some("Off".into());
        return f;
    }

    // Frequency: 0 = when low on space (default), 1 = daily, 7 = weekly, 30 = monthly
    let cadence: u32 = policy.get_value("2048").unwrap_or(0);
    let cleanup_temp: u32 = policy.get_value("04").unwrap_or(0);

    let cadence_label = match cadence {
        0 => "when low on space",
        1 => "daily",
        7 => "weekly",
        30 => "monthly",
        _ => "custom",
    };

    if cadence == 1 && cleanup_temp == 1 {
        Finding {
            id: "system.storage_sense".into(),
            category: Category::Storage,
            severity: Severity::Info,
            title: "Storage Sense Running Daily".into(),
            summary: "Storage Sense is configured to delete temp files daily, which can include DirectX shader caches — games stutter on launch the day after a cleanup until shaders re-compile.".into(),
            detail: "Daily cleanup is overkill on healthy systems. Cleanup 'when low on space' or weekly is plenty. Specifically the temp-files cleanup category includes shader caches, browser caches, and recycle bin — none urgently need daily attention.".into(),
            fix_steps: vec![
                "Settings → System → Storage → Storage Sense → Configure or run now".into(),
                "Set 'Run Storage Sense' to 'Every week' or 'When my free disk space is low'".into(),
                "Optionally exclude DirectX cache folders (advanced)".into(),
            ],
            estimated_gain: Some("Eliminates day-after-cleanup shader-recompile stutter".into()),
            safety_note: Some("Safe — Microsoft-supported toggle.".into()),
            doc_url: None,
            current_value: Some(format!("On, runs {}, cleans temp files", cadence_label)),
            expected_value: Some("Off / weekly / when low on space".into()),
        auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "system.storage_sense",
            Category::Storage,
            "Storage Sense",
            &format!("On ({}), reasonable cadence", cadence_label),
        );
        f.current_value = Some(format!("On, {}", cadence_label));
        f
    }
}

// TPM check removed — not gaming-relevant, and Win32_Tpm namespace requires elevation
// to read on most systems, producing confusing false-negative "Not detected" findings.
