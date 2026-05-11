use super::wmi_util::wmi_query;
use super::{AutoFix, Category, Finding, Severity};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct GpuName {
    name: Option<String>,
}

/// Returns true if any installed GPU is recent enough that HAGS gives a measurable benefit.
/// Conservative match — when in doubt, mark eligible (false positives just cost a recommendation,
/// false negatives hide a real free-perf win).
fn any_gpu_supports_hags() -> Option<bool> {
    let gpus: Vec<GpuName> = wmi_query("SELECT Name FROM Win32_VideoController").ok()?;

    let mut saw_any = false;
    for g in gpus {
        let Some(name) = g.name else { continue };
        let n = name.to_lowercase();
        // Skip "basic display adapter" / virtual / RDP fallbacks
        if n.contains("basic display") || n.contains("microsoft basic") || n.contains("remote") {
            continue;
        }
        saw_any = true;
        // NVIDIA: RTX 20xx and newer (Turing was the architecture HAGS was first written against)
        if n.contains("rtx") {
            return Some(true);
        }
        // GTX 16xx (Turing) also supports HAGS
        if n.contains("gtx 16") {
            return Some(true);
        }
        // AMD: RX 5000/6000/7000+ (RDNA1+)
        if n.contains("rx 5") || n.contains("rx 6") || n.contains("rx 7") || n.contains("rx 8") || n.contains("rx 9") {
            return Some(true);
        }
        // Intel Arc
        if n.contains("arc ") || n.contains("intel arc") {
            return Some(true);
        }
        // Intel Xe / Iris Xe (12th gen+ integrated)
        if n.contains("iris xe") || n.contains(" xe graphics") {
            return Some(true);
        }
    }
    if saw_any { Some(false) } else { None }
}

/// VBS / Memory Integrity check — major gaming perf hit (5–25%)
pub fn check_vbs() -> Finding {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    // Memory Integrity (HVCI)
    let hvci_enabled: u32 = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity")
        .and_then(|k| k.get_value("Enabled"))
        .unwrap_or(0);

    // VBS overall
    let vbs_enabled: u32 = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\DeviceGuard")
        .and_then(|k| k.get_value("EnableVirtualizationBasedSecurity"))
        .unwrap_or(0);

    let any_on = hvci_enabled == 1 || vbs_enabled == 1;

    if any_on {
        let what = if hvci_enabled == 1 && vbs_enabled == 1 {
            "VBS + Memory Integrity"
        } else if hvci_enabled == 1 {
            "Memory Integrity (HVCI)"
        } else {
            "Virtualization-Based Security"
        };

        Finding {
            id: "windows.vbs".into(),
            category: Category::Windows,
            severity: Severity::Critical,
            title: format!("{} is ON", what),
            summary: "Virtualization-Based Security is active. Documented gaming performance impact ranges from 5% to 25% depending on title and CPU.".into(),
            detail: "VBS uses Hyper-V to isolate kernel memory. Great for security on a work machine — measurable cost on a gaming PC. Microsoft documents this tradeoff publicly. Decide based on whether this PC is primarily for gaming or for sensitive work.".into(),
            fix_steps: vec![
                "Open: Windows Security → Device security → Core isolation".into(),
                "Toggle 'Memory integrity' OFF".into(),
                "Restart PC".into(),
                "(Optional, advanced) For full VBS off: regedit → HKLM\\System\\CurrentControlSet\\Control\\DeviceGuard → set EnableVirtualizationBasedSecurity to 0".into(),
            ],
            estimated_gain: Some("5–25% in CPU-bound games".into()),
            safety_note: Some("⚠ Tradeoff: reduces protection against advanced kernel-mode malware. Recommended OFF only on dedicated gaming PCs.".into()),
            doc_url: Some("https://www.tomshardware.com/how-to/disable-vbs-windows-11".into()),
            current_value: Some(format!("HVCI={}, VBS={}", hvci_enabled, vbs_enabled)),
            expected_value: Some("Both 0 for max gaming perf".into()),
        auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "windows.vbs",
            Category::Windows,
            "VBS / Memory Integrity",
            "Off — full performance available",
        );
        f.current_value = Some("Disabled".into());
        f
    }
}

/// Hardware-Accelerated GPU Scheduling — should be on for HAGS-eligible GPUs.
///
/// HwSchMode interpretation:
///   2 = Enabled (user toggled on via Windows Settings)
///   1 = Disabled (user toggled off)
///   0 = Default (Windows hands the decision to the GPU driver — recent AMD/NVIDIA drivers
///       often default to ON even when the registry shows 0)
pub fn check_hags() -> Finding {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let hw_sch: Option<u32> = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers")
        .and_then(|k| k.get_value("HwSchMode"))
        .ok();

    let gpu_supports = any_gpu_supports_hags();

    // Explicitly Enabled
    if hw_sch == Some(2) {
        let mut f = Finding::ok(
            "windows.hags",
            Category::Windows,
            "Hardware-Accelerated GPU Scheduling",
            "Enabled (HwSchMode=2) — reduced CPU overhead for GPU work",
        );
        f.current_value = Some("On (HwSchMode=2)".into());
        return f;
    }

    // Explicitly Disabled by the user
    if hw_sch == Some(1) {
        return match gpu_supports {
            Some(true) => Finding {
                id: "windows.hags".into(),
                category: Category::Windows,
                severity: Severity::Warning,
                title: "HAGS Explicitly Disabled".into(),
                summary: "Hardware-Accelerated GPU Scheduling is turned off in Windows Settings. Your GPU supports it — enabling can reduce CPU overhead and improve frametimes.".into(),
                detail: "HAGS moves GPU scheduling work from the OS to a dedicated GPU scheduler. Helps most in CPU-bound titles and with NVIDIA Reflex. If you experience issues with a specific game, you can disable it again — fully reversible.".into(),
                fix_steps: vec![
                    "Settings → System → Display → Graphics".into(),
                    "Click 'Change default graphics settings'".into(),
                    "Toggle 'Hardware-accelerated GPU scheduling' ON".into(),
                    "Restart PC".into(),
                ],
                estimated_gain: Some("1–5% in CPU-bound titles, smoother 1% lows".into()),
                safety_note: Some("Safe — Microsoft-supported feature, fully reversible.".into()),
                doc_url: Some("https://devblogs.microsoft.com/directx/hardware-accelerated-gpu-scheduling/".into()),
                current_value: Some("HwSchMode=1 (Off)".into()),
                expected_value: Some("HwSchMode=2 (On)".into()),
        auto_fix: None,
            },
            Some(false) => {
                let mut f = Finding::ok(
                    "windows.hags",
                    Category::Windows,
                    "HAGS Not Applicable",
                    "Your GPU is older than the HAGS-supported generation — leaving it off is correct.",
                );
                f.current_value = Some("Off (GPU does not benefit)".into());
                f
            }
            None => Finding::unknown(
                "windows.hags",
                Category::Windows,
                "HAGS Status",
                "HwSchMode=1 (Off) — but couldn't read GPU model to confirm if it'd benefit",
            ),
        };
    }

    // HwSchMode=0 (default) or missing key — driver decides. We can't tell from the registry alone.
    // Best advice: tell the user to verify directly in Windows Settings.
    Finding {
        id: "windows.hags".into(),
        category: Category::Windows,
        severity: Severity::Unknown,
        title: "HAGS — Default (Driver Decides)".into(),
        summary: format!(
            "Windows registry shows HwSchMode={} (default). Recent AMD/NVIDIA drivers often default HAGS ON when the registry isn't explicitly set. Verify directly in Windows Settings.",
            hw_sch.map(|v| v.to_string()).unwrap_or_else(|| "missing".into())
        ),
        detail: "When HwSchMode is 0 or unset, Windows hands the on/off decision to the GPU driver. The actual state can differ from the registry value — driver defaults vary by vendor and version. The most reliable check is the Windows Settings toggle itself.".into(),
        fix_steps: vec![
            "VERIFY actual state:".into(),
            "  Settings → System → Display → Graphics → 'Change default graphics settings'".into(),
            "  → 'Hardware-accelerated GPU scheduling' shows the real on/off state".into(),
            "If OFF and you want it ON: toggle the switch and restart".into(),
            "If already ON: nothing to do — dismiss this finding".into(),
        ],
        estimated_gain: Some("1–5% in CPU-bound titles if currently off".into()),
        safety_note: Some("Safe — Microsoft-supported feature, fully reversible.".into()),
        doc_url: Some(
            "https://devblogs.microsoft.com/directx/hardware-accelerated-gpu-scheduling/".into(),
        ),
        current_value: Some(format!(
            "HwSchMode={} (default — driver decides)",
            hw_sch.map(|v| v.to_string()).unwrap_or_else(|| "unset".into())
        )),
        expected_value: Some("Verify in Windows Settings".into()),
        auto_fix: None,
    }
}

/// Game Mode — should be on for any gaming PC
pub fn check_game_mode() -> Finding {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let auto: u32 = hkcu
        .open_subkey(r"Software\Microsoft\GameBar")
        .and_then(|k| k.get_value("AutoGameModeEnabled"))
        .unwrap_or(1);

    if auto == 1 {
        let mut f = Finding::ok(
            "windows.gamemode",
            Category::Windows,
            "Game Mode",
            "Enabled — Windows prioritizes the foreground game",
        );
        f.current_value = Some("On".into());
        f
    } else {
        Finding {
            id: "windows.gamemode".into(),
            category: Category::Windows,
            severity: Severity::Info,
            title: "Game Mode Off".into(),
            summary: "Windows Game Mode prioritizes resources for the focused game and pauses non-critical background work.".into(),
            detail: "Modest but free improvement, especially on PCs with lots of background apps.".into(),
            fix_steps: vec![
                "Settings → Gaming → Game Mode".into(),
                "Toggle ON".into(),
            ],
            estimated_gain: Some("1–3% on busy systems".into()),
            safety_note: Some("Safe — Microsoft-supported feature.".into()),
            doc_url: None,
            current_value: Some("Off".into()),
            expected_value: Some("On".into()),
            auto_fix: Some(AutoFix {
                label: "Turn ON".into(),
                requires_admin: false,
                restart_required: false,
            }),
        }
    }
}

// Microsoft well-known stock power scheme GUIDs.
// Source: https://learn.microsoft.com/en-us/windows-hardware/customize/power-settings/configure-power-settings
const GUID_POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const GUID_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const GUID_HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const GUID_ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

fn extract_guid_from_powercfg(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .find(|tok| tok.len() == 36 && tok.chars().filter(|&c| c == '-').count() == 4)
        .map(|s| s.to_lowercase())
}

fn extract_plan_name(output: &str) -> String {
    output
        .lines()
        .find(|l| l.contains(":"))
        .and_then(|l| {
            let after = l.split(':').nth(1)?;
            let p = after.find('(')?;
            let q = after.rfind(')')?;
            Some(after[p + 1..q].trim().to_string())
        })
        .unwrap_or_else(|| "Unknown".to_string())
}

/// Read the actual CPU max performance state percentage for a given plan + AC/DC.
/// Returns Some(0..=100) on success.
fn read_proc_throttle_max(plan_guid: &str, ac: bool) -> Option<u32> {
    // SUB_PROCESSOR PROCTHROTTLEMAX
    // 54533251-82be-4824-96c1-47b60b740d00 = SUB_PROCESSOR
    // bc5038f7-23e0-4960-96da-33abaf5935ec = PROCTHROTTLEMAX
    let out = Command::new("powercfg")
        .args([
            "/query",
            plan_guid,
            "54533251-82be-4824-96c1-47b60b740d00",
            "bc5038f7-23e0-4960-96da-33abaf5935ec",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Lines look like:
    //   Current AC Power Setting Index: 0x00000064
    //   Current DC Power Setting Index: 0x00000064
    let needle = if ac {
        "Current AC Power Setting Index"
    } else {
        "Current DC Power Setting Index"
    };
    for line in text.lines() {
        if line.contains(needle) {
            let hex = line.split(':').nth(1)?.trim();
            let hex = hex.trim_start_matches("0x");
            return u32::from_str_radix(hex, 16).ok();
        }
    }
    None
}

/// Power plan check — uses the active scheme's GUID to identify stock plans, and verifies
/// CPU max performance state for custom plans so a user-tuned "Power Saver" name doesn't
/// produce a false-positive critical finding.
pub fn check_power_plan() -> Finding {
    let active = match Command::new("powercfg")
        .args(["/getactivescheme"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        Ok(o) => {
            return Finding::unknown(
                "windows.powerplan",
                Category::Windows,
                "Power Plan",
                &format!("powercfg failed: {}", String::from_utf8_lossy(&o.stderr)),
            )
        }
        Err(e) => {
            return Finding::unknown(
                "windows.powerplan",
                Category::Windows,
                "Power Plan",
                &format!("powercfg spawn: {e}"),
            )
        }
    };

    let plan_name = extract_plan_name(&active);
    let plan_guid = extract_guid_from_powercfg(&active).unwrap_or_default();

    let stock_kind = match plan_guid.as_str() {
        GUID_POWER_SAVER => Some("saver"),
        GUID_BALANCED => Some("balanced"),
        GUID_HIGH_PERF => Some("high"),
        GUID_ULTIMATE => Some("ultimate"),
        _ => None,
    };

    // Custom plan: check actual CPU throttle max instead of guessing from the name.
    if stock_kind.is_none() && !plan_guid.is_empty() {
        let ac_max = read_proc_throttle_max(&plan_guid, true).unwrap_or(100);
        let label = format!("{} (custom plan)", plan_name);
        if ac_max < 70 {
            return Finding {
                id: "windows.powerplan".into(),
                category: Category::Windows,
                severity: Severity::Warning,
                title: format!("Custom Plan Caps CPU at {}%", ac_max),
                summary: format!(
                    "Active plan '{}' is configured to cap CPU at {}% on AC power.",
                    plan_name, ac_max
                ),
                detail: "The plan's processor max-state limit is lower than 70%. If this is intentional (quiet/cool operation), ignore. If you want full performance, raise the cap or switch to Balanced.".into(),
                fix_steps: vec![
                    "Open powercfg.cpl → click 'Change plan settings' next to the active plan".into(),
                    "Click 'Change advanced power settings'".into(),
                    "Expand Processor power management → Maximum processor state → set to 100%".into(),
                ],
                estimated_gain: Some(format!("Up to {}% in CPU-bound workloads", 100 - ac_max)),
                safety_note: Some("Safe — only changes a slider in your existing plan.".into()),
                doc_url: None,
                current_value: Some(format!("Max CPU state: {}% on AC", ac_max)),
                expected_value: Some("100% on AC (for performance)".into()),
        auto_fix: None,
            };
        }
        let mut f = Finding::ok(
            "windows.powerplan",
            Category::Windows,
            "Power Plan",
            &format!("{} — CPU max state {}% on AC", label, ac_max),
        );
        f.current_value = Some(format!("{} · CPU max {}%", plan_name, ac_max));
        return f;
    }

    match stock_kind {
        Some("saver") => Finding {
            id: "windows.powerplan".into(),
            category: Category::Windows,
            severity: Severity::Critical,
            title: "Stock Power Saver Plan Active".into(),
            summary: "The Windows-default Power Saver scheme caps CPU clocks and parks cores aggressively.".into(),
            detail: "Designed for laptop battery preservation. On a desktop or AC-powered laptop you're throwing away clock speed and adding wake-up latency.".into(),
            fix_steps: vec![
                "Right-click Start → Run → 'powercfg.cpl'".into(),
                "Select 'Balanced' (or 'High Performance' if shown)".into(),
                "Or in Settings → System → Power → Power mode → set to 'Balanced' or 'Best performance'".into(),
            ],
            estimated_gain: Some("5–20% — CPU was being held back".into()),
            safety_note: Some("Safe — standard Windows plan.".into()),
            doc_url: None,
            current_value: Some(plan_name),
            expected_value: Some("Balanced or High Performance".into()),
        auto_fix: None,
        },
        Some("balanced") => {
            let mut f = Finding::ok(
                "windows.powerplan",
                Category::Windows,
                "Power Plan",
                "Balanced — recommended default",
            );
            f.current_value = Some(plan_name);
            f.expected_value = Some("Balanced (or High Performance for desktops)".into());
            f
        }
        Some("high") | Some("ultimate") => {
            let mut f = Finding::ok(
                "windows.powerplan",
                Category::Windows,
                "Power Plan",
                &format!("{} — clocks held high", plan_name),
            );
            f.current_value = Some(plan_name);
            f
        }
        _ => Finding::unknown(
            "windows.powerplan",
            Category::Windows,
            "Power Plan",
            &format!("Unrecognized plan: {}", plan_name),
        ),
    }
}
