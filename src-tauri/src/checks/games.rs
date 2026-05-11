// Steam library scanning. Reads `libraryfolders.vdf` to find every install folder Steam
// uses, then parses each `appmanifest_*.acf` to map AppID → game name + install size.
// Cross-references with the drive's media type so we can name the *specific* games sitting
// on slow disks (HDD), instead of the generic "you have an HDD" finding.

use super::{Category, Finding, Severity};
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
struct SteamGame {
    name: String,
    size_bytes: u64,
}

fn find_steam_install() -> Option<PathBuf> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    // 64-bit Windows: Steam is 32-bit, lives in WOW6432Node
    let steam: Result<RegKey, _> = hklm
        .open_subkey(r"SOFTWARE\WOW6432Node\Valve\Steam")
        .or_else(|_| hklm.open_subkey(r"SOFTWARE\Valve\Steam"));
    let val: String = steam.ok()?.get_value("InstallPath").ok()?;
    let path = PathBuf::from(val);
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

/// VDF (Valve Data Format) is a JSON-like key-value text format. We only need to extract
/// `"key" "value"` pairs — minimal regex-style parser is enough.
fn extract_quoted_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let trimmed = line.trim();
    let key_quoted = format!("\"{}\"", key);
    if !trimmed.starts_with(&key_quoted) {
        return None;
    }
    let after_key = &trimmed[key_quoted.len()..];
    let val_start = after_key.find('"')?;
    let after_open = &after_key[val_start + 1..];
    let val_end = after_open.find('"')?;
    Some(&after_open[..val_end])
}

fn parse_libraryfolders(steam_path: &PathBuf) -> Vec<PathBuf> {
    let vdf_path = steam_path.join("steamapps").join("libraryfolders.vdf");
    let Ok(content) = fs::read_to_string(&vdf_path) else {
        return vec![];
    };

    let mut paths = Vec::new();
    for line in content.lines() {
        if let Some(raw_path) = extract_quoted_value(line, "path") {
            // VDF escapes backslashes — unescape them
            let unescaped = raw_path.replace("\\\\", "\\");
            let p = PathBuf::from(unescaped);
            if p.exists() {
                paths.push(p);
            }
        }
    }
    paths
}

fn parse_appmanifest(path: &PathBuf) -> Option<SteamGame> {
    let content = fs::read_to_string(path).ok()?;
    let mut name: Option<String> = None;
    let mut size_bytes: u64 = 0;

    for line in content.lines() {
        if let Some(v) = extract_quoted_value(line, "name") {
            if name.is_none() {
                name = Some(v.to_string());
            }
        } else if let Some(v) = extract_quoted_value(line, "SizeOnDisk") {
            size_bytes = v.parse().unwrap_or(0);
        }
    }

    name.map(|n| SteamGame { name: n, size_bytes })
}

fn list_games_in_library(library_path: &PathBuf) -> Vec<SteamGame> {
    let steamapps = library_path.join("steamapps");
    let Ok(entries) = fs::read_dir(&steamapps) else {
        return vec![];
    };

    let mut games = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("appmanifest_") && name_str.ends_with(".acf") {
            if let Some(g) = parse_appmanifest(&entry.path()) {
                games.push(g);
            }
        }
    }
    games
}

/// Map drive letter → human label of media type ("NVMe", "SATA SSD", "HDD", "USB", "Unknown").
/// Uses PowerShell to walk PhysicalDisk → Partition → DriveLetter, simpler than the equivalent
/// chain of WMI ASSOCIATORS joins.
fn drive_media_types() -> HashMap<char, String> {
    let script = r#"
Get-PhysicalDisk -ErrorAction SilentlyContinue | ForEach-Object {
    $disk = $_
    try {
        Get-Partition -DiskNumber $disk.DeviceId -ErrorAction SilentlyContinue | Where-Object { $_.DriveLetter } | ForEach-Object {
            $type = if ($disk.BusType -eq 'USB') { 'USB' }
                    elseif ($disk.MediaType -eq 'HDD') { 'HDD' }
                    elseif ($disk.MediaType -eq 'SSD' -and $disk.BusType -eq 'NVMe') { 'NVMe' }
                    elseif ($disk.MediaType -eq 'SSD') { 'SATA SSD' }
                    elseif ($disk.MediaType -eq 'SCM') { 'NVMe' }
                    else { 'Unknown' }
            "$($_.DriveLetter)|$type"
        }
    } catch {}
}
"#;
    let mut map = HashMap::new();
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return map;
    };

    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.split('|').collect();
        if parts.len() == 2 {
            if let Some(letter) = parts[0].chars().next() {
                map.insert(letter.to_ascii_uppercase(), parts[1].to_string());
            }
        }
    }
    map
}

pub fn check_steam_games() -> Finding {
    let Some(steam_path) = find_steam_install() else {
        let mut f = Finding::ok(
            "games.steam",
            Category::Storage,
            "Steam Library",
            "Steam not detected — skipping per-game disk check",
        );
        f.current_value = Some("Steam not installed".into());
        return f;
    };

    let libraries = parse_libraryfolders(&steam_path);
    if libraries.is_empty() {
        return Finding::unknown(
            "games.steam",
            Category::Storage,
            "Steam Library",
            "Found Steam install but couldn't parse libraryfolders.vdf",
        );
    }

    let drive_types = drive_media_types();

    let mut games_on_slow: Vec<(String, u64, String)> = Vec::new(); // (name, bytes, drive)
    let mut total_games = 0u32;
    let mut total_install_gb = 0u64;
    let mut library_summaries: Vec<String> = Vec::new();

    for lib in &libraries {
        let lib_str = lib.to_string_lossy().to_string();
        let drive_letter = lib_str
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('?');
        let drive_type = drive_types
            .get(&drive_letter)
            .cloned()
            .unwrap_or_else(|| "Unknown".to_string());

        let games = list_games_in_library(lib);
        total_games += games.len() as u32;
        let lib_size_gb: u64 = games.iter().map(|g| g.size_bytes).sum::<u64>() / 1_073_741_824;
        total_install_gb += lib_size_gb;

        library_summaries.push(format!(
            "{}: {} games, {} GB ({})",
            lib_str,
            games.len(),
            lib_size_gb,
            drive_type
        ));

        // Flag games on HDDs (slow). Could expand to "or USB external" later but those are
        // usually intentional offload drives.
        if drive_type == "HDD" {
            for g in games {
                games_on_slow.push((g.name, g.size_bytes, format!("{}: ({})", drive_letter, drive_type)));
            }
        }
    }

    if total_games == 0 {
        let mut f = Finding::ok(
            "games.steam",
            Category::Storage,
            "Steam Library",
            "Steam installed but no games detected",
        );
        f.current_value = Some(library_summaries.join(" · "));
        return f;
    }

    if games_on_slow.is_empty() {
        let mut f = Finding::ok(
            "games.steam",
            Category::Storage,
            "Steam Library",
            &format!(
                "{} games / {} GB across {} libraries — all on SSD",
                total_games,
                total_install_gb,
                libraries.len()
            ),
        );
        f.current_value = Some(library_summaries.join(" · "));
        return f;
    }

    // Sort by size descending; the biggest games on HDD are the highest impact moves
    games_on_slow.sort_by(|a, b| b.1.cmp(&a.1));
    let total_hdd_gb: u64 = games_on_slow.iter().map(|g| g.1).sum::<u64>() / 1_073_741_824;
    let top_n = 8.min(games_on_slow.len());
    let top_str: Vec<String> = games_on_slow
        .iter()
        .take(top_n)
        .map(|(name, bytes, _)| format!("{} ({:.0} GB)", name, *bytes as f64 / 1_073_741_824.0))
        .collect();
    let more = if games_on_slow.len() > top_n {
        format!(", +{} more", games_on_slow.len() - top_n)
    } else {
        "".to_string()
    };

    Finding {
        id: "games.steam".into(),
        category: Category::Storage,
        severity: Severity::Warning,
        title: format!(
            "{} Steam Game(s) on HDD — {} GB total",
            games_on_slow.len(),
            total_hdd_gb
        ),
        summary: format!(
            "Biggest by size: {}{}.",
            top_str.join(", "),
            more
        ),
        detail: "HDD-installed games load 5-20× slower than SSD. Open-world titles (Cyberpunk, RDR2, Hogwarts Legacy) stream textures continuously — on HDD that causes texture pop-in, area-load stutter, and minute-long initial loads. Move at minimum the games you actively play.".into(),
        fix_steps: vec![
            "Steam → Library → right-click the game → Properties → Local files".into(),
            "Click 'Move install folder' → pick your fastest SSD/NVMe drive".into(),
            "Steam handles the move (10 min – 1 hr per game depending on size)".into(),
            "Order to prioritize: games you play weekly first, save the dust collectors for last (or leave on HDD)".into(),
        ],
        estimated_gain: Some(format!(
            "Per-game: 5-20× faster loads. {} GB of games getting the speedup.",
            total_hdd_gb
        )),
        safety_note: Some("Safe — Steam's built-in move feature, no manual file ops.".into()),
        doc_url: None,
        current_value: Some(library_summaries.join(" · ")),
        expected_value: Some("All games on SSD/NVMe".into()),
        auto_fix: None,
    }
}
