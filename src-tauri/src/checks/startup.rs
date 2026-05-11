use super::{Category, Finding, Severity};
use winreg::enums::*;
use winreg::RegKey;

/// Known offenders — heavy startup apps frequently flagged in PC tuning guides.
const HEAVY_APPS: &[(&str, &str)] = &[
    ("icue", "Corsair iCUE — RGB & fan control daemon, can use 200+ MB RAM and load slowly"),
    ("armoury", "ASUS Armoury Crate — heavy persistent process"),
    ("g hub", "Logitech G HUB — known to consume CPU even idle"),
    ("ghub", "Logitech G HUB — known to consume CPU even idle"),
    ("synapse", "Razer Synapse — large background presence"),
    ("razer", "Razer software stack"),
    ("nvidia geforce experience", "GeForce Experience — overlay can add latency / cause stutter; many prefer NVIDIA App or just driver"),
    ("nahimic", "Nahimic audio service — frequently flagged for audio glitches/perf hits"),
    ("xboxapp", "Xbox app overlay — can be a stutter source if unused"),
    ("xbox game bar", "Xbox Game Bar — can be a stutter source if unused"),
    ("epicgameslauncher", "Epic Games Launcher — autostart usually unnecessary"),
    ("steamwebhelper", "Steam Web Helper (heavy if Steam is set to autostart)"),
    ("origin", "EA App / Origin autostart"),
    ("battle.net", "Battle.net launcher autostart"),
    ("rockstar", "Rockstar Launcher autostart"),
    ("ubisoft", "Ubisoft Connect autostart"),
    ("spotify", "Spotify autostart — fine if you use it, otherwise wasted RAM"),
    ("dropbox", "Dropbox sync — can saturate disk I/O while gaming"),
    ("onedrive", "OneDrive sync — can stutter games during background sync"),
    ("teams.exe", "Microsoft Teams — heavy Electron app autostart"),
    ("discord", "Discord — fine if you use it, but still 100-300 MB"),
    ("malwarebytes", "Malwarebytes — second AV running with Defender = scanning conflict"),
];

fn read_run_keys() -> Vec<(String, String, String)> {
    let mut entries = Vec::new();
    let roots = [
        (HKEY_LOCAL_MACHINE, "HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
        (HKEY_CURRENT_USER, "HKCU", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
        (HKEY_LOCAL_MACHINE, "HKLM(WoW64)", r"SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Run"),
    ];

    for (root, label, path) in roots {
        let key = RegKey::predef(root);
        let Ok(run) = key.open_subkey(path) else { continue };
        for (name, value) in run.enum_values().filter_map(Result::ok) {
            let val_str = format!("{}", value);
            entries.push((label.to_string(), name, val_str));
        }
    }
    entries
}

pub fn check_startup_apps() -> Finding {
    let entries = read_run_keys();

    let mut hits: Vec<(String, String)> = Vec::new();
    for (_root, name, path) in &entries {
        let needle = format!("{} {}", name, path).to_lowercase();
        for (key, why) in HEAVY_APPS {
            if needle.contains(key) {
                hits.push((name.clone(), why.to_string()));
                break;
            }
        }
    }

    if hits.is_empty() {
        let mut f = Finding::ok(
            "background.startup",
            Category::Background,
            "Startup Apps",
            &format!(
                "{} startup entries — none flagged as known performance hogs",
                entries.len()
            ),
        );
        f.current_value = Some(format!("{} entries", entries.len()));
        f
    } else {
        let summary = format!(
            "{} of your {} startup apps are known to impact gaming or boot time:",
            hits.len(),
            entries.len()
        );
        let detail = hits
            .iter()
            .map(|(name, why)| format!("• {} — {}", name, why))
            .collect::<Vec<_>>()
            .join("\n");

        Finding {
            id: "background.startup".into(),
            category: Category::Background,
            severity: if hits.len() >= 3 {
                Severity::Warning
            } else {
                Severity::Info
            },
            title: format!("{} Heavy Startup App(s)", hits.len()),
            summary,
            detail,
            fix_steps: vec![
                "Open Task Manager (Ctrl+Shift+Esc) → Startup apps tab".into(),
                "Disable launchers you don't need at boot — you can always start them manually".into(),
                "Disable RGB/peripheral software autostart if you only need the lighting profile (most save the profile to firmware)".into(),
                "Keep what you actually use — the goal is not to disable everything".into(),
            ],
            estimated_gain: Some("Faster boot + cleaner background, fewer stutter sources".into()),
            safety_note: Some("Safe — Task Manager toggles are reversible.".into()),
            doc_url: None,
            current_value: Some(
                hits.iter()
                    .map(|(n, _)| n.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            expected_value: Some("Only what you actively use".into()),
            auto_fix: None,
        }
    }
}
