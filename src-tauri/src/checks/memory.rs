use super::wmi_util::wmi_query;
use super::{Category, Finding, Severity};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32PhysicalMemory {
    capacity: Option<u64>,
    speed: Option<u32>,
    configured_clock_speed: Option<u32>,
    bank_label: Option<String>,
    device_locator: Option<String>,
    manufacturer: Option<String>,
    part_number: Option<String>,
}

fn query_memory() -> Result<Vec<Win32PhysicalMemory>, String> {
    wmi_query::<Win32PhysicalMemory>("SELECT Capacity, Speed, ConfiguredClockSpeed, BankLabel, DeviceLocator, Manufacturer, PartNumber FROM Win32_PhysicalMemory")
}

/// XMP/EXPO check — RAM running below its rated SPD speed.
pub fn check_xmp() -> Finding {
    let modules = match query_memory() {
        Ok(m) => m,
        Err(e) => return Finding::unknown("memory.xmp", Category::Memory, "RAM Speed Profile", &e),
    };

    if modules.is_empty() {
        return Finding::unknown(
            "memory.xmp",
            Category::Memory,
            "RAM Speed Profile",
            "No memory modules reported by WMI",
        );
    }

    let mut max_rated: u32 = 0;
    let mut min_configured: u32 = u32::MAX;
    for m in &modules {
        if let Some(s) = m.speed {
            if s > max_rated {
                max_rated = s;
            }
        }
        if let Some(c) = m.configured_clock_speed {
            if c < min_configured && c > 0 {
                min_configured = c;
            }
        }
    }

    if max_rated == 0 || min_configured == u32::MAX {
        return Finding::unknown(
            "memory.xmp",
            Category::Memory,
            "RAM Speed Profile",
            "WMI did not report rated/configured speeds",
        );
    }

    // Allow ~50 MHz tolerance for reporting noise
    let running_at_rated = min_configured + 50 >= max_rated;

    let current = format!("{} MT/s", min_configured);
    let expected = format!("{} MT/s", max_rated);

    if running_at_rated {
        let mut f = Finding::ok(
            "memory.xmp",
            Category::Memory,
            "RAM Speed Profile",
            &format!("Memory running at rated {} MT/s", max_rated),
        );
        f.current_value = Some(current);
        f.expected_value = Some(expected);
        f
    } else {
        let pct_loss = ((max_rated as f32 - min_configured as f32) / max_rated as f32) * 100.0;
        Finding {
            id: "memory.xmp".into(),
            category: Category::Memory,
            severity: Severity::Critical,
            title: "XMP / EXPO Profile NOT Enabled".into(),
            summary: format!(
                "Your RAM is running at {} MT/s but is rated for {} MT/s — losing roughly {:.0}% of its speed.",
                min_configured, max_rated, pct_loss
            ),
            detail: "By default, motherboards boot RAM at the conservative JEDEC speed to ensure compatibility. Your kit was tested and certified by the manufacturer at a higher speed via XMP (Intel) or EXPO (AMD).".into(),
            fix_steps: vec![
                "Restart your PC and enter BIOS (usually F2, Del, or F12 at boot)".into(),
                "Find: Memory / OC / AI Tweaker / Extreme Tweaker section".into(),
                "Set 'XMP Profile' or 'EXPO Profile' to 'Profile 1' (or 'Auto')".into(),
                "Save & Exit (usually F10)".into(),
                "If PC fails to boot, BIOS will revert — try Profile 2 if available, or return here".into(),
            ],
            estimated_gain: Some(format!("Up to {:.0}% in CPU-bound games", pct_loss)),
            safety_note: Some(
                "Safe — XMP/EXPO is the speed your RAM was certified for by the manufacturer."
                    .into(),
            ),
            doc_url: Some(
                "https://www.corsair.com/us/en/explorer/diy-builder/memory/how-to-enable-xmpexpo-in-bios/"
                    .into(),
            ),
            current_value: Some(current),
            expected_value: Some(expected),
            auto_fix: None,
        }
    }
}

/// Single channel detection — count populated banks across distinct channels.
/// On most consumer boards, channel can be inferred from BankLabel ("BANK 0" / "BANK 1") or
/// DeviceLocator ("DIMM_A1" / "DIMM_B1" — A vs B = different channel).
pub fn check_channels() -> Finding {
    let modules = match query_memory() {
        Ok(m) => m,
        Err(e) => {
            return Finding::unknown("memory.channels", Category::Memory, "Memory Channels", &e)
        }
    };

    if modules.is_empty() {
        return Finding::unknown(
            "memory.channels",
            Category::Memory,
            "Memory Channels",
            "No memory modules reported",
        );
    }

    if modules.len() == 1 {
        return Finding {
            id: "memory.channels".into(),
            category: Category::Memory,
            severity: Severity::Critical,
            title: "Single RAM Stick — Single Channel".into(),
            summary: format!(
                "Only one stick installed ({}). Adding a matching second stick can ~double memory bandwidth.",
                modules[0].part_number.as_deref().unwrap_or("unknown")
            ),
            detail: "Modern CPUs have a dual-channel memory controller. With a single stick, you are using only half of the memory bandwidth available. This shows up most as 1% lows / stutter in games and slowdowns in creative apps.".into(),
            fix_steps: vec![
                "Buy an identical second RAM stick (same brand, capacity, speed, timings)".into(),
                "Power off PC, unplug, hold power 10s to discharge".into(),
                "Install second stick in the matching slot — usually slot A2/2 or B2/4 (check motherboard manual)".into(),
                "Boot, verify BIOS reports Dual-Channel and re-enable XMP/EXPO".into(),
            ],
            estimated_gain: Some("10–25% in games and bandwidth-heavy apps".into()),
            safety_note: Some("Safe — adding a matching kit is the manufacturer-intended config.".into()),
            doc_url: Some("https://www.cgdirector.com/check-ram-dual-channel/".into()),
            current_value: Some("1 stick (single-channel)".into()),
            expected_value: Some("2+ matching sticks in dual-channel slots".into()),
            auto_fix: None,
        };
    }

    // Count distinct channels by parsing locator letter (DIMM_A1 / DIMM_B1)
    let mut channels: std::collections::HashSet<char> = std::collections::HashSet::new();
    let mut banks_used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for m in &modules {
        let dev_loc = m.device_locator.as_deref().unwrap_or("");
        let bank = m.bank_label.as_deref().unwrap_or("");
        banks_used.insert(format!("{dev_loc}|{bank}"));
        // Check BOTH DeviceLocator and BankLabel — some SMBIOS implementations put the
        // channel info only in BankLabel (e.g. "P0 CHANNEL A") with a generic
        // DeviceLocator like "DIMM 1". ASRock B450M Steel Legend is one such board.
        let ch = extract_channel_letter(dev_loc).or_else(|| extract_channel_letter(bank));
        if let Some(c) = ch {
            channels.insert(c);
        }
    }

    let installed = modules.len();
    let dual_or_more = channels.len() >= 2;

    if dual_or_more {
        let mut f = Finding::ok(
            "memory.channels",
            Category::Memory,
            "Memory Channels",
            &format!(
                "{} sticks across {} channels — operating dual-channel or better",
                installed,
                channels.len()
            ),
        );
        f.current_value = Some(format!("{} sticks / {} channels", installed, channels.len()));
        f
    } else {
        Finding {
            id: "memory.channels".into(),
            category: Category::Memory,
            severity: Severity::Critical,
            title: "RAM Sticks in Wrong Slots".into(),
            summary: format!(
                "{} sticks installed but all in the same channel — running single-channel.",
                installed
            ),
            detail: "Modern motherboards have 4 slots in 2 channels. To run dual-channel, sticks must be in slots from different channels — typically A2 + B2 (slots 2 and 4). Putting both sticks in A1+A2 (slots 1 and 2) leaves you in single-channel.".into(),
            fix_steps: vec![
                "Open your motherboard manual to the 'Memory Configuration' section".into(),
                "Look for the recommended 2-stick slot pairing — almost always slots 2 and 4".into(),
                "Power off PC, unplug, hold power 10s".into(),
                "Move sticks to the recommended slots".into(),
                "Boot, verify BIOS reports Dual-Channel".into(),
            ],
            estimated_gain: Some("10–25% in games and bandwidth-heavy apps".into()),
            safety_note: Some("Safe — physical reseat per manufacturer manual.".into()),
            doc_url: Some("https://www.xda-developers.com/your-pc-might-be-running-single-channel-ram-right-now/".into()),
            current_value: Some(format!("{} sticks / 1 channel", installed)),
            expected_value: Some("Sticks in matching dual-channel slots".into()),
            auto_fix: None,
        }
    }
}

#[derive(serde::Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct MemTypeRow {
    #[serde(rename = "SMBIOSMemoryType")]
    smbios_memory_type: Option<u32>,
}

/// Extract the memory channel letter (A, B, C, D…) from a DeviceLocator string.
///
/// Naive "first letter A-H" fails on ASRock and many AMD boards because "DIMM_A2" starts
/// with 'D' (in "DIMM") which is in the A-H range. We need to look for specific patterns:
///   - `DIMM_X` style (ASRock, MSI on some boards) — letter after underscore
///   - `ChannelX-DIMM` style (ASUS, MSI) — letter after "Channel"
///   - `XDIMM0` / `DIMM_X1` style — letter immediately before a digit
///
/// Falls back to None when we genuinely can't tell, instead of guessing wrong.
pub fn extract_channel_letter(loc: &str) -> Option<char> {
    let upper = loc.to_uppercase();

    // ASUS / MSI pattern: "ChannelA-DIMM0" or "CHANNEL_A_DIMM"
    if let Some(idx) = upper.find("CHANNEL") {
        let rest = &upper[idx + 7..];
        let c = rest.chars().find(|c| c.is_alphabetic());
        if let Some(c) = c {
            if matches!(c, 'A'..='H') {
                return Some(c);
            }
        }
    }

    // ASRock / many AMD: "DIMM_A1", "DIMM_B2"  → letter right after underscore
    if let Some(idx) = upper.find("DIMM_") {
        if let Some(c) = upper[idx + 5..].chars().next() {
            if matches!(c, 'A'..='H') {
                return Some(c);
            }
        }
    }

    // Generic fallback: find a single letter A-H directly followed by a digit
    // ("A1", "B2", "A_DIMM_0" etc.). Walk char-by-char with peekahead.
    let bytes: Vec<char> = upper.chars().collect();
    for (i, &c) in bytes.iter().enumerate() {
        if !matches!(c, 'A'..='H') {
            continue;
        }
        // Reject if previous char is also alphabetic (we want isolated channel letter)
        if i > 0 && bytes[i - 1].is_alphabetic() {
            continue;
        }
        // Accept if next char is a digit
        if bytes.get(i + 1).map(|n| n.is_ascii_digit()).unwrap_or(false) {
            return Some(c);
        }
    }

    None
}

/// Platform info — surfaces an upgrade opportunity for DDR4 systems. Pure FYI, never blocks
/// a healthy score; relevant only when the user is planning a CPU/motherboard refresh.
pub fn check_ddr_platform() -> Finding {
    let rows: Vec<MemTypeRow> =
        match super::wmi_util::wmi_query("SELECT SMBIOSMemoryType FROM Win32_PhysicalMemory") {
            Ok(v) => v,
            Err(_) => {
                return Finding::ok(
                    "memory.ddr_platform",
                    Category::Memory,
                    "Memory Platform",
                    "Memory type unknown",
                );
            }
        };

    let primary_type = rows.iter().find_map(|r| r.smbios_memory_type).unwrap_or(0);
    match primary_type {
        // 26 = DDR4
        26 => Finding {
            id: "memory.ddr_platform".into(),
            category: Category::Memory,
            severity: Severity::Info,
            title: "DDR4 Platform — DDR5 Available".into(),
            summary: "You're on DDR4. DDR5 platforms (Intel 12th gen+, AMD Ryzen 7000+) typically yield 5–15% in CPU-bound games and significantly more in productivity workloads.".into(),
            detail: "DDR4 is a fine, mature standard — there's no urgency. But if you're planning a CPU/motherboard upgrade in the next year, DDR5 gives a real performance jump that grows over time as kits get faster (DDR4 caps out around 4000 MT/s usable; DDR5 is at 8000+ MT/s and climbing).".into(),
            fix_steps: vec![
                "If upgrading CPU+board: pick DDR5-capable platform (AM5 / LGA1700+/1851)".into(),
                "Buy the fastest DDR5 your CPU's IMC supports — 6000-6400 MT/s is the sweet spot for AMD AM5, 6400-7200 for Intel".into(),
                "Make sure new DDR5 supports XMP/EXPO and ENABLE the profile in BIOS".into(),
            ],
            estimated_gain: Some("5–15% in CPU-bound games on DDR5 platform".into()),
            safety_note: Some("Optional — DDR4 is still very capable for most gaming.".into()),
            doc_url: None,
            current_value: Some("DDR4".into()),
            expected_value: Some("DDR5 (only if upgrading platform)".into()),
            auto_fix: None,
        },
        // 24 = DDR3
        24 => Finding {
            id: "memory.ddr_platform".into(),
            category: Category::Memory,
            severity: Severity::Warning,
            title: "DDR3 Platform — Upgrade Strongly Recommended".into(),
            summary: "You're on DDR3, which is 2-3 generations behind. CPU + motherboard + RAM upgrade would be a massive jump.".into(),
            detail: "DDR3 platforms (Intel 4th gen / earlier, AMD AM3+) are well past their useful life for modern gaming. Single-stick performance is roughly 1/3 of DDR5. Many newer games and apps demand DDR4-era CPU instructions you may not have.".into(),
            fix_steps: vec![
                "Plan a full platform upgrade: new CPU + motherboard + RAM at minimum".into(),
                "Skip DDR4 unless budget is very tight — go directly to DDR5".into(),
            ],
            estimated_gain: Some("Massive — entire platform generation".into()),
            safety_note: None,
            doc_url: None,
            current_value: Some("DDR3".into()),
            expected_value: Some("DDR5 (or DDR4 if budget-bound)".into()),
            auto_fix: None,
        },
        // 34 = DDR5 — current modern standard
        34 => {
            let mut f = Finding::ok(
                "memory.ddr_platform",
                Category::Memory,
                "Memory Platform",
                "DDR5 — current modern platform",
            );
            f.current_value = Some("DDR5".into());
            f
        }
        _ => Finding::ok(
            "memory.ddr_platform",
            Category::Memory,
            "Memory Platform",
            "Memory type unrecognized — informational only",
        ),
    }
}

/// Mismatched RAM kit — different speeds will downclock everything to the slowest.
pub fn check_mismatch() -> Finding {
    let modules = match query_memory() {
        Ok(m) => m,
        Err(e) => return Finding::unknown("memory.mismatch", Category::Memory, "RAM Kit Match", &e),
    };

    if modules.len() < 2 {
        return Finding::ok(
            "memory.mismatch",
            Category::Memory,
            "RAM Kit Match",
            "Single stick — no mismatch possible",
        );
    }

    let speeds: Vec<u32> = modules.iter().filter_map(|m| m.speed).collect();
    let parts: Vec<&str> = modules
        .iter()
        .filter_map(|m| m.part_number.as_deref())
        .collect();

    let speed_min = speeds.iter().min().copied().unwrap_or(0);
    let speed_max = speeds.iter().max().copied().unwrap_or(0);

    let mismatched_speed = speed_max > 0 && (speed_max - speed_min) > 50;
    let mismatched_part = parts.len() >= 2 && parts.iter().any(|p| *p != parts[0]);

    if mismatched_speed {
        Finding {
            id: "memory.mismatch".into(),
            category: Category::Memory,
            severity: Severity::Warning,
            title: "Mismatched RAM Speeds".into(),
            summary: format!(
                "Sticks rated for different speeds ({} ↔ {} MT/s) — system runs at the slowest.",
                speed_min, speed_max
            ),
            detail: "Memory always runs at the speed the slowest stick can sustain. You're paying for fast memory but getting slow memory.".into(),
            fix_steps: vec![
                "Replace the slower kit so all sticks match (same brand, model, speed, capacity)".into(),
                "If kits look the same but speeds differ, manufacturers sometimes update SPD — match the model number too".into(),
            ],
            estimated_gain: Some("5–15% memory bandwidth recovered".into()),
            safety_note: Some("Safe — matched kits are the supported configuration.".into()),
            doc_url: None,
            current_value: Some(format!("Speeds: {:?}", speeds)),
            expected_value: Some("All sticks identical".into()),
            auto_fix: None,
        }
    } else if mismatched_part {
        Finding {
            id: "memory.mismatch".into(),
            category: Category::Memory,
            severity: Severity::Info,
            title: "Mixed RAM Models".into(),
            summary: "Different RAM models detected — speed matches but timings may not.".into(),
            detail: "Speeds are equal, but different models may have different sub-timings. Usually fine, but if you experience instability with XMP enabled, this is a likely cause.".into(),
            fix_steps: vec![
                "If experiencing crashes, run a memory test (MemTest86)".into(),
                "Consider matching to a single kit when upgrading".into(),
            ],
            estimated_gain: None,
            safety_note: None,
            doc_url: None,
            current_value: Some(format!("Models: {:?}", parts)),
            expected_value: Some("Single matched kit".into()),
            auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "memory.mismatch",
            Category::Memory,
            "RAM Kit Match",
            "All sticks match in speed and model",
        );
        f.current_value = Some(format!("{} matched sticks", modules.len()));
        f
    }
}
