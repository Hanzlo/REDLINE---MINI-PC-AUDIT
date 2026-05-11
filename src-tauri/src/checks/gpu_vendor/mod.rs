// Vendor SDK FFI for live GPU telemetry (temps, fans, power, clocks, PCIe, ReBAR/SAM).
//
// Each vendor has its own SDK shipped with the GPU driver:
//   - AMD:    atiadlxx.dll (ADL — Display Library)
//   - NVIDIA: nvapi64.dll (NVAPI — NVIDIA API)
//   - Intel:  igcl.dll    (IGCL — Intel Graphics Control Library)
//
// We load each at runtime with libloading and gracefully degrade when a DLL isn't present
// (the user's GPU driver supplies its DLL; missing means that vendor's GPU isn't installed).

pub mod amd;
pub mod intel;
pub mod nvidia;

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct GpuVendorData {
    /// Which vendor's SDK actually returned data ("AMD ADL", "NVIDIA NVAPI", "Intel IGCL")
    pub source: Option<String>,
    pub adapter_name: Option<String>,

    // Thermals
    pub temp_edge_c: Option<f32>,
    pub temp_junction_c: Option<f32>,
    pub temp_memory_c: Option<f32>,

    // Cooling
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u32>,

    // Activity
    pub gpu_usage_percent: Option<u32>,

    // Power
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,

    // Clocks
    pub clock_core_mhz: Option<u32>,
    pub clock_memory_mhz: Option<u32>,

    // PCIe link (current dynamic state)
    pub pcie_gen: Option<u32>,
    pub pcie_width: Option<u32>,
    // PCIe link (hardware capability — what the GPU+slot+BIOS support)
    pub pcie_max_gen: Option<u32>,
    pub pcie_max_width: Option<u32>,

    // Resizable BAR / Smart Access Memory: true=on, false=off, None=unknown
    pub rebar_enabled: Option<bool>,
}

/// Try each vendor SDK in turn. First one that returns data wins.
/// On a hybrid system (e.g., Optimus laptop with NVIDIA dGPU + Intel iGPU), we prefer the
/// dGPU vendor if multiple respond.
pub fn query_primary_gpu() -> GpuVendorData {
    // Order matters: AMD first since the developer machine is AMD; this just affects which
    // SDK we try first if multiple are available — typical desktops have one dGPU vendor.
    if let Some(d) = amd::query() {
        return d;
    }
    if let Some(d) = nvidia::query() {
        return d;
    }
    if let Some(d) = intel::query() {
        return d;
    }
    GpuVendorData::default()
}
