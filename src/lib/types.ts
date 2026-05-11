export type Severity = "critical" | "warning" | "info" | "ok" | "unknown";

export type Category =
  | "memory"
  | "gpu"
  | "display"
  | "storage"
  | "windows"
  | "firmware"
  | "background";

export interface AutoFix {
  label: string;
  requires_admin: boolean;
  restart_required: boolean;
}

export interface Finding {
  id: string;
  category: Category;
  severity: Severity;
  title: string;
  summary: string;
  detail: string;
  fix_steps: string[];
  estimated_gain: string | null;
  safety_note: string | null;
  doc_url: string | null;
  current_value: string | null;
  expected_value: string | null;
  auto_fix: AutoFix | null;
}

export interface ApplyResult {
  success: boolean;
  message: string;
  previous_value: string | null;
  new_value: string | null;
  restart_required: boolean;
  rescan_recommended: boolean;
}

export interface SystemSummary {
  cpu_name: string;
  cpu_cores: number | null;
  cpu_threads: number | null;
  cpu_max_mhz: number | null;
  cpu_current_mhz: number | null;
  gpu_names: string[];
  gpu_vendor: string | null;
  gpu_driver: string | null;
  ram_total_gb: number;
  ram_type: string | null;
  ram_speed_mhz: number | null;
  ram_slots_used: number | null;
  ram_channels: number | null;
  os_caption: string;
  os_install_date: string | null;
  motherboard_vendor: string | null;
  motherboard_model: string | null;
  bios_vendor: string;
  bios_version: string;
  bios_release_date: string | null;
  firmware_type: string;
}

export interface GpuLive {
  source: string | null;
  adapter_name: string | null;
  temp_edge_c: number | null;
  temp_junction_c: number | null;
  temp_memory_c: number | null;
  fan_rpm: number | null;
  fan_percent: number | null;
  gpu_usage_percent: number | null;
  power_w: number | null;
  power_limit_w: number | null;
  clock_core_mhz: number | null;
  clock_memory_mhz: number | null;
  pcie_gen: number | null;
  pcie_width: number | null;
  pcie_max_gen: number | null;
  pcie_max_width: number | null;
  rebar_enabled: boolean | null;
}

export interface ScanReport {
  timestamp_ms: number;
  findings: Finding[];
  system: SystemSummary;
  gpu_live: GpuLive;
}

export const CATEGORY_LABELS: Record<Category, string> = {
  memory: "MEMORY",
  gpu: "GPU",
  display: "DISPLAY",
  storage: "STORAGE",
  windows: "WINDOWS",
  firmware: "FIRMWARE",
  background: "BACKGROUND",
};

export const SEVERITY_RANK: Record<Severity, number> = {
  critical: 0,
  warning: 1,
  info: 2,
  unknown: 3,
  ok: 4,
};

export function computeHealthScore(findings: Finding[]): number {
  let score = 100;
  for (const f of findings) {
    if (f.severity === "critical") score -= 15;
    else if (f.severity === "warning") score -= 6;
    else if (f.severity === "info") score -= 2;
  }
  return Math.max(0, Math.min(100, score));
}

export function counts(findings: Finding[]): Record<Severity, number> {
  const c: Record<Severity, number> = {
    critical: 0,
    warning: 0,
    info: 0,
    unknown: 0,
    ok: 0,
  };
  for (const f of findings) c[f.severity]++;
  return c;
}
