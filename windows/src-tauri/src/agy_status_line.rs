// The Antigravity CLI's quotas, from agy's own status line.
//
// agy hands its status line command a JSON of its state, quotas included
// ("gemini-5h", "gemini-weekly"…: how much is left and when it resets), every
// time its terminal window draws it: as it opens, and after each answer. Not
// over ACP (the island's chat). Lumo puts its relay there (`lumo-hook
// --statusline agy`), which passes only the quotas on to the island (never the
// email, the folder, the model or the conversation). A status line of the
// user's own is kept in statusline-agy-previous.json beside the relay, which
// still runs it, so it keeps working.
//
// Writing ~/.gemini/antigravity-cli/settings.json goes through the hardened
// writer (config_file.rs), as Claude Code's settings.json does (hooks.rs):
// strict read, diff shown, fingerprint, dated backup, then the write, only
// after a click.
//
// Lumo makes no network call of its own and reads no credential. The numbers
// come when the user opens agy, or — Settings → Agents → Antigravity →
// "Refresh by opening agy in the background", off by default, the user's
// choice — when Lumo opens agy in a hidden console window as the user would in
// a terminal, sends it nothing, and closes it once the quotas have come
// (`open_hidden`). That runs only while the island shows the Antigravity pill
// or card and the numbers are older than its interval, or from the card's
// Refresh; never while Lumo is paused.

use std::path::PathBuf;
use std::sync::atomic::{self, AtomicBool, AtomicU64};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::agents::{Relay, Shell};
use crate::config_file::{self, FileEdit};
use crate::hooks::HookPreview;
use crate::{platform, settings};

/// What follows the relay's path in agy's settings.json.
const ARGS: &str = "--statusline agy";

/// agy's settings, beside its sessions (agy_project.rs).
pub fn settings_path() -> PathBuf {
    platform::home_dir().join(".gemini").join("antigravity-cli").join("settings.json")
}

/// Where the user's own agy status line waits while the relay stands in for it.
fn previous_path() -> PathBuf {
    settings::hook_exe_path().with_file_name("statusline-agy-previous.json")
}

fn read_previous() -> Option<Value> {
    let bytes = std::fs::read(previous_path()).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok().filter(Value::is_object)
}

/// The `statusLine` is Lumo's relay for agy.
fn is_ours(v: &Value) -> bool {
    v.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| crate::hooks::is_relay_command(c) && c.contains(ARGS))
}

/// True when agy's settings.json runs Lumo's relay as its status line.
pub fn installed() -> bool {
    config_file::read(&settings_path())
        .ok()
        .flatten()
        .and_then(|bytes| config_file::parse_json(Some(&bytes), "settings.json").ok())
        .is_some_and(|v| v.get("statusLine").is_some_and(is_ours))
}

/// The relay as agy's status line command. agy runs it through `cmd /c` and
/// passes a quoted path on with its quotes escaped, which cmd doesn't
/// understand: a path with a space goes in by its short (8.3) name, which has
/// none. None when even that isn't plain (8.3 names turned off on the drive).
fn relay_command() -> Option<String> {
    let exe = settings::hook_exe_path();
    let plain = |p: &str| p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | ':' | '.' | '_' | '-' | '~'));
    let path = exe.to_string_lossy().to_string();
    let path = if plain(&path) { path } else { short_path(&exe).filter(|p| plain(p))? };
    Some(Relay { exe: path }.command(Shell::Cmd, ARGS))
}

#[cfg(windows)]
fn short_path(path: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use ::windows::core::PCWSTR;
    use ::windows::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

#[cfg(not(windows))]
fn short_path(_: &std::path::Path) -> Option<String> {
    None
}

/// `statusLine` as it reads after installing or removing the relay (`None`:
/// the key goes). Installing swaps only `command` (and turns it on); a new one
/// keeps agy's own status line under it (`stack_with_default`).
fn after(existing: Option<&Value>, install: bool, previous: Option<&Value>, command: &str) -> Option<Value> {
    if install {
        let fresh = existing.filter(|v| v.is_object()).is_none();
        let mut sl = existing.filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
        let obj = sl.as_object_mut().expect("an object");
        obj.insert("type".into(), json!("command"));
        obj.insert("command".into(), json!(command));
        obj.insert("enabled".into(), json!(true));
        if fresh {
            obj.insert("stack_with_default".into(), json!(true));
        }
        Some(sl)
    } else if existing.is_some_and(is_ours) {
        previous.cloned()
    } else {
        existing.cloned() // not ours any more: left alone
    }
}

fn changed(current: &Value, install: bool, previous: Option<&Value>, command: &str) -> Result<Value, String> {
    let mut root = current.as_object().cloned().unwrap_or_default();
    // A statusLine that is not an object is something we do not understand.
    if install && root.get("statusLine").is_some_and(|v| !v.is_object()) {
        return Err(crate::i18n::tf(
            "settings.json: {what} has an unexpected type — Lumo has not touched it.",
            &[("what", "\"statusLine\"")],
        ));
    }
    match after(root.get("statusLine"), install, previous, command) {
        Some(sl) => root.insert("statusLine".into(), sl),
        None => root.shift_remove("statusLine"),
    };
    Ok(Value::Object(root))
}

fn edits(install: bool, previous: Option<Value>) -> Result<Vec<FileEdit<'static>>, String> {
    let command = if install {
        relay_command().ok_or_else(|| crate::i18n::t("Lumo's folder has a name agy can't run a status line from; nothing was changed."))?
    } else {
        String::new()
    };
    Ok(vec![FileEdit {
        path: settings_path(),
        edit: config_file::json_edit("settings.json".into(), move |current| {
            Ok(Some(changed(current, install, previous.as_ref(), &command)?))
        }),
    }])
}

/// The diff the user looks at before the relay goes in or out.
pub fn preview(install: bool) -> Result<HookPreview, String> {
    let plan = config_file::preview(&edits(install, read_previous())?)?;
    Ok(HookPreview { diff: plan.diff, backup: plan.backup, settings_path: plan.path, fingerprint: plan.fingerprint })
}

/// Installs or removes the relay, after the backup and fingerprint checks.
/// Installing first saves a status line of the user's own; removing puts it
/// back (or removes the key if there was none).
pub fn write(install: bool, fingerprint: &str) -> Result<String, String> {
    let before = config_file::read(&settings_path())
        .and_then(|bytes| config_file::parse_json(bytes.as_deref(), "settings.json"))?;
    let previous = read_previous();
    let own = before.get("statusLine").filter(|v| !is_ours(v)).cloned();
    let saved = match (install, own.as_ref()) {
        (true, Some(own)) => {
            save_previous(own).map_err(|_| {
                crate::i18n::t("Could not save your current status line next to the relay; nothing was changed.")
            })?;
            true
        }
        _ => false,
    };
    let result = config_file::apply(&edits(install, previous)?, fingerprint);
    match &result {
        Ok(_) if !install => {
            let _ = std::fs::remove_file(previous_path());
        }
        Err(_) if saved => {
            let _ = std::fs::remove_file(previous_path());
        }
        _ => {}
    }
    let backups = result?;
    Ok(backups.first().map(|p| p.to_string_lossy().to_string()).unwrap_or_default())
}

fn save_previous(status_line: &Value) -> std::io::Result<()> {
    let path = previous_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    config_file::write_like(&path, config_file::pretty(status_line).as_bytes())
}

// ── Opening agy in the background (the user's choice, off by default) ────────

/// How long a hidden agy may take to hand its quotas over before it is closed.
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);

static OPENING: AtomicBool = AtomicBool::new(false);
/// When the relay last brought agy's quotas (ms since the epoch); pipe.rs sets it.
static QUOTA_AT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The relay brought agy's quotas (pipe.rs, event `AgyQuota`).
pub fn quota_arrived() {
    QUOTA_AT.store(now_ms(), atomic::Ordering::Release);
}

struct NotOpening;
impl Drop for NotOpening {
    fn drop(&mut self) {
        OPENING.store(false, atomic::Ordering::Release);
    }
}

/// Opens agy in a hidden console window, as the user would in a terminal,
/// sends it nothing, and closes it as soon as its status line has passed the
/// quotas on (or after 20 s). True when they came. Only with the relay in,
/// one at a time, never while Lumo is paused. Blocking: call it off the main
/// thread.
pub fn open_hidden() -> bool {
    if crate::integrations::PAUSED.load(atomic::Ordering::Relaxed) || !installed() {
        return false;
    }
    if OPENING.swap(true, atomic::Ordering::AcqRel) {
        return false;
    }
    let _opening = NotOpening;
    let Some(exe) = platform::agy_candidates().into_iter().next() else { return false };
    let dir = platform::local_dir().join("agy-quota");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let started = now_ms();
    let Some(process) = hidden::spawn(&exe, &dir) else { return false };
    let clock = Instant::now();
    let came = loop {
        if QUOTA_AT.load(atomic::Ordering::Acquire) >= started {
            break true;
        }
        if clock.elapsed() >= OPEN_TIMEOUT || !process.running() {
            break false;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    process.close();
    crate::log::line(format!("agy opened in the background for its quotas: {}", if came { "they came" } else { "nothing came" }));
    came
}

#[cfg(windows)]
mod hidden {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::process::Command;

    use ::windows::core::{PCWSTR, PWSTR};
    use ::windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
    use ::windows::Win32::System::Threading::{
        CreateProcessW, WaitForSingleObject, CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION,
        STARTF_USESHOWWINDOW, STARTUPINFOW,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    pub struct Process {
        handle: HANDLE,
        pid: u32,
    }

    impl Process {
        pub fn running(&self) -> bool {
            unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT }
        }

        /// Ends agy and whatever it started.
        pub fn close(self) {
            let mut kill = Command::new("taskkill");
            kill.args(["/T", "/F", "/PID", &self.pid.to_string()]);
            crate::platform::no_console(&mut kill);
            let _ = kill.status();
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The environment Lumo has, plus LUMO_ISLAND_RUN=1: agy's hooks then
    /// don't show this run as a session (lumo-hook).
    fn environment() -> Vec<u16> {
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> =
            std::env::vars_os().filter(|(k, _)| !k.eq_ignore_ascii_case("LUMO_ISLAND_RUN")).collect();
        vars.push(("LUMO_ISLAND_RUN".into(), "1".into()));
        vars.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
        let mut block = Vec::new();
        for (k, v) in vars {
            block.extend(k.encode_wide());
            block.push(u16::from(b'='));
            block.extend(v.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    }

    /// agy in a console window of its own that is never shown.
    pub fn spawn(exe: &Path, dir: &Path) -> Option<Process> {
        let app = wide(exe.as_os_str());
        let mut line: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain(std::iter::once(0)).collect();
        let cwd = wide(dir.as_os_str());
        let env = environment();
        let info = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: SW_HIDE.0 as u16,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(app.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
                Some(env.as_ptr().cast()),
                PCWSTR(cwd.as_ptr()),
                &info,
                &mut process,
            )
            .ok()?;
            let _ = CloseHandle(process.hThread);
        }
        Some(Process { handle: process.hProcess, pid: process.dwProcessId })
    }
}

#[cfg(not(windows))]
mod hidden {
    pub struct Process;
    impl Process {
        pub fn running(&self) -> bool {
            false
        }
        pub fn close(self) {}
    }
    pub fn spawn(_: &std::path::Path, _: &std::path::Path) -> Option<Process> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: &str = r"C:\Users\me\AppData\Local\com.rccrd12.lumo\bin\lumo-hook.exe --statusline agy";

    #[test]
    fn the_relay_takes_agys_status_line_and_keeps_the_other_settings() {
        let fresh = changed(&json!({ "model": "Orchestrator (Neon)" }), true, None, RELAY).unwrap();
        assert_eq!(fresh["model"], "Orchestrator (Neon)");
        assert_eq!(
            fresh["statusLine"],
            json!({ "type": "command", "command": RELAY, "enabled": true, "stack_with_default": true })
        );
        assert!(is_ours(&fresh["statusLine"]));

        // A status line of the user's own keeps its other fields.
        let own = json!({ "statusLine": { "type": "command", "command": "~/line.cmd", "padding": 2, "enabled": false } });
        let taken = changed(&own, true, None, RELAY).unwrap();
        assert_eq!(taken["statusLine"], json!({ "type": "command", "command": RELAY, "padding": 2, "enabled": true }));

        // Something that is not an object is refused, not replaced.
        assert!(changed(&json!({ "statusLine": "echo hi" }), true, None, RELAY).is_err());
    }

    #[test]
    fn removing_puts_the_users_status_line_back_or_takes_the_key_away() {
        let ours = changed(&json!({ "a": 1 }), true, None, RELAY).unwrap();
        let previous = json!({ "type": "command", "command": "~/line.cmd" });
        assert_eq!(changed(&ours, false, Some(&previous), "").unwrap()["statusLine"], previous);
        let gone = changed(&ours, false, None, "").unwrap();
        assert!(gone.get("statusLine").is_none());
        assert_eq!(gone["a"], 1);
        // Changed by the user since: left alone.
        let theirs = json!({ "statusLine": { "type": "command", "command": "other" } });
        assert_eq!(changed(&theirs, false, Some(&previous), "").unwrap(), theirs);
    }

    #[test]
    fn only_lumos_agy_relay_counts_as_ours() {
        assert!(is_ours(&json!({ "command": RELAY })));
        // Claude Code's relay, or another program: not agy's.
        assert!(!is_ours(&json!({ "command": r"C:\x\lumo-hook.exe --statusline" })));
        assert!(!is_ours(&json!({ "command": "powershell -File line.ps1" })));
    }
}
