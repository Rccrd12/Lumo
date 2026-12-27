// Windows: Win32 for the island window and the cursor, %APPDATA% for files.

use std::collections::HashMap;
use std::os::windows::io::RawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicIsize, Ordering};

use tauri::{AppHandle, Manager, WebviewWindow};

use ::windows::core::{BOOL, PCWSTR, PWSTR};
use ::windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, HWND, LPARAM, LocalFree, POINT, RECT};
use ::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use ::windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use ::windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use ::windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use ::windows::Win32::System::ApplicationInstallationAndServicing::MsiEnumRelatedProductsW;
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::Ole::RevokeDragDrop;
use ::windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use ::windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use ::windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, UOI_NAME,
};
use ::windows::Win32::System::SystemInformation::GetLocalTime;
use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayoutList, MapVirtualKeyExW, ToUnicodeEx, HKL, MAPVK_VK_TO_VSC,
    VK_CONTROL, VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use ::windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, EVENT_SYSTEM_FOREGROUND, GWL_EXSTYLE, GW_OWNER, HWND_TOPMOST,
    SM_SWAPBUTTON, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SW_RESTORE, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
// The drag's own (thread_under, may_carry_file): apart, so the list above stays as other changes edit it.
use ::windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, WindowFromPoint, GUITHREADINFO, GUI_INMOVESIZE};
// The windows above the island (overlay_above_island).
use ::windows::Win32::UI::WindowsAndMessaging::GW_HWNDPREV;
// The island's window moved and sized at once (set_frame).
use ::windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER;

use super::LocalTime;
use crate::session_window::{self, Proc};

/// File name of the Claude Code relay.
pub const HOOK_EXE: &str = "lumo-hook.exe";

/// Environment variable holding the home directory.
pub const HOME_VAR: &str = "USERPROFILE";

/// Keeps spawned helpers from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

// ── Files ─────────────────────────────────────────────────────────────────────

/// %APPDATA%\com.rccrd12.lumo — preferences.
pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(crate::IDENTIFIER)
}

/// %LOCALAPPDATA%\com.rccrd12.lumo — where lumo-hook.exe, the inbox and the
/// log live, beside the WebView's own data (EBWebView). Not %LOCALAPPDATA%\Lumo:
/// that is where the installer puts the app.
pub fn local_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(crate::IDENTIFIER)
}

/// Where a saved image goes, best first: Pictures (also where OneDrive moves
/// it), then Downloads and the profile folder. The caller takes the first one
/// that exists. Read from the environment rather than the Known Folders API: a
/// relocated Pictures folder falls back to Downloads, which is fine for a PNG.
pub fn picture_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if let Some(home) = &home {
        dirs.push(home.join("Pictures"));
    }
    if let Some(onedrive) = std::env::var_os("OneDrive").map(PathBuf::from) {
        dirs.push(onedrive.join("Pictures"));
    }
    if let Some(home) = home {
        dirs.push(home.join("Downloads"));
        dirs.push(home);
    }
    dirs
}

/// %APPDATA% and %LOCALAPPDATA% are already private to the user.
pub fn ensure_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub fn local_time() -> LocalTime {
    let t = unsafe { GetLocalTime() };
    LocalTime {
        year: t.wYear.into(),
        month: t.wMonth.into(),
        day: t.wDay.into(),
        hour: t.wHour.into(),
        minute: t.wMinute.into(),
        second: t.wSecond.into(),
    }
}

// ── Processes ─────────────────────────────────────────────────────────────────

/// Spawned helpers must never flash a console window.
pub fn no_console(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// A program the user talks to (a CLI's own sign-in): in a console window of
/// its own, as if started from a terminal.
pub fn new_console(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NEW_CONSOLE)
}

/// Ties a chat's program (Claude Code, Codex, an ACP server, agy) to Lumo:
/// it and whatever it starts end when Lumo does, quit, crashed or killed,
/// rather than stay behind with nobody to answer them. A Windows job that
/// ends its processes when its last handle closes, which Lumo's exit does.
/// A job of its own, not Unsloth Studio's (`end_with_lumo`), which "Stop
/// after: Never" lets outlive Lumo. A program that asks to leave the job
/// (CREATE_BREAKAWAY_FROM_JOB) may.
pub fn chat_ends_with_lumo(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use ::windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    // The job's handle, kept open for Lumo's whole life (as a number: a
    // HANDLE can't be shared between threads as it is).
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set.is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job.0 as isize)
    });
    let Some(job) = *job else { return };
    let process = HANDLE(child.as_raw_handle());
    if let Err(e) = unsafe { AssignProcessToJobObject(HANDLE(job as *mut std::ffi::c_void), process) } {
        crate::log::line(format!("a chat's program is not tied to Lumo: {e}"));
    }
}

/// COM on this thread while it is kept, given back when it is dropped: a
/// thread of the blocking pool goes on to serve other work. Only a set-up that
/// worked (`S_FALSE` too, when the thread already had it) is undone. Not
/// `Send`: it is dropped on the thread that set it up.
pub struct Com(bool, std::marker::PhantomData<*const ()>);

impl Com {
    pub fn init(model: ::windows::Win32::System::Com::COINIT) -> Com {
        // SAFETY: no pointer is passed; Drop balances a call that worked.
        Com(unsafe { ::windows::Win32::System::Com::CoInitializeEx(None, model) }.is_ok(), std::marker::PhantomData)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this thread's CoInitializeEx above succeeded.
            unsafe { ::windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

pub fn open_url(url: &str) {
    let _ = no_console(Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]))
        .spawn();
}

/// `path` with Windows' own separators: File Explorer reads `C:/a/b.txt` as
/// no path at all and opens its usual folder (Documents) instead.
fn windows_path(path: &str) -> String {
    path.replace('/', "\\")
}

/// File Explorer on a folder. Quoted raw, as open_file: unquoted, a comma in
/// its path is read as Explorer's separator and opens another place.
pub fn reveal_folder(path: &str) {
    if path.contains('"') {
        return;
    }
    let path = windows_path(path);
    let path = path.as_str();
    // No separator before the closing quote, but a drive's own (`C:\`).
    let path = if path.len() > 3 { path.trim_end_matches(['\\', '/']) } else { path };
    let _ = Command::new("explorer").raw_arg(format!("\"{path}\"")).spawn();
}

/// A file opened by its type, in the app registered for it (ShellExecute's
/// "open"). A type no app is registered for gets Windows' Open with window:
/// handed to File Explorer instead, such a file (a `.jsonl`) opened a folder
/// that had nothing to do with it.
pub fn open_file(path: &str) {
    if path.contains('"') {
        return;
    }
    let path = windows_path(path);
    let file: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: both strings end with a zero and outlive the call.
    let code = unsafe {
        ::windows::Win32::UI::Shell::ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    // Above 32 is success; anything else (no app for the type) asks which app.
    if code.0 as isize <= 32 {
        open_with(&path);
    }
}

/// Windows' "Open with" window for a file: the user picks the app. Quoted
/// raw, as open_file.
pub fn open_with(path: &str) {
    if path.contains('"') {
        return;
    }
    let path = windows_path(path);
    let _ = Command::new("rundll32.exe").raw_arg(format!("shell32.dll,OpenAs_RunDLL \"{path}\"")).spawn();
}

/// File Explorer on the folder that holds `path`, with the file selected.
/// `/select,` must reach Explorer with the path quoted right after it, as one
/// piece: written raw (a Windows path cannot hold a quote).
pub fn reveal_file(path: &str) {
    if path.contains('"') {
        return;
    }
    let path = windows_path(path);
    let _ = Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn();
}

/// Our own `where`: walks %PATH% against %PATHEXT%, no shell involved.
/// Rust quotes arguments correctly for `.cmd`/`.bat` targets since 1.77, so
/// spawning `code.cmd` directly is safe.
pub fn find_on_path(stem: &str) -> Option<PathBuf> {
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let dirs = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&dirs) {
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            let candidate = dir.join(format!("{stem}{}", ext.to_lowercase()));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Where the Codex CLI may be, best first: %PATH% (codex.exe or npm's
/// codex.cmd), then npm's global folder and the Volta / Bun / pnpm ones.
/// Rust quotes the one fixed argument safely for a `.cmd` (see find_on_path).
pub fn codex_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = find_on_path("codex").into_iter().collect();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(appdata) = var("APPDATA") {
        out.push(appdata.join("npm").join("codex.cmd"));
    }
    if let Some(local) = var("LOCALAPPDATA") {
        out.push(local.join("Volta").join("bin").join("codex.exe"));
        out.push(local.join("pnpm").join("codex.cmd"));
    }
    if let Some(home) = var("USERPROFILE") {
        out.push(home.join(".bun").join("bin").join("codex.exe"));
        out.push(home.join(".local").join("bin").join("codex.exe"));
    }
    out.retain(|p| p.is_file());
    out
}

/// Where GitHub Copilot CLI (`copilot`) may be, best first: %PATH%, then
/// npm's global `copilot.cmd` and WinGet's link. Only fixed arguments and the
/// model and effort Lumo checked go on its command line (acp_chat.rs).
pub fn copilot_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = find_on_path("copilot").into_iter().collect();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(appdata) = var("APPDATA") {
        out.push(appdata.join("npm").join("copilot.cmd"));
    }
    if let Some(local) = var("LOCALAPPDATA") {
        out.push(local.join("Microsoft").join("WinGet").join("Links").join("copilot.exe"));
        out.push(local.join("pnpm").join("copilot.cmd"));
    }
    out.retain(|p| p.is_file());
    out
}

/// Where Cursor's CLI (`cursor-agent`, also installed as `agent`) may be, best
/// first: `cursor-agent` on %PATH%, then the install script's
/// `%LOCALAPPDATA%\cursor-agent` and `~\.local\bin`. A bare `agent` on %PATH%
/// counts only in a folder of Cursor's, the name being too common.
pub fn cursor_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = find_on_path("cursor-agent").into_iter().collect();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(local) = var("LOCALAPPDATA") {
        let dir = local.join("cursor-agent");
        out.push(dir.join("cursor-agent.cmd"));
        out.push(dir.join("cursor-agent.exe"));
        out.push(dir.join("agent.cmd"));
        out.push(dir.join("agent.exe"));
    }
    if let Some(home) = var("USERPROFILE") {
        out.push(home.join(".local").join("bin").join("cursor-agent.exe"));
        out.push(home.join(".local").join("bin").join("cursor-agent.cmd"));
    }
    out.extend(find_on_path("agent").filter(|p| p.to_string_lossy().to_lowercase().contains("cursor")));
    out.retain(|p| p.is_file());
    out
}

/// Where the Claude Code CLI may be, best first: %PATH%, the native installer's
/// `~\.local\bin\claude.exe`, then npm's global `claude.cmd`. The prompt goes
/// on stdin (claude_code.rs), never as an argument a `.cmd` would interpret.
pub fn claude_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = find_on_path("claude").into_iter().collect();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(home) = var("USERPROFILE") {
        out.push(home.join(".local").join("bin").join("claude.exe"));
    }
    if let Some(appdata) = var("APPDATA") {
        out.push(appdata.join("npm").join("claude.cmd"));
    }
    out.retain(|p| p.is_file());
    out
}

/// Where the Antigravity CLI (`agy`) may be, best first: %PATH%, then the
/// install script's `%LOCALAPPDATA%\agy\bin`. The prompt goes on stdin
/// (antigravity_cli.rs), never as an argument.
pub fn agy_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = find_on_path("agy").into_iter().collect();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(local) = var("LOCALAPPDATA") {
        out.push(local.join("agy").join("bin").join("agy.exe"));
    }
    if let Some(home) = var("USERPROFILE") {
        out.push(home.join(".local").join("bin").join("agy.exe"));
    }
    out.retain(|p| p.is_file());
    out
}

// ── Who we are ────────────────────────────────────────────────────────────────
//
// Named pipes share one machine-wide namespace, so the SID in the name is what
// keeps two accounts on the same machine from ever meeting on `lumo-*`.
// lumo-hook computes the same string (hook/src/win.rs) and additionally checks
// that the process serving the pipe really is us.

/// The SID of the account this process runs as, as `S-1-5-21-…`.
pub fn current_user_sid() -> Option<String> {
    unsafe { token_sid(GetCurrentProcess()) }
}

/// The SID of the account the process on the other end of a relay connection
/// runs as. None when it cannot be read: an elevated relay's token is closed
/// to a Lumo that is not, and the pipe's own access list already keeps every
/// other account out (relay_pipe_attributes).
pub fn pipe_client_sid(handle: RawHandle) -> Option<String> {
    use ::windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let pid = pipe_client_pid(handle)?;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let sid = token_sid(process);
        let _ = CloseHandle(process);
        sid
    }
}

/// The relay pipe's security: only this account (and the system) may open it,
/// where the default would let every account on the machine read it. Made
/// once and kept for the life of the app; its address, for
/// `ServerOptions::create_with_security_attributes_raw`. None if it cannot be
/// made: the pipe then has the default, and the SID in its name and the
/// relay's own check of the server still stand.
pub fn relay_pipe_attributes() -> Option<usize> {
    use std::sync::OnceLock;
    use ::windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use ::windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    static ATTRIBUTES: OnceLock<Option<usize>> = OnceLock::new();
    *ATTRIBUTES.get_or_init(|| {
        let sid = current_user_sid()?;
        // Protected (no inherited entries), full access for us and for the system.
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)").encode_utf16().chain([0]).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut descriptor, None).ok()?;
        }
        // Never freed: every pipe instance Lumo makes uses it.
        let attributes = Box::leak(Box::new(SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        }));
        Some(attributes as *mut SECURITY_ATTRIBUTES as usize)
    })
}

/// The job the processes Lumo must not outlive go in (unsloth_studio.rs): Windows
/// ends everything in it when its last handle closes, which is when Lumo's
/// process ends, a crash or the Task Manager included. Made once; its handle
/// is kept for the life of the app and never closed by hand.
fn lumo_job() -> Option<HANDLE> {
    use std::sync::OnceLock;
    use ::windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let raw = (*JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set.is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job.0 as usize)
    }))?;
    Some(HANDLE(raw as *mut std::ffi::c_void))
}

/// Puts `child` (and what it starts from now on) in Lumo's job: it ends with
/// Lumo. False when Windows refused, and the child then runs as before.
pub fn end_with_lumo(child: &std::process::Child) -> bool {
    use std::os::windows::io::AsRawHandle;
    use ::windows::Win32::System::JobObjects::AssignProcessToJobObject;
    let Some(job) = lumo_job() else { return false };
    unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_ok() }
}

/// Takes Windows' power throttling (EcoQoS) off `root` and every process under
/// it. Windows throttles a program started without a console as background work:
/// its threads go to the efficiency cores at a low clock, and Mantissa's engine, whose
/// processor computes the experts the card lacks, then decodes at a third of its
/// speed (12 tok/s instead of 40 on a Core Ultra 9 285H). The number of processes
/// changed.
pub fn full_speed_tree(root: u32) -> usize {
    use ::windows::Win32::System::Threading::{
        OpenProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_SET_INFORMATION,
    };
    let table = process_table();
    let mut tree = vec![root];
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        let children: Vec<u32> = table.iter().filter(|(pid, p)| p.parent == parent && !tree.contains(*pid)).map(|(pid, _)| *pid).collect();
        tree.extend(children);
        i += 1;
    }
    // Throttling's control taken, its state off: Windows runs the process at full speed.
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let mut changed = 0;
    for pid in tree {
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) else { continue };
            if SetProcessInformation(
                process,
                ProcessPowerThrottling,
                &state as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
            .is_ok()
            {
                changed += 1;
            }
            let _ = CloseHandle(process);
        }
    }
    changed
}

/// Lumo quits and leaves what is in its job running ("Stop after: Never"):
/// the job no longer ends it when Lumo's handle closes.
pub fn let_job_outlive_lumo() {
    use ::windows::Win32::System::JobObjects::{
        JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    let Some(job) = lumo_job() else { return };
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    unsafe {
        let _ = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
    }
}

/// The SHA-256 of `bytes`, in lower-case hex, from Windows' own cryptography.
pub fn sha256_hex(bytes: &[u8]) -> Option<String> {
    use ::windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out).ok().ok()? };
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// The user SID behind a process handle. `process` is borrowed, never closed.
unsafe fn token_sid(process: HANDLE) -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;

        // First call sizes the buffer, second fills it.
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        // u64s: TOKEN_USER holds pointers and must be 8-byte aligned.
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }

        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let sid = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0 as *mut _)));
        sid
    }
}

// ── Installation ──────────────────────────────────────────────────────────────

/// True when Windows Installer has a product installed with this upgrade code
/// ("{…}"): Lumo installed from its .msi (updater.rs).
pub fn msi_installed(upgrade_code: &str) -> bool {
    let code: Vec<u16> = upgrade_code.encode_utf16().chain(std::iter::once(0)).collect();
    // A product code: a GUID in braces, 38 characters and the null.
    let mut product = [0u16; 39];
    unsafe { MsiEnumRelatedProductsW(PCWSTR(code.as_ptr()), None, 0, PWSTR(product.as_mut_ptr())) == 0 }
}

/// The folder a program's installer put it in, as Windows' "Installed apps"
/// has it: the `InstallLocation` of its uninstall key (`key`, an Inno Setup
/// one is "{AppId}_is1"), the user's own first (a per-user install), then
/// the computer's. None when it isn't installed, or its folder is gone.
pub fn installed_at(key: &str) -> Option<PathBuf> {
    use ::windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let path = wide(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{key}"));
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for value in ["InstallLocation", "Inno Setup: App Path"] {
            let name = wide(value);
            let mut buffer = vec![0u16; 1024];
            let mut size = (buffer.len() * 2) as u32;
            // SAFETY: NUL-terminated strings and a buffer whose size in bytes is passed, all outliving the call.
            let read = unsafe {
                RegGetValueW(hive, PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
            };
            if read.is_err() {
                continue;
            }
            let len = (size as usize / 2).min(buffer.len());
            let text = String::from_utf16_lossy(&buffer[..len]);
            // (Inno Setup writes InstallLocation with a backslash at the end)
            let text = text.trim_end_matches('\0').trim().trim_end_matches(['\\', '/']);
            let dir = PathBuf::from(text);
            if !text.is_empty() && dir.is_dir() {
                return Some(dir);
            }
        }
    }
    None
}

// ── Cursor ────────────────────────────────────────────────────────────────────

/// The power source (energy.rs): whether the computer runs on its battery,
/// and whether Windows' energy saver (battery saver before Windows 11) is on,
/// which it can be on mains power too. Unknown reads as mains power, saver off.
pub fn power_status() -> (bool, bool) {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return (false, false);
    }
    (status.ACLineStatus == 0, status.SystemStatusFlag == 1)
}

/// The session is locked (or its secure desktop is up, as for a UAC prompt):
/// the input desktop is not the user's "Default" one, or cannot even be
/// opened. Nothing on screen is seen then (island.rs stops drawing).
pub fn screen_locked() -> bool {
    let Ok(desk) = (unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) }) else {
        return true;
    };
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    let read = unsafe {
        GetUserObjectInformationW(
            HANDLE(desk.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            (name.len() * 2) as u32,
            Some(&mut needed),
        )
    };
    let _ = unsafe { CloseDesktop(desk) };
    if read.is_err() {
        return false;
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    !String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case("Default")
}

/// Cursor position in physical screen pixels.
pub fn cursor_physical() -> Option<(f64, f64)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok()? };
    Some((p.x as f64, p.y as f64))
}

/// True while the primary mouse button is held — the only signal we get that a
/// drag might be in flight before it reaches the window. GetAsyncKeyState reads
/// the physical button, so a left-handed mouse (buttons swapped) asks the right.
pub fn left_button_down() -> bool {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let button = if swapped { VK_RBUTTON } else { VK_LBUTTON };
    unsafe { (GetAsyncKeyState(button.0 as i32) as u16 & 0x8000) != 0 }
}

/// The thread of the window under a point (physical pixels), read as a press
/// starts. The island is click-through there (WS_EX_TRANSPARENT), so
/// WindowFromPoint finds the window the press was meant for. 0 for none.
pub fn thread_under(x: f64, y: f64) -> u32 {
    let hwnd = unsafe { WindowFromPoint(POINT { x: x as i32, y: y as i32 }) };
    if hwnd.0.is_null() {
        return 0;
    }
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

/// Whether a press held in that thread may be carrying a file (island.rs
/// `came_near`): the thread holds the mouse capture, as an OLE drag does for
/// its whole length, and is not moving or sizing a window. A press with no
/// capture gets its release only from the window under the cursor, so the
/// island must not be that window (audit 33); a window being moved is never a
/// file.
pub fn may_carry_file(thread: u32) -> bool {
    if thread == 0 {
        return false;
    }
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    if unsafe { GetGUIThreadInfo(thread, &mut info) }.is_err() {
        return false;
    }
    !info.hwndCapture.0.is_null() && info.flags.0 & GUI_INMOVESIZE.0 == 0
}

/// Whether Windows is moving or sizing a window right now: the window in the
/// foreground is in its move or size loop (`GUI_INMOVESIZE`), from a press on
/// its title bar or an edge, or from its system menu's Move or Size. A cursor
/// carried over the island that way is the window's, not a hover (island.rs
/// CursorPayload::window_moving). A file being dragged is not a window being
/// moved, so a drop still finds the island.
pub fn window_moving() -> bool {
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // Thread 0: the foreground thread, the one a move or size loop runs in.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
        return false;
    }
    info.flags.0 & GUI_INMOVESIZE.0 != 0
}

/// Waits for the display's next frame (DwmFlush), so a window moved once per
/// wait moves on every frame, by even steps. Moved on a clock of its own (8 ms
/// sleeps), it drifted against the display's: two moves in one frame, none in
/// the next, and the island went by jerks. Never shorter than MIN_FRAME, as
/// DWM may answer at once when it has nothing to draw; a plain 8 ms sleep
/// where DWM says no.
pub fn wait_for_frame() {
    let started = std::time::Instant::now();
    if unsafe { ::windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() {
        std::thread::sleep(std::time::Duration::from_millis(8));
        return;
    }
    let spent = started.elapsed();
    if spent < MIN_FRAME {
        std::thread::sleep(MIN_FRAME - spent);
    }
}

/// The shortest wait between two frames: a 240 Hz display's.
const MIN_FRAME: std::time::Duration = std::time::Duration::from_millis(4);

// ── Island window ─────────────────────────────────────────────────────────────

fn hwnd_of(win: &WebviewWindow) -> Option<HWND> {
    let raw = win.hwnd().ok()?.0 as isize;
    if raw == 0 {
        return None;
    }
    Some(HWND(raw as *mut _))
}

/// Keeps the settings window from showing the "no drop" cursor.
///
/// wry installs its drop target by walking the webview's child windows **once**,
/// when the webview is created. WebView2 creates `Chrome_RenderWidgetHostHWND`
/// later and registers its own target on it; being the innermost window, that one
/// wins, and since the page has no HTML5 drop handler it refuses everything.
/// Revoking it makes OLE fall through to wry's target. The island is the other
/// way round: it takes drops through WebView2's own target (see webview_drop.rs),
/// so its windows are left alone.
///
/// Cheap and idempotent, so it is simply re-run whenever a drag might be starting.
pub fn unblock_webview_drops(app: &AppHandle) {
    let Some(win) = app.get_webview_window("settings") else { return };
    let Some(hwnd) = hwnd_of(&win) else { return };
    unsafe {
        let _ = EnumChildWindows(Some(hwnd), Some(revoke_render_widget), LPARAM(0));
    }
}

unsafe extern "system" fn revoke_render_widget(hwnd: HWND, _: LPARAM) -> BOOL {
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut name) };
    if len > 0 {
        let class = String::from_utf16_lossy(&name[..len as usize]);
        if class == "Chrome_RenderWidgetHostHWND" {
            let _ = unsafe { RevokeDragDrop(hwnd) };
        }
    }
    true.into()
}

/// WS_EX_NOACTIVATE keeps clicks from stealing focus; WS_EX_TOOLWINDOW keeps the
/// island out of Alt-Tab.
pub fn make_non_activating(win: &WebviewWindow) {
    let Some(hwnd) = hwnd_of(win) else { return };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = ex | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
    }
}

/// Temporarily allow activation so a text field inside the island can be typed in.
pub fn set_activating(win: &WebviewWindow, activating: bool) {
    let Some(hwnd) = hwnd_of(win) else { return };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = if activating {
            ex & !(WS_EX_NOACTIVATE.0 as isize)
        } else {
            ex | WS_EX_NOACTIVATE.0 as isize
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
    }
}

/// Puts the window back on top of every other always-on-top window.
///
/// `set_always_on_top(true)` is not enough to stay there: tao only calls
/// SetWindowPos when the flag changes, so asking again does nothing, and every
/// other topmost window (the taskbar, another app's overlay or player) that
/// comes to the front is put above ours.
///
/// Not while a screen capture is open (`capturing`): its overlay stays above
/// the island, so the island can be captured where it is.
pub fn raise_topmost(win: &WebviewWindow) {
    if capturing() {
        return;
    }
    let Some(hwnd) = hwnd_of(win) else { return };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Moves and sizes the window in one change (x, y, width, height, physical
/// pixels), where set_size then set_position show it for a moment at its new
/// size in its old place.
pub fn set_frame(win: &WebviewWindow, (x, y, w, h): (i32, i32, u32, u32)) {
    let Some(hwnd) = hwnd_of(win) else {
        let _ = win.set_size(tauri::PhysicalSize::new(w, h));
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        return;
    };
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w as i32, h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

static FOREGROUND_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// The overlay of a screen capture tool (Win+Shift+S, ShareX…) that came to
/// the front last, or 0.
static CAPTURE_WINDOW: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn foreground_changed(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(tool) = unsafe { capture_overlay(hwnd) } {
        // Climbing above it would cover the capture's toolbar and take the
        // mouse from its selection: the island stays under it, dimmed with
        // the rest of the screen, and can be captured where it is.
        if CAPTURE_WINDOW.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize {
            crate::log::line(format!("screen capture open ({tool}): the island stays under it"));
        }
        // Not climbing is not enough: an island that climbed a moment before
        // (the tool's own window came first, or that event came late) goes
        // under it now, and under the tool's other windows on top as well
        // (`capture_floor`: the overlay of each display, not only this one's).
        if let Some(app) = FOREGROUND_APP.get() {
            crate::island::stay_under(app, capture_floor(hwnd.0 as isize));
        }
        return;
    }
    CAPTURE_WINDOW.store(0, Ordering::Relaxed);
    if let Some(app) = FOREGROUND_APP.get() {
        crate::island::keep_on_top(app);
    }
}

/// The capture tool's name, when `hwnd` is the always-on-top window of one.
/// Its other windows (ShareX's or Snipping Tool's own window, an editor) are
/// ordinary ones the island is above anyway. Of a tool other than Windows'
/// own, an always-on-top window counts only while the tool covers a whole
/// display with one (its overlay, or the toolbar over it): an image it pinned
/// to the screen is no capture (`island::capture_is_any_window`).
unsafe fn capture_overlay(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() || !unsafe { is_topmost(hwnd) } {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let name = crate::screen::exe_name(pid);
    if !crate::island::is_capture_tool(&name) {
        return None;
    }
    if crate::island::capture_is_any_window(&name) || unsafe { covers_a_display(hwnd) } || covers_with_another(pid) {
        return Some(name);
    }
    None
}

unsafe fn is_topmost(hwnd: HWND) -> bool {
    (unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32) & WS_EX_TOPMOST.0 != 0
}

/// `hwnd` is on screen, always on top, and covers the whole display it is on.
unsafe fn covers_a_display(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || !is_topmost(hwnd) || is_cloaked(hwnd) {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        crate::island::covers_display((rect.left, rect.top, rect.right, rect.bottom), (m.left, m.top, m.right, m.bottom))
    }
}

/// A window hidden by the system (another virtual desktop, a suspended app):
/// visible to IsWindowVisible, never on screen.
unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let ok = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, std::mem::size_of::<u32>() as u32)
    };
    ok.is_ok() && cloaked != 0
}

/// Another window of process `pid` covers a whole display: a capture's
/// toolbar is in front, its overlay under it.
fn covers_with_another(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == search.pid && unsafe { covers_a_display(hwnd) } {
            search.found = true;
            return false.into();
        }
        true.into()
    }
    let mut search = Search { pid, found: false };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut search as *mut _ as isize));
    }
    search.found
}

/// A screen capture is open over the island: its overlay is in front, or it
/// is above the island without being in front (`overlay_above_island`: the
/// Windows 11 Snipping Tool's can show over everything without taking the
/// front, so no foreground event ever says it came). Asked each time rather
/// than remembered, so a capture that ended without another app coming to the
/// front (Lumo's own Settings did) never leaves it set; and an overlay the
/// tool only hid is no capture either.
pub fn capturing() -> bool {
    capture_window().is_some()
}

/// The capture's window `capturing` found: the overlay in front, or the one
/// above the island.
pub fn capture_window() -> Option<isize> {
    let overlay = CAPTURE_WINDOW.load(Ordering::Relaxed);
    if overlay != 0
        && unsafe { GetForegroundWindow() }.0 as isize == overlay
        && unsafe { IsWindowVisible(HWND(overlay as *mut _)) }.as_bool()
    {
        return Some(overlay);
    }
    overlay_above_island()
}

/// The always-on-top windows, front to back (they all come before the
/// others in the windows' order): a few dozen at most, most of them hidden.
/// Whether one covers a whole display is asked of process `pid`'s alone.
fn topmost_band(pid_of_capture: u32) -> Vec<crate::island::TopWindow> {
    use ::windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GW_HWNDNEXT};
    let mut band = Vec::new();
    let mut next = unsafe { GetTopWindow(None) };
    while let Ok(hwnd) = next {
        if hwnd.0.is_null() || band.len() >= 256 || !unsafe { is_topmost(hwnd) } {
            break;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let on_screen = unsafe { IsWindowVisible(hwnd).as_bool() && !is_cloaked(hwnd) };
        band.push(crate::island::TopWindow {
            hwnd: hwnd.0 as isize,
            pid,
            on_screen,
            whole_display: on_screen && pid == pid_of_capture && unsafe { covers_a_display(hwnd) },
        });
        next = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
    }
    band
}

/// The window the island goes right under while `overlay`'s capture is open:
/// the lowest of the capture's windows on top (`island::capture_floor`).
fn capture_floor(overlay: isize) -> isize {
    let pid = pid_of(overlay);
    floor_in(&topmost_band(pid), overlay, pid)
}

fn floor_in(band: &[crate::island::TopWindow], overlay: isize, pid: u32) -> isize {
    if pid == 0 {
        return overlay;
    }
    let any = crate::island::capture_is_any_window(&exe_name_cached(pid));
    crate::island::capture_floor(band, overlay, any)
}

fn pid_of(hwnd: isize) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid
}

/// While `overlay`'s capture is open: the window the island must go right
/// under, when it is above one of the capture's windows (a display's overlay
/// that is not in front, a toolbar's overlay), or None when it is under all of
/// them already. Asked by the cursor poll during a capture, so an island put
/// in between by an event, or left there by a late one, never stays there.
pub fn under_capture(overlay: isize) -> Option<isize> {
    let island = island_hwnd()?.0 as isize;
    let pid = pid_of(overlay);
    let band = topmost_band(pid);
    let floor = floor_in(&band, overlay, pid);
    let at = |hwnd: isize| band.iter().position(|w| w.hwnd == hwnd);
    match (at(island), at(floor)) {
        (Some(i), Some(f)) if i < f => {
            if UNDER_LOGGED.swap(floor, Ordering::Relaxed) != floor {
                crate::log::line("screen capture: the island was above one of its windows, it goes under them all");
            }
            Some(floor)
        }
        _ => None,
    }
}

/// The last window `under_capture` put the island under, written in the log once.
static UNDER_LOGGED: AtomicIsize = AtomicIsize::new(0);

/// The island's own window, from the app the foreground watch was given.
fn island_hwnd() -> Option<HWND> {
    let app = FOREGROUND_APP.get()?;
    hwnd_of(&crate::island::window(app)?)
}

/// Program names by process, for the windows above the island: asked of the
/// cursor poll many times a second, read from the process once.
static EXE_NAMES: std::sync::Mutex<Option<HashMap<u32, String>>> = std::sync::Mutex::new(None);

fn exe_name_cached(pid: u32) -> String {
    let mut names = EXE_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let map = names.get_or_insert_with(HashMap::new);
    if let Some(name) = map.get(&pid) {
        return name.clone();
    }
    // Process ids come back once their process ended: a few dozen at most.
    if map.len() >= 64 {
        map.clear();
    }
    let name = crate::screen::exe_name(pid);
    map.insert(pid, name.clone());
    name
}

/// The last overlay found above the island without being in front, and the
/// full-screen programs on top of the island already written in the log.
static ABOVE_LOGGED: AtomicIsize = AtomicIsize::new(0);
static OVER_LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A capture tool's overlay above the island in the windows' order, in front
/// or not. Only the always-on-top windows above the island are looked at:
/// none, most of the time (the island is the top one), a handful at most.
/// A full-screen window on top of the island from a program that is no known
/// capture tool is written in the log once, to tell which one a capture that
/// Lumo did not recognise came from.
fn overlay_above_island() -> Option<isize> {
    let island = island_hwnd()?;
    let own = std::process::id();
    let mut hwnd = island;
    for _ in 0..64 {
        hwnd = match unsafe { GetWindow(hwnd, GW_HWNDPREV) } {
            Ok(h) if !h.0.is_null() => h,
            _ => break,
        };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || !is_topmost(hwnd) || is_cloaked(hwnd) {
                continue;
            }
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == own {
            continue;
        }
        let name = exe_name_cached(pid);
        let known = crate::island::is_capture_tool(&name);
        let whole = unsafe { covers_a_display(hwnd) };
        if known && (whole || crate::island::capture_is_any_window(&name)) {
            if ABOVE_LOGGED.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize {
                crate::log::line(format!("screen capture over the island, not in front ({name}): the island stays under it"));
            }
            return Some(hwnd.0 as isize);
        }
        if whole && !known {
            let mut seen = OVER_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
            if !seen.contains(&name) && seen.len() < 32 {
                crate::log::line(format!("a full-screen window on top of the island, not a known capture tool: {name}"));
                seen.push(name);
            }
        }
    }
    None
}

/// Puts the window right under `overlay` (a screen capture's, `capturing`),
/// still always on top, without activating it.
pub fn place_under(win: &WebviewWindow, overlay: isize) {
    let Some(hwnd) = hwnd_of(win) else { return };
    if overlay == 0 || hwnd.0 as isize == overlay {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND(overlay as *mut _)),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Calls `island::keep_on_top` each time a window of another app comes to the
/// front. An event from the system, not a timer: nothing runs in between.
/// Called once, on the main thread, whose message loop delivers the events.
pub fn watch_foreground(app: &AppHandle) {
    if FOREGROUND_APP.set(app.clone()).is_err() {
        return;
    }
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
    }
}

// ── Session windows ("Open terminal") ─────────────────────────────────────────
//
// See session_window.rs: the relay's ancestors lead to the terminal or editor
// window a Claude Code session runs in.

/// The process on the other end of a relay connection.
pub fn pipe_client_pid(handle: RawHandle) -> Option<u32> {
    let mut pid = 0u32;
    unsafe { GetNamedPipeClientProcessId(HANDLE(handle), &mut pid).ok()? };
    (pid != 0).then_some(pid)
}

/// Every process, by ID: its parent and its executable's name.
fn process_table() -> HashMap<u32, Proc> {
    let mut out = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            out.insert(
                entry.th32ProcessID,
                Proc {
                    parent: entry.th32ParentProcessID,
                    exe: String::from_utf16_lossy(&entry.szExeFile[..len]),
                },
            );
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// The battery and the mains, for listening (listen.rs): the battery's percent
/// (None: no battery, or unknown), and whether the PC is plugged in.
pub struct Power {
    pub percent: Option<u32>,
    pub plugged: bool,
}

pub fn power() -> Option<Power> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128: no battery; 255: unknown.
    let percent = (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent as u32);
    Some(Power { percent, plugged: s.ACLineStatus != 0 })
}

/// The removable drives there now ("E:"): USB sticks, card readers.
pub fn removable_drives() -> Vec<String> {
    use ::windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_REMOVABLE: u32 = 2;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:", (b'A' + i as u8) as char))
        .filter(|drive| {
            let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain(Some(0)).collect();
            unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOVABLE }
        })
        .collect()
}

/// How long since the user last typed or moved the mouse, in ms.
pub fn idle_ms() -> u64 {
    use ::windows::Win32::System::SystemInformation::GetTickCount;
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0;
    }
    unsafe { GetTickCount() }.wrapping_sub(info.dwTime) as u64
}

/// This PC's addresses on the home network, the likeliest first: the Wi-Fi's
/// and the cable's, those with a router behind them (a virtual machine's or a
/// VPN's network has none, or is not one a phone at home is on).
pub fn home_addresses() -> Vec<std::net::Ipv4Addr> {
    use ::windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
    };
    use ::windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use ::windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 32 * 1024u32;
    let mut buffer: Vec<u64> = Vec::new();
    let mut read = u32::MAX;
    // It says how much room it needs when this was not enough.
    for _ in 0..3 {
        // u64s: the structures in it want 8-byte alignment.
        buffer = vec![0u64; size as usize / 8 + 1];
        // SAFETY: a buffer of at least `size` bytes, aligned, that outlives every pointer read from it below.
        read = unsafe { GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(buffer.as_mut_ptr().cast()), &mut size) };
        if read != ::windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
    }
    if read != 0 {
        return Vec::new();
    }
    let mut found: Vec<(bool, u32, std::net::Ipv4Addr)> = Vec::new();
    let mut next: *const IP_ADAPTER_ADDRESSES_LH = buffer.as_ptr().cast();
    // SAFETY: the list Windows wrote in `buffer`, each pointer in it null or into that buffer.
    while let Some(adapter) = unsafe { next.as_ref() } {
        next = adapter.Next;
        let usual = adapter.IfType == IF_TYPE_ETHERNET_CSMACD || adapter.IfType == IF_TYPE_IEEE80211;
        if !usual || adapter.OperStatus != IfOperStatusUp || adapter.FirstGatewayAddress.is_null() {
            continue;
        }
        let about = unsafe { adapter.Description.to_string() }.unwrap_or_default().to_lowercase();
        let tunnel = ["tap-", "vpn", "wireguard", "tunnel", "zerotier", "hamachi", "radmin"].iter().any(|w| about.contains(w));
        let mut address = adapter.FirstUnicastAddress;
        while let Some(a) = unsafe { address.as_ref() } {
            address = a.Next;
            let Some(ip) = (unsafe { a.Address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() }).filter(|ip| ip.sin_family == AF_INET) else { continue };
            // SAFETY: an IPv4 address reads as its four bytes in every view of the union.
            let ip = std::net::Ipv4Addr::from(unsafe { ip.sin_addr.S_un.S_addr }.to_ne_bytes());
            if ip.is_private() {
                found.push((tunnel, adapter.Ipv4Metric, ip));
            }
        }
    }
    found.sort();
    found.dedup_by_key(|f| f.2);
    found.into_iter().map(|(_, _, ip)| ip).collect()
}

/// The user's first name, as their Windows account has it; None when it has
/// only the account's name.
pub fn first_name() -> Option<String> {
    use ::windows::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetUserGetInfo, USER_INFO_10};
    let user: Vec<u16> = std::env::var("USERNAME").ok()?.encode_utf16().chain(Some(0)).collect();
    let mut buffer: *mut u8 = std::ptr::null_mut();
    // SAFETY: a NUL-terminated name; Windows allocates the answer, freed below.
    let name = unsafe {
        if NetUserGetInfo(None, PCWSTR(user.as_ptr()), 10, &mut buffer) != 0 || buffer.is_null() {
            return None;
        }
        let name = (*buffer.cast::<USER_INFO_10>()).usri10_full_name.to_string().unwrap_or_default();
        NetApiBufferFree(Some(buffer.cast()));
        name
    };
    name.split_whitespace().next().map(str::to_string)
}

/// Keeps this PC from going to sleep by itself, or lets it again: the screen
/// still goes off. Windows shows why in `powercfg /requests`.
pub fn keep_awake(on: bool) {
    use ::windows::Win32::System::Power::{PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest};
    use ::windows::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};
    // DIAGNOSTIC_REASON_VERSION: the only version there is.
    const VERSION: u32 = 0;
    static REQUEST: std::sync::Mutex<Option<isize>> = std::sync::Mutex::new(None);
    let mut request = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    if on == request.is_some() {
        return;
    }
    // SAFETY: the reason outlives the call that copies it; the handle is one this function made.
    unsafe {
        if let Some(handle) = request.take() {
            let handle = HANDLE(handle as *mut _);
            let _ = PowerClearRequest(handle, PowerRequestSystemRequired);
            let _ = CloseHandle(handle);
            return;
        }
        let mut reason: Vec<u16> = "Lumo can be used from other devices".encode_utf16().chain(Some(0)).collect();
        let context = REASON_CONTEXT {
            Version: VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: ::windows::core::PWSTR(reason.as_mut_ptr()) },
        };
        let Ok(handle) = PowerCreateRequest(&context) else { return };
        if PowerSetRequest(handle, PowerRequestSystemRequired).is_ok() {
            *request = Some(handle.0 as isize);
        } else {
            let _ = CloseHandle(handle);
        }
    }
}

/// The executables running now, by name in lower case ("node.exe"), for listening (listen_local.rs).
pub fn process_names() -> std::collections::HashSet<String> {
    process_table().into_values().map(|p| p.exe.to_lowercase()).collect()
}

/// The ancestors of a process, nearest first, below the desktop shell.
pub fn process_ancestors(pid: u32) -> Vec<u32> {
    session_window::ancestors(&process_table(), pid)
}

/// Visible top-level windows that are nobody's dialog and have a title:
/// (handle, process ID, title).
fn top_windows() -> Vec<(isize, u32, String)> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<(isize, u32, String)>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
                return true.into();
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
            let mut text = [0u16; 512];
            let len = GetWindowTextW(hwnd, &mut text);
            if len > 0 {
                list.push((hwnd.0 as isize, pid, String::from_utf16_lossy(&text[..len as usize])));
            }
        }
        true.into()
    }
    let mut list: Vec<(isize, u32, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// The first of `pids` that owns a window.
pub fn first_with_window(pids: &[u32]) -> Option<u32> {
    let windows = top_windows();
    pids.iter().copied().find(|pid| windows.iter().any(|(_, owner, _)| owner == pid))
}

fn bring_forward(raw: isize) -> bool {
    let hwnd = HWND(raw as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // Allowed: the click on the island that asked for this was the last input.
        SetForegroundWindow(hwnd).as_bool()
    }
}

/// Brings `pid`'s window forward — the one titled after `folder` if there are several.
pub fn focus_process_window(pid: u32, folder: &str) -> bool {
    let candidates: Vec<(isize, String)> = top_windows()
        .into_iter()
        .filter(|(_, owner, _)| *owner == pid)
        .map(|(hwnd, _, title)| (hwnd, title))
        .collect();
    session_window::pick_window(&candidates, folder).is_some_and(|hwnd| bring_forward(*hwnd))
}

/// Brings forward the window of a running app, by executable name.
fn focus_app(exe: &str) -> bool {
    let pids: Vec<u32> = process_table()
        .into_iter()
        .filter(|(_, p)| p.exe.eq_ignore_ascii_case(exe))
        .map(|(pid, _)| pid)
        .collect();
    top_windows()
        .into_iter()
        .find(|(_, owner, _)| pids.contains(owner))
        .is_some_and(|(hwnd, _, _)| bring_forward(hwnd))
}

/// The Claude desktop app: brought forward when it runs (Claude Code's own
/// `claude.exe` has no window of its own, so it is never the one picked),
/// started from where its installer puts it otherwise.
pub fn open_claude_desktop() -> bool {
    if focus_app("claude.exe") {
        return true;
    }
    let Some(base) = std::env::var_os("LOCALAPPDATA") else { return false };
    let exe = PathBuf::from(base).join("AnthropicClaude").join("claude.exe");
    exe.is_file() && Command::new(exe).spawn().is_ok()
}

// ── Global shortcuts ──────────────────────────────────────────────────────────

/// The character Ctrl+Alt(+Shift)+`vk` types on one of the installed keyboard
/// layouts, if any. Windows reads Ctrl+Alt as AltGr, so registering such a
/// combination as a global shortcut would stop the user typing that character
/// (AltGr+E is € on most European layouts, AltGr+A is ą in Polish).
pub fn ctrl_alt_types(vk: u16, shift: bool) -> Option<String> {
    let mut layouts = [HKL::default(); 32];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts[..])) };
    let count = usize::try_from(count).unwrap_or(0).min(layouts.len());

    let mut state = [0u8; 256];
    state[VK_CONTROL.0 as usize] = 0x80;
    state[VK_MENU.0 as usize] = 0x80;
    if shift {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    for &layout in &layouts[..count] {
        let scan = unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC, Some(layout)) };
        let mut buf = [0u16; 8];
        // Flag 0x4: leave the keyboard state alone, so a dead key met here
        // doesn't change what the user types next (Windows 10 1607 and later).
        let n = unsafe { ToUnicodeEx(u32::from(vk), scan, &state, &mut buf, 0x4, Some(layout)) };
        let typed = match n {
            // A dead key (´ ^ ¨…) is still something the user types with it.
            n if n < 0 => String::from_utf16_lossy(&buf[..1]),
            0 => continue,
            n => String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]),
        };
        if typed.chars().any(|c| !c.is_control()) {
            return Some(typed);
        }
    }
    None
}


// ── Chat backups (backup.rs) ──────────────────────────────────────────────────

fn wide_path(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// NTFS compresses the folder: what is written in it from then on is
/// compressed, and read back as it was. Nothing when it already is, or the
/// drive can't (FAT, exFAT, a network share that refuses).
pub fn compress_folder(dir: &std::path::Path) {
    use std::os::windows::fs::MetadataExt;
    use ::windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use ::windows::Win32::System::Ioctl::FSCTL_SET_COMPRESSION;
    use ::windows::Win32::System::IO::DeviceIoControl;
    const FILE_ATTRIBUTE_COMPRESSED: u32 = 0x800;
    const COMPRESSION_FORMAT_DEFAULT: u16 = 1;
    if std::fs::metadata(dir).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_COMPRESSED != 0) {
        return;
    }
    let wide = wide_path(dir);
    unsafe {
        let Ok(handle) = CreateFileW(
            PCWSTR(wide.as_ptr()),
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) else {
            return;
        };
        let format = COMPRESSION_FORMAT_DEFAULT;
        let mut returned = 0u32;
        let _ = DeviceIoControl(
            handle,
            FSCTL_SET_COMPRESSION,
            Some(&format as *const u16 as *const core::ffi::c_void),
            2,
            None,
            0,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
    }
}

/// The file or folder goes to the Recycle Bin, where the user can put it
/// back; never deleted for good by this. Err when Windows did not move it.
pub fn to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    use ::windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };
    if !path.exists() {
        return Ok(());
    }
    // A full path, ended by two nulls (a list of one); no \\?\ prefix, which it refuses.
    let full = std::path::absolute(path).map_err(|e| e.to_string())?;
    let shown = full.to_string_lossy();
    let plain = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
    let from: Vec<u16> = plain.encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("error {code:#x}"));
    }
    if op.fAnyOperationsAborted.as_bool() || path.exists() {
        return Err("not moved".into());
    }
    Ok(())
}

/// Watches `dir` and what is in it, at any depth, until it can't: `changed`
/// hears the first part of each path that changed under it (a file come,
/// gone, renamed or written), or None when too much changed at once to say.
/// Blocks in the system between changes (no CPU): run it on a thread of its own.
pub fn watch_folder(dir: &std::path::Path, mut changed: impl FnMut(Option<String>)) -> Result<(), String> {
    use ::windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let wide = wide_path(dir);
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(|e| e.to_string())?;
    // Aligned on 4 bytes, as the system writes its records.
    let mut buffer = vec![0u32; 16 * 1024];
    let result = loop {
        let mut got = 0u32;
        let read = unsafe {
            ReadDirectoryChangesW(
                handle,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 4) as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE,
                Some(&mut got),
                None,
                None,
            )
        };
        if let Err(e) = read {
            break Err(e.to_string());
        }
        if got == 0 {
            changed(None);
            continue;
        }
        let base = buffer.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            if offset + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() > got as usize {
                break;
            }
            let info = unsafe { &*base.add(offset).cast::<FILE_NOTIFY_INFORMATION>() };
            let chars = (info.FileNameLength / 2) as usize;
            let name = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), chars) };
            let name = String::from_utf16_lossy(name);
            if let Some(first) = name.split('\\').next().filter(|f| !f.is_empty()) {
                changed(Some(first.to_string()));
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    result
}

/// What the files take on the disk that nothing else takes: compressed as
/// they are, and none of a file that has another name too (a hard link, the
/// chat's own file), which costs nothing more.
pub fn disk_usage(files: &[std::path::PathBuf]) -> u64 {
    use std::os::windows::io::AsRawHandle;
    use ::windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut total = 0u64;
    for path in files {
        if let Ok(file) = std::fs::File::open(path) {
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.is_ok() && info.nNumberOfLinks > 1 {
                continue;
            }
        }
        let wide = wide_path(path);
        let mut high = 0u32;
        let low = unsafe { GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high)) };
        if low == u32::MAX {
            total += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        } else {
            total += (u64::from(high) << 32) | u64::from(low);
        }
    }
    total
}
