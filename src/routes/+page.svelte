<script lang="ts">
  import { onMount } from "svelte";
  import {
    type Finding,
    type ScanReport,
    type Severity,
    type Category,
    type ApplyResult,
    CATEGORY_LABELS,
    SEVERITY_RANK,
    computeHealthScore,
    counts,
  } from "$lib/types";
  import { mockReport } from "$lib/mockData";

  type FilterMode = "all" | "issues" | "ok" | Category;

  let report = $state<ScanReport | null>(null);
  let scanning = $state(false);
  let lastScanError = $state<string | null>(null);
  let filter = $state<FilterMode>("issues");
  let expandedId = $state<string | null>(null);
  let isTauri = $state(false);

  async function runScan() {
    scanning = true;
    lastScanError = null;
    try {
      // Detect Tauri runtime; if absent (browser preview), use mock data
      // @ts-expect-error tauri internals
      if (typeof window !== "undefined" && window.__TAURI_INTERNALS__) {
        isTauri = true;
        const { invoke } = await import("@tauri-apps/api/core");
        report = await invoke<ScanReport>("scan_system");
      } else {
        isTauri = false;
        // Simulate latency for visual feedback
        await new Promise((r) => setTimeout(r, 800));
        report = mockReport;
      }
    } catch (e) {
      lastScanError = String(e);
      console.error("scan", e);
    } finally {
      scanning = false;
    }
  }

  onMount(runScan);

  let healthScore = $derived(report ? computeHealthScore(report.findings) : 0);
  let counts_ = $derived(report ? counts(report.findings) : null);

  // Sorted, then filtered list
  let displayFindings = $derived.by(() => {
    if (!report) return [];
    const sorted = [...report.findings].sort(
      (a, b) => SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity],
    );
    if (filter === "all") return sorted;
    if (filter === "issues")
      return sorted.filter(
        (f) => f.severity === "critical" || f.severity === "warning" || f.severity === "info" || f.severity === "unknown",
      );
    if (filter === "ok") return sorted.filter((f) => f.severity === "ok");
    return sorted.filter((f) => f.category === filter);
  });

  let topFixes = $derived(
    report
      ? [...report.findings]
          .filter((f) => f.severity === "critical" || f.severity === "warning")
          .sort((a, b) => SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity])
          .slice(0, 4)
      : [],
  );

  let autoFixCount = $derived(
    report ? report.findings.filter((f) => f.auto_fix !== null).length : 0,
  );

  // Tachometer geometry
  const GAUGE_R = 110;
  const GAUGE_CX = 150;
  const GAUGE_CY = 160;
  const ARC_START_DEG = -135;
  const ARC_END_DEG = 135;
  const ARC_SPAN = ARC_END_DEG - ARC_START_DEG;

  function polar(cx: number, cy: number, r: number, deg: number) {
    const rad = ((deg - 90) * Math.PI) / 180;
    return { x: cx + r * Math.cos(rad), y: cy + r * Math.sin(rad) };
  }
  function arcPath(r: number, startDeg: number, endDeg: number) {
    const s = polar(GAUGE_CX, GAUGE_CY, r, startDeg);
    const e = polar(GAUGE_CX, GAUGE_CY, r, endDeg);
    const large = endDeg - startDeg > 180 ? 1 : 0;
    return `M ${s.x} ${s.y} A ${r} ${r} 0 ${large} 1 ${e.x} ${e.y}`;
  }

  let needleAngle = $derived(ARC_START_DEG + (healthScore / 100) * ARC_SPAN);
  let scoreColor = $derived(
    healthScore >= 85
      ? "#2dd4a4"
      : healthScore >= 60
        ? "#ffa233"
        : healthScore >= 30
          ? "#ff7733"
          : "#ff3850",
  );
  let scoreLabel = $derived(
    healthScore >= 85
      ? "OPTIMAL"
      : healthScore >= 60
        ? "TUNABLE"
        : healthScore >= 30
          ? "UNDERPERFORMING"
          : "CRITICAL",
  );

  const SEV_META: Record<
    Severity,
    { label: string; color: string; glyph: string }
  > = {
    critical: { label: "CRITICAL", color: "#ff3850", glyph: "▲" },
    warning: { label: "WARNING", color: "#ffa233", glyph: "●" },
    info: { label: "INFO", color: "#4a9eff", glyph: "●" },
    ok: { label: "OK", color: "#2dd4a4", glyph: "✓" },
    unknown: { label: "UNKNOWN", color: "#7a7e8c", glyph: "?" },
  };

  function toggleExpand(id: string) {
    expandedId = expandedId === id ? null : id;
  }

  async function openLink(url: string) {
    if (isTauri) {
      try {
        const { openUrl } = await import("@tauri-apps/plugin-opener");
        await openUrl(url);
      } catch (e) {
        console.error("opener", e);
        window.open(url, "_blank");
      }
    } else {
      window.open(url, "_blank");
    }
  }

  function categoriesPresent(): Category[] {
    if (!report) return [];
    const set = new Set<Category>();
    for (const f of report.findings) set.add(f.category);
    return Array.from(set);
  }

  // Per-finding apply state: 'idle' | 'applying' | 'done' | 'error' + last message
  let applyState = $state<Record<string, { state: string; message: string }>>({});

  async function applyFix(finding: Finding) {
    if (!finding.auto_fix) return;
    applyState = { ...applyState, [finding.id]: { state: "applying", message: "" } };
    try {
      let result: ApplyResult;
      if (isTauri) {
        const { invoke } = await import("@tauri-apps/api/core");
        result = await invoke<ApplyResult>("apply_fix", { findingId: finding.id });
      } else {
        // Browser preview: simulate
        await new Promise((r) => setTimeout(r, 600));
        result = {
          success: true,
          message: "(demo mode) Pretend the fix was applied",
          previous_value: finding.current_value,
          new_value: finding.expected_value,
          restart_required: false,
          rescan_recommended: true,
        };
      }
      if (result.success) {
        applyState = { ...applyState, [finding.id]: { state: "done", message: result.message } };
        if (result.rescan_recommended) {
          // Soft-rescan after a short delay so the user sees the success state first
          setTimeout(() => runScan(), 1200);
        }
      } else {
        applyState = { ...applyState, [finding.id]: { state: "error", message: result.message } };
      }
    } catch (e) {
      applyState = {
        ...applyState,
        [finding.id]: { state: "error", message: String(e) },
      };
    }
  }

  let copyState = $state<"idle" | "copied" | "error">("idle");
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  let reportPanelOpen = $state(false);
  let reportText = $state("");

  function formatReport(r: ScanReport): string {
    const ts = new Date(r.timestamp_ms).toISOString().split("T")[0];
    const score = computeHealthScore(r.findings);
    const c = counts(r.findings);
    const sortedFindings = [...r.findings].sort(
      (a, b) => SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity],
    );

    const lines: string[] = [];
    lines.push(`# REDLINE Report — ${ts}`);
    lines.push("");
    lines.push("## System");
    let cpuLine = `- **CPU**: ${r.system.cpu_name}`;
    if (r.system.cpu_cores && r.system.cpu_threads) {
      cpuLine += ` — ${r.system.cpu_cores}C/${r.system.cpu_threads}T`;
    }
    if (r.system.cpu_max_mhz) {
      cpuLine += ` @ ${(r.system.cpu_max_mhz / 1000).toFixed(2)} GHz base`;
    }
    if (r.system.cpu_current_mhz) {
      cpuLine += ` (current: ${(r.system.cpu_current_mhz / 1000).toFixed(2)} GHz)`;
    }
    lines.push(cpuLine);
    let gpuLine = `- **GPU**: ${r.system.gpu_names.join(" + ") || "—"}`;
    if (r.system.gpu_vendor) gpuLine += ` (board by ${r.system.gpu_vendor})`;
    if (r.system.gpu_driver) gpuLine += ` — driver ${r.system.gpu_driver}`;
    lines.push(gpuLine);
    let ramLine = `- **RAM**: ${r.system.ram_total_gb.toFixed(1)} GB`;
    if (r.system.ram_type) ramLine += ` ${r.system.ram_type}`;
    if (r.system.ram_speed_mhz) ramLine += ` @ ${r.system.ram_speed_mhz} MT/s`;
    if (r.system.ram_channels) {
      const ch = r.system.ram_channels;
      const label = ch === 1 ? "single" : ch === 2 ? "dual" : ch === 4 ? "quad" : `${ch}-way`;
      ramLine += ` ${label}-channel`;
    }
    if (r.system.ram_slots_used)
      ramLine += ` (${r.system.ram_slots_used} stick${r.system.ram_slots_used === 1 ? "" : "s"})`;
    lines.push(ramLine);
    if (r.system.motherboard_model) {
      const vendor = r.system.motherboard_vendor
        ? `${r.system.motherboard_vendor} `
        : "";
      lines.push(`- **Motherboard**: ${vendor}${r.system.motherboard_model}`);
    }
    let osLine = `- **OS**: ${r.system.os_caption}`;
    if (r.system.os_install_date)
      osLine += ` (installed ${r.system.os_install_date})`;
    lines.push(osLine);
    lines.push(
      `- **BIOS**: ${r.system.bios_vendor} ${r.system.bios_version}` +
        (r.system.bios_release_date ? ` (${r.system.bios_release_date})` : ""),
    );
    lines.push(`- **Boot**: ${r.system.firmware_type}`);
    lines.push("");
    lines.push(`## Health Score: ${score}/100`);
    lines.push(
      `${c.critical} critical · ${c.warning} warning · ${c.info} info · ${c.ok} ok`,
    );
    lines.push("");

    const buckets: { sev: Severity; heading: string }[] = [
      { sev: "critical", heading: "## Critical Issues" },
      { sev: "warning", heading: "## Warnings" },
      { sev: "info", heading: "## Info" },
      { sev: "unknown", heading: "## Could not detect" },
      { sev: "ok", heading: "## OK" },
    ];

    for (const b of buckets) {
      const items = sortedFindings.filter((f) => f.severity === b.sev);
      if (items.length === 0) continue;
      lines.push(b.heading);
      lines.push("");
      for (const f of items) {
        lines.push(`### ${f.title}`);
        if (f.summary) lines.push(f.summary);
        if (f.current_value)
          lines.push(`- Current: \`${f.current_value}\``);
        if (f.expected_value)
          lines.push(`- Target: \`${f.expected_value}\``);
        if (f.estimated_gain)
          lines.push(`- Estimated gain: ${f.estimated_gain}`);
        if (b.sev !== "ok" && f.fix_steps.length > 0) {
          lines.push("");
          lines.push("**Fix:**");
          f.fix_steps.forEach((s, i) => lines.push(`${i + 1}. ${s}`));
        }
        if (f.safety_note) {
          lines.push("");
          lines.push(`> ${f.safety_note}`);
        }
        lines.push("");
      }
    }
    lines.push("---");
    lines.push("Generated by REDLINE PC Audit");
    return lines.join("\n");
  }

  async function copyReport() {
    if (!report) return;
    if (copyTimer) clearTimeout(copyTimer);
    const md = formatReport(report);
    reportText = md;
    try {
      await navigator.clipboard.writeText(md);
      copyState = "copied";
      copyTimer = setTimeout(() => (copyState = "idle"), 2200);
    } catch (e) {
      console.error("clipboard", e);
      // Fallback: open the panel so the user can manually select+copy
      copyState = "error";
      reportPanelOpen = true;
      copyTimer = setTimeout(() => (copyState = "idle"), 2200);
    }
  }

  function openReportPanel() {
    if (!report) return;
    reportText = formatReport(report);
    reportPanelOpen = true;
  }

  function closeReportPanel() {
    reportPanelOpen = false;
  }

  async function copyFromPanel(textarea: HTMLTextAreaElement) {
    textarea.select();
    try {
      await navigator.clipboard.writeText(textarea.value);
      copyState = "copied";
    } catch {
      // Last resort: legacy execCommand
      try {
        document.execCommand("copy");
        copyState = "copied";
      } catch {
        copyState = "error";
      }
    }
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copyState = "idle"), 2200);
  }
</script>

<main class="app">
  <!-- Background layers -->
  <div class="bg-grid"></div>
  <div class="bg-glow a"></div>
  <div class="bg-glow b"></div>

  <!-- Top bar -->
  <header class="topbar">
    <div class="brand">
      <span class="brand-mark">▲</span>
      <span class="brand-text">RED<span class="accent">LINE</span></span>
      <span class="brand-tag">PC AUDIT</span>
    </div>
    <div class="top-actions">
      {#if !isTauri && report}
        <span class="demo-badge">DEMO DATA</span>
      {/if}
      {#if report}
        <span class="meta">
          Last scan: {new Date(report.timestamp_ms).toLocaleTimeString()}
        </span>
      {/if}
      <button
        class="btn-secondary"
        class:copied={copyState === "copied"}
        class:errored={copyState === "error"}
        disabled={!report || scanning}
        onclick={copyReport}
        title="Copy a markdown report to your clipboard"
      >
        {#if copyState === "copied"}
          <span class="btn-icon">✓</span> COPIED
        {:else if copyState === "error"}
          <span class="btn-icon">✕</span> FAILED
        {:else}
          <span class="btn-icon">⎘</span> COPY REPORT
        {/if}
      </button>
      <button class="btn-primary" disabled={scanning} onclick={runScan}>
        {#if scanning}
          <span class="spinner"></span> SCANNING…
        {:else}
          <span class="btn-icon">↻</span> RESCAN
        {/if}
      </button>
    </div>
  </header>

  {#if !report && scanning}
    <div class="loading-state">
      <div class="loading-text">SCANNING SYSTEM…</div>
      <div class="loading-bar"><div class="loading-fill"></div></div>
    </div>
  {:else if !report && lastScanError}
    <div class="error-state">
      <h2>Scan failed</h2>
      <pre>{lastScanError}</pre>
      <button class="btn-primary" onclick={runScan}>Retry</button>
    </div>
  {:else if report}
    <!-- HERO ROW: gauge + system summary -->
    <section class="hero">
      <div class="gauge-card">
        <svg viewBox="0 0 300 260" class="gauge">
          <!-- Outer ring decoration -->
          <circle
            cx={GAUGE_CX}
            cy={GAUGE_CY}
            r={GAUGE_R + 10}
            fill="none"
            stroke="#2a2c36"
            stroke-width="1"
            stroke-dasharray="2 4"
          />

          <!-- Background arc (track) -->
          <path
            d={arcPath(GAUGE_R, ARC_START_DEG, ARC_END_DEG)}
            stroke="#1c1e26"
            stroke-width="22"
            fill="none"
            stroke-linecap="round"
          />

          <!-- Colored zones -->
          <path
            d={arcPath(GAUGE_R, ARC_START_DEG, ARC_START_DEG + ARC_SPAN * 0.30)}
            stroke="#ff3850"
            stroke-width="22"
            fill="none"
            stroke-linecap="butt"
            opacity="0.85"
          />
          <path
            d={arcPath(GAUGE_R, ARC_START_DEG + ARC_SPAN * 0.30, ARC_START_DEG + ARC_SPAN * 0.60)}
            stroke="#ff7733"
            stroke-width="22"
            fill="none"
            stroke-linecap="butt"
            opacity="0.85"
          />
          <path
            d={arcPath(GAUGE_R, ARC_START_DEG + ARC_SPAN * 0.60, ARC_START_DEG + ARC_SPAN * 0.85)}
            stroke="#ffa233"
            stroke-width="22"
            fill="none"
            stroke-linecap="butt"
            opacity="0.85"
          />
          <path
            d={arcPath(GAUGE_R, ARC_START_DEG + ARC_SPAN * 0.85, ARC_END_DEG)}
            stroke="#2dd4a4"
            stroke-width="22"
            fill="none"
            stroke-linecap="butt"
            opacity="0.85"
          />

          <!-- Tick marks every 10% (no numeric labels — the colored zones convey the scale) -->
          {#each Array.from({ length: 11 }, (_, i) => i) as i}
            {@const tickAngle = ARC_START_DEG + (i / 10) * ARC_SPAN}
            {@const inner = polar(GAUGE_CX, GAUGE_CY, GAUGE_R - 15, tickAngle)}
            {@const outer = polar(GAUGE_CX, GAUGE_CY, GAUGE_R - 4, tickAngle)}
            <line
              x1={inner.x}
              y1={inner.y}
              x2={outer.x}
              y2={outer.y}
              stroke={i % 5 === 0 ? "#e8eaf0" : "#5a5e6c"}
              stroke-width={i % 5 === 0 ? 2 : 1}
            />
          {/each}

          <!-- Needle -->
          <g
            transform="rotate({needleAngle} {GAUGE_CX} {GAUGE_CY})"
            style="transition: transform 1.4s cubic-bezier(.4,1.6,.4,1);"
          >
            <line
              x1={GAUGE_CX}
              y1={GAUGE_CY}
              x2={GAUGE_CX}
              y2={GAUGE_CY - GAUGE_R + 10}
              stroke={scoreColor}
              stroke-width="3"
              stroke-linecap="round"
              filter="url(#needleGlow)"
            />
            <circle cx={GAUGE_CX} cy={GAUGE_CY} r="9" fill="#1a1b22" stroke={scoreColor} stroke-width="2" />
            <circle cx={GAUGE_CX} cy={GAUGE_CY} r="3" fill={scoreColor} />
          </g>

          <defs>
            <filter id="needleGlow" x="-50%" y="-50%" width="200%" height="200%">
              <feGaussianBlur stdDeviation="2.5" />
            </filter>
          </defs>

          <!-- Score number under needle pivot -->
          <text
            x={GAUGE_CX}
            y={GAUGE_CY + 50}
            text-anchor="middle"
            fill="#e8eaf0"
            font-size="44"
            font-weight="200"
            font-family="'Segoe UI Variable', 'Inter', sans-serif"
            style="letter-spacing: -2px;"
          >
            {healthScore}
          </text>
          <text
            x={GAUGE_CX}
            y={GAUGE_CY + 70}
            text-anchor="middle"
            fill={scoreColor}
            font-size="11"
            font-weight="800"
            font-family="monospace"
            style="letter-spacing: 3px;"
          >
            {scoreLabel}
          </text>
        </svg>
        {#if counts_}
          <div class="severity-counts">
            {#if counts_.critical > 0}
              <div class="count-pill" style="--c: #ff3850">
                <span class="count-num">{counts_.critical}</span>
                <span class="count-lab">CRITICAL</span>
              </div>
            {/if}
            {#if counts_.warning > 0}
              <div class="count-pill" style="--c: #ffa233">
                <span class="count-num">{counts_.warning}</span>
                <span class="count-lab">WARNING</span>
              </div>
            {/if}
            {#if counts_.info > 0}
              <div class="count-pill" style="--c: #4a9eff">
                <span class="count-num">{counts_.info}</span>
                <span class="count-lab">INFO</span>
              </div>
            {/if}
            {#if counts_.unknown > 0}
              <div class="count-pill" style="--c: #7a7e8c">
                <span class="count-num">{counts_.unknown}</span>
                <span class="count-lab">UNKNOWN</span>
              </div>
            {/if}
            {#if counts_.ok > 0}
              <div class="count-pill" style="--c: #2dd4a4">
                <span class="count-num">{counts_.ok}</span>
                <span class="count-lab">OK</span>
              </div>
            {/if}
          </div>
        {/if}
      </div>

      <div class="system-card">
        <div class="card-title">
          <span class="title-bar"></span>
          <span>SYSTEM</span>
        </div>
        <dl class="sys-grid">
          <dt>CPU</dt>
          <dd class="mono">
            {report.system.cpu_name}
            {#if report.system.cpu_cores || report.system.cpu_max_mhz}
              <div class="sub">
                {#if report.system.cpu_cores && report.system.cpu_threads}
                  {report.system.cpu_cores}C / {report.system.cpu_threads}T
                {/if}
                {#if report.system.cpu_max_mhz}
                  · {(report.system.cpu_max_mhz / 1000).toFixed(2)} GHz base
                {/if}
                {#if report.system.cpu_current_mhz}
                  · <span class="strong">{(report.system.cpu_current_mhz / 1000).toFixed(2)} GHz now</span>
                {/if}
              </div>
            {/if}
          </dd>

          <dt>GPU</dt>
          <dd class="mono">
            {report.system.gpu_names.join(" + ") || "—"}
            <div class="sub">
              {#if report.system.gpu_vendor}
                Board by <span class="strong">{report.system.gpu_vendor}</span>
              {/if}
              {#if report.system.gpu_vendor && report.system.gpu_driver}
                ·
              {/if}
              {#if report.system.gpu_driver}
                Driver {report.system.gpu_driver}
              {/if}
            </div>
          </dd>

          <dt>RAM</dt>
          <dd class="mono">
            {report.system.ram_total_gb.toFixed(1)} GB
            {#if report.system.ram_type}· {report.system.ram_type}{/if}
            {#if report.system.ram_speed_mhz}
              <span class="strong">@ {report.system.ram_speed_mhz} MT/s</span>
            {/if}
            {#if report.system.ram_channels}
              {@const ch = report.system.ram_channels}
              {@const label = ch === 1 ? "single" : ch === 2 ? "dual" : ch === 4 ? "quad" : `${ch}-way`}
              <span class="strong" class:warn={ch === 1 && (report.system.ram_slots_used ?? 0) > 1}>
                · {label}-channel
              </span>
            {/if}
            {#if report.system.ram_slots_used}
              <span class="muted">· {report.system.ram_slots_used} stick{report.system.ram_slots_used === 1 ? "" : "s"}</span>
            {/if}
          </dd>

          {#if report.system.motherboard_model}
            <dt>Board</dt>
            <dd class="mono">
              {report.system.motherboard_model}
              {#if report.system.motherboard_vendor}
                <div class="sub">{report.system.motherboard_vendor}</div>
              {/if}
            </dd>
          {/if}

          <dt>OS</dt>
          <dd class="mono">
            {report.system.os_caption}
            {#if report.system.os_install_date}
              <span class="muted"> · installed {report.system.os_install_date}</span>
            {/if}
          </dd>

          <dt>BIOS</dt>
          <dd class="mono">
            {report.system.bios_vendor} {report.system.bios_version}
            {#if report.system.bios_release_date}
              <span class="muted"> · {report.system.bios_release_date}</span>
            {/if}
          </dd>

          <dt>Boot</dt>
          <dd class="mono">{report.system.firmware_type}</dd>
        </dl>
      </div>
    </section>

    <!-- LIVE GPU TELEMETRY STRIP -->
    {#if report.gpu_live.source}
      {@const gl = report.gpu_live}
      {@const isHot = (gl.temp_junction_c ?? 0) >= 100 || (gl.temp_edge_c ?? 0) >= 90}
      {@const isIdle = (gl.power_w ?? 0) < 30}
      <section class="live-strip" class:hot={isHot}>
        <div class="live-head">
          <span class="title-bar"></span>
          <span class="live-label">LIVE — {gl.adapter_name || "GPU"}</span>
          <span class="live-source">via {gl.source}</span>
          <span class="live-state">
            {#if isHot}🔥 HOT{:else if isIdle}💤 IDLE{:else}⚡ ACTIVE{/if}
          </span>
        </div>
        <div class="live-grid">
          {#if gl.temp_edge_c !== null}
            <div class="live-tile">
              <div class="tile-label">EDGE</div>
              <div class="tile-value">{gl.temp_edge_c.toFixed(0)}<span class="tile-unit">°C</span></div>
            </div>
          {/if}
          {#if gl.temp_junction_c !== null}
            <div class="live-tile" class:warn={gl.temp_junction_c >= 95} class:crit={gl.temp_junction_c >= 100}>
              <div class="tile-label">JUNCTION</div>
              <div class="tile-value">{gl.temp_junction_c.toFixed(0)}<span class="tile-unit">°C</span></div>
            </div>
          {/if}
          {#if gl.temp_memory_c !== null}
            <div class="live-tile" class:warn={gl.temp_memory_c >= 95}>
              <div class="tile-label">MEM</div>
              <div class="tile-value">{gl.temp_memory_c.toFixed(0)}<span class="tile-unit">°C</span></div>
            </div>
          {/if}
          {#if gl.fan_rpm !== null}
            <div class="live-tile">
              <div class="tile-label">FAN</div>
              <div class="tile-value">{gl.fan_rpm}<span class="tile-unit">rpm{#if gl.fan_percent !== null} · {gl.fan_percent}%{/if}</span></div>
            </div>
          {/if}
          {#if gl.gpu_usage_percent !== null}
            <div class="live-tile">
              <div class="tile-label">USAGE</div>
              <div class="tile-value">{gl.gpu_usage_percent}<span class="tile-unit">%</span></div>
            </div>
          {/if}
          {#if gl.power_w !== null}
            <div class="live-tile">
              <div class="tile-label">POWER</div>
              <div class="tile-value">{gl.power_w.toFixed(0)}<span class="tile-unit">W</span></div>
            </div>
          {/if}
          {#if gl.clock_core_mhz !== null}
            <div class="live-tile">
              <div class="tile-label">CORE</div>
              <div class="tile-value">{gl.clock_core_mhz}<span class="tile-unit">MHz</span></div>
            </div>
          {/if}
          {#if gl.clock_memory_mhz !== null}
            <div class="live-tile">
              <div class="tile-label">VRAM CLK</div>
              <div class="tile-value">{gl.clock_memory_mhz}<span class="tile-unit">MHz</span></div>
            </div>
          {/if}
          {#if gl.pcie_gen !== null}
            <div class="live-tile">
              <div class="tile-label">PCIe</div>
              <div class="tile-value">
                {gl.pcie_gen}.0<span class="tile-unit">×{gl.pcie_width ?? "?"}</span>
              </div>
              {#if gl.pcie_max_gen !== null && gl.pcie_max_gen > gl.pcie_gen}
                <div class="tile-sub">max {gl.pcie_max_gen}.0×{gl.pcie_max_width ?? gl.pcie_width}</div>
              {/if}
            </div>
          {/if}
        </div>
      </section>
    {/if}

    <!-- TOP FIXES -->
    {#if topFixes.length > 0}
      <section class="top-fixes">
        <div class="section-header">
          <span class="title-bar"></span>
          <h2>TOP FIXES</h2>
          <span class="section-count">{topFixes.length} actionable</span>
        </div>
        <div class="fixes-grid">
          {#each topFixes as f (f.id)}
            <button
              class="fix-card"
              style="--sev: {SEV_META[f.severity].color}"
              onclick={() => {
                expandedId = f.id;
                document
                  .getElementById(`finding-${f.id}`)
                  ?.scrollIntoView({ behavior: "smooth", block: "center" });
              }}
            >
              <div class="fix-head">
                <span class="fix-glyph" style="color: {SEV_META[f.severity].color}">
                  {SEV_META[f.severity].glyph}
                </span>
                <span class="fix-title">{f.title}</span>
              </div>
              {#if f.estimated_gain}
                <div class="fix-gain">+ {f.estimated_gain}</div>
              {/if}
              <div class="fix-summary">{f.summary}</div>
            </button>
          {/each}
        </div>
      </section>
    {:else}
      <section class="all-clear">
        <div class="all-clear-mark">✓</div>
        <h2>NO CRITICAL ISSUES</h2>
        <p>Your system is hitting its rated performance.</p>
      </section>
    {/if}

    <!-- FULL REPORT -->
    <section class="report">
      <div class="section-header">
        <span class="title-bar"></span>
        <h2>FULL REPORT</h2>
        <div class="filter-chips">
          <button class:on={filter === "issues"} onclick={() => (filter = "issues")}>
            Issues
          </button>
          <button class:on={filter === "ok"} onclick={() => (filter = "ok")}>
            OK
          </button>
          <button class:on={filter === "all"} onclick={() => (filter = "all")}>
            All
          </button>
          <span class="chip-divider"></span>
          {#each categoriesPresent() as cat}
            <button class:on={filter === cat} onclick={() => (filter = cat)}>
              {CATEGORY_LABELS[cat]}
            </button>
          {/each}
        </div>
      </div>

      <div class="findings">
        {#each displayFindings as f (f.id)}
          <article
            id="finding-{f.id}"
            class="finding"
            class:expanded={expandedId === f.id}
            style="--sev: {SEV_META[f.severity].color}"
          >
            <button class="finding-head" onclick={() => toggleExpand(f.id)}>
              <div class="head-left">
                <span class="sev-pip" style="background: {SEV_META[f.severity].color}"
                  >{SEV_META[f.severity].glyph}</span
                >
                <div class="head-text">
                  <div class="finding-title">{f.title}</div>
                  <div class="finding-summary">{f.summary}</div>
                  {#if f.current_value && f.severity !== "ok"}
                    <div class="finding-current">
                      <span class="cv-label">Now:</span>
                      <span class="cv-value">{f.current_value}</span>
                    </div>
                  {/if}
                </div>
              </div>
              <div class="head-right">
                <span class="finding-cat">{CATEGORY_LABELS[f.category]}</span>
                {#if f.estimated_gain}
                  <span class="finding-gain">+{f.estimated_gain}</span>
                {/if}
                <span class="chevron" class:rotated={expandedId === f.id}>▾</span>
              </div>
            </button>

            {#if expandedId === f.id}
              <div class="finding-body">
                {#if f.detail}
                  <p class="detail">{f.detail}</p>
                {/if}

                {#if f.current_value || f.expected_value}
                  <div class="kv-grid">
                    {#if f.current_value}
                      <div class="kv">
                        <span class="kv-key">CURRENT</span>
                        <span class="kv-val">{f.current_value}</span>
                      </div>
                    {/if}
                    {#if f.expected_value}
                      <div class="kv">
                        <span class="kv-key">TARGET</span>
                        <span class="kv-val">{f.expected_value}</span>
                      </div>
                    {/if}
                  </div>
                {/if}

                {#if f.fix_steps.length > 0}
                  <div class="fix-block">
                    <div class="fix-block-title">HOW TO FIX</div>
                    <ol class="fix-steps">
                      {#each f.fix_steps as step}
                        <li>{step}</li>
                      {/each}
                    </ol>
                  </div>
                {/if}

                {#if f.safety_note}
                  <div class="safety">
                    {f.safety_note}
                  </div>
                {/if}

                <div class="action-row">
                  {#if f.auto_fix}
                    {@const state = applyState[f.id]?.state || "idle"}
                    {@const message = applyState[f.id]?.message || ""}
                    <button
                      class="apply-btn"
                      class:applying={state === "applying"}
                      class:done={state === "done"}
                      class:errored={state === "error"}
                      disabled={state === "applying" || state === "done"}
                      onclick={() => applyFix(f)}
                    >
                      {#if state === "applying"}
                        <span class="spinner"></span> APPLYING…
                      {:else if state === "done"}
                        ✓ APPLIED
                      {:else if state === "error"}
                        ✕ FAILED — RETRY
                      {:else}
                        ⚡ {f.auto_fix.label}
                        {#if f.auto_fix.requires_admin}
                          <span class="admin-tag">ADMIN</span>
                        {/if}
                      {/if}
                    </button>
                    {#if message && (state === "done" || state === "error")}
                      <span class="apply-message" class:err={state === "error"}>
                        {message}
                      </span>
                    {/if}
                  {/if}

                  {#if f.doc_url}
                    <button class="docs-link" onclick={() => openLink(f.doc_url!)}>
                      Read more →
                    </button>
                  {/if}
                </div>
              </div>
            {/if}
          </article>
        {/each}

        {#if displayFindings.length === 0}
          <div class="empty">Nothing in this category.</div>
        {/if}
      </div>
    </section>

    <footer class="footer">
      REDLINE v0.1.2 · {report.findings.length} checks · {autoFixCount} ⚡ one-click fixes available · Click ▾ on any card to expand details
    </footer>
  {/if}

  {#if reportPanelOpen}
    <div
      class="modal-backdrop"
      role="presentation"
      onclick={(e) => {
        if (e.target === e.currentTarget) closeReportPanel();
      }}
    >
      <div class="modal" role="dialog" aria-label="Report preview">
        <div class="modal-head">
          <div>
            <div class="modal-title">REPORT PREVIEW</div>
            <div class="modal-sub">
              Markdown — paste into Reddit, Discord, GitHub, or anywhere
            </div>
          </div>
          <button class="modal-close" onclick={closeReportPanel} aria-label="Close">
            ✕
          </button>
        </div>
        <textarea
          class="report-text"
          readonly
          value={reportText}
          onclick={(e) => (e.currentTarget as HTMLTextAreaElement).select()}
        ></textarea>
        <div class="modal-actions">
          <span class="modal-hint">Tip: click the text to select all</span>
          <button
            class="btn-secondary"
            class:copied={copyState === "copied"}
            class:errored={copyState === "error"}
            onclick={(e) => {
              const ta = (e.currentTarget as HTMLElement)
                .closest(".modal")
                ?.querySelector("textarea") as HTMLTextAreaElement | null;
              if (ta) copyFromPanel(ta);
            }}
          >
            {#if copyState === "copied"}
              <span class="btn-icon">✓</span> COPIED
            {:else if copyState === "error"}
              <span class="btn-icon">✕</span> COPY FAILED
            {:else}
              <span class="btn-icon">⎘</span> COPY ALL
            {/if}
          </button>
        </div>
      </div>
    </div>
  {/if}
</main>

<style>
  :global(html), :global(body) {
    margin: 0;
    padding: 0;
    background: #07080c;
    color: #e8eaf0;
    font-family: 'Segoe UI Variable', 'Inter', system-ui, -apple-system, sans-serif;
    -webkit-font-smoothing: antialiased;
    overflow-x: hidden;
    min-height: 100vh;
  }
  :global(*) { box-sizing: border-box; }
  :global(button) { font-family: inherit; }

  .app {
    position: relative;
    min-height: 100vh;
    padding: 0 28px 32px;
    max-width: 1280px;
    margin: 0 auto;
  }

  /* Background atmosphere */
  .bg-grid {
    position: fixed;
    inset: 0;
    background-image:
      linear-gradient(rgba(255, 56, 80, 0.04) 1px, transparent 1px),
      linear-gradient(90deg, rgba(255, 56, 80, 0.04) 1px, transparent 1px);
    background-size: 48px 48px;
    mask-image: radial-gradient(ellipse at top, black 20%, transparent 80%);
    -webkit-mask-image: radial-gradient(ellipse at top, black 20%, transparent 80%);
    pointer-events: none;
    z-index: 0;
  }
  .bg-glow {
    position: fixed;
    width: 600px;
    height: 600px;
    border-radius: 50%;
    filter: blur(80px);
    pointer-events: none;
    z-index: 0;
  }
  .bg-glow.a {
    top: -200px;
    right: -100px;
    background: radial-gradient(circle, rgba(255, 56, 80, 0.18), transparent 70%);
  }
  .bg-glow.b {
    bottom: -200px;
    left: -100px;
    background: radial-gradient(circle, rgba(255, 122, 51, 0.12), transparent 70%);
  }

  /* Topbar */
  .topbar {
    position: relative;
    z-index: 2;
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 22px 0 18px;
    border-bottom: 1px solid #1d1f28;
    margin-bottom: 28px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .brand-mark {
    color: #ff3850;
    font-size: 18px;
    text-shadow: 0 0 12px rgba(255, 56, 80, 0.7);
  }
  .brand-text {
    font-weight: 800;
    font-size: 18px;
    letter-spacing: 4px;
    color: #e8eaf0;
  }
  .accent {
    color: #ff3850;
    text-shadow: 0 0 14px rgba(255, 56, 80, 0.5);
  }
  .brand-tag {
    margin-left: 12px;
    padding: 3px 8px;
    border: 1px solid #2a2c36;
    border-radius: 3px;
    font-size: 9px;
    letter-spacing: 2.5px;
    color: #7a7e8c;
    font-weight: 700;
  }
  .top-actions {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .demo-badge {
    padding: 4px 10px;
    background: rgba(74, 158, 255, 0.12);
    border: 1px solid rgba(74, 158, 255, 0.4);
    border-radius: 4px;
    font-size: 9px;
    letter-spacing: 2px;
    color: #4a9eff;
    font-weight: 700;
  }
  .meta {
    font-size: 11px;
    color: #7a7e8c;
    font-family: monospace;
  }
  .btn-primary {
    background: #ff3850;
    color: #fff;
    border: none;
    padding: 10px 18px;
    font-size: 11px;
    font-weight: 800;
    letter-spacing: 2.5px;
    border-radius: 4px;
    cursor: pointer;
    display: flex;
    align-items: center;
    gap: 6px;
    transition: all 140ms ease;
    box-shadow: 0 0 16px rgba(255, 56, 80, 0.35);
  }
  .btn-primary:hover:not(:disabled) {
    background: #ff5066;
    box-shadow: 0 0 24px rgba(255, 56, 80, 0.55);
    transform: translateY(-1px);
  }
  .btn-primary:disabled { opacity: 0.6; cursor: not-allowed; }
  .btn-icon { font-size: 14px; }

  .btn-secondary {
    background: transparent;
    color: #c8cad6;
    border: 1px solid #2a2c36;
    padding: 9px 14px;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 2px;
    border-radius: 4px;
    cursor: pointer;
    display: flex;
    align-items: center;
    gap: 6px;
    transition: all 140ms ease;
  }
  .btn-secondary:hover:not(:disabled) {
    border-color: #ff3850;
    color: #ff3850;
    background: rgba(255, 56, 80, 0.06);
  }
  .btn-secondary:disabled { opacity: 0.4; cursor: not-allowed; }
  .btn-secondary.copied {
    border-color: #2dd4a4;
    color: #2dd4a4;
    background: rgba(45, 212, 164, 0.08);
    box-shadow: 0 0 12px rgba(45, 212, 164, 0.3);
  }
  .btn-secondary.errored {
    border-color: #ff3850;
    color: #ff3850;
    background: rgba(255, 56, 80, 0.08);
  }
  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid rgba(255,255,255,0.3);
    border-top-color: #fff;
    border-radius: 50%;
    animation: spin 800ms linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }

  /* Loading state */
  .loading-state {
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 120px 0;
    gap: 24px;
  }
  .loading-text {
    font-size: 14px;
    letter-spacing: 5px;
    font-weight: 700;
    color: #ff3850;
    text-shadow: 0 0 14px rgba(255, 56, 80, 0.5);
  }
  .loading-bar {
    width: 240px;
    height: 3px;
    background: #1c1e26;
    overflow: hidden;
    border-radius: 2px;
  }
  .loading-fill {
    height: 100%;
    background: linear-gradient(90deg, transparent, #ff3850, transparent);
    animation: scan 1.4s ease-in-out infinite;
  }
  @keyframes scan {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(240px); }
  }

  /* Error */
  .error-state {
    position: relative;
    z-index: 2;
    padding: 80px 24px;
    text-align: center;
  }
  .error-state pre {
    color: #ff3850;
    background: #14151c;
    padding: 16px;
    border-radius: 6px;
    text-align: left;
    overflow: auto;
    border: 1px solid #2a2c36;
  }

  /* Hero row */
  .hero {
    position: relative;
    z-index: 2;
    display: grid;
    grid-template-columns: 360px 1fr;
    gap: 18px;
    margin-bottom: 28px;
  }
  .gauge-card, .system-card {
    background: linear-gradient(180deg, #14151c 0%, #0e1015 100%);
    border: 1px solid #1f2129;
    border-radius: 10px;
    padding: 18px;
    box-shadow: 0 4px 30px rgba(0,0,0,0.4);
  }
  .gauge {
    width: 100%;
    height: auto;
    display: block;
  }

  .severity-counts {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
    margin-top: 6px;
  }
  .count-pill {
    background: #0e1015;
    border: 1px solid #1f2129;
    border-left: 3px solid var(--c);
    padding: 8px 6px;
    text-align: center;
    border-radius: 3px;
  }
  .count-num {
    display: block;
    font-size: 20px;
    font-weight: 700;
    color: var(--c);
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  .count-lab {
    display: block;
    font-size: 8.5px;
    letter-spacing: 2px;
    color: #7a7e8c;
    margin-top: 4px;
    font-weight: 700;
  }

  /* System card */
  .card-title {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 14px;
  }
  .title-bar {
    width: 3px;
    height: 14px;
    background: #ff3850;
    box-shadow: 0 0 8px rgba(255, 56, 80, 0.6);
  }
  .card-title span:last-child {
    font-size: 11px;
    letter-spacing: 3px;
    color: #e8eaf0;
    font-weight: 700;
  }
  .sys-grid {
    display: grid;
    grid-template-columns: 70px 1fr;
    gap: 9px 16px;
    margin: 0;
  }
  .sys-grid dt {
    font-size: 9.5px;
    letter-spacing: 2px;
    color: #7a7e8c;
    font-weight: 700;
    align-self: center;
  }
  .sys-grid dd {
    margin: 0;
    color: #c8cad6;
    font-size: 13px;
    align-self: center;
  }
  .mono {
    font-family: 'Cascadia Code', 'Consolas', monospace;
    font-size: 12.5px;
  }
  .muted { color: #7a7e8c; }
  .sub {
    font-size: 11px;
    color: #7a7e8c;
    margin-top: 2px;
    letter-spacing: 0.3px;
  }
  .strong {
    color: #ffffff;
    font-weight: 700;
  }
  .strong.warn {
    color: #ff7733;
  }

  /* Section header */
  .section-header {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
    padding-bottom: 10px;
    border-bottom: 1px solid #1d1f28;
  }
  .section-header h2 {
    font-size: 12px;
    letter-spacing: 4px;
    color: #e8eaf0;
    font-weight: 800;
    margin: 0;
  }
  .section-count {
    font-size: 10px;
    color: #7a7e8c;
    font-family: monospace;
    margin-left: auto;
  }

  /* Top fixes grid */
  .top-fixes {
    position: relative;
    z-index: 2;
    margin-bottom: 28px;
  }
  .fixes-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 12px;
  }
  .fix-card {
    text-align: left;
    background: linear-gradient(180deg, #161721 0%, #0e1015 100%);
    border: 1px solid #1f2129;
    border-left: 3px solid var(--sev);
    border-radius: 8px;
    padding: 14px;
    cursor: pointer;
    transition: all 160ms ease;
    color: #e8eaf0;
    box-shadow: 0 2px 10px rgba(0,0,0,0.3);
  }
  .fix-card:hover {
    border-color: var(--sev);
    background: linear-gradient(180deg, #1a1c27 0%, #12141a 100%);
    transform: translateY(-2px);
    box-shadow: 0 8px 24px rgba(0,0,0,0.5), 0 0 16px color-mix(in srgb, var(--sev) 25%, transparent);
  }
  .fix-head {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 6px;
  }
  .fix-glyph {
    font-size: 14px;
  }
  .fix-title {
    font-weight: 700;
    font-size: 13px;
    color: #fff;
  }
  .fix-gain {
    color: var(--sev);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 1px;
    margin-bottom: 6px;
    font-family: monospace;
  }
  .fix-summary {
    color: #9aa0b3;
    font-size: 12px;
    line-height: 1.5;
  }

  /* All clear */
  .all-clear {
    position: relative;
    z-index: 2;
    text-align: center;
    padding: 32px;
    background: linear-gradient(180deg, rgba(45, 212, 164, 0.06), transparent);
    border: 1px solid rgba(45, 212, 164, 0.2);
    border-radius: 10px;
    margin-bottom: 28px;
  }
  .all-clear-mark {
    font-size: 48px;
    color: #2dd4a4;
    text-shadow: 0 0 24px rgba(45, 212, 164, 0.5);
    margin-bottom: 8px;
  }
  .all-clear h2 {
    font-size: 16px;
    letter-spacing: 3px;
    color: #2dd4a4;
    margin: 0 0 6px;
  }
  .all-clear p {
    color: #7a7e8c;
    margin: 0;
    font-size: 13px;
  }

  /* Report */
  .report {
    position: relative;
    z-index: 2;
  }
  .filter-chips {
    display: flex;
    gap: 6px;
    margin-left: auto;
    flex-wrap: wrap;
  }
  .filter-chips button {
    background: #14151c;
    border: 1px solid #2a2c36;
    color: #9aa0b3;
    padding: 5px 11px;
    font-size: 9.5px;
    letter-spacing: 1.5px;
    font-weight: 700;
    border-radius: 3px;
    cursor: pointer;
    transition: all 140ms ease;
  }
  .filter-chips button:hover {
    color: #e8eaf0;
    border-color: #3a3c4a;
  }
  .filter-chips button.on {
    background: #ff3850;
    border-color: #ff3850;
    color: #fff;
    box-shadow: 0 0 10px rgba(255, 56, 80, 0.4);
  }
  .chip-divider {
    width: 1px;
    height: 16px;
    background: #2a2c36;
    margin: 0 2px;
    align-self: center;
  }

  .findings {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .finding {
    background: #14151c;
    border: 1px solid #1f2129;
    border-left: 3px solid var(--sev);
    border-radius: 6px;
    overflow: hidden;
    transition: border-color 160ms ease;
  }
  .finding:hover {
    border-color: #2a2c36;
  }
  .finding.expanded {
    border-color: var(--sev);
    background: #16171f;
  }
  .finding-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    background: transparent;
    border: none;
    padding: 14px 18px;
    cursor: pointer;
    text-align: left;
    color: #e8eaf0;
  }
  .head-left {
    display: flex;
    align-items: center;
    gap: 14px;
    flex: 1;
    min-width: 0;
  }
  .sev-pip {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #0a0b10;
    font-size: 12px;
    font-weight: 800;
    flex-shrink: 0;
    box-shadow: 0 0 12px color-mix(in srgb, var(--sev) 50%, transparent);
  }
  .finding-title {
    font-weight: 700;
    font-size: 13.5px;
    color: #fff;
    margin-bottom: 2px;
  }
  .finding-summary {
    color: #9aa0b3;
    font-size: 12px;
    line-height: 1.4;
  }
  .head-right {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-shrink: 0;
  }
  .finding-cat {
    font-size: 9px;
    letter-spacing: 2px;
    color: #5a5e6c;
    font-weight: 700;
  }
  .finding-gain {
    font-size: 10px;
    color: var(--sev);
    font-family: monospace;
    font-weight: 700;
  }
  .chevron {
    color: #5a5e6c;
    font-size: 14px;
    transition: transform 220ms ease;
  }
  .chevron.rotated { transform: rotate(180deg); color: var(--sev); }

  .finding-body {
    padding: 0 18px 18px 56px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    border-top: 1px solid #1f2129;
    padding-top: 14px;
    margin-left: 0;
  }
  .detail {
    margin: 0;
    color: #9aa0b3;
    font-size: 13px;
    line-height: 1.6;
  }
  .kv-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 8px;
  }
  .kv {
    background: #0e1015;
    border: 1px solid #1f2129;
    border-radius: 4px;
    padding: 10px 12px;
  }
  .kv-key {
    display: block;
    font-size: 9px;
    letter-spacing: 2px;
    color: #7a7e8c;
    font-weight: 700;
    margin-bottom: 4px;
  }
  .kv-val {
    font-family: monospace;
    color: #e8eaf0;
    font-size: 12px;
  }
  .fix-block {
    background: #0e1015;
    border: 1px solid #1f2129;
    border-radius: 6px;
    padding: 12px 14px;
  }
  .fix-block-title {
    font-size: 9.5px;
    letter-spacing: 2.5px;
    color: var(--sev);
    font-weight: 800;
    margin-bottom: 8px;
  }
  .fix-steps {
    margin: 0;
    padding-left: 18px;
    color: #c8cad6;
    font-size: 13px;
    line-height: 1.7;
  }
  .fix-steps li { margin-bottom: 4px; white-space: pre-wrap; }
  .safety {
    background: rgba(255, 162, 51, 0.06);
    border: 1px solid rgba(255, 162, 51, 0.2);
    color: #ffc480;
    padding: 10px 14px;
    border-radius: 4px;
    font-size: 12px;
    line-height: 1.5;
  }
  .docs-link {
    background: transparent;
    border: 1px solid var(--sev);
    color: var(--sev);
    padding: 6px 14px;
    font-size: 10.5px;
    letter-spacing: 1.5px;
    font-weight: 700;
    border-radius: 4px;
    cursor: pointer;
    transition: all 140ms ease;
  }
  .docs-link:hover {
    background: var(--sev);
    color: #0a0b10;
  }
  .action-row {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .apply-btn {
    background: linear-gradient(180deg, var(--sev), color-mix(in srgb, var(--sev) 75%, black));
    border: 1px solid var(--sev);
    color: #fff;
    padding: 8px 16px;
    font-size: 11px;
    letter-spacing: 1.5px;
    font-weight: 800;
    border-radius: 4px;
    cursor: pointer;
    display: flex;
    align-items: center;
    gap: 8px;
    transition: all 140ms ease;
    box-shadow: 0 0 14px color-mix(in srgb, var(--sev) 35%, transparent);
  }
  .apply-btn:hover:not(:disabled) {
    transform: translateY(-1px);
    box-shadow: 0 0 22px color-mix(in srgb, var(--sev) 55%, transparent);
  }
  .apply-btn:disabled {
    cursor: not-allowed;
    opacity: 0.7;
  }
  .apply-btn.done {
    background: linear-gradient(180deg, #2dd4a4, #1a9d77);
    border-color: #2dd4a4;
    box-shadow: 0 0 14px rgba(45, 212, 164, 0.4);
  }
  .apply-btn.errored {
    background: transparent;
    color: #ff3850;
    border-color: #ff3850;
  }
  .admin-tag {
    background: rgba(0, 0, 0, 0.35);
    padding: 2px 6px;
    border-radius: 3px;
    font-size: 8.5px;
    letter-spacing: 1.5px;
  }
  .apply-message {
    font-size: 11.5px;
    color: #c8cad6;
    line-height: 1.4;
  }
  .apply-message.err {
    color: #ff7755;
  }

  .empty {
    text-align: center;
    padding: 36px;
    color: #5a5e6c;
    font-size: 12px;
    letter-spacing: 2px;
  }

  .footer {
    position: relative;
    z-index: 2;
    text-align: center;
    color: #4a4e5c;
    font-size: 10px;
    letter-spacing: 2px;
    padding: 32px 0 16px;
    margin-top: 32px;
    border-top: 1px solid #1d1f28;
  }

  /* Live telemetry strip */
  .live-strip {
    position: relative;
    z-index: 2;
    background: linear-gradient(180deg, #14161e 0%, #0f111a 100%);
    border: 1px solid #1f2129;
    border-left: 3px solid #2dd4a4;
    border-radius: 10px;
    padding: 16px 18px;
    margin-bottom: 28px;
    box-shadow: 0 4px 30px rgba(0,0,0,0.4);
  }
  .live-strip.hot { border-left-color: #ff3850; }
  .live-head {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
    flex-wrap: wrap;
  }
  .live-label {
    font-size: 11px;
    letter-spacing: 3px;
    color: #e8eaf0;
    font-weight: 800;
  }
  .live-source {
    font-size: 10px;
    color: #5a5e6c;
    letter-spacing: 1.5px;
    font-family: monospace;
  }
  .live-state {
    margin-left: auto;
    font-size: 10px;
    letter-spacing: 2px;
    font-weight: 700;
    color: #9aa0b3;
  }
  .live-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    gap: 10px;
  }
  .live-tile {
    background: #0a0b10;
    border: 1px solid #1d1f28;
    border-radius: 6px;
    padding: 10px 12px;
    text-align: center;
    transition: border-color 200ms ease;
  }
  .live-tile.warn { border-color: rgba(255, 162, 51, 0.5); }
  .live-tile.crit {
    border-color: #ff3850;
    box-shadow: 0 0 14px rgba(255, 56, 80, 0.3);
  }
  .tile-label {
    font-size: 9px;
    letter-spacing: 2px;
    color: #5a5e6c;
    font-weight: 700;
    margin-bottom: 6px;
  }
  .tile-value {
    font-size: 22px;
    font-weight: 600;
    color: #ffffff;
    font-family: 'Cascadia Code', 'Consolas', monospace;
    letter-spacing: -0.5px;
    line-height: 1;
  }
  .live-tile.warn .tile-value { color: #ffa233; }
  .live-tile.crit .tile-value { color: #ff3850; }
  .tile-unit {
    font-size: 11px;
    color: #7a7e8c;
    font-weight: 400;
    margin-left: 3px;
  }
  .tile-sub {
    font-size: 9px;
    color: #5a5e6c;
    margin-top: 4px;
    letter-spacing: 0.5px;
    font-family: 'Cascadia Code', 'Consolas', monospace;
  }

  /* Inline current_value on collapsed finding cards */
  .head-text {
    min-width: 0;
    flex: 1;
  }
  .finding-current {
    margin-top: 6px;
    font-size: 11px;
    font-family: 'Cascadia Code', 'Consolas', monospace;
    color: #8da4d8;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cv-label {
    color: #5a5e6c;
    margin-right: 6px;
    letter-spacing: 1px;
    font-weight: 600;
    text-transform: uppercase;
    font-size: 9.5px;
  }
  .cv-value {
    color: #c8cad6;
  }

  /* Modal */
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(5, 5, 10, 0.78);
    -webkit-backdrop-filter: blur(4px);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
    z-index: 100;
    opacity: 1;
  }
  .modal {
    width: 100%;
    max-width: 760px;
    max-height: calc(100vh - 80px);
    background: #0e1015;
    border: 1px solid #2a2c36;
    border-radius: 10px;
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.7), 0 0 30px rgba(255, 56, 80, 0.15);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .modal-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    padding: 16px 20px;
    border-bottom: 1px solid #1f2129;
    background: linear-gradient(180deg, #14151c, #0e1015);
  }
  .modal-title {
    font-size: 12px;
    letter-spacing: 3px;
    color: #ff3850;
    font-weight: 800;
    margin-bottom: 4px;
  }
  .modal-sub {
    font-size: 11px;
    color: #7a7e8c;
  }
  .modal-close {
    background: transparent;
    border: 1px solid #2a2c36;
    color: #7a7e8c;
    width: 28px;
    height: 28px;
    border-radius: 4px;
    cursor: pointer;
    font-size: 14px;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: all 140ms ease;
  }
  .modal-close:hover {
    border-color: #ff3850;
    color: #ff3850;
  }
  .report-text {
    flex: 1;
    min-height: 280px;
    background: #07080c;
    color: #c8cad6;
    border: none;
    padding: 16px 20px;
    font-family: 'Cascadia Code', 'Consolas', monospace;
    font-size: 12px;
    line-height: 1.55;
    resize: none;
    outline: none;
    white-space: pre;
    overflow: auto;
  }
  .report-text:focus {
    background: #08090e;
  }
  .modal-actions {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 14px 20px;
    border-top: 1px solid #1f2129;
    gap: 12px;
  }
  .modal-hint {
    font-size: 10.5px;
    color: #7a7e8c;
    letter-spacing: 1px;
  }

  /* Responsive */
  @media (max-width: 880px) {
    .hero { grid-template-columns: 1fr; }
    .head-right { display: none; }
    .topbar { flex-wrap: wrap; gap: 12px; }
  }
  @media (max-width: 560px) {
    .app { padding: 0 14px 24px; }
    .top-actions { flex-wrap: wrap; gap: 8px; }
    .meta { display: none; }
    .btn-primary, .btn-secondary {
      padding: 8px 12px;
      font-size: 10px;
      letter-spacing: 1.5px;
    }
    .brand-tag { display: none; }
    .section-header { flex-wrap: wrap; }
    .filter-chips { width: 100%; margin-left: 0; margin-top: 8px; }
    .modal { max-height: calc(100vh - 32px); }
    .modal-actions { flex-direction: column; align-items: stretch; gap: 8px; }
    .report-text { font-size: 11px; padding: 12px; }
  }
</style>
