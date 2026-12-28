// The WebView2 Runtime when Windows' registry has it wrong.
//
// WebView2's loader goes by the registry: it opens the folder written there
// and, when that version is not on the disk, says there is no runtime at all.
// Windows Sandbox can be like that since the Windows updates of September 2026
// (MicrosoftEdge/WebView2Feedback issue 5697): the runtime is there, under
// another version. The installers go by the same registry and download
// nothing, so Lumo stopped at "Could not find the WebView2 Runtime".
//
// When the loader finds none, Lumo looks in the folders the runtime installs
// itself in and names the newest one that works to the loader, for its own
// process only: nothing is written in Windows. With no runtime on the disk,
// Tauri's error stays.

use std::path::{Path, PathBuf};

/// The folder the loader opens instead of the registry's (WebView2's own variable).
const FOLDER_VAR: &str = "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER";

/// Called before any window is made. Does nothing where the loader finds a runtime by itself.
pub fn ensure() {
    if tauri::webview_version().is_ok() {
        return;
    }
    let before = std::env::var_os(FOLDER_VAR);
    let roots = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"];
    for root in roots.iter().filter_map(std::env::var_os) {
        for folder in installed(&PathBuf::from(root).join(r"Microsoft\EdgeWebView\Application")) {
            std::env::set_var(FOLDER_VAR, &folder);
            if let Ok(version) = tauri::webview_version() {
                crate::log::line(format!("webview2: not where the registry says, using {version} in {}", folder.display()));
                return;
            }
        }
    }
    match before {
        Some(folder) => std::env::set_var(FOLDER_VAR, folder),
        None => std::env::remove_var(FOLDER_VAR),
    }
    crate::log::line("webview2: no runtime on this computer");
}

/// The runtimes in `dir`, one folder per version, the newest first.
fn installed(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(Vec<u32>, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((version(entry.file_name().to_str()?)?, entry.path())))
        .filter(|(_, folder)| folder.join("msedgewebview2.exe").is_file())
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, folder)| folder).collect()
}

/// `143.0.3650.96` as numbers; None for the folders that are no version (`SetupMetrics`).
fn version(name: &str) -> Option<Vec<u32>> {
    let parts: Vec<u32> = name.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    (parts.len() == 4).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_runtime_comes_first_and_only_whole_ones_count() {
        let dir = std::env::temp_dir().join(format!("lumo-webview2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["99.0.1150.30", "143.0.3650.96", "143.0.3650.139", "SetupMetrics"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("msedgewebview2.exe"), b"").unwrap();
        }
        // What an update leaves behind: the folder without its program.
        std::fs::create_dir_all(dir.join("144.0.3719.35")).unwrap();

        let names: Vec<String> = installed(&dir).iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["143.0.3650.139", "143.0.3650.96", "99.0.1150.30"]);
        assert!(installed(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
