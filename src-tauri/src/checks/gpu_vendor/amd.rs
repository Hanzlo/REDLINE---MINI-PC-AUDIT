// AMD ADL (Display Library) — runtime FFI for live GPU telemetry on Radeon hardware.
//
// We dynamically load `atiadlxx.dll` (ships with every AMD Radeon driver). When the DLL is
// missing (no AMD GPU installed, or driver not loaded), we silently return None — REDLINE
// falls back to existing checks.
//
// The ADL surface is huge (hundreds of functions); we only bind what we need for v0.2.0:
//   - Initialize / shutdown                        → Main_Control_Create / Destroy
//   - Enumerate adapters                           → Adapter_NumberOfAdapters_Get + AdapterInfo_Get
//   - Live sensor snapshot                         → New_QueryPMLogData_Get
//
// PMLog returns 256 sensor slots (each value + supported flag). We pick out: edge / hotspot
// / memory temps, fan RPM + %, ASIC power, gfx + memory clocks, PCIe gen + width.

use super::GpuVendorData;
use libloading::{Library, Symbol};
use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

// ─── ADL return codes ───
const ADL_OK: c_int = 0;
const ADL_OK_WARNING: c_int = 1;

// ─── PMLog sensor type IDs (subset) ───
// From ADL header `adl_structures.h`, enum ADLSensorType.
const PMLOG_CLK_GFXCLK: usize = 1;
const PMLOG_CLK_MEMCLK: usize = 2;
const PMLOG_TEMPERATURE_EDGE: usize = 8;
const PMLOG_TEMPERATURE_MEM: usize = 9;
const PMLOG_FAN_RPM: usize = 14;
const PMLOG_FAN_PERCENTAGE: usize = 15;
const PMLOG_INFO_ACTIVITY_GFX: usize = 19;
const PMLOG_ASIC_POWER: usize = 23;
const PMLOG_TEMPERATURE_HOTSPOT: usize = 27;
const PMLOG_GFX_POWER: usize = 30; // newer GPUs use this instead of ASIC_POWER
const PMLOG_BUS_SPEED: usize = 40; // PCIe gen (1/2/3/4/5)
const PMLOG_BUS_LANES: usize = 41; // PCIe width (1/2/4/8/16)

// ─── Structs (mirror C definitions exactly, #[repr(C)]) ───

#[repr(C)]
#[derive(Copy, Clone)]
struct AdapterInfo {
    i_size: c_int,
    i_adapter_index: c_int,
    str_udid: [c_char; 256],
    i_bus_number: c_int,
    i_device_number: c_int,
    i_function_number: c_int,
    i_vendor_id: c_int,
    str_adapter_name: [c_char; 256],
    str_display_name: [c_char; 256],
    i_present: c_int,
    i_exist: c_int,
    str_driver_path: [c_char; 256],
    str_driver_path_ext: [c_char; 256],
    str_pnp_string: [c_char; 256],
    i_os_display_index: c_int,
}

const ADL_PMLOG_MAX_SENSORS: usize = 256;

#[repr(C)]
#[derive(Copy, Clone)]
struct AdlSingleSensorData {
    supported: c_int,
    value: c_int,
}

#[repr(C)]
struct AdlPMLogDataOutput {
    size: c_int,
    sensors: [AdlSingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

// ─── ADL function signatures (C ABI) ───

type AdlMainMallocCallback = unsafe extern "C" fn(c_int) -> *mut c_void;
type AdlContextHandle = *mut c_void;

type FnMainControlCreate =
    unsafe extern "C" fn(AdlMainMallocCallback, c_int, *mut AdlContextHandle) -> c_int;
type FnMainControlDestroy = unsafe extern "C" fn(AdlContextHandle) -> c_int;
type FnNumberOfAdapters = unsafe extern "C" fn(AdlContextHandle, *mut c_int) -> c_int;
type FnAdapterInfoGet = unsafe extern "C" fn(AdlContextHandle, *mut c_void, c_int) -> c_int;
type FnQueryPMLogData =
    unsafe extern "C" fn(AdlContextHandle, c_int, *mut AdlPMLogDataOutput) -> c_int;

// ADL malloc callback — uses Win32 HeapAlloc so memory is allocated from the process heap.
unsafe extern "C" fn adl_alloc(size: c_int) -> *mut c_void {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapAlloc, HEAP_ZERO_MEMORY};
    let heap = GetProcessHeap();
    if heap.is_null() {
        return std::ptr::null_mut();
    }
    HeapAlloc(heap, HEAP_ZERO_MEMORY, size as usize) as *mut c_void
}

/// Loads ADL, runs the queries, returns whatever we got. Returns None if ADL isn't installed
/// or fundamental init failed (i.e., no AMD driver / GPU on this system).
pub fn query() -> Option<GpuVendorData> {
    // Run on a worker thread — ADL has been seen to interact poorly with Tauri's COM-init'd
    // thread on some setups, similar to WMI. Cheap to spawn for one-shot read.
    std::thread::spawn(do_query).join().ok().flatten()
}

fn do_query() -> Option<GpuVendorData> {
    // Load ADL64 DLL — present whenever an AMD Radeon driver is installed
    let lib = unsafe { Library::new("atiadlxx.dll") }.ok()?;

    let create: Symbol<FnMainControlCreate> =
        unsafe { lib.get(b"ADL2_Main_Control_Create") }.ok()?;
    let destroy: Symbol<FnMainControlDestroy> =
        unsafe { lib.get(b"ADL2_Main_Control_Destroy") }.ok()?;
    let num_adapters: Symbol<FnNumberOfAdapters> =
        unsafe { lib.get(b"ADL2_Adapter_NumberOfAdapters_Get") }.ok()?;
    let adapter_info: Symbol<FnAdapterInfoGet> =
        unsafe { lib.get(b"ADL2_Adapter_AdapterInfo_Get") }.ok()?;

    // Init context — pass 1 to enum only currently-connected adapters
    let mut ctx: AdlContextHandle = std::ptr::null_mut();
    let rc = unsafe { create(adl_alloc, 1, &mut ctx) };
    if rc != ADL_OK && rc != ADL_OK_WARNING {
        return None;
    }
    if ctx.is_null() {
        return None;
    }

    // Defer destroy via guard
    struct CtxGuard<'a> {
        ctx: AdlContextHandle,
        destroy: &'a Symbol<'a, FnMainControlDestroy>,
    }
    impl<'a> Drop for CtxGuard<'a> {
        fn drop(&mut self) {
            unsafe {
                (self.destroy)(self.ctx);
            }
        }
    }
    let _guard = CtxGuard {
        ctx,
        destroy: &destroy,
    };

    // How many adapters?
    let mut count: c_int = 0;
    let rc = unsafe { num_adapters(ctx, &mut count) };
    if rc != ADL_OK || count == 0 {
        return None;
    }

    // Allocate buffer for all adapters and read them
    let mut adapters: Vec<AdapterInfo> = vec![
        AdapterInfo {
            i_size: std::mem::size_of::<AdapterInfo>() as c_int,
            i_adapter_index: 0,
            str_udid: [0; 256],
            i_bus_number: 0,
            i_device_number: 0,
            i_function_number: 0,
            i_vendor_id: 0,
            str_adapter_name: [0; 256],
            str_display_name: [0; 256],
            i_present: 0,
            i_exist: 0,
            str_driver_path: [0; 256],
            str_driver_path_ext: [0; 256],
            str_pnp_string: [0; 256],
            i_os_display_index: 0,
        };
        count as usize
    ];
    let total_bytes = (std::mem::size_of::<AdapterInfo>() * count as usize) as c_int;
    let rc = unsafe { adapter_info(ctx, adapters.as_mut_ptr() as *mut c_void, total_bytes) };
    if rc != ADL_OK {
        return None;
    }

    // Pick the first PRESENT adapter (some entries are placeholders)
    let primary = adapters.iter().find(|a| a.i_present != 0)?;
    let adapter_idx = primary.i_adapter_index;
    let adapter_name = c_str_to_string(&primary.str_adapter_name);

    // PMLog snapshot — fail soft (some older RDNA1 cards may not support all sensors)
    let mut data = GpuVendorData {
        source: Some("AMD ADL".into()),
        adapter_name: Some(adapter_name.clone()),
        ..Default::default()
    };

    let query_pm_res: Result<Symbol<FnQueryPMLogData>, _> =
        unsafe { lib.get(b"ADL2_New_QueryPMLogData_Get") };
    if let Ok(query_pm) = query_pm_res {
        let mut output: AdlPMLogDataOutput = unsafe { std::mem::zeroed() };
        output.size = std::mem::size_of::<AdlPMLogDataOutput>() as c_int;
        let rc = unsafe { query_pm(ctx, adapter_idx, &mut output) };
        if rc == ADL_OK || rc == ADL_OK_WARNING {
            // Pull out the sensors we care about
            data.temp_edge_c = sensor_f32(&output, PMLOG_TEMPERATURE_EDGE);
            data.temp_junction_c = sensor_f32(&output, PMLOG_TEMPERATURE_HOTSPOT);
            data.temp_memory_c = sensor_f32(&output, PMLOG_TEMPERATURE_MEM);
            data.fan_rpm = sensor_u32(&output, PMLOG_FAN_RPM);
            data.fan_percent = sensor_u32(&output, PMLOG_FAN_PERCENTAGE);
            data.gpu_usage_percent = sensor_u32(&output, PMLOG_INFO_ACTIVITY_GFX);
            // Newer ASICs report GFX_POWER; older ones report ASIC_POWER. Take whichever is non-zero.
            data.power_w = sensor_f32(&output, PMLOG_GFX_POWER)
                .or_else(|| sensor_f32(&output, PMLOG_ASIC_POWER));
            data.clock_core_mhz = sensor_u32(&output, PMLOG_CLK_GFXCLK);
            data.clock_memory_mhz = sensor_u32(&output, PMLOG_CLK_MEMCLK);
            data.pcie_gen = sensor_u32(&output, PMLOG_BUS_SPEED);
            data.pcie_width = sensor_u32(&output, PMLOG_BUS_LANES);
        }
    }

    Some(data)
}

/// Read a sensor value as u32. Returns None if sensor is marked unsupported or zero.
fn sensor_u32(output: &AdlPMLogDataOutput, sensor_idx: usize) -> Option<u32> {
    if sensor_idx >= ADL_PMLOG_MAX_SENSORS {
        return None;
    }
    let s = output.sensors[sensor_idx];
    if s.supported == 0 || s.value <= 0 {
        return None;
    }
    Some(s.value as u32)
}

/// Same but as f32 — temperatures are reported in tenths of a degree on some ASICs and as
/// whole degrees on others. We pick the heuristic: values > 200 are 0.1 °C ticks.
fn sensor_f32(output: &AdlPMLogDataOutput, sensor_idx: usize) -> Option<f32> {
    let raw = sensor_u32(output, sensor_idx)? as f32;
    let scaled = if raw > 200.0 { raw / 10.0 } else { raw };
    if scaled.is_finite() {
        Some(scaled)
    } else {
        None
    }
}

fn c_str_to_string(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}
