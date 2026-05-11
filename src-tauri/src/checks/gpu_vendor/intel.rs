// Intel IGCL (Intel Graphics Control Library) — stub for v0.2.2.
//
// Planned implementation: load igcl.dll, ctlInit(), enumerate adapters, query telemetry
// modules for temp/fan/power/clocks. Less mature ecosystem (newer SDK, no good Rust crate),
// so deferred until Arc adoption justifies the FFI work.

use super::GpuVendorData;

pub fn query() -> Option<GpuVendorData> {
    None
}
