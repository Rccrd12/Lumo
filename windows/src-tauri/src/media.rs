// What is playing, for the closed island's music line (src/core/compact.ts)
// and the home's Music tile, and its three buttons: the system's media
// controls (the same ones the volume flyout shows). Nothing leaves the
// computer.
//
// The island asks only while it is on screen, every few seconds: a hidden
// island asks nothing, so it still costs nothing.
//
// The player's name and icon come from the Start menu's list of apps (the
// shell's Apps folder, which holds the Store's apps and the others alike),
// looked up once for each player and kept. The same list says which music
// apps are installed, for the Music tile to open one when nothing plays.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    /// The player, as the Start menu names it ("Spotify", "Firefox"), else
    /// as the system names it ("Spotify.exe" → "Spotify").
    pub app: String,
    pub playing: bool,
    /// The player's icon, a PNG `data:` URL; "" when none was found.
    pub icon: String,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub enum MediaAction {
    Toggle,
    Next,
    Previous,
}

/// A music app installed on the computer, for the home's Music tile.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MusicApp {
    /// Its id in the Apps folder: an AppUserModelID, or a path for an app without one.
    pub id: String,
    pub name: String,
    /// A PNG `data:` URL, or "".
    pub icon: String,
}

/// "Spotify.exe", "308046B0AF4A39CB" or "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"
/// as a name to show: the part before the `!` or `_`, without `.exe`.
pub fn app_name(id: &str) -> String {
    let id = id.split('!').next().unwrap_or(id);
    let id = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let id = id.strip_suffix(".exe").or_else(|| id.strip_suffix(".EXE")).unwrap_or(id);
    let id = id.split('_').next().unwrap_or(id);
    // "Microsoft.ZuneMusic" → "ZuneMusic".
    let last = id.rsplit('.').next().unwrap_or(id);
    // A bare hash says nothing.
    if last.len() >= 12 && last.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    last.to_string()
}

// ── Which apps play music ─────────────────────────────────────────────────────

/// Music apps by their Start menu name, lowercase: the name itself, or the
/// name and only a version or an edition ("AIMP 5", "foobar2000 (x64)"),
/// never more words ("Strawberry Perl" is no music player).
const MUSIC_NAMES: &[&str] = &[
    "spotify", "apple music", "itunes", "amazon music", "deezer", "tidal", "youtube music", "soundcloud",
    "pandora", "qobuz", "napster", "audiomack", "plexamp", "cider", "musicbee", "foobar2000", "aimp",
    "winamp", "mediamonkey", "dopamine", "strawberry", "clementine", "audirvana", "roon", "tauon",
    "vlc media player", "vlc",
];

/// Music apps from the Store, by the start of their AppUserModelID (whatever
/// the name in the user's language).
const MUSIC_PACKAGES: &[&str] = &[
    "spotifyab.spotifymusic_",
    "appleinc.applemusicwin_",
    "appleinc.itunes_",
    "amazonmobilellc.amazonmusic_",
    "deezer",
    "tidalmusicas.tidal",
    "videolan.vlc_",
];

/// Windows' own Media Player ("Lettore multimediale"): offered only when no
/// other music app is installed, so one app installed opens with one click.
const SYSTEM_PLAYER: &str = "microsoft.zunemusic_";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum MusicKind {
    Music,
    /// Windows' Media Player.
    System,
}

/// Whether the Apps folder's entry `name` (its id `id`) is a music app.
pub fn music_kind(name: &str, id: &str) -> Option<MusicKind> {
    let name = name.trim().to_lowercase();
    let id = id.to_lowercase();
    // "Uninstall Spotify", "Spotify Uninstaller": never what the user wants to open.
    if name.is_empty() || name.contains("uninstall") || name.contains("disinstall") {
        return None;
    }
    if id.starts_with(SYSTEM_PLAYER) {
        return Some(MusicKind::System);
    }
    if MUSIC_PACKAGES.iter().any(|p| id.starts_with(p)) {
        return Some(MusicKind::Music);
    }
    // A shortcut to a document or a site ("… README", "… Website") is no app.
    if [".url", ".txt", ".htm", ".html", ".pdf", ".chm", ".rtf", ".md"].iter().any(|ext| id.ends_with(ext)) {
        return None;
    }
    let named = MUSIC_NAMES.iter().any(|m| name.strip_prefix(m).is_some_and(only_a_version));
    named.then_some(MusicKind::Music)
}

/// What may follow a music app's name: nothing, a version ("5", "2.1"), an
/// edition in brackets ("(x64)") or a bitness.
fn only_a_version(rest: &str) -> bool {
    if rest.is_empty() {
        return true;
    }
    // The name ends where a word does ("Spotifyx" is not Spotify).
    let Some(rest) = rest.strip_prefix(' ') else { return false };
    let rest = rest.trim();
    (rest.starts_with('(') && rest.ends_with(')'))
        || matches!(rest, "x64" | "x86" | "64-bit" | "32-bit")
        || (!rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// From every app of the Apps folder (name, id), the music apps to offer: by
/// name, one entry per name, the system's player only when there is no other.
pub fn music_apps_of(all: &[(String, String)]) -> Vec<(String, String)> {
    let mut music: Vec<(String, String)> = Vec::new();
    let mut system: Vec<(String, String)> = Vec::new();
    for (name, id) in all {
        let list = match music_kind(name, id) {
            Some(MusicKind::Music) => &mut music,
            Some(MusicKind::System) => &mut system,
            None => continue,
        };
        if !list.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            list.push((name.trim().to_string(), id.clone()));
        }
    }
    let mut out = if music.is_empty() { system } else { music };
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out
}

/// The Apps folder's entry that is the player `source` (the system's
/// SourceAppUserModelId): the same id, else an app started by the same
/// program ("Spotify.exe" → "…\Spotify.exe"), else one with the same name.
pub fn player_entry<'a>(all: &'a [(String, String)], source: &str) -> Option<&'a (String, String)> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    if let Some(e) = all.iter().find(|(_, id)| id.eq_ignore_ascii_case(source)) {
        return Some(e);
    }
    let lower = source.to_lowercase();
    if lower.ends_with(".exe") {
        let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
        if let Some(e) = all.iter().find(|(_, id)| {
            let id = id.to_lowercase();
            id.rsplit(['\\', '/']).next() == Some(file)
        }) {
            return Some(e);
        }
    }
    let name = app_name(source);
    if name.is_empty() {
        return None;
    }
    all.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name))
}

// ── Icons ─────────────────────────────────────────────────────────────────────

/// Premultiplied BGRA rows (as the shell draws icons) as straight RGBA; an
/// icon with no alpha at all (an old one) as opaque.
pub fn rgba_of_premultiplied_bgra(bgra: &[u8]) -> Vec<u8> {
    let pixels = bgra.as_chunks::<4>().0;
    let no_alpha = pixels.iter().all(|p| p[3] == 0);
    let mut out = Vec::with_capacity(bgra.len());
    for p in pixels {
        let (b, g, r, a) = (p[0] as u32, p[1] as u32, p[2] as u32, p[3] as u32);
        if no_alpha {
            out.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
        } else if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let un = |c: u32| ((c * 255 + a / 2) / a).min(255) as u8;
            out.extend_from_slice(&[un(r), un(g), un(b), a as u8]);
        }
    }
    out
}

fn crc32(chunks: &[&[u8]]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for data in chunks {
        for &byte in *data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
    }
    !crc
}

/// A PNG of `w`×`h` straight RGBA pixels, its data stored without
/// compression: an icon of a few KB, no library needed.
pub fn png_rgba(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // Each row starts with filter 0 (none).
    let mut raw = Vec::with_capacity(((w * 4 + 1) * h) as usize);
    for row in rgba.chunks_exact((w * 4) as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    // zlib: a header, stored blocks of at most 65535 bytes, Adler-32.
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        z.push(if blocks.peek().is_none() { 1 } else { 0 });
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    // 8 bits, RGBA, deflate, no filter method, not interlaced.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    png
}

/// The icons' side, in pixels: the tile shows them at 14 and the menu at 16,
/// on screens up to twice as dense.
const ICON_PX: i32 = 32;

// ── Commands ──────────────────────────────────────────────────────────────────

/// The player's name and icon for each SourceAppUserModelId seen, so the
/// island's few-second asks look them up only once.
static PLAYERS: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);

#[tauri::command]
pub async fn media_now() -> Option<NowPlaying> {
    tauri::async_runtime::spawn_blocking(now_playing).await.ok().flatten()
}

#[tauri::command]
pub async fn media_control(action: MediaAction) -> bool {
    tauri::async_runtime::spawn_blocking(move || control(action)).await.unwrap_or(false)
}

/// The music apps installed, with their icons.
#[tauri::command]
pub async fn music_apps() -> Vec<MusicApp> {
    tauri::async_runtime::spawn_blocking(|| imp::music_apps(true)).await.unwrap_or_default()
}

/// Starts the music app `id`, as a click in the Start menu would; only one
/// of the music apps listed, never anything else the page names.
#[tauri::command]
pub async fn music_open(id: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        if !imp::music_apps(false).iter().any(|a| a.id == id) {
            crate::log::line(format!("music: {id} is not one of the music apps"));
            return false;
        }
        let ok = imp::launch(&id);
        if !ok {
            crate::log::line(format!("music: couldn't open {id}"));
        }
        ok
    })
    .await
    .unwrap_or(false)
}

type Session = windows::Media::Control::GlobalSystemMediaTransportControlsSession;

fn is_playing(session: &Session) -> bool {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|s| s == Status::Playing)
        .unwrap_or(false)
}

/// The player to show and to drive: the one Windows calls current, unless it
/// is paused while another plays (a browser playing while Spotify waits).
fn session() -> Option<Session> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let manager = Manager::RequestAsync().ok()?.join().ok()?;
    let current = manager.GetCurrentSession().ok();
    if current.as_ref().is_some_and(is_playing) {
        return current;
    }
    let playing = manager.GetSessions().ok().and_then(|all| {
        let n = all.Size().ok()?;
        (0..n).filter_map(|i| all.GetAt(i).ok()).find(is_playing)
    });
    playing.or(current)
}

fn now_playing() -> Option<NowPlaying> {
    let session = session()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    if title.trim().is_empty() && artist.trim().is_empty() {
        return None;
    }
    let playing = is_playing(&session);
    let source = session.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default();
    let (app, icon) = player(&source);
    Some(NowPlaying { title, artist, app, playing, icon })
}

/// The name and icon of the player `source`, looked up once.
fn player(source: &str) -> (String, String) {
    if let Some(found) = PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(source) {
        return found.clone();
    }
    let found = imp::player(source).unwrap_or_else(|| (app_name(source), String::new()));
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    let players = players.get_or_insert_with(HashMap::new);
    // A handful of players in a day; a bound all the same.
    if players.len() > 64 {
        players.clear();
    }
    players.insert(source.to_string(), found.clone());
    found
}

fn control(action: MediaAction) -> bool {
    let Some(session) = session() else { return false };
    let op = match action {
        MediaAction::Toggle => session.TryTogglePlayPauseAsync(),
        MediaAction::Next => session.TrySkipNextAsync(),
        MediaAction::Previous => session.TrySkipPreviousAsync(),
    };
    op.and_then(|op| op.join()).unwrap_or(false)
}

mod imp {
    use super::*;

    use ::windows::core::{Interface, PCWSTR, PWSTR};
    use ::windows::Win32::Foundation::SIZE;
    use ::windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
    };
    use ::windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
    use ::windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName,
        SHGetKnownFolderItem, ShellExecuteW, KF_FLAG_DEFAULT, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
        SIIGBF_ICONONLY,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Runs `f` with COM ready for the shell on this thread.
    fn with_com<T>(f: impl FnOnce() -> T) -> T {
        // SAFETY: paired with CoUninitialize below when it succeeded.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let out = f();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        out
    }

    fn name_of(item: &IShellItem, how: SIGDN) -> Option<String> {
        // SAFETY: the shell allocates the string; it is copied, then freed.
        unsafe {
            let p: PWSTR = item.GetDisplayName(how).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }

    /// Every app of the Apps folder (the Start menu's "All apps"): (name, id), and its item.
    fn apps_folder() -> Vec<(String, String, IShellItem)> {
        let mut out = Vec::new();
        // SAFETY: plain shell calls on this thread's COM.
        unsafe {
            let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
                return out;
            };
            let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
            loop {
                let mut one = [None];
                let mut fetched = 0u32;
                if items.Next(&mut one, Some(&mut fetched as *mut u32)).is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = one[0].take() else { break };
                if let (Some(name), Some(id)) = (name_of(&item, SIGDN_NORMALDISPLAY), name_of(&item, SIGDN_PARENTRELATIVEPARSING)) {
                    out.push((name, id, item));
                }
            }
        }
        out
    }

    /// The item's icon as the shell draws it, as a PNG `data:` URL.
    fn icon_of(item: &IShellItem) -> Option<String> {
        // SAFETY: the bitmap is the shell's copy for us, read and deleted here.
        unsafe {
            let factory: IShellItemImageFactory = item.cast().ok()?;
            let bitmap = factory.GetImage(SIZE { cx: ICON_PX, cy: ICON_PX }, SIIGBF_ICONONLY).ok()?;
            let pixels = pixels_of(bitmap);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let (w, h, bgra) = pixels?;
            let png = png_rgba(w, h, &rgba_of_premultiplied_bgra(&bgra));
            Some(format!("data:image/png;base64,{}", crate::claude::base64_for(&png)))
        }
    }

    /// A bitmap's pixels: width, height, BGRA rows top first.
    unsafe fn pixels_of(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
        let mut info = BITMAP::default();
        let got = unsafe {
            GetObjectW(HGDIOBJ(bitmap.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _))
        };
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if got == 0 || w <= 0 || h <= 0 || w > 256 || h > 256 {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: rows top first.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let dc = unsafe { GetDC(None) };
        let lines = unsafe {
            GetDIBits(dc, bitmap, 0, h as u32, Some(bgra.as_mut_ptr() as *mut _), &mut header, DIB_RGB_COLORS)
        };
        unsafe { ReleaseDC(None, dc) };
        (lines == h).then_some((w as u32, h as u32, bgra))
    }

    /// The music apps, with their icons when `icons`.
    pub fn music_apps(icons: bool) -> Vec<MusicApp> {
        with_com(|| {
            let all = apps_folder();
            let pairs: Vec<(String, String)> = all.iter().map(|(n, id, _)| (n.clone(), id.clone())).collect();
            music_apps_of(&pairs)
                .into_iter()
                .map(|(name, id)| {
                    let icon = if icons {
                        all.iter().find(|(_, i, _)| *i == id).and_then(|(_, _, item)| icon_of(item)).unwrap_or_default()
                    } else {
                        String::new()
                    };
                    MusicApp { id, name, icon }
                })
                .collect()
        })
    }

    /// The player `source`'s name and icon: from the Apps folder, else (a
    /// program the Start menu doesn't list) the running program's own icon.
    pub fn player(source: &str) -> Option<(String, String)> {
        with_com(|| {
            let all = apps_folder();
            let pairs: Vec<(String, String)> = all.iter().map(|(n, id, _)| (n.clone(), id.clone())).collect();
            if let Some((name, id)) = player_entry(&pairs, source) {
                let icon = all.iter().find(|(_, i, _)| i == id).and_then(|(_, _, item)| icon_of(item)).unwrap_or_default();
                return Some((name.clone(), icon));
            }
            let path = running_program(source)?;
            let file = wide(&path);
            // SAFETY: a NUL-terminated path that outlives the call.
            let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(file.as_ptr()), None) }.ok()?;
            let icon = icon_of(&item).unwrap_or_default();
            Some((app_name(source), icon))
        })
    }

    /// Where the running program `exe` ("Spotify.exe") lives.
    fn running_program(exe: &str) -> Option<String> {
        use ::windows::Win32::Foundation::CloseHandle;
        use ::windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        use ::windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
        if !exe.to_lowercase().ends_with(".exe") {
            return None;
        }
        // SAFETY: a snapshot walked and closed here; each process opened only to read its path.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut found = None;
            let mut more = Process32FirstW(snap, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case(exe) {
                    if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                        let mut buf = [0u16; 1024];
                        let mut size = buf.len() as u32;
                        if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size).is_ok() {
                            found = Some(String::from_utf16_lossy(&buf[..size as usize]));
                        }
                        let _ = CloseHandle(process);
                    }
                    if found.is_some() {
                        break;
                    }
                }
                more = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    /// Starts the Apps folder's app `id`, as the Start menu would.
    pub fn launch(id: &str) -> bool {
        let target = wide(&format!("shell:AppsFolder\\{id}"));
        let verb = wide("open");
        // A shell: address needs COM on the calling thread.
        with_com(|| {
            // SAFETY: both strings are NUL-terminated and outlive the call.
            let code = unsafe {
                ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
            };
            // Above 32 is success.
            code.0 as isize > 32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_get_a_readable_name() {
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "ZuneMusic");
        assert_eq!(app_name("308046B0AF4A39CB"), "");
        assert_eq!(app_name(r"C:\Program Files\VLC\vlc.exe"), "vlc");
    }

    fn pair(name: &str, id: &str) -> (String, String) {
        (name.to_string(), id.to_string())
    }

    #[test]
    fn music_apps_are_known_by_name_or_package() {
        assert_eq!(music_kind("Spotify", "Spotify.exe"), Some(MusicKind::Music));
        assert_eq!(music_kind("Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Some(MusicKind::Music));
        assert_eq!(music_kind("Apple Music", "AppleInc.AppleMusicWin_nzyj5cx40ttak!App"), Some(MusicKind::Music));
        assert_eq!(music_kind("VLC media player", r"{6D809377-6AF0-444B-8957-A3773F02200E}\VideoLAN\VLC\vlc.exe"), Some(MusicKind::Music));
        assert_eq!(music_kind("AIMP", "AIMP"), Some(MusicKind::Music));
        assert_eq!(
            music_kind("Lettore multimediale", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            Some(MusicKind::System)
        );
        // Not music: an uninstaller, a name that only starts the same, the old Media Player.
        assert_eq!(music_kind("AIMP 5", "AIMP"), Some(MusicKind::Music));
        assert_eq!(music_kind("foobar2000 (x64)", "foobar2000.exe"), Some(MusicKind::Music));
        assert_eq!(music_kind("Strawberry", r"C:\Program Files\Strawberry Music Player\strawberry.exe"), Some(MusicKind::Music));
        // Another program of the same name, and its documents.
        assert_eq!(music_kind("Strawberry Perl README", r"C:\Strawberry\README.txt"), None);
        assert_eq!(music_kind("Strawberry Perl Website", r"C:\Strawberry\perl\Website.url"), None);
        assert_eq!(music_kind("Strawberry Perl Release Notes", "https://strawberryperl.com/release-notes/"), None);
        assert_eq!(music_kind("Spotify Website", "Spotify.url"), None);
        assert_eq!(music_kind("Uninstall Spotify", "x"), None);
        assert_eq!(music_kind("Spotifyx", "x"), None);
        assert_eq!(music_kind("Roonserver", "x"), None);
        assert_eq!(music_kind("Windows Media Player Legacy", "Microsoft.Windows.MediaPlayer32"), None);
        assert_eq!(music_kind("Firefox", "308046B0AF4A39CB"), None);
    }

    #[test]
    fn the_system_player_only_when_alone() {
        let player = pair("Media Player", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic");
        let spotify = pair("Spotify", "Spotify.exe");
        let apple = pair("Apple Music", "AppleInc.AppleMusicWin_nzyj5cx40ttak!App");
        let edge = pair("Microsoft Edge", "MSEdge");
        assert_eq!(music_apps_of(&[player.clone(), spotify.clone(), edge.clone()]), vec![spotify.clone()]);
        assert_eq!(music_apps_of(&[player.clone(), edge.clone()]), vec![player.clone()]);
        assert_eq!(music_apps_of(&[edge]), vec![]);
        // By name, and one Spotify though the Store's and the other are both there.
        let store = pair("Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify");
        assert_eq!(music_apps_of(&[spotify.clone(), apple.clone(), store]), vec![apple, spotify]);
    }

    #[test]
    fn the_playing_app_is_found_in_the_start_menu() {
        let all = vec![
            pair("Firefox", "308046B0AF4A39CB"),
            pair("Media Player", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            pair("Spotify", r"C:\Users\me\AppData\Roaming\Spotify\Spotify.exe"),
            pair("Chrome", "Chrome"),
        ];
        let name = |source: &str| player_entry(&all, source).map(|(n, _)| n.as_str());
        assert_eq!(name("308046B0AF4A39CB"), Some("Firefox"));
        assert_eq!(name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), Some("Media Player"));
        assert_eq!(name("Spotify.exe"), Some("Spotify"));
        assert_eq!(name("chrome"), Some("Chrome"));
        assert_eq!(name("foobar2000.exe"), None);
        assert_eq!(name(""), None);
    }

    #[test]
    fn premultiplied_pixels_come_out_straight() {
        // Half-transparent white, a clear pixel, opaque red (BGRA in, RGBA out).
        let bgra = [128, 128, 128, 128, 0, 0, 0, 0, 0, 0, 255, 255];
        assert_eq!(rgba_of_premultiplied_bgra(&bgra), vec![255, 255, 255, 128, 0, 0, 0, 0, 255, 0, 0, 255]);
        // No alpha at all: an old icon, opaque.
        assert_eq!(rgba_of_premultiplied_bgra(&[10, 20, 30, 0]), vec![30, 20, 10, 255]);
    }

    #[test]
    fn icons_are_valid_pngs() {
        let png = png_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        // IEND's CRC, as every PNG has it.
        assert_eq!(&png[png.len() - 4..], &[0xae, 0x42, 0x60, 0x82]);
        // A 32×32 icon fits in one stored block.
        let big = png_rgba(32, 32, &vec![7; 32 * 32 * 4]);
        assert!(big.len() > 32 * 32 * 4 && big.len() < 32 * 32 * 4 + 200);
    }
}
