use super::wmi_util::wmi_query;
use super::{Category, Finding, Severity};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct Win32NetworkAdapter {
    name: Option<String>,
    net_connection_id: Option<String>,
    speed: Option<u64>,
    max_speed: Option<u64>,
    adapter_type: Option<String>,
    physical_adapter: Option<bool>,
    net_enabled: Option<bool>,
    mac_address: Option<String>,
}

/// Returns the maximum link speed (in bps) the named adapter is capable of, based on a small
/// table of common consumer NICs that frequently underlink. Returns None if the adapter isn't
/// in the table — we won't flag adapters we can't classify.
fn expected_max_bps(name: &str) -> Option<u64> {
    let n = name.to_lowercase();
    // 10 Gbps NICs
    if n.contains("aquantia") || n.contains("aqc107") || n.contains("aqc113") || n.contains("x550") || n.contains("x710") {
        return Some(10_000_000_000);
    }
    // 5 Gbps NICs
    if n.contains("aqc111") || n.contains("aqc112") {
        return Some(5_000_000_000);
    }
    // 2.5 Gbps NICs (super common consumer market — these very often link at 1 Gbps incorrectly)
    if n.contains("rtl8125")
        || n.contains("rtl 8125")
        || n.contains("realtek 2.5")
        || n.contains("i225")
        || n.contains("i226")
        || n.contains("killer e3100")
        || n.contains("killer e3000")
    {
        return Some(2_500_000_000);
    }
    // Wi-Fi 7 (BE) — capable of 5+ Gbps but real-world link rates much lower
    if n.contains("wi-fi 7") || n.contains("wifi 7") || n.contains("be200") {
        return Some(5_800_000_000);
    }
    // Wi-Fi 6E (AX) — capable of ~2.4 Gbps theoretical
    if n.contains("ax210") || n.contains("ax211") || n.contains("ax411") {
        return Some(2_400_000_000);
    }
    // Wi-Fi 6 (AX) — capable of ~1.2 Gbps
    if n.contains("ax200") || n.contains("ax201") || n.contains("ax3000") {
        return Some(1_200_000_000);
    }
    None
}

fn human_bps(bps: u64) -> String {
    if bps >= 1_000_000_000 {
        let g = bps as f64 / 1_000_000_000.0;
        if g >= 10.0 {
            format!("{:.0} Gbps", g)
        } else {
            format!("{:.1} Gbps", g)
        }
    } else if bps >= 1_000_000 {
        format!("{} Mbps", bps / 1_000_000)
    } else if bps >= 1_000 {
        format!("{} Kbps", bps / 1_000)
    } else {
        format!("{} bps", bps)
    }
}

/// Network link speed check — flags physical adapters linked below their hardware capability.
/// Most common case: a 2.5 GbE NIC (Realtek RTL8125 / Intel I225-V/I226-V) negotiating at
/// 1 Gbps because of cable, switch, or driver issues.
pub fn check_network_link_speed() -> Finding {
    let adapters: Vec<Win32NetworkAdapter> = match wmi_query(
        "SELECT Name, NetConnectionID, Speed, MaxSpeed, AdapterType, PhysicalAdapter, NetEnabled, MACAddress FROM Win32_NetworkAdapter",
    ) {
        Ok(v) => v,
        Err(e) => {
            return Finding::unknown(
                "network.linkspeed",
                Category::Background,
                "Network Link Speed",
                &e,
            )
        }
    };

    // Filter to active physical adapters with a non-zero link speed (i.e. actually connected)
    let active: Vec<&Win32NetworkAdapter> = adapters
        .iter()
        .filter(|a| {
            a.physical_adapter == Some(true)
                && a.net_enabled == Some(true)
                && a.speed.unwrap_or(0) > 0
                && a.mac_address.is_some()
        })
        .collect();

    if active.is_empty() {
        return Finding::unknown(
            "network.linkspeed",
            Category::Background,
            "Network Link Speed",
            "No active network adapters detected",
        );
    }

    let mut underlinked: Vec<(String, u64, u64)> = Vec::new();
    let mut summary_lines: Vec<String> = Vec::new();
    for a in &active {
        let name = a.name.clone().unwrap_or_else(|| "Unknown".into());
        let speed = a.speed.unwrap_or(0);
        let conn = a.net_connection_id.clone().unwrap_or_else(|| "-".into());
        summary_lines.push(format!("{} ({}): {}", conn, name, human_bps(speed)));
        if let Some(expected) = expected_max_bps(&name) {
            // Only flag if linked at less than 80% of expected — small mismatches happen normally
            if speed > 0 && (speed as f64) < (expected as f64 * 0.8) {
                underlinked.push((name, speed, expected));
            }
        }
    }

    if underlinked.is_empty() {
        let mut f = Finding::ok(
            "network.linkspeed",
            Category::Background,
            "Network Link Speed",
            "All active adapters linked at expected speeds",
        );
        f.current_value = Some(summary_lines.join(" · "));
        f
    } else {
        let (name, speed, expected) = &underlinked[0];
        Finding {
            id: "network.linkspeed".into(),
            category: Category::Background,
            severity: Severity::Warning,
            title: "Network Adapter Linked Below Capability".into(),
            summary: format!(
                "{} is capable of {} but is linked at only {}. Likely the cable, the switch port, or the driver's auto-negotiation.",
                name,
                human_bps(*expected),
                human_bps(*speed)
            ),
            detail: "Realtek RTL8125 and Intel I225-V/I226-V are the most common consumer 2.5 GbE NICs and they very often negotiate down to 1 Gbps when paired with a Cat5e cable or a 1 Gbps router/switch port. The cap is silent — Windows just shows '1.0 Gbps'.".into(),
            fix_steps: vec![
                "Check the cable: needs Cat5e+ for 2.5G, Cat6+ recommended for stability".into(),
                "Check the router/switch port: must explicitly support 2.5/5/10 GbE — most home routers don't".into(),
                "Force the speed in Device Manager: NIC properties → Advanced → 'Speed & Duplex' → set to '2.5 Gbps Full Duplex'".into(),
                "If forcing fails immediately, the OTHER end (router) is the limit — needs a 2.5G+ switch".into(),
                "For Intel I225-V Rev_03 specifically: known firmware issues, update Intel LAN driver to latest from Intel.com".into(),
            ],
            estimated_gain: Some(format!(
                "{} additional bandwidth (only relevant for LAN transfers, not internet usually)",
                human_bps(expected - speed)
            )),
            safety_note: Some("Safe — driver setting, fully reversible.".into()),
            doc_url: Some(
                "https://forums.tomshardware.com/threads/only-1-gbps-networking-speed-on-an-advertised-2-5-gbps-network-motherboard.3678631/".into(),
            ),
            current_value: Some(summary_lines.join(" · ")),
            expected_value: Some(format!("{} on the affected adapter", human_bps(*expected))),
            auto_fix: None,
        }
    }
}
