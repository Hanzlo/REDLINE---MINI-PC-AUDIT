mod checks;

use checks::apply::ApplyResult;
use checks::{Finding, ScanReport};

#[tauri::command]
fn apply_fix(finding_id: String) -> Result<ApplyResult, String> {
    checks::apply::apply_fix(&finding_id)
}

#[tauri::command]
fn scan_system() -> Result<ScanReport, String> {
    let mut findings: Vec<Finding> = Vec::new();

    // Single vendor-SDK query, shared by gpu_health checks AND surfaced as live telemetry
    let mut gpu_live = checks::gpu_vendor::query_primary_gpu();
    // Override the vendor-SDK PCIe values with Windows PnP — vastly more reliable, especially
    // on AMD where ADL's PMLOG_BUS_SPEED gives wrong values on RDNA3. PnP also gives us the
    // hardware MAX (what GPU + slot + BIOS combine to actually support), removing reliance on
    // our hardcoded model→expected-gen table.
    if let Some(pcie) = checks::pcie::query_gpu_pcie() {
        if pcie.current_gen.is_some() {
            gpu_live.pcie_gen = pcie.current_gen;
        }
        if pcie.current_width.is_some() {
            gpu_live.pcie_width = pcie.current_width;
        }
        gpu_live.pcie_max_gen = pcie.max_gen;
        gpu_live.pcie_max_width = pcie.max_width;
    }

    // Memory
    findings.push(checks::memory::check_xmp());
    findings.push(checks::memory::check_channels());
    findings.push(checks::memory::check_mismatch());
    findings.push(checks::memory::check_ddr_platform());

    // Display / GPU
    findings.push(checks::display::check_gpu_summary());
    findings.push(checks::display::check_display_routing());
    findings.push(checks::display::check_igpu_coexistence());
    findings.push(checks::display::check_resizable_bar());
    findings.push(checks::display::check_refresh_rate());
    findings.push(checks::gpu_health::check_telemetry(&gpu_live));
    findings.push(checks::gpu_health::check_pcie_link(&gpu_live));

    // Windows OS
    findings.push(checks::windows_settings::check_vbs());
    findings.push(checks::windows_settings::check_hags());
    findings.push(checks::windows_settings::check_game_mode());
    findings.push(checks::windows_settings::check_power_plan());
    findings.push(checks::updates::check_pending_updates());
    findings.push(checks::system_misc::check_reboot_pending());
    findings.push(checks::system_misc::check_mouse_precision());
    findings.push(checks::system_misc::check_gamedvr_recording());

    // Storage
    findings.push(checks::storage::check_drive_full());
    findings.push(checks::storage::check_storage_types());
    findings.push(checks::system_misc::check_storage_sense());
    findings.push(checks::games::check_steam_games());

    // Firmware + drivers
    findings.push(checks::firmware::check_firmware_mode());
    findings.push(checks::firmware::check_bios_age());
    findings.push(checks::drivers::check_gpu_driver_age());
    findings.push(checks::drivers::check_chipset_driver_age());

    // Background
    findings.push(checks::startup::check_startup_apps());
    findings.push(checks::network::check_network_link_speed());

    let system = checks::firmware::get_system_summary();

    Ok(ScanReport {
        timestamp_ms: chrono::Utc::now().timestamp_millis(),
        findings,
        system,
        gpu_live,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![scan_system, apply_fix])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
