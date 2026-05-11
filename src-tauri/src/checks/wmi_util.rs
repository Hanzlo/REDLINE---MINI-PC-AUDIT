use serde::de::DeserializeOwned;
use wmi::{COMLibrary, WMIConnection};

/// Run a WMI query on a fresh OS thread.
///
/// Required because Tauri's command threads have COM initialized in a mode that conflicts with
/// what the `wmi` crate wants — calling `COMLibrary::new()` directly returns `RPC_E_CHANGED_MODE`
/// (HRESULT 0x80010106). A fresh `std::thread::spawn` worker has no prior COM init, so the wmi
/// crate can initialize it as MULTITHREADED on its own.
pub fn wmi_query<T>(query: &'static str) -> Result<Vec<T>, String>
where
    T: DeserializeOwned + Send + 'static,
{
    std::thread::spawn(move || -> Result<Vec<T>, String> {
        let com = COMLibrary::new().map_err(|e| format!("COM init: {e}"))?;
        let wmi = WMIConnection::new(com).map_err(|e| format!("WMI connect: {e}"))?;
        wmi.raw_query::<T>(query)
            .map_err(|e| format!("WMI query: {e}"))
    })
    .join()
    .map_err(|_| "WMI worker thread panicked".to_string())?
}

/// Same as `wmi_query` but against a specific WMI namespace (e.g. `root\Microsoft\Windows\Storage`).
pub fn wmi_query_namespace<T>(
    namespace: &'static str,
    query: &'static str,
) -> Result<Vec<T>, String>
where
    T: DeserializeOwned + Send + 'static,
{
    std::thread::spawn(move || -> Result<Vec<T>, String> {
        let com = COMLibrary::new().map_err(|e| format!("COM init: {e}"))?;
        let wmi = WMIConnection::with_namespace_path(namespace, com)
            .map_err(|e| format!("WMI connect: {e}"))?;
        wmi.raw_query::<T>(query)
            .map_err(|e| format!("WMI query: {e}"))
    })
    .join()
    .map_err(|_| "WMI worker thread panicked".to_string())?
}
