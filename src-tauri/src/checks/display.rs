use super::firmware::is_uefi;
use super::wmi_util::wmi_query;
use super::{Category, Finding, Severity};
use serde::Deserialize;
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplaySettingsExW, DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
};

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct MonitorInfo {
    device_name: String,
    adapter_name: String,
    current_refresh_hz: u32,
    max_refresh_hz: u32,
    width: u32,
    height: u32,
}

/// Returns true if the GPU model name matches a known integrated graphics part.
/// Handles iGPU naming across Intel (UHD/HD/Iris/Iris Xe) and AMD APU integrated Radeon
/// (Vega 3-11, base "Radeon Graphics" without an RX prefix, RDNA2 iGPUs in 6000G/7000-series).
/// Excludes Intel Arc — that's discrete despite the Intel branding.
pub fn is_igpu(name: &str) -> bool {
    let n = name.to_lowercase();
    if n.contains("arc ") || n.contains("battlemage") {
        return false;
    }
    n.contains("intel uhd")
        || n.contains("intel hd graphics")
        || n.contains("iris xe")
        || n.contains("iris plus")
        || n.contains("iris pro")
        || (n.contains("amd radeon") && !n.contains("rx ") && !n.contains("pro w"))
        || n.contains("vega 3")
        || n.contains("vega 6")
        || n.contains("vega 7")
        || n.contains("vega 8")
        || n.contains("vega 10")
        || n.contains("vega 11")
}

/// True if the GPU model name matches a discrete card.
pub fn is_dgpu(name: &str) -> bool {
    let n = name.to_lowercase();
    if n.contains("basic display") || n.contains("microsoft basic") {
        return false;
    }
    n.contains("rtx ")
        || n.contains("gtx ")
        || n.contains("rx ")
        || n.contains("arc ")
        || n.contains("battlemage")
        || n.contains("nvidia geforce")
        || n.contains("quadro")
        || n.contains("tesla ")
        || n.contains("titan ")
        || n.contains("amd radeon pro w")
}

fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors = Vec::new();
    let mut device_index = 0u32;

    loop {
        let mut display: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        display.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), device_index, &mut display, 0) };
        if ok == 0 {
            break;
        }
        device_index += 1;

        // Skip mirroring / inactive
        const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP: u32 = 0x1;
        const DISPLAY_DEVICE_MIRRORING_DRIVER: u32 = 0x8;
        if display.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
            continue;
        }
        if display.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }

        let device_name = String::from_utf16_lossy(
            &display.DeviceName[..display.DeviceName.iter().position(|&c| c == 0).unwrap_or(32)],
        );
        let adapter_name = String::from_utf16_lossy(
            &display.DeviceString
                [..display.DeviceString.iter().position(|&c| c == 0).unwrap_or(128)],
        );

        // Current settings
        let mut current: DEVMODEW = unsafe { std::mem::zeroed() };
        current.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let got_current = unsafe {
            EnumDisplaySettingsExW(
                display.DeviceName.as_ptr(),
                ENUM_CURRENT_SETTINGS,
                &mut current,
                0,
            )
        };
        if got_current == 0 {
            continue;
        }

        // Find max refresh at the current resolution
        let mut mode_index = 0u32;
        let mut max_refresh = current.dmDisplayFrequency;
        loop {
            let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
            mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            let got = unsafe {
                EnumDisplaySettingsExW(display.DeviceName.as_ptr(), mode_index, &mut mode, 0)
            };
            if got == 0 {
                break;
            }
            if mode.dmPelsWidth == current.dmPelsWidth
                && mode.dmPelsHeight == current.dmPelsHeight
                && mode.dmDisplayFrequency > max_refresh
            {
                max_refresh = mode.dmDisplayFrequency;
            }
            mode_index += 1;
            if mode_index > 5000 {
                break;
            }
        }

        monitors.push(MonitorInfo {
            device_name,
            adapter_name,
            current_refresh_hz: current.dmDisplayFrequency,
            max_refresh_hz: max_refresh,
            width: current.dmPelsWidth,
            height: current.dmPelsHeight,
        });
    }

    monitors
}

/// Refresh rate check — flag if current is below max supported at current resolution.
pub fn check_refresh_rate() -> Finding {
    let monitors = enumerate_monitors();
    if monitors.is_empty() {
        return Finding::unknown(
            "display.refresh",
            Category::Display,
            "Refresh Rate",
            "No active displays detected",
        );
    }

    let mut underclocked: Vec<&MonitorInfo> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();
    for m in &monitors {
        summary_parts.push(format!(
            "{}×{} @ {}Hz (max {}Hz)",
            m.width, m.height, m.current_refresh_hz, m.max_refresh_hz
        ));
        if m.max_refresh_hz > m.current_refresh_hz + 5 {
            underclocked.push(m);
        }
    }

    if underclocked.is_empty() {
        let mut f = Finding::ok(
            "display.refresh",
            Category::Display,
            "Refresh Rate",
            &format!(
                "{} display(s) running at native refresh rate",
                monitors.len()
            ),
        );
        f.current_value = Some(summary_parts.join(", "));
        f
    } else {
        let first = underclocked[0];
        Finding {
            id: "display.refresh".into(),
            category: Category::Display,
            severity: Severity::Critical,
            title: "Display Below Max Refresh Rate".into(),
            summary: format!(
                "Display running at {} Hz but supports {} Hz at the current resolution.",
                first.current_refresh_hz, first.max_refresh_hz
            ),
            detail: "Windows often defaults a high-refresh monitor to 60Hz after a driver update or cable swap. You may have paid for a 144/165/240Hz panel and be using a fraction of it.".into(),
            fix_steps: vec![
                "Settings → System → Display → Advanced display".into(),
                "Pick the affected monitor".into(),
                format!("Set 'Choose a refresh rate' to {} Hz", first.max_refresh_hz),
                "If the max isn't shown, your cable may be the bottleneck (HDMI 1.4 caps at 60Hz @ 4K — use DisplayPort or HDMI 2.1)".into(),
            ],
            estimated_gain: Some("Massive perceived smoothness improvement".into()),
            safety_note: Some("Safe — using your monitor's certified mode.".into()),
            doc_url: None,
            current_value: Some(summary_parts.join(", ")),
            expected_value: Some(format!("{} Hz", first.max_refresh_hz)),
        auto_fix: None,
        }
    }
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32VideoController {
    name: Option<String>,
    adapter_ram: Option<u64>,
    driver_version: Option<String>,
    driver_date: Option<wmi::WMIDateTime>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct GpuNameOnly {
    name: Option<String>,
}

/// Returns label of detected ReBAR-capable GPU (e.g. "NVIDIA RTX 30 series or newer"), or None
/// if no installed GPU is in the supported generation.
fn detect_rebar_capable_gpu() -> Option<&'static str> {
    let gpus: Vec<GpuNameOnly> = wmi_query("SELECT Name FROM Win32_VideoController").ok()?;
    for g in &gpus {
        let n = g.name.as_deref().unwrap_or("").to_lowercase();
        if n.contains("basic display") || n.contains("microsoft basic") {
            continue;
        }
        // NVIDIA: Ampere (RTX 30) introduced ReBAR support, Ada (40) and Blackwell (50) inherit
        if n.contains("rtx 30")
            || n.contains("rtx 40")
            || n.contains("rtx 50")
            || n.contains("rtx a")
        {
            return Some("NVIDIA RTX 30 series or newer");
        }
        // AMD: RDNA2 (RX 6000) introduced Smart Access Memory; RDNA3 (7000) and onward keep it
        if n.contains("rx 6") || n.contains("rx 7") || n.contains("rx 8") || n.contains("rx 9") {
            return Some("AMD RX 6000 series or newer");
        }
        // Intel discrete GPUs all support ReBAR
        if n.contains("arc ") || n.contains("intel arc") {
            return Some("Intel Arc");
        }
    }
    None
}

/// Resizable BAR / Smart Access Memory check.
/// True ReBAR enabled/disabled status requires NVAPI (NVIDIA) or ADL/ADLX (AMD) FFI which is
/// out of scope for v0.1. Instead this surfaces whether the hardware *supports* ReBAR plus the
/// boot-mode prerequisite, with explicit verification + enablement instructions.
pub fn check_resizable_bar() -> Finding {
    let Some(gpu_label) = detect_rebar_capable_gpu() else {
        return Finding::ok(
            "display.rebar",
            Category::Gpu,
            "Resizable BAR",
            "GPU is older than the ReBAR-supported generation — not applicable",
        );
    };

    if !is_uefi() {
        return Finding {
            id: "display.rebar".into(),
            category: Category::Gpu,
            severity: Severity::Warning,
            title: "ReBAR Blocked by Legacy Boot".into(),
            summary: format!("Your {} supports Resizable BAR but the system is in Legacy / CSM boot mode, which blocks it.", gpu_label),
            detail: "Resizable BAR requires UEFI boot + Above 4G Decoding. See the 'Boot Mode' finding for the conversion path before you try to enable ReBAR.".into(),
            fix_steps: vec![
                "Switch to UEFI boot first (see Boot Mode finding for the steps)".into(),
                "Then enable Above 4G Decoding and Resizable BAR / Re-Size BAR Support in BIOS".into(),
            ],
            estimated_gain: Some("5–15% in supported titles once enabled".into()),
            safety_note: None,
            doc_url: Some(
                "https://www.nvidia.com/en-us/geforce/news/geforce-rtx-30-series-resizable-bar-support/"
                    .into(),
            ),
            current_value: Some("Blocked by Legacy boot".into()),
            expected_value: Some("UEFI + Above 4G + ReBAR all enabled".into()),
        auto_fix: None,
        };
    }

    // GPU capable + UEFI confirmed. Direct ReBAR status query needs NVAPI (NVIDIA) or
    // ADL/ADLX (AMD), which require vendor-SDK FFI — slated for v0.2. Surfacing this as
    // Unknown rather than Info so the user understands REDLINE genuinely cannot tell.
    Finding {
        id: "display.rebar".into(),
        category: Category::Gpu,
        severity: Severity::Unknown,
        title: "Resizable BAR / SAM — Status Unknown".into(),
        summary: format!("Your {} and UEFI boot support ReBAR / SAM, but REDLINE v0.1 can't read the on/off state — that needs vendor SDK access (NVAPI / AMD ADL), coming in v0.2. Check it yourself with the steps below.", gpu_label),
        detail: "ReBAR lets the CPU access the entire GPU framebuffer at once instead of in 256 MB chunks. In supported games (Spider-Man, Cyberpunk, Forza, Hogwarts Legacy, etc.) this is a documented 5-15% boost. If you've already verified it's on, dismiss this finding.".into(),
        fix_steps: vec![
            "── HOW TO CHECK IF IT'S ON ──".into(),
            "• GPU-Z (free, techpowerup.com) — 'Resizable BAR' row says Enabled / Disabled".into(),
            "• AMD Software → Performance → Tuning → 'Smart Access Memory' shows on/off toggle".into(),
            "• NVIDIA Control Panel → 'System Information' → 'Resizable BAR' line".into(),
            "".into(),
            "── IF OFF, HOW TO ENABLE ──".into(),
            "1. Reboot, enter BIOS (Del / F2 at POST)".into(),
            "2. Advanced → PCIe Subsystem (location varies by board)".into(),
            "3. Enable 'Above 4G Decoding' FIRST (mandatory prerequisite)".into(),
            "4. Enable 'Re-Size BAR Support' / 'Resizable BAR'".into(),
            "5. Save & reboot".into(),
        ],
        estimated_gain: Some("5–15% in supported titles if currently off".into()),
        safety_note: Some("Safe — vendor-supported BIOS feature, fully reversible.".into()),
        doc_url: Some(
            "https://www.nvidia.com/en-us/geforce/news/geforce-rtx-30-series-resizable-bar-support/"
                .into(),
        ),
        current_value: Some(format!("{} · UEFI ✓ · on/off unreadable in v0.1", gpu_label)),
        expected_value: Some("Enabled in BIOS for full benefit".into()),
        auto_fix: None,
    }
}

/// THE classic new-builder mistake: monitor plugged into the motherboard's HDMI port
/// while a discrete GPU is installed. The display routes through the iGPU, which then
/// hands frames to the dGPU through PCIe — massive perf loss, dGPU effectively idle.
pub fn check_display_routing() -> Finding {
    let monitors = enumerate_monitors();

    // First, check if any installed GPU is discrete — using WMI to see all adapters
    // (active or not), so we don't miss a dGPU whose output isn't currently driving a display.
    let all_gpus: Vec<GpuNameOnly> =
        wmi_query("SELECT Name FROM Win32_VideoController").unwrap_or_default();
    let dgpu_present = all_gpus
        .iter()
        .any(|g| g.name.as_deref().map(is_dgpu).unwrap_or(false));
    let igpu_present = all_gpus
        .iter()
        .any(|g| g.name.as_deref().map(is_igpu).unwrap_or(false));

    if !dgpu_present {
        // Pure iGPU system (laptop / office build) — routing through iGPU is correct
        return Finding::ok(
            "display.routing",
            Category::Display,
            "Display Routing",
            "iGPU-only system — display routing is as expected",
        );
    }

    // dGPU is in the system. Check if any active display is on an iGPU output.
    let displays_on_igpu: Vec<&MonitorInfo> = monitors
        .iter()
        .filter(|m| is_igpu(&m.adapter_name))
        .collect();
    let displays_on_dgpu: Vec<&MonitorInfo> = monitors
        .iter()
        .filter(|m| is_dgpu(&m.adapter_name))
        .collect();

    if !displays_on_igpu.is_empty() {
        let igpu_outputs: Vec<String> = displays_on_igpu
            .iter()
            .map(|m| {
                format!(
                    "{}×{}@{}Hz on {}",
                    m.width, m.height, m.current_refresh_hz, m.adapter_name
                )
            })
            .collect();
        let dgpu_label = all_gpus
            .iter()
            .find_map(|g| g.name.as_ref().filter(|n| is_dgpu(n)).cloned())
            .unwrap_or_else(|| "your dGPU".into());

        return Finding {
            id: "display.routing".into(),
            category: Category::Display,
            severity: Severity::Critical,
            title: "Monitor Plugged Into Motherboard (iGPU)".into(),
            summary: format!(
                "At least one display is connected through your CPU's integrated graphics — your {} is sitting idle. This is THE classic new-builder mistake.",
                dgpu_label
            ),
            detail: "When a monitor cable goes into the motherboard's HDMI/DisplayPort, all rendering happens on the iGPU even though the dGPU is installed. Games, video, browser hardware acceleration — everything routes through the slow integrated graphics. Performance loss can exceed 80%.".into(),
            fix_steps: vec![
                "Power off the PC".into(),
                "Find your dGPU's outputs — they're on the back of the case, lower section (where the GPU is plugged in)".into(),
                "Move the monitor cable from the motherboard's HDMI/DP to the dGPU's HDMI/DP".into(),
                "If you only have DisplayPort on the GPU and HDMI on the monitor, get a DP-to-HDMI adapter (~€10)".into(),
                "Power on — monitor should detect the new connection automatically".into(),
            ],
            estimated_gain: Some("Up to 5-10× FPS in games, your dGPU finally doing real work".into()),
            safety_note: Some("Safe — physical cable swap only.".into()),
            doc_url: Some("https://pcguide101.com/motherboard/should-you-connect-monitor-to-gpu-or-motherboard/".into()),
            current_value: Some(format!("Display(s) on iGPU: {}", igpu_outputs.join(" · "))),
            expected_value: Some("All displays connected to the dGPU's outputs".into()),
        auto_fix: None,
        };
    }

    if displays_on_dgpu.is_empty() && !monitors.is_empty() {
        // Displays are routed through something we couldn't classify — surface as Unknown
        return Finding::unknown(
            "display.routing",
            Category::Display,
            "Display Routing",
            "Displays detected but couldn't determine if iGPU or dGPU outputs are in use",
        );
    }

    // dGPU exists and all displays are on dGPU outputs — correct.
    let mut f = Finding::ok(
        "display.routing",
        Category::Display,
        "Display Routing",
        &format!(
            "{} display(s) correctly driven by the dGPU",
            displays_on_dgpu.len()
        ),
    );
    if igpu_present {
        f.current_value = Some("All displays on dGPU; iGPU also active (used for QuickSync etc.)".into());
    }
    f
}

/// Coexistence info — when both iGPU + dGPU are active and the user might want to know
/// they could disable the iGPU in BIOS for a slightly cleaner system. Not a perf issue,
/// pure FYI. Only surfaces on systems where both exist.
pub fn check_igpu_coexistence() -> Finding {
    let all_gpus: Vec<GpuNameOnly> =
        wmi_query("SELECT Name FROM Win32_VideoController").unwrap_or_default();
    let igpus: Vec<String> = all_gpus
        .iter()
        .filter_map(|g| g.name.clone())
        .filter(|n| is_igpu(n))
        .collect();
    let dgpus: Vec<String> = all_gpus
        .iter()
        .filter_map(|g| g.name.clone())
        .filter(|n| is_dgpu(n))
        .collect();

    if igpus.is_empty() || dgpus.is_empty() {
        return Finding::ok(
            "display.igpu_coexist",
            Category::Display,
            "iGPU / dGPU Coexistence",
            "Single-GPU system — nothing to coordinate",
        );
    }

    Finding {
        id: "display.igpu_coexist".into(),
        category: Category::Display,
        severity: Severity::Info,
        title: "Both iGPU and dGPU Active".into(),
        summary: format!(
            "iGPU ({}) is active alongside the dGPU ({}). Usually fine — leave it on for QuickSync / hardware video decode. Disable in BIOS only if you want a cleaner setup.",
            igpus.first().map(String::as_str).unwrap_or("?"),
            dgpus.first().map(String::as_str).unwrap_or("?")
        ),
        detail: "On modern Windows 11, having an iGPU active alongside a dGPU costs almost nothing in performance. Benefits of leaving iGPU on: Intel Quick Sync / AMD VCE for hardware-accelerated video encoding (streaming, video editing), can drive a secondary display without using dGPU resources, fallback if dGPU has issues. Disable in BIOS only if: you want one less device in Device Manager, or running into a specific app that mis-routes to iGPU.".into(),
        fix_steps: vec![
            "If you want to disable: BIOS → Advanced → Integrated Graphics → set to 'Disabled'".into(),
            "Or: BIOS → Primary Display → set to 'PEG' or 'PCIe'".into(),
            "Most users should LEAVE THIS ALONE — the iGPU costs <1% perf and gives you Quick Sync / VCE encoding".into(),
        ],
        estimated_gain: None,
        safety_note: Some("Optional — no performance benefit either way for gaming.".into()),
        doc_url: None,
        current_value: Some(format!("iGPU + dGPU both active")),
        expected_value: Some("OK as-is, or disable iGPU in BIOS for cleanliness".into()),
        auto_fix: None,
    }
}

/// GPU summary — informational, lists detected adapters
pub fn check_gpu_summary() -> Finding {
    let gpus: Vec<Win32VideoController> = match wmi_query(
        "SELECT Name, AdapterRAM, DriverVersion, DriverDate FROM Win32_VideoController",
    ) {
        Ok(v) => v,
        Err(e) => return Finding::unknown("display.gpu", Category::Gpu, "GPU", &e),
    };

    if gpus.is_empty() {
        return Finding::unknown(
            "display.gpu",
            Category::Gpu,
            "GPU",
            "No video controllers reported",
        );
    }

    let names: Vec<String> = gpus.iter().filter_map(|g| g.name.clone()).collect();
    let mut f = Finding::ok(
        "display.gpu",
        Category::Gpu,
        "GPU Detected",
        &names.join(" + "),
    );
    f.current_value = Some(names.join(" + "));
    f
}
