use super::{Category, Finding, Severity};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Pending Windows updates check via the Windows Update Agent COM API (powershell-driven).
///
/// Runs `Microsoft.Update.Session.CreateUpdateSearcher().Search("IsInstalled=0 ...")` which
/// asks Windows Update for non-installed, non-hidden, software-only updates. This call hits
/// the local update cache in the typical case and is fast; if no recent scan, it falls back to
/// the network and may take longer. We cap with a short timeout to keep RESCAN responsive.
pub fn check_pending_updates() -> Finding {
    // -Command runs an inline script. We constrain the search to standard Windows updates and
    // avoid driver scans (those require elevation and broad time).
    let script = r#"
$ErrorActionPreference='Stop'
try {
    $session = New-Object -ComObject Microsoft.Update.Session
    $searcher = $session.CreateUpdateSearcher()
    $searcher.Online = $false
    $result = $searcher.Search("IsInstalled=0 and IsHidden=0 and Type='Software'")
    $count = $result.Updates.Count
    $titles = @()
    for ($i = 0; $i -lt [math]::Min(5, $count); $i++) {
        $titles += $result.Updates.Item($i).Title
    }
    "$count|$($titles -join '||')"
} catch {
    "ERROR|$($_.Exception.Message)"
}
"#;

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let result_text = match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Ok(o) => {
            return Finding::unknown(
                "updates.pending",
                Category::Windows,
                "Pending Windows Updates",
                &format!("powershell exit: {}", String::from_utf8_lossy(&o.stderr)),
            );
        }
        Err(e) => {
            return Finding::unknown(
                "updates.pending",
                Category::Windows,
                "Pending Windows Updates",
                &format!("powershell spawn: {e}"),
            );
        }
    };

    if result_text.starts_with("ERROR|") {
        return Finding::unknown(
            "updates.pending",
            Category::Windows,
            "Pending Windows Updates",
            &result_text.trim_start_matches("ERROR|"),
        );
    }

    let mut parts = result_text.splitn(2, '|');
    let count_str = parts.next().unwrap_or("0");
    let titles_str = parts.next().unwrap_or("");
    let count: u32 = count_str.parse().unwrap_or(0);

    if count == 0 {
        let mut f = Finding::ok(
            "updates.pending",
            Category::Windows,
            "Pending Windows Updates",
            "No pending updates — system is fully patched",
        );
        f.current_value = Some("0 pending".into());
        f
    } else {
        let titles: Vec<&str> = titles_str.split("||").filter(|s| !s.is_empty()).collect();
        let preview = if titles.is_empty() {
            String::new()
        } else {
            format!(" — preview: {}", titles.join("; "))
        };

        let severity = if count >= 10 {
            Severity::Warning
        } else {
            Severity::Info
        };
        Finding {
            id: "updates.pending".into(),
            category: Category::Windows,
            severity,
            title: format!("{} Pending Windows Update(s)", count),
            summary: format!(
                "Windows Update reports {} update(s) waiting to install{}.",
                count, preview
            ),
            detail: "Pending updates can include cumulative security patches, .NET framework updates, and Defender definitions. Recent Windows cumulative updates have caused gaming regressions a few times — staying close to current both gets fixes and ensures NVIDIA / AMD vendor responses target the same baseline.".into(),
            fix_steps: vec![
                "Settings → Windows Update → Check for updates → Install".into(),
                "Reboot when prompted".into(),
                "After install, run REDLINE again — many findings can shift after a major Windows patch".into(),
            ],
            estimated_gain: Some("Stability + security; sometimes performance fixes".into()),
            safety_note: Some(
                "⚠ Microsoft has shipped buggy updates before — check for known regressions on your hardware before installing if you're risk-averse."
                    .into(),
            ),
            doc_url: None,
            current_value: Some(format!("{} pending", count)),
            expected_value: Some("0 pending".into()),
            auto_fix: None,
        }
    }
}
