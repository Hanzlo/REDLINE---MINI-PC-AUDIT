// Windows Performance Counters via the PDH API.
//
// AMD Ryzen with CPPC requires `% Processor Performance` — the only counter that correctly
// represents boost. `Processor Frequency` and `% of Maximum Frequency` both report base on
// Ryzen because Microsoft's implementation reads from the OS power management state machine,
// which only knows about base + P-states (CPPC sidesteps it). Task Manager itself switched
// to `% Processor Performance` for the live CPU MHz display in Windows 8.1+.
//
// Reference: https://devblogs.microsoft.com/performance-diagnostics/handling-of-processor-performance-counters-changed-in-windows-8-1/

use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE,
};

/// Read the live CPU frequency in MHz. Returns None if PDH fails or base_mhz is unknown.
/// Uses `% Processor Performance` × base — the only path that captures Ryzen boost.
pub fn read_cpu_mhz(base_mhz: Option<u32>) -> Option<u32> {
    let max = base_mhz.filter(|&v| v > 0)?;
    let pct = read_processor_performance_pct()?;
    let mhz = ((pct / 100.0) * max as f64).round() as u32;
    if mhz > 0 {
        Some(mhz)
    } else {
        None
    }
}

/// `\Processor Information(_Total)\% Processor Performance`
/// Rate counter — needs two samples spaced apart. Returns 0..~150 (>100 means boosting
/// above base). Multiply by base MHz to get the real instantaneous frequency.
fn read_processor_performance_pct() -> Option<f64> {
    unsafe {
        let mut query: isize = 0;
        if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
            return None;
        }
        let path: Vec<u16> = "\\Processor Information(_Total)\\% Processor Performance"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut counter: isize = 0;
        if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 {
            let _ = PdhCloseQuery(query);
            return None;
        }
        // First sample seeds the rate counter
        let _ = PdhCollectQueryData(query);
        std::thread::sleep(std::time::Duration::from_millis(500));
        if PdhCollectQueryData(query) != 0 {
            let _ = PdhCloseQuery(query);
            return None;
        }
        let mut val: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
        let res = PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut val);
        let _ = PdhCloseQuery(query);
        if res != 0 {
            return None;
        }
        let pct = val.Anonymous.doubleValue;
        if pct.is_finite() && pct >= 0.0 {
            Some(pct)
        } else {
            None
        }
    }
}
