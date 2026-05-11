pub mod apply;
pub mod display;
pub mod drivers;
pub mod firmware;
pub mod games;
pub mod gpu_health;
pub mod gpu_vendor;
pub mod memory;
pub mod network;
pub mod pcie;
pub mod perf;
pub mod startup;
pub mod storage;
pub mod system_misc;
pub mod updates;
pub mod windows_settings;
pub mod wmi_util;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    Warning,
    Info,
    Ok,
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Memory,
    Gpu,
    Display,
    Storage,
    Windows,
    Firmware,
    Background,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Finding {
    pub id: String,
    pub category: Category,
    pub severity: Severity,
    pub title: String,
    pub summary: String,
    pub detail: String,
    pub fix_steps: Vec<String>,
    pub estimated_gain: Option<String>,
    pub safety_note: Option<String>,
    pub doc_url: Option<String>,
    pub current_value: Option<String>,
    pub expected_value: Option<String>,
    /// If Some, the apply_fix Tauri command will dispatch on this id and run an automatic fix.
    /// Label is what shows on the button ("Disable", "Turn ON", etc.).
    #[serde(default)]
    pub auto_fix: Option<AutoFix>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AutoFix {
    pub label: String,
    pub requires_admin: bool,
    pub restart_required: bool,
}

impl Finding {
    pub fn ok(id: &str, category: Category, title: &str, summary: &str) -> Self {
        Self {
            id: id.into(),
            category,
            severity: Severity::Ok,
            title: title.into(),
            summary: summary.into(),
            detail: String::new(),
            fix_steps: vec![],
            estimated_gain: None,
            safety_note: None,
            doc_url: None,
            current_value: None,
            expected_value: None,
            auto_fix: None,
        }
    }

    pub fn unknown(id: &str, category: Category, title: &str, reason: &str) -> Self {
        Self {
            id: id.into(),
            category,
            severity: Severity::Unknown,
            title: title.into(),
            summary: reason.into(),
            detail: String::new(),
            fix_steps: vec![],
            estimated_gain: None,
            safety_note: None,
            doc_url: None,
            current_value: None,
            expected_value: None,
            auto_fix: None,
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct ScanReport {
    pub timestamp_ms: i64,
    pub findings: Vec<Finding>,
    pub system: SystemSummary,
    pub gpu_live: gpu_vendor::GpuVendorData,
}

#[derive(Serialize, Clone, Debug)]
pub struct SystemSummary {
    pub cpu_name: String,
    pub cpu_cores: Option<u32>,
    pub cpu_threads: Option<u32>,
    pub cpu_max_mhz: Option<u32>,
    pub cpu_current_mhz: Option<u32>,
    pub gpu_names: Vec<String>,
    pub gpu_vendor: Option<String>,
    pub gpu_driver: Option<String>,
    pub ram_total_gb: f32,
    pub ram_type: Option<String>,
    pub ram_speed_mhz: Option<u32>,
    pub ram_slots_used: Option<u32>,
    pub ram_channels: Option<u32>,
    pub os_caption: String,
    pub os_install_date: Option<String>,
    pub motherboard_vendor: Option<String>,
    pub motherboard_model: Option<String>,
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_release_date: Option<String>,
    pub firmware_type: String,
}
