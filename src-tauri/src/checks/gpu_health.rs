// Live GPU telemetry surface — pulls vendor SDK data and emits readable findings:
//   - thermals (edge / junction / memory temps)
//   - cooling (fan RPM, %)
//   - power draw
//   - clocks (core, memory)
//   - PCIe link (gen, width)
//
// Each is a separate finding so users can quickly scan / filter. Severity is conservative —
// only escalate to Warning when there's a real performance or hardware-health concern.

use super::display::is_dgpu;
use super::gpu_vendor::GpuVendorData;
use super::{Category, Finding, Severity};

/// One combined finding showing all live sensors. Cleaner than 5 separate cards.
pub fn check_telemetry(d: &GpuVendorData) -> Finding {

    if d.source.is_none() {
        // No vendor SDK available — this is the normal case for systems where REDLINE can't
        // load any vendor DLL (e.g., NVIDIA-only system, since NVAPI isn't wired yet).
        return Finding::ok(
            "gpu.telemetry",
            Category::Gpu,
            "GPU Live Telemetry",
            "No supported vendor SDK responded (AMD ADL only in v0.2.0; NVIDIA / Intel coming later)",
        );
    }

    // Build a rich one-line summary of everything we got
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = d.temp_edge_c {
        parts.push(format!("Edge {}°C", t.round() as u32));
    }
    if let Some(t) = d.temp_junction_c {
        parts.push(format!("Junction {}°C", t.round() as u32));
    }
    if let Some(t) = d.temp_memory_c {
        parts.push(format!("Mem {}°C", t.round() as u32));
    }
    if let Some(rpm) = d.fan_rpm {
        let pct = d.fan_percent.map(|p| format!(" ({}%)", p)).unwrap_or_default();
        parts.push(format!("Fan {} RPM{}", rpm, pct));
    } else if let Some(pct) = d.fan_percent {
        parts.push(format!("Fan {}%", pct));
    }
    if let Some(w) = d.power_w {
        parts.push(format!("{} W", w.round() as u32));
    }
    if let (Some(core), Some(mem)) = (d.clock_core_mhz, d.clock_memory_mhz) {
        parts.push(format!("{}/{} MHz core/mem", core, mem));
    }
    if let (Some(gen), Some(width)) = (d.pcie_gen, d.pcie_width) {
        parts.push(format!("PCIe {}.0 ×{}", gen, width));
    }

    let summary = if parts.is_empty() {
        format!(
            "Vendor SDK ({}) responded but no sensors readable on {}",
            d.source.as_deref().unwrap_or("?"),
            d.adapter_name.as_deref().unwrap_or("GPU")
        )
    } else {
        parts.join(" · ")
    };

    // Severity: warn only on real overheating
    let mut severity = Severity::Info;
    if d.temp_junction_c.unwrap_or(0.0) >= 100.0 {
        severity = Severity::Warning;
    } else if d.temp_edge_c.unwrap_or(0.0) >= 90.0 {
        severity = Severity::Warning;
    }

    let title = if severity == Severity::Warning {
        format!(
            "GPU Running Hot — {}",
            d.adapter_name.as_deref().unwrap_or("GPU")
        )
    } else {
        format!(
            "GPU Live: {}",
            d.adapter_name.as_deref().unwrap_or("Telemetry")
        )
    };

    let detail = format!(
        "Live values from {}. Read at scan time — re-run RESCAN under load to see how the GPU behaves at the limit.",
        d.source.as_deref().unwrap_or("vendor SDK")
    );

    if severity == Severity::Info {
        let mut f = Finding::ok("gpu.telemetry", Category::Gpu, &title, &summary);
        f.detail = detail;
        f.current_value = Some(format!(
            "{} via {}",
            d.adapter_name.as_deref().unwrap_or("?"),
            d.source.as_deref().unwrap_or("?")
        ));
        f
    } else {
        Finding {
            id: "gpu.telemetry".into(),
            category: Category::Gpu,
            severity,
            title,
            summary,
            detail: detail.clone(),
            fix_steps: vec![
                "Check that case airflow is good — front intake + rear exhaust at minimum".into(),
                "Reapply thermal paste / pads if the GPU is 3+ years old".into(),
                "Increase fan curve in AMD Software → Performance → Tuning → Manual fan".into(),
                "Lower power limit by 5-10% (negligible perf hit, big temp drop)".into(),
            ],
            estimated_gain: Some("Stable boost clocks, less throttling".into()),
            safety_note: Some("Junction temp >100°C means the GPU is throttling itself.".into()),
            doc_url: None,
            current_value: Some(detail),
            expected_value: Some("Junction <95°C under sustained load".into()),
            auto_fix: None,
        }
    }
}

/// PCIe link gen check.
///
/// **Important**: modern AMD + NVIDIA GPUs aggressively downshift the PCIe link at idle (ASPM
/// — Active State Power Management). A 7800 XT in desktop idle will show PCIe 1.1 / 2.0 ×16
/// because there's nothing to transfer; under load it ramps to full Gen 4. So we only flag
/// a Warning when the GPU is *actually busy* and linked below capability. Idle scenes get an
/// Info-level "this is ASPM, verify under load" message.
pub fn check_pcie_link(d: &GpuVendorData) -> Finding {
    let Some(gpu_name) = d.adapter_name.clone() else {
        return Finding::ok(
            "gpu.pcie_link",
            Category::Gpu,
            "PCIe Link",
            "Vendor SDK didn't report adapter info — skipped",
        );
    };

    let Some(gen) = d.pcie_gen else {
        return Finding::ok(
            "gpu.pcie_link",
            Category::Gpu,
            "PCIe Link",
            "Vendor SDK reachable but PCIe info not exposed by this driver",
        );
    };

    let width = d.pcie_width.unwrap_or(0);
    // Prefer PnP-reported max (real hardware capability including BIOS/slot constraints) over
    // our hardcoded model lookup (which only knows what the chip supports in isolation).
    let expected_gen = d.pcie_max_gen.or_else(|| expected_pcie_gen(&gpu_name));
    let n = gpu_name.to_lowercase();
    let dgpu_match = is_dgpu(&n);

    // Load detection — try power first (most reliable when reported), then GPU usage % as
    // backup since some RDNA3 setups report power as 0 even under load. Anything >20% util
    // counts as active.
    let load_state = match (d.power_w, d.gpu_usage_percent) {
        (Some(w), _) if w > 30.0 => LoadState::Active(w),
        (Some(w), _) => LoadState::Idle(w),
        (None, Some(pct)) if pct > 20 => LoadState::ActiveByUsage(pct),
        (None, Some(pct)) => LoadState::IdleByUsage(pct),
        (None, None) => LoadState::Unknown,
    };

    let summary_link = format!("PCIe {}.0 ×{}", gen, width);
    let power_label = match &load_state {
        LoadState::Active(w) => format!("{} W active", w.round() as u32),
        LoadState::Idle(w) => format!("{} W idle", w.round() as u32),
        LoadState::ActiveByUsage(pct) => format!("{}% util active", pct),
        LoadState::IdleByUsage(pct) => format!("{}% util idle", pct),
        LoadState::Unknown => "load unknown — driver didn't expose power or activity".to_string(),
    };
    let _ = load_state; // load_state is captured by power_label; severity is no longer load-dependent

    if let (Some(exp), true) = (expected_gen, dgpu_match) {
        if gen >= exp {
            let mut f = Finding::ok(
                "gpu.pcie_link",
                Category::Gpu,
                "PCIe Link",
                &format!("{} — at or above expected ({}.0)", summary_link, exp),
            );
            f.current_value = Some(format!("{} · {}", summary_link, power_label));
            return f;
        }

        // Linked below capability — but on AMD this is OFTEN intentional dynamic scaling, not
        // a real bottleneck. The link only ramps to max gen when bandwidth demand justifies it.
        // Even moderately demanding games (Dota 2, CS2) use little PCIe bandwidth and stay at
        // Gen 2 ×16 (8 GB/s, plenty). Only stress workloads (3DMark Port Royal, 4K + RT, GPU
        // compute) push the link to its capability limit.
        //
        // So: NEVER raise this above Info. If the platform is genuinely capped (B450), that's a
        // separate finding (motherboard/chipset).
        Finding {
            id: "gpu.pcie_link".into(),
            category: Category::Gpu,
            severity: Severity::Info,
            title: format!("PCIe Link Currently {}.0 — Capable of {}.0", gen, exp),
            summary: format!(
                "{} is on a PCIe {}.0 ×{} link right now ({}). Probably normal — modern AMD/NVIDIA GPUs scale PCIe gen by bandwidth demand and only ramp to full speed under stress workloads.",
                gpu_name, gen, width, power_label
            ),
            detail: "AMD's driver dynamically scales PCIe link generation based on actual bandwidth demand. Most games (including esports titles like Dota / CS2) don't saturate Gen 2 ×16 (8 GB/s), so the driver keeps the link at Gen 2 to save power. Only sustained heavy workloads — 3DMark Port Royal, 4K with ray tracing, GPU compute, video encoding — push it to its max gen. So 'PCIe 2.0 in Dota' is usually CORRECT behavior, not a problem.\n\nTo verify your hardware is REALLY capable of Gen 4, see the fix steps below.".into(),
            fix_steps: vec![
                "GROUND TRUTH check: download GPU-Z (free, techpowerup.com), look at the 'Bus Interface' row".into(),
                "GPU-Z shows BOTH the capability and the current link, e.g. 'PCIe x16 4.0 @ x16 2.0' — capable of 4, currently at 2".into(),
                "Click the small '?' next to Bus Interface in GPU-Z → runs PCIe Render Test → forces max gen briefly".into(),
                "If PCIe Render Test bumps it to 4.0 → your hardware works fine, dynamic scaling is doing its job".into(),
                "If even the test stays at <4.0 → real cap (B450 chipset only Gen 3, BIOS forced Gen 3 for stability, GPU in chipset slot, etc.)".into(),
                format!("Current REDLINE reading: {} ({}). Could be ASPM / dynamic scaling / real cap — only GPU-Z's render test can tell.", summary_link, power_label),
            ],
            estimated_gain: Some("Likely no actual gain — verify with GPU-Z first".into()),
            safety_note: Some("ADL's PCIe sensor reflects current dynamic state, not max capability. Don't panic about Gen 2 readings until you've checked GPU-Z.".into()),
            doc_url: Some("https://www.techpowerup.com/gpuz/".into()),
            current_value: Some(format!("{} · {}", summary_link, power_label)),
            expected_value: Some(format!("Capable: PCIe {}.0 ×16 — current scales by bandwidth demand", exp)),
            auto_fix: None,
        }
    } else {
        let mut f = Finding::ok(
            "gpu.pcie_link",
            Category::Gpu,
            "PCIe Link",
            &format!("{} at negotiated speed", summary_link),
        );
        f.current_value = Some(format!("{} · {}", summary_link, power_label));
        f
    }
}

enum LoadState {
    Active(f32),
    Idle(f32),
    ActiveByUsage(u32),
    IdleByUsage(u32),
    Unknown,
}

/// Returns the highest PCIe generation a given GPU model is rated for, based on chip family.
fn expected_pcie_gen(gpu_name: &str) -> Option<u32> {
    let n = gpu_name.to_lowercase();
    // RDNA3 (RX 7000) and RDNA4 (RX 8000+/RX 9000+): PCIe 4.0
    // (RDNA4 reportedly stays on PCIe 4.0 too; AMD has been conservative here)
    if n.contains("rx 7") || n.contains("rx 8") || n.contains("rx 9") {
        return Some(4);
    }
    // RDNA2 (RX 6000): PCIe 4.0
    if n.contains("rx 6") {
        return Some(4);
    }
    // RDNA1 (RX 5000): PCIe 4.0
    if n.contains("rx 5") {
        return Some(4);
    }
    // RTX 30: PCIe 4.0; RTX 40: PCIe 4.0; RTX 50: PCIe 5.0
    if n.contains("rtx 50") {
        return Some(5);
    }
    if n.contains("rtx 30") || n.contains("rtx 40") {
        return Some(4);
    }
    // Intel Arc Battlemage: PCIe 5.0; Arc Alchemist: PCIe 4.0
    if n.contains("battlemage") || n.contains("arc b") {
        return Some(5);
    }
    if n.contains("arc ") {
        return Some(4);
    }
    None
}
