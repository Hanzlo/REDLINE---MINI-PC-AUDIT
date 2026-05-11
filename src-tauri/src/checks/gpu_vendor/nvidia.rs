// NVIDIA NVAPI — stub for v0.2.1.
//
// Planned implementation: load nvapi64.dll, init via NvAPI_Initialize(), enumerate physical
// GPUs via NvAPI_EnumPhysicalGPUs(), then call:
//   - NvAPI_GPU_GetThermalSettings()       → temps
//   - NvAPI_GPU_GetTachReading()           → fan RPM
//   - NvAPI_GPU_GetCoolerSettings()        → fan %
//   - NvAPI_GPU_GetCurrentPstate() / ...   → clocks
//   - NvAPI_GPU_GetCurrentPCIEDownstream*  → PCIe gen + width
//   - NvAPI_GPU_GetResizableBarStatus()    → ReBAR on/off
//
// The `nvapi-sys` crate provides bindings; not pulled in here yet.

use super::GpuVendorData;

pub fn query() -> Option<GpuVendorData> {
    // No-op until v0.2.1
    None
}
