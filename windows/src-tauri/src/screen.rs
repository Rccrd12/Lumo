// What is on the user's screen, for the chat — only when they ask for it.
//
// The screen button in the chat offers "Open windows" and one entry per
// display. Nothing here runs until the user clicks one of them: there is no
// background capture, no timer, nothing kept in memory. The window list is
// titles and app names only (what each window shows is share.rs's, once the
// user picks it). A screenshot is one PNG per display, downscaled
// so its long edge is at most 1568 px (what Claude reads at full detail),
// written to the same inbox as dropped files (files.rs) so Claude Code can
// read it from its path; the island shows it first, and Cancel deletes it.
//
// EnumWindows for the list, GDI for the capture, WIC for the PNG, all through
// the `windows` crate.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::i18n::t;
use crate::platform::LocalTime;

/// A screenshot's long edge, at most: Claude's own limit before it downscales.
pub const MAX_EDGE: u32 = 1568;
/// The list is for context, not an inventory.
const MAX_WINDOWS: usize = 60;
const MAX_TITLE_CHARS: usize = 160;

/// One open window, as the chat shows it and the model reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    /// The window's handle, for picking it (share.rs); 0 when not known.
    #[serde(default)]
    pub id: i64,
    pub title: String,
    pub app: String,
    /// The window the user was in (the one in front, Lumo aside).
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub minimized: bool,
}

/// One display the user can capture. `index` is its place in the menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// A screenshot just written to the inbox, with a data URL for the preview.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    /// The display it shows, from 0, in menu order.
    pub display: usize,
    pub name: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub preview: String,
}

/// A screenshot the user kept, as the chat sends it back with a question.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotRef {
    pub name: String,
    pub path: String,
}

/// Text the user selected in another app and shared with the shortcut (selection.rs).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionRef {
    pub text: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
}

/// What the user added from the screen button or the shortcuts, sent once
/// with the next question.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenContext {
    #[serde(default)]
    pub windows: Vec<WindowInfo>,
    #[serde(default)]
    pub shots: Vec<ShotRef>,
    #[serde(default)]
    pub selection: Option<SelectionRef>,
    /// More text the user selected and shared before asking, after `selection`.
    #[serde(default)]
    pub selections: Vec<SelectionRef>,
    /// More files the user added (dropped, pasted, picked) after the first
    /// one, which goes as the chat's file context. In the inbox only.
    #[serde(default)]
    pub files: Vec<ShotRef>,
    /// The folder open in File Explorer, with what is in it (explorer.rs).
    #[serde(default)]
    pub folder: Option<crate::explorer::ExplorerFolder>,
    /// More folders open in File Explorer, shared at once with `folder` or alone.
    #[serde(default)]
    pub folders: Vec<crate::explorer::ExplorerFolder>,
    /// Windows the user picked, with what each one shows (share.rs).
    #[serde(default)]
    pub shared_windows: Vec<crate::share::SharedWindow>,
    /// Browser tabs the user picked, with their pages' text (share.rs).
    #[serde(default)]
    pub tabs: Vec<crate::share::BrowserTab>,
    /// The documents the windows show (desk.rs). Only Rust fills it: what a
    /// page sends here is never read.
    #[serde(skip_deserializing)]
    pub documents: Vec<crate::desk::OpenDocument>,
}

impl ScreenContext {
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
            && self.shots.is_empty()
            && self.selection.as_ref().is_none_or(|s| s.text.trim().is_empty())
            && self.selections.iter().all(|s| s.text.trim().is_empty())
            && self.files.is_empty()
            && self.folder.is_none()
            && self.folders.is_empty()
            && self.shared_windows.is_empty()
            && self.tabs.is_empty()
            && self.documents.is_empty()
    }
}

// ── Pure parts ────────────────────────────────────────────────────────────────

/// The size a `width` × `height` capture is saved at: the same, or scaled
/// down so the long edge is `max`, keeping the aspect ratio.
pub fn fit(width: u32, height: u32, max: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max || long == 0 {
        return (width, height);
    }
    let scale = |v: u32| (((v as u64 * max as u64) + long as u64 / 2) / long as u64).max(1) as u32;
    if width >= height {
        (max, scale(height))
    } else {
        (scale(width), max)
    }
}

/// The inbox file name of a screenshot of display `index` (from 0), taken at `at`.
pub fn shot_file_name(at: &LocalTime, index: usize) -> String {
    format!(
        "screenshot-{:04}-{:02}-{:02}-{:02}{:02}{:02}-screen{}.png",
        at.year,
        at.month,
        at.day,
        at.hour,
        at.minute,
        at.second,
        index + 1
    )
}

/// An executable's name without its folder or `.exe`: "Code", "chrome".
pub fn app_name(exe_path: &str) -> String {
    let file = exe_path.rsplit(['\\', '/']).next().unwrap_or(exe_path);
    match file.len().checked_sub(4) {
        Some(cut) if file.is_char_boundary(cut) && file[cut..].eq_ignore_ascii_case(".exe") => file[..cut].to_string(),
        _ => file.to_string(),
    }
}

/// A title cut to a sensible length, on one line.
pub fn clip_title(title: &str) -> String {
    let one_line: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let trimmed = one_line.trim();
    if trimmed.chars().count() <= MAX_TITLE_CHARS {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(MAX_TITLE_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// Marks the window the user was in: the foreground one when it is in the
/// list, else the first (front-most) one — Lumo's own island, which the
/// click just went to, is never listed.
pub fn mark_active(list: &mut [WindowInfo], foreground: Option<usize>) {
    for w in list.iter_mut() {
        w.active = false;
    }
    let pick = foreground.filter(|i| *i < list.len()).or(if list.is_empty() { None } else { Some(0) });
    if let Some(i) = pick {
        list[i].active = true;
    }
}

/// The window list as the model reads it, front to back.
pub fn windows_text(list: &[WindowInfo]) -> String {
    let mut out = String::from("Windows open on the user's computer, front to back (titles and app names only, shared by the user just now):\n");
    for w in list.iter().take(MAX_WINDOWS) {
        let title = clip_title(&w.title);
        let app = clip_title(&w.app);
        out.push_str("- ");
        out.push_str(&title);
        if !app.is_empty() {
            out.push_str(&format!(" — {app}"));
        }
        if w.active {
            out.push_str(" (active)");
        }
        if w.minimized {
            out.push_str(" (minimized)");
        }
        out.push('\n');
    }
    out
}

/// What the screen context adds before the question. `with_paths`: the model
/// reads the screenshots from the inbox (Claude Code); otherwise the images
/// travel with the message and only their names are said.
pub fn context_text(screen: &ScreenContext, with_paths: bool) -> String {
    let mut out = String::new();
    let selected = screen.selection.iter().chain(screen.selections.iter());
    for (sel, text) in selected.filter_map(|s| crate::selection::tidy(&s.text).map(|t| (s, t))) {
        let app = clip_title(&sel.app);
        let title = clip_title(&sel.title);
        let place = match (app.is_empty(), title.is_empty()) {
            (false, false) => format!(" in {app} (\"{title}\")"),
            (false, true) => format!(" in {app}"),
            (true, false) => format!(" in \"{title}\""),
            (true, true) => String::new(),
        };
        out.push_str(&format!(
            "The user selected this text{place} and shared it just now:\n<selected_text>\n{text}\n</selected_text>\n\n"
        ));
    }
    if !screen.files.is_empty() {
        if with_paths {
            out.push_str("The user added more files to the chat. Read them from these paths:\n");
            for f in &screen.files {
                out.push_str(&format!("- {}: {}\n", clip_title(&f.name), f.path));
            }
        } else {
            let names: Vec<String> = screen.files.iter().map(|f| clip_title(&f.name)).collect();
            out.push_str(&format!("The user added more files to the chat (attached: {}).\n", names.join(", ")));
        }
        out.push('\n');
    }
    if !screen.shots.is_empty() {
        if with_paths {
            out.push_str("The user shared screenshots of their screen, taken just now at their request. Read them from these paths:\n");
            for s in &screen.shots {
                out.push_str(&format!("- {}: {}\n", clip_title(&s.name), s.path));
            }
        } else {
            let names: Vec<String> = screen.shots.iter().map(|s| clip_title(&s.name)).collect();
            out.push_str(&format!(
                "The user shared screenshots of their screen, taken just now at their request (attached: {}).\n",
                names.join(", ")
            ));
        }
        out.push('\n');
    }
    if !screen.windows.is_empty() {
        out.push_str(&windows_text(&screen.windows));
        out.push('\n');
    }
    if !screen.shared_windows.is_empty() {
        out.push_str(&crate::share::windows_text(&screen.shared_windows, with_paths));
        out.push('\n');
    }
    if !screen.tabs.is_empty() {
        out.push_str(&crate::share::tabs_text(&screen.tabs));
        out.push('\n');
    }
    for folder in screen.folder.iter().chain(screen.folders.iter()) {
        out.push_str(&crate::explorer::context_text(folder, with_paths));
        out.push('\n');
    }
    if !screen.documents.is_empty() {
        out.push_str(&crate::desk::documents_text(&screen.documents, with_paths));
        out.push('\n');
    }
    out
}

/// The inbox file name of a screenshot of one window, taken at `at`.
pub fn window_shot_file_name(at: &LocalTime) -> String {
    format!(
        "window-{:04}-{:02}-{:02}-{:02}{:02}{:02}.png",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    )
}

/// The menu order of displays given as (x, y, primary): the primary display
/// first, then the others left to right, top to bottom.
pub fn display_order(rects: &[(i32, i32, bool)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by_key(|&i| {
        let (x, y, primary) = rects[i];
        (!primary, x, y)
    });
    order
}

// ── Screenshots Lumo wrote ──────────────────────────────────────────────────

/// Screenshots taken this session: only these can be deleted from the page.
static TAKEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn remember(path: &Path) {
    let mut list = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    list.push(path.to_path_buf());
    let excess = list.len().saturating_sub(64);
    list.drain(..excess);
}

/// Cancel in the preview, or a screenshot removed before it was sent: deletes
/// the file. Anything that is not one of this session's screenshots is left alone.
pub fn discard(paths: &[String]) {
    let mut list = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    for p in paths {
        let path = PathBuf::from(p);
        if let Some(i) = list.iter().position(|taken| *taken == path) {
            let _ = std::fs::remove_file(&path);
            list.remove(i);
        }
    }
}

fn preview_url(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", crate::claude::base64_for(&bytes)))
}

/// A screenshot just written, remembered (so it can be deleted) and with its preview.
fn shot_of(display: usize, path: PathBuf, width: u32, height: u32) -> Result<Shot, String> {
    remember(&path);
    let preview = match preview_url(&path) {
        Ok(url) => url,
        Err(e) => {
            discard(&[path.to_string_lossy().to_string()]);
            return Err(e);
        }
    };
    Ok(Shot {
        display,
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        path: path.to_string_lossy().to_string(),
        width,
        height,
        preview,
    })
}

/// A pixel's brightness, 0–255, as the eye weighs red, green and blue.
pub fn gray(r: u8, g: u8, b: u8) -> u8 {
    ((299 * r as u32 + 587 * g as u32 + 114 * b as u32) / 1000) as u8
}

// ── Platform ──────────────────────────────────────────────────────────────────

/// An app's executable name from its process id ("chrome", "WINWORD").
pub use imp::exe_name;

/// The displays, in menu order. Asked when the menu opens; captures nothing.
pub fn displays() -> Result<Vec<Display>, String> {
    imp::displays()
}

/// `capture` with the island kept out of the picture (Windows 10 2004 and
/// later: content protection, which Lumo never uses otherwise). Blocking.
pub fn capture_unseen<R: tauri::Runtime>(app: &tauri::AppHandle<R>, index: Option<usize>) -> Result<Vec<Shot>, String> {
    unseen(app, |hidden| capture(index, hidden))
}

/// Runs `f` with Lumo's window (the island) kept out of screenshots; `f`
/// hears whether it was, to give the compositor a moment.
pub fn unseen<R: tauri::Runtime, T>(app: &tauri::AppHandle<R>, f: impl FnOnce(bool) -> T) -> T {
    kept_out(app, &[crate::island::WINDOW_LABEL], f)
}

/// `unseen` for what Claude sees while it uses the computer (computer.rs):
/// Settings, when it is open, is left out too, as it is out of what Claude
/// may click (computer.rs not_on_lumo).
pub fn unseen_by_claude<R: tauri::Runtime, T>(app: &tauri::AppHandle<R>, f: impl FnOnce(bool) -> T) -> T {
    kept_out(app, &[crate::island::WINDOW_LABEL, crate::confirmed::SETTINGS_WINDOW], f)
}

fn kept_out<R: tauri::Runtime, T>(app: &tauri::AppHandle<R>, labels: &[&str], f: impl FnOnce(bool) -> T) -> T {
    use tauri::Manager;
    let windows: Vec<_> = labels
        .iter()
        .filter_map(|label| app.get_webview_window(label))
        .filter(|w| w.set_content_protected(true).is_ok())
        .collect();
    let out = f(!windows.is_empty());
    for w in &windows {
        let _ = w.set_content_protected(false);
    }
    out
}

/// Every display's rectangle in physical pixels (left, top, right, bottom), in menu order.
pub fn monitor_rects() -> Vec<(i32, i32, i32, i32)> {
    imp::monitor_rects()
}

/// The part `rect` of the desktop (physical pixels) as a `w` × `h` PNG, in
/// memory. `settle`: Lumo's windows were just kept out of the picture. Blocking.
pub fn grab_png(rect: (i32, i32, i32, i32), w: u32, h: u32, settle: bool) -> Result<Vec<u8>, String> {
    imp::grab_png(rect, w, h, settle)
}

/// The part `rect` of the desktop as `w` × `h` BGR pixels, three bytes each,
/// row after row, not yet a picture: what computer.rs compares with the last
/// one it sent and encodes with `encode_jpeg`. `settle` as for `grab_png`. Blocking.
pub fn grab_bgr(rect: (i32, i32, i32, i32), w: u32, h: u32, settle: bool) -> Result<Vec<u8>, String> {
    imp::grab_bgr(rect, w, h, settle)
}

/// `w` × `h` BGR pixels (`grab_bgr`) as a JPEG of `quality` (0 to 1): a
/// screenshot several times lighter than its PNG for a model to read. Blocking.
pub fn encode_jpeg(w: u32, h: u32, bgr: &[u8], quality: f32) -> Result<Vec<u8>, String> {
    imp::encode_jpeg(w, h, bgr, quality)
}

/// The part `rect` of the desktop as a small `w` × `h` gray picture, one
/// byte a pixel: what computer.rs compares to see the screen stop changing.
/// Lumo's windows are not kept out here: the caller does it. Blocking.
pub fn grab_gray(rect: (i32, i32, i32, i32), w: u32, h: u32) -> Result<Vec<u8>, String> {
    imp::grab_gray(rect, w, h)
}

/// The display the cursor is on, in menu order: what "Ask about my screen" captures.
pub fn display_under_cursor() -> Option<usize> {
    imp::display_under_cursor()
}

/// The visible top-level windows, front to back, Lumo's own aside.
pub fn windows() -> Result<Vec<WindowInfo>, String> {
    imp::windows()
}

/// Captures display `index`, or every display when `None`, into the inbox.
/// `settle`: the island was just asked to keep out of the picture (lib.rs);
/// give the compositor a frame or two to drop it first.
pub fn capture(index: Option<usize>, settle: bool) -> Result<Vec<Shot>, String> {
    let shots = imp::capture(index, settle)?;
    let mut out = Vec::new();
    for (display, path, width, height) in shots {
        out.push(shot_of(display, path, width, height)?);
    }
    Ok(out)
}

/// One window, as it is drawn even behind others (not minimized), into the
/// inbox. Blocking.
pub fn capture_window(id: i64) -> Result<Shot, String> {
    let (path, width, height) = imp::capture_window(id)?;
    shot_of(0, path, width, height)
}

mod imp {
    use super::*;

    use std::collections::HashMap;
    use std::os::windows::ffi::OsStrExt;
    use std::time::Duration;

    use ::windows::core::{BOOL, GUID, PCWSTR, PWSTR};
    use ::windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HGLOBAL, HWND, LPARAM, RECT};
    use ::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use ::windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use ::windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
        GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, HMONITOR, MONITORINFO, SRCCOPY,
    };
    use ::windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
        IWICImagingFactory, WICBitmapEncoderNoCache,
    };
    use ::windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, PROPBAG2};
    use ::windows::Win32::System::Variant::VARIANT;
    use ::windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IStream, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STREAM_SEEK_END, STREAM_SEEK_SET,
    };
    use ::windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, MONITORINFOF_PRIMARY,
        PW_RENDERFULLCONTENT, WS_EX_TOOLWINDOW,
    };

    // ── Displays ──────────────────────────────────────────────────────────────

    /// Every monitor's rectangle in physical pixels, in menu order.
    fn monitors() -> Vec<(RECT, bool)> {
        unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
            let list = unsafe { &mut *(data.0 as *mut Vec<(RECT, bool)>) };
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                list.push((info.rcMonitor, info.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
            true.into()
        }
        let mut found: Vec<(RECT, bool)> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut _ as isize));
        }
        let keys: Vec<(i32, i32, bool)> = found.iter().map(|(r, p)| (r.left, r.top, *p)).collect();
        display_order(&keys).into_iter().map(|i| found[i]).collect()
    }

    pub fn monitor_rects() -> Vec<(i32, i32, i32, i32)> {
        monitors().into_iter().map(|(r, _)| (r.left, r.top, r.right, r.bottom)).collect()
    }

    pub fn grab_png(rect: (i32, i32, i32, i32), w: u32, h: u32, settle: bool) -> Result<Vec<u8>, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let r = RECT { left: rect.0, top: rect.1, right: rect.2, bottom: rect.3 };
        if w == 0 || h == 0 || r.right <= r.left || r.bottom <= r.top {
            return Err(t("That screen isn't connected anymore."));
        }
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if settle {
            std::thread::sleep(Duration::from_millis(150));
        }
        let result = (|| {
            let pixels = grab(r, w, h)?;
            // WIC writes to a file: a private one, read back and deleted at once.
            let dir = crate::settings::local_dir();
            crate::platform::ensure_private_dir(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("computer-{}-{}.png", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let written = write_image(&path, w, h, &pixels, None).map_err(|e| e.message());
            let bytes = written.and_then(|_| std::fs::read(&path).map_err(|e| e.to_string()));
            let _ = std::fs::remove_file(&path);
            bytes
        })();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        result.map_err(|e| crate::i18n::tf("Couldn't take the screenshot: {error}", &[("error", &e)]))
    }

    pub fn grab_bgr(rect: (i32, i32, i32, i32), w: u32, h: u32, settle: bool) -> Result<Vec<u8>, String> {
        let r = RECT { left: rect.0, top: rect.1, right: rect.2, bottom: rect.3 };
        if w == 0 || h == 0 || r.right <= r.left || r.bottom <= r.top {
            return Err(t("That screen isn't connected anymore."));
        }
        if settle {
            std::thread::sleep(Duration::from_millis(150));
        }
        grab(r, w, h).map_err(|e| crate::i18n::tf("Couldn't take the screenshot: {error}", &[("error", &e)]))
    }

    pub fn encode_jpeg(w: u32, h: u32, bgr: &[u8], quality: f32) -> Result<Vec<u8>, String> {
        if w == 0 || h == 0 || bgr.len() != w as usize * h as usize * 3 {
            return Err("The picture has no pixels".into());
        }
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let result = (|| unsafe {
            // In memory: many a second go to a device that watches (computer_live.rs).
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            write_picture(&factory, &stream, w, h, bgr, Some(quality))?;
            let mut size = 0u64;
            stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0u8; size as usize];
            let mut read = 0u32;
            stream.Read(bytes.as_mut_ptr() as *mut _, bytes.len() as u32, Some(&mut read)).ok()?;
            bytes.truncate(read as usize);
            Ok(bytes)
        })();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        result.map_err(|e: ::windows::core::Error| crate::i18n::tf("Couldn't take the screenshot: {error}", &[("error", &e.message())]))
    }

    pub fn grab_gray(rect: (i32, i32, i32, i32), w: u32, h: u32) -> Result<Vec<u8>, String> {
        let r = RECT { left: rect.0, top: rect.1, right: rect.2, bottom: rect.3 };
        if w == 0 || h == 0 || r.right <= r.left || r.bottom <= r.top {
            return Err(t("That screen isn't connected anymore."));
        }
        Ok(grab(r, w, h)?.as_chunks::<3>().0.iter().map(|p| gray(p[2], p[1], p[0])).collect())
    }

    pub fn displays() -> Result<Vec<Display>, String> {
        Ok(monitors()
            .into_iter()
            .enumerate()
            .map(|(index, (r, primary))| Display {
                index,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
                primary,
            })
            .collect())
    }

    pub fn display_under_cursor() -> Option<usize> {
        let (x, y) = crate::platform::cursor_physical()?;
        let (x, y) = (x as i32, y as i32);
        monitors().iter().position(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    }

    // ── Windows ───────────────────────────────────────────────────────────────

    struct Found {
        hwnd: isize,
        pid: u32,
        title: String,
        minimized: bool,
    }

    /// Classes of the desktop and the taskbar: always there, never what the user means.
    const SHELL_CLASSES: &[&str] = &["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

    fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked = 0u32;
        let ok = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, std::mem::size_of::<u32>() as u32)
        };
        ok.is_ok() && cloaked != 0
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }

    pub fn exe_name(pid: u32) -> String {
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(process);
            if ok.is_err() {
                return String::new();
            }
            app_name(&String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    pub fn windows() -> Result<Vec<WindowInfo>, String> {
        unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let list = unsafe { &mut *(lparam.0 as *mut Vec<Found>) };
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
                    return true.into();
                }
                if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 || is_cloaked(hwnd) {
                    return true.into();
                }
                let mut text = [0u16; 512];
                let len = GetWindowTextW(hwnd, &mut text);
                if len <= 0 || SHELL_CLASSES.contains(&class_name(hwnd).as_str()) {
                    return true.into();
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
                list.push(Found {
                    hwnd: hwnd.0 as isize,
                    pid,
                    title: String::from_utf16_lossy(&text[..len as usize]),
                    minimized: IsIconic(hwnd).as_bool(),
                });
            }
            true.into()
        }

        let mut found: Vec<Found> = Vec::new();
        unsafe {
            EnumWindows(Some(collect), LPARAM(&mut found as *mut _ as isize))
                .map_err(|e| crate::i18n::tf("Couldn't list the windows: {error}", &[("error", &e.message())]))?;
        }
        let own = std::process::id();
        found.retain(|w| w.pid != own && !w.title.trim().is_empty());
        found.truncate(MAX_WINDOWS);

        let foreground = unsafe { GetForegroundWindow() }.0 as isize;
        let mut names: HashMap<u32, String> = HashMap::new();
        let mut list: Vec<WindowInfo> = found
            .iter()
            .map(|w| WindowInfo {
                id: w.hwnd as i64,
                title: clip_title(&w.title),
                app: names.entry(w.pid).or_insert_with(|| exe_name(w.pid)).clone(),
                active: false,
                minimized: w.minimized,
            })
            .collect();
        mark_active(&mut list, found.iter().position(|w| w.hwnd == foreground));
        Ok(list)
    }

    // ── Capture ───────────────────────────────────────────────────────────────

    /// Copies `r` of the desktop into a `w` × `h` bitmap (scaled with GDI's
    /// halftone filter when smaller) and returns it as tightly packed BGR rows.
    fn grab(r: RECT, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let (src_w, src_h) = (r.right - r.left, r.bottom - r.top);
        let (dst_w, dst_h) = (w as i32, h as i32);
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("GetDC failed".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, dst_w, dst_h);
            if mem.is_invalid() || bitmap.is_invalid() {
                if !bitmap.is_invalid() {
                    let _ = DeleteObject(bitmap.into());
                }
                if !mem.is_invalid() {
                    let _ = DeleteDC(mem);
                }
                ReleaseDC(None, screen);
                return Err("Out of graphics memory".into());
            }
            let old = SelectObject(mem, bitmap.into());
            let copied = if (src_w, src_h) == (dst_w, dst_h) {
                BitBlt(mem, 0, 0, dst_w, dst_h, Some(screen), r.left, r.top, SRCCOPY).is_ok()
            } else {
                SetStretchBltMode(mem, HALFTONE);
                let _ = SetBrushOrgEx(mem, 0, 0, None);
                StretchBlt(mem, 0, 0, dst_w, dst_h, Some(screen), r.left, r.top, src_w, src_h, SRCCOPY).as_bool()
            };
            // GetDIBits wants the bitmap out of any device context.
            SelectObject(mem, old);

            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dst_w,
                    biHeight: -dst_h, // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; w as usize * h as usize * 4];
            let lines = if copied {
                GetDIBits(mem, bitmap, 0, h, Some(bgra.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS)
            } else {
                0
            };
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            if !copied || lines != dst_h {
                return Err("The screen could not be copied".into());
            }
            Ok(bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect())
        }
    }

    /// Window `hwnd` drawn by itself (PrintWindow, which also draws what other
    /// windows cover), its visible frame only, scaled to `w` × `h` as BGR rows.
    fn grab_window(hwnd: HWND, frame: RECT, outer: RECT, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let (outer_w, outer_h) = (outer.right - outer.left, outer.bottom - outer.top);
        let (src_x, src_y) = (frame.left - outer.left, frame.top - outer.top);
        let (src_w, src_h) = (frame.right - frame.left, frame.bottom - frame.top);
        let (dst_w, dst_h) = (w as i32, h as i32);
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("GetDC failed".into());
            }
            let whole_dc = CreateCompatibleDC(Some(screen));
            let whole = CreateCompatibleBitmap(screen, outer_w, outer_h);
            let mem = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, dst_w, dst_h);
            let release = || {
                if !bitmap.is_invalid() {
                    let _ = DeleteObject(bitmap.into());
                }
                if !whole.is_invalid() {
                    let _ = DeleteObject(whole.into());
                }
                if !mem.is_invalid() {
                    let _ = DeleteDC(mem);
                }
                if !whole_dc.is_invalid() {
                    let _ = DeleteDC(whole_dc);
                }
                ReleaseDC(None, screen);
            };
            if whole_dc.is_invalid() || whole.is_invalid() || mem.is_invalid() || bitmap.is_invalid() {
                release();
                return Err("Out of graphics memory".into());
            }
            let old_whole = SelectObject(whole_dc, whole.into());
            let printed = PrintWindow(hwnd, whole_dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
            let old = SelectObject(mem, bitmap.into());
            SetStretchBltMode(mem, HALFTONE);
            let _ = SetBrushOrgEx(mem, 0, 0, None);
            let copied =
                printed && StretchBlt(mem, 0, 0, dst_w, dst_h, Some(whole_dc), src_x, src_y, src_w, src_h, SRCCOPY).as_bool();
            SelectObject(mem, old);
            SelectObject(whole_dc, old_whole);

            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dst_w,
                    biHeight: -dst_h, // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; w as usize * h as usize * 4];
            let lines = if copied {
                GetDIBits(mem, bitmap, 0, h, Some(bgra.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS)
            } else {
                0
            };
            release();
            if !copied || lines != dst_h {
                return Err("The window could not be copied".into());
            }
            Ok(bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect())
        }
    }

    pub fn capture_window(id: i64) -> Result<(PathBuf, u32, u32), String> {
        let hwnd = HWND(id as isize as *mut _);
        let gone = || t("That window isn't open anymore.");
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return Err(gone());
            }
            if IsIconic(hwnd).as_bool() {
                return Err(t("That window is minimized."));
            }
        }
        let mut outer = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut outer) }.map_err(|_| gone())?;
        // Without the invisible borders Windows 10 and 11 draw around it.
        let mut frame = RECT::default();
        let framed = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32)
        };
        let inside = frame.left >= outer.left && frame.top >= outer.top && frame.right <= outer.right && frame.bottom <= outer.bottom;
        if framed.is_err() || !inside || frame.right <= frame.left || frame.bottom <= frame.top {
            frame = outer;
        }
        let (src_w, src_h) = ((frame.right - frame.left).max(0) as u32, (frame.bottom - frame.top).max(0) as u32);
        if src_w == 0 || src_h == 0 {
            return Err(gone());
        }
        let (w, h) = fit(src_w, src_h, MAX_EDGE);
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let result = (|| {
            let pixels = grab_window(hwnd, frame, outer, w, h)?;
            let path = crate::files::new_inbox_file(&window_shot_file_name(&crate::platform::local_time()))?;
            if let Err(e) = write_png(&path, w, h, &pixels) {
                let _ = std::fs::remove_file(&path);
                return Err(e.message());
            }
            Ok((path, w, h))
        })();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        result.map_err(|e| crate::i18n::tf("Couldn't take the screenshot: {error}", &[("error", &e)]))
    }

    /// Writes 24-bit BGR rows as a PNG with the Windows Imaging Component.
    fn write_png(path: &std::path::Path, w: u32, h: u32, bgr: &[u8]) -> ::windows::core::Result<()> {
        write_image(path, w, h, bgr, None)
    }

    /// BGR rows as a PNG, or as a JPEG of `jpeg` quality (0 to 1).
    fn write_image(path: &std::path::Path, w: u32, h: u32, bgr: &[u8], jpeg: Option<f32>) -> ::windows::core::Result<()> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)?;
            write_picture(&factory, &stream, w, h, bgr, jpeg)
        }
    }

    /// `write_image`, to any stream.
    unsafe fn write_picture(factory: &IWICImagingFactory, stream: &IStream, w: u32, h: u32, bgr: &[u8], jpeg: Option<f32>) -> ::windows::core::Result<()> {
        unsafe {
            let container = if jpeg.is_some() { GUID_ContainerFormatJpeg } else { GUID_ContainerFormatPng };
            let encoder = factory.CreateEncoder(&container, std::ptr::null())?;
            encoder.Initialize(stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut options = None;
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or_else(::windows::core::Error::empty)?;
            if let (Some(quality), Some(bag)) = (jpeg, options.as_ref()) {
                // WIC's own default is 0.9; a lower one is ignored when refused.
                let mut name: Vec<u16> = "ImageQuality".encode_utf16().chain(std::iter::once(0)).collect();
                let option = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
                let value = VARIANT::from(quality.clamp(0.0, 1.0));
                let _ = bag.Write(1, &option, &value);
            }
            frame.Initialize(options.as_ref())?;
            frame.SetSize(w, h)?;
            let mut format: GUID = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            if format != GUID_WICPixelFormat24bppBGR {
                return Err(::windows::core::Error::empty());
            }
            frame.WritePixels(h, w * 3, bgr)?;
            frame.Commit()?;
            encoder.Commit()?;
        }
        Ok(())
    }

    fn save(index: usize, r: RECT) -> Result<(usize, PathBuf, u32, u32), String> {
        let (src_w, src_h) = ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32);
        if src_w == 0 || src_h == 0 {
            return Err(t("That screen isn't connected anymore."));
        }
        let (w, h) = fit(src_w, src_h, MAX_EDGE);
        let pixels = grab(r, w, h)?;
        let path = crate::files::new_inbox_file(&shot_file_name(&crate::platform::local_time(), index))?;
        if let Err(e) = write_png(&path, w, h, &pixels) {
            let _ = std::fs::remove_file(&path);
            return Err(e.message());
        }
        Ok((index, path, w, h))
    }

    pub fn capture(index: Option<usize>, settle: bool) -> Result<Vec<(usize, PathBuf, u32, u32)>, String> {
        let all = monitors();
        let wanted: Vec<(usize, RECT)> = match index {
            Some(i) => vec![(i, all.get(i).map(|m| m.0).ok_or_else(|| t("That screen isn't connected anymore."))?)],
            None => all.iter().enumerate().map(|(i, m)| (i, m.0)).collect(),
        };
        // COM for WIC on this worker thread; S_FALSE (already on) is fine too.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if settle {
            std::thread::sleep(Duration::from_millis(150));
        }
        let result = (|| {
            let mut out = Vec::new();
            for (i, r) in wanted {
                match save(i, r) {
                    Ok(shot) => out.push(shot),
                    Err(e) => {
                        for (_, path, _, _) in &out {
                            let _ = std::fs::remove_file(path);
                        }
                        return Err(e);
                    }
                }
            }
            Ok(out)
        })();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        result.map_err(|e| crate::i18n::tf("Couldn't take the screenshot: {error}", &[("error", &e)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(title: &str, app: &str) -> WindowInfo {
        WindowInfo { id: 0, title: title.into(), app: app.into(), active: false, minimized: false }
    }

    #[test]
    fn a_jpeg_is_made_in_memory_whole_and_of_its_size() {
        let bgr: Vec<u8> = (0..64 * 40).flat_map(|i| [(i % 64 * 4) as u8, 90, 200]).collect();
        let jpeg = encode_jpeg(64, 40, &bgr, 0.6).expect("the encoder of Windows");
        assert!(jpeg.starts_with(&[0xFF, 0xD8]) && jpeg.ends_with(&[0xFF, 0xD9]));
        // Its frame header: the marker, its length, 8 bits a colour, then height and width.
        let at = jpeg.windows(2).position(|m| m == [0xFF, 0xC0]).expect("a baseline JPEG");
        assert_eq!(jpeg[at + 4..at + 9], [8, 0, 40, 0, 64]);
        assert!(encode_jpeg(64, 40, &bgr[1..], 0.6).is_err());
    }

    #[test]
    fn a_capture_is_scaled_down_to_a_long_edge_of_1568_keeping_its_shape() {
        assert_eq!(fit(1280, 720, MAX_EDGE), (1280, 720), "small enough already");
        assert_eq!(fit(1568, 1000, MAX_EDGE), (1568, 1000));
        assert_eq!(fit(3840, 2160, MAX_EDGE), (1568, 882));
        assert_eq!(fit(2560, 1440, MAX_EDGE), (1568, 882));
        assert_eq!(fit(1920, 1080, MAX_EDGE), (1568, 882));
        assert_eq!(fit(1440, 2560, MAX_EDGE), (882, 1568), "portrait display");
        assert_eq!(fit(5120, 1440, MAX_EDGE), (1568, 441), "ultrawide");
        assert_eq!(fit(100_000, 10, MAX_EDGE), (1568, 1), "never zero");
        assert_eq!(fit(0, 0, MAX_EDGE), (0, 0));
    }

    #[test]
    fn screenshots_are_named_by_time_and_screen() {
        let at = LocalTime { year: 2026, month: 10, day: 8, hour: 9, minute: 5, second: 3 };
        assert_eq!(shot_file_name(&at, 0), "screenshot-2026-10-08-090503-screen1.png");
        assert_eq!(shot_file_name(&at, 1), "screenshot-2026-10-08-090503-screen2.png");
    }

    #[test]
    fn app_names_and_titles_are_tidied() {
        assert_eq!(app_name("C:\\Program Files\\Microsoft VS Code\\Code.exe"), "Code");
        assert_eq!(app_name("C:\\Windows\\explorer.EXE"), "explorer");
        assert_eq!(app_name("/usr/bin/firefox"), "firefox");
        assert_eq!(app_name("é.exe"), "é");
        assert_eq!(app_name(""), "");
        assert_eq!(clip_title("  a\nb\t "), "a b");
        let long = "x".repeat(500);
        let clipped = clip_title(&long);
        assert_eq!(clipped.chars().count(), MAX_TITLE_CHARS);
        assert!(clipped.ends_with('…'));
    }

    #[test]
    fn the_foreground_window_is_marked_else_the_front_most_one() {
        let mut list = vec![win("a", "x"), win("b", "y"), win("c", "z")];
        mark_active(&mut list, Some(2));
        assert_eq!(list.iter().map(|w| w.active).collect::<Vec<_>>(), [false, false, true]);
        mark_active(&mut list, None);
        assert_eq!(list.iter().map(|w| w.active).collect::<Vec<_>>(), [true, false, false]);
        mark_active(&mut list, Some(9));
        assert!(list[0].active);
        let mut empty: Vec<WindowInfo> = Vec::new();
        mark_active(&mut empty, None);
    }

    #[test]
    fn the_window_list_reads_front_to_back() {
        let mut list = vec![win("main.rs — lumo", "Code"), win("Inbox", "outlook"), win("Notes", "")];
        list[0].active = true;
        list[1].minimized = true;
        let text = windows_text(&list);
        assert!(text.starts_with("Windows open on the user's computer, front to back"));
        assert!(text.contains("- main.rs — lumo — Code (active)\n"));
        assert!(text.contains("- Inbox — outlook (minimized)\n"));
        assert!(text.contains("- Notes\n"));
        let many: Vec<WindowInfo> = (0..100).map(|i| win(&format!("w{i}"), "a")).collect();
        assert_eq!(windows_text(&many).lines().count(), 1 + MAX_WINDOWS);
    }

    #[test]
    fn every_selection_and_every_added_file_goes() {
        let sel = |text: &str, app: &str| SelectionRef { text: text.into(), app: app.into(), title: String::new() };
        let screen = ScreenContext {
            selection: Some(sel("first bit", "Word")),
            selections: vec![sel("second bit", "Edge")],
            files: vec![ShotRef { name: "b.pdf".into(), path: "C:\\inbox\\b.pdf".into() }],
            ..Default::default()
        };
        assert!(!screen.is_empty());
        let text = context_text(&screen, true);
        assert!(text.contains("first bit") && text.contains(" in Word"));
        assert!(text.contains("second bit") && text.contains(" in Edge"));
        assert!(text.contains("- b.pdf: C:\\inbox\\b.pdf"));
        assert!(context_text(&screen, false).contains("(attached: b.pdf)"));
    }

    #[test]
    fn the_context_says_where_the_screenshots_are_or_only_names_them() {
        let screen = ScreenContext {
            windows: vec![win("Docs", "msedge")],
            shots: vec![
                ShotRef { name: "Screen 1".into(), path: "C:\\inbox\\screenshot-1.png".into() },
                ShotRef { name: "Screen 2".into(), path: "C:\\inbox\\screenshot-2.png".into() },
            ],
            selection: None,
            selections: Vec::new(),
            files: Vec::new(),
            folder: None,
            folders: Vec::new(),
            shared_windows: Vec::new(),
            tabs: Vec::new(),
            documents: Vec::new(),
        };
        let cli = context_text(&screen, true);
        assert!(cli.contains("Read them from these paths:\n- Screen 1: C:\\inbox\\screenshot-1.png\n- Screen 2: C:\\inbox\\screenshot-2.png\n"));
        assert!(cli.contains("- Docs — msedge\n"));
        let api = context_text(&screen, false);
        assert!(api.contains("(attached: Screen 1, Screen 2)"));
        assert!(!api.contains("C:\\inbox"), "the API gets the images, not paths");
        assert_eq!(context_text(&ScreenContext::default(), true), "");
        assert!(ScreenContext::default().is_empty());
    }

    #[test]
    fn a_shared_folder_comes_last_as_its_own_block() {
        use crate::explorer::{ExplorerFolder, FolderEntry};
        let folder = ExplorerFolder {
            path: "C:\\Users\\me\\PDFs".into(),
            name: "PDFs".into(),
            entries: vec![FolderEntry { name: "file.pdf".into(), dir: false, size: 2048, modified: "2026-10-08 09:05".into() }],
            omitted: 0,
        };
        let screen = ScreenContext { windows: vec![win("Docs", "msedge")], folder: Some(folder), ..Default::default() };
        assert!(!screen.is_empty());
        let text = context_text(&screen, true);
        let windows = text.find("Windows open").unwrap();
        let block = text.find("<explorer_folder path=\"C:\\Users\\me\\PDFs\">\n- file.pdf — 2.0 KB, 2026-10-08 09:05\n</explorer_folder>").unwrap();
        assert!(windows < block, "{text}");

        // Several folders: each its own block, in order.
        let other = ExplorerFolder { path: "C:\\Users\\me\\Music".into(), name: "Music".into(), entries: Vec::new(), omitted: 0 };
        let both = ScreenContext { folders: vec![other.clone()], ..screen.clone() };
        let text = context_text(&both, true);
        let first = text.find("<explorer_folder path=\"C:\\Users\\me\\PDFs\">").unwrap();
        let second = text.find("<explorer_folder path=\"C:\\Users\\me\\Music\">\n(empty)\n").unwrap();
        assert!(first < second, "{text}");
        assert!(!ScreenContext { folders: vec![other], ..Default::default() }.is_empty());
    }

    #[test]
    fn a_selection_comes_first_says_where_it_was_and_blank_is_nothing() {
        let sel = |text: &str, app: &str, title: &str| ScreenContext {
            selection: Some(SelectionRef { text: text.into(), app: app.into(), title: title.into() }),
            ..Default::default()
        };
        let both = ScreenContext { windows: vec![win("Docs", "msedge")], ..sel("  hi  ", "chrome", "News") };
        let text = context_text(&both, true);
        assert!(text.starts_with("The user selected this text in chrome (\"News\") and shared it just now:\n<selected_text>\nhi\n</selected_text>\n\nWindows open"));
        assert!(context_text(&sel("x", "", "Notes"), true).starts_with("The user selected this text in \"Notes\" and"));
        assert!(context_text(&sel("x", "", ""), true).starts_with("The user selected this text and"));
        assert!(sel(" \n ", "a", "b").is_empty());
        assert_eq!(context_text(&sel(" \n ", "a", "b"), true), "");
        assert!(!sel("x", "", "").is_empty());
    }

    #[test]
    fn the_primary_display_comes_first_then_left_to_right() {
        assert_eq!(display_order(&[(1920, 0, false), (0, 0, true), (-1920, 0, false)]), vec![1, 2, 0]);
        assert_eq!(display_order(&[(0, 0, true)]), vec![0]);
        assert!(display_order(&[]).is_empty());
    }

    #[test]
    fn only_this_sessions_screenshots_can_be_discarded() {
        let dir = std::env::temp_dir().join(format!("lumo-screen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ours = dir.join("screenshot-a.png");
        let other = dir.join("other.png");
        std::fs::write(&ours, b"png").unwrap();
        std::fs::write(&other, b"png").unwrap();
        remember(&ours);
        discard(&[ours.to_string_lossy().to_string(), other.to_string_lossy().to_string()]);
        assert!(!ours.exists());
        assert!(other.exists(), "never taken by Lumo: left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
