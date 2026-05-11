// Auto-apply implementations for fixable findings. Each apply_* function:
//   1. Captures the current registry value (so we know what changed)
//   2. Writes the new value
//   3. Returns ApplyResult with previous + new values and whether a restart/relog is needed
//
// Strict scope rules:
//   - HKCU writes only (no admin escalation needed) for v0.2.0
//   - HKLM writes deferred until we add an elevation prompt UI
//   - Pure registry writes — no scripts, no executables, no system changes beyond the
//     specific value. Easy to revert by re-running with the previous value.

use serde::{Deserialize, Serialize};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ApplyResult {
    pub success: bool,
    pub message: String,
    pub previous_value: Option<String>,
    pub new_value: Option<String>,
    pub restart_required: bool,
    /// Hint for the UI to nudge a re-scan after this fix lands
    pub rescan_recommended: bool,
}

pub fn apply_fix(finding_id: &str) -> Result<ApplyResult, String> {
    match finding_id {
        "windows.gamemode" => apply_game_mode_on(),
        "system.mouse_precision" => apply_mouse_precision_off(),
        "system.gamedvr" => apply_gamedvr_off(),
        _ => Err(format!(
            "No automatic fix available for finding '{}' yet — follow the manual steps in the card",
            finding_id
        )),
    }
}

// === Game Mode (HKCU) ===
fn apply_game_mode_on() -> Result<ApplyResult, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\GameBar")
        .map_err(|e| format!("Open GameBar key: {e}"))?;
    let prev: u32 = key.get_value("AutoGameModeEnabled").unwrap_or(0);
    if prev == 1 {
        return Ok(ApplyResult {
            success: true,
            message: "Game Mode is already on — no change".into(),
            previous_value: Some("1".into()),
            new_value: Some("1".into()),
            restart_required: false,
            rescan_recommended: false,
        });
    }
    key.set_value("AutoGameModeEnabled", &1u32)
        .map_err(|e| format!("Write AutoGameModeEnabled: {e}"))?;
    Ok(ApplyResult {
        success: true,
        message: "Game Mode enabled. No restart needed.".into(),
        previous_value: Some(prev.to_string()),
        new_value: Some("1".into()),
        restart_required: false,
        rescan_recommended: true,
    })
}

// === Mouse Pointer Precision off (HKCU) ===
fn apply_mouse_precision_off() -> Result<ApplyResult, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Control Panel\Mouse")
        .map_err(|e| format!("Open Mouse key: {e}"))?;
    let prev: String = key.get_value("MouseSpeed").unwrap_or_else(|_| "1".to_string());
    key.set_value("MouseSpeed", &"0".to_string())
        .map_err(|e| format!("Write MouseSpeed: {e}"))?;
    key.set_value("MouseThreshold1", &"0".to_string())
        .map_err(|e| format!("Write MouseThreshold1: {e}"))?;
    key.set_value("MouseThreshold2", &"0".to_string())
        .map_err(|e| format!("Write MouseThreshold2: {e}"))?;
    Ok(ApplyResult {
        success: true,
        message: "Pointer precision disabled. Sign out and back in (or restart) for it to take effect everywhere.".into(),
        previous_value: Some(format!("MouseSpeed={}", prev)),
        new_value: Some("MouseSpeed=0, Thresholds=0".into()),
        restart_required: false,
        rescan_recommended: true,
    })
}

// === Game DVR background recording off (HKCU) ===
fn apply_gamedvr_off() -> Result<ApplyResult, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    let (gcs, _) = hkcu
        .create_subkey(r"System\GameConfigStore")
        .map_err(|e| format!("Open GameConfigStore: {e}"))?;
    let prev_dvr: u32 = gcs.get_value("GameDVR_Enabled").unwrap_or(1);
    gcs.set_value("GameDVR_Enabled", &0u32)
        .map_err(|e| format!("Write GameDVR_Enabled: {e}"))?;

    let (dvr, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\GameDVR")
        .map_err(|e| format!("Open GameDVR: {e}"))?;
    let prev_bg: u32 = dvr.get_value("HistoricalCaptureEnabled").unwrap_or(0);
    dvr.set_value("HistoricalCaptureEnabled", &0u32)
        .map_err(|e| format!("Write HistoricalCaptureEnabled: {e}"))?;

    Ok(ApplyResult {
        success: true,
        message: "Background game recording disabled. You can still record manually with Win+G.".into(),
        previous_value: Some(format!("DVR={}, Background={}", prev_dvr, prev_bg)),
        new_value: Some("DVR=0, Background=0".into()),
        restart_required: false,
        rescan_recommended: true,
    })
}
