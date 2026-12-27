// Gemini Live: a spoken conversation with Gemini 3.8 Live (or a newer Live
// model Google lists for the user's key, `live_models`), from the island.
//
// The conversation itself runs in the island's page (src/live): the
// microphone, Gemini's voice and the WebSocket to Google's Live API. The
// Google AI key never goes there. Rust asks Google for a short-lived token
// that opens one conversation (`token`), and the page connects with that.
//
// What the model may do on the computer runs here too, each time it asks for
// it (src/live/tools.ts): read a file or a folder, find a file by name, read a
// PDF or an image with Gemini (`document`), open a file, a folder, a web page
// or an app, and hand a task to Claude Code or Antigravity CLI (`help`), whose
// actions are Allow / Deny cards in the island as in the chat. Screenshots and
// the window list are screen.rs's, the folder open in File Explorer is
// explorer.rs's. Nothing runs on a timer and nothing is kept: each call
// answers one request of the model's.
//
// Nothing here starts a program or a script by its type: a file is opened by
// its type only when it is a document (`is_runnable`), and an app only from
// the shortcuts the Start menu lists.
//
// The microphone: the island's webview may use it once a conversation starts
// (`arm_microphone`), and only then is its request allowed without the
// webview's own prompt (`install`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::chat::Stop;
use crate::explorer::{self, FolderEntry};
use crate::i18n::{t, tf};
use crate::island::WINDOW_LABEL;
use crate::settings::LiveModel;
use crate::{net, platform, secrets};

/// The Google AI key of Settings → Chat (openai_compat.rs keeps it there too).
pub const KEY: &str = "google-api-key";
/// What the island calls the provider in its messages.
const NAME: &str = "Google AI";
const API: &str = "https://generativelanguage.googleapis.com/v1beta";
/// The Live API endpoint for a short-lived token (ephemeral tokens are v1beta).
pub const WS_URL: &str =
    "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContentConstrained";
/// A token keeps a conversation going this long (it reconnects with it every
/// ten minutes or so), and has to open it within the second figure.
const TOKEN_LIFE: Duration = Duration::from_secs(30 * 60);
const TOKEN_OPENS_WITHIN: Duration = Duration::from_secs(2 * 60);

/// Reads PDFs and images for the model (`document`): Gemini's current Flash,
/// or the alias that follows the newest one when this one is gone.
const DOC_MODEL: &str = "gemini-3.8-flash";
const DOC_MODEL_LATEST: &str = "gemini-flash-latest";
/// Google takes up to 20 MB in one request, the question included.
const MAX_DOC_BYTES: u64 = 18 * 1024 * 1024;
const DOC_TIMEOUT: Duration = Duration::from_secs(120);

/// A text file is read up to this much; the model is told when it is cut.
const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_TEXT_CHARS: usize = 60_000;
/// An image goes back to the page, which makes it a small JPEG for the model.
const MAX_IMAGE_BYTES: u64 = 12 * 1024 * 1024;

/// Finding a file by name: where to stop.
const FIND_RESULTS: usize = 25;
const FIND_DEPTH: usize = 6;
const FIND_FOLDERS: usize = 6000;
const FIND_TIME: Duration = Duration::from_secs(4);

// ── Token ─────────────────────────────────────────────────────────────────────

/// What the page needs to open one conversation: never the key itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub token: String,
    pub url: String,
}

fn no_key() -> String {
    tf("{name} API key missing. Add it in Settings.", &[("name", NAME)])
}

fn network(e: reqwest::Error) -> String {
    tf("Network error: {error}", &[("error", &e.to_string())])
}

/// Google's error for a status, as the chat words its own (openai_compat.rs).
/// A bad key is a 400 at Google, not a 401.
pub fn api_error(status: u16, body: &[u8]) -> String {
    let detail = net::error_detail(body);
    let bad_key = detail.contains("API key") || detail.contains("API_KEY");
    match status {
        400 if bad_key => tf(
            "{name} rejected the API key ({status}). Check it in Settings.",
            &[("name", NAME), ("status", &status.to_string())],
        ),
        401 | 403 => tf(
            "{name} rejected the API key ({status}). Check it in Settings.",
            &[("name", NAME), ("status", &status.to_string())],
        ),
        429 => tf("{name} rate limit reached (429): {detail}", &[("name", NAME), ("detail", &detail)]),
        _ => format!("{NAME} {status}: {detail}"),
    }
}

/// `secs` since the epoch as RFC 3339, in UTC: "2026-10-09T15:04:05Z".
pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What Google is asked for: a token for one conversation, for a while.
pub fn token_request(now: u64) -> Value {
    json!({
        "uses": 1,
        "expireTime": rfc3339(now + TOKEN_LIFE.as_secs()),
        "newSessionExpireTime": rfc3339(now + TOKEN_OPENS_WITHIN.as_secs()),
    })
}

/// A short-lived token for one Live conversation, made with the Google AI key.
pub async fn token() -> Result<Token, String> {
    let key = secrets::get(KEY).filter(|k| !k.trim().is_empty()).ok_or_else(no_key)?;
    let url = Url::parse(&format!("{API}/auth_tokens")).map_err(|e| e.to_string())?;
    let client = net::client(&url, Duration::from_secs(20))?;
    let response = client
        .post(url)
        .header("x-goog-api-key", key.trim())
        .json(&token_request(unix_now()))
        .send()
        .await
        .map_err(network)?;
    let status = response.status().as_u16();
    let bytes = net::read_capped(response, 256 * 1024).await?;
    if !(200..300).contains(&status) {
        return Err(api_error(status, &bytes));
    }
    let name = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
        .filter(|n| !n.is_empty())
        .ok_or_else(|| t("Unexpected API response."))?;
    Ok(Token { token: name, url: WS_URL.to_string() })
}

// ── Newer models ──────────────────────────────────────────────────────────────

/// The Live models Lumo knows by itself: the ones every call falls back on.
const OWN_VERSION: (u32, u32) = (3, 8);

/// The version in a Live model's id, `gemini-4-live` → (4, 0),
/// `gemini-3.8-live` → (3, 8); None for an id that is not a Live model's
/// (src/live/protocol.ts isLiveId keeps the same ones).
pub fn live_version(id: &str) -> Option<(u32, u32)> {
    if id.is_empty() || id.len() > 100 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') {
        return None;
    }
    let rest = id.strip_prefix("gemini-")?;
    if !rest.split('-').skip(1).any(|w| w == "live") {
        return None;
    }
    let version = rest.split('-').next()?;
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// What Google's model list (`GET /models`) holds of Live models newer than
/// Gemini 3.8: each one that takes a Live conversation (`bidiGenerateContent`),
/// by its id and the name Google gives it, newest first.
pub fn newer_live_models(body: &Value) -> Vec<LiveModel> {
    let mut out: Vec<(LiveModel, (u32, u32))> = Vec::new();
    for m in body.get("models").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = m.get("name").and_then(Value::as_str).and_then(|n| n.strip_prefix("models/")) else { continue };
        let live = m
            .get("supportedGenerationMethods")
            .and_then(Value::as_array)
            .is_some_and(|all| all.iter().any(|x| x.as_str() == Some("bidiGenerateContent")));
        let Some(version) = live_version(id).filter(|v| live && *v > OWN_VERSION) else { continue };
        if out.iter().any(|(o, _)| o.id == id) {
            continue;
        }
        let name = m
            .get("displayName")
            .and_then(Value::as_str)
            .map(|n| n.trim().chars().filter(|c| !c.is_control()).take(80).collect::<String>())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.to_string());
        out.push((LiveModel { id: id.to_string(), name }, version));
    }
    // Newest first; Google's order within a version.
    out.sort_by_key(|m| std::cmp::Reverse(m.1));
    out.into_iter().map(|(m, _)| m).collect()
}

/// Settings → Voice: the Live models newer than Gemini 3.8 that Google lists
/// for the user's key. None without a key; asked only when that page opens.
pub async fn live_models_listed() -> Result<Vec<LiveModel>, String> {
    let Some(key) = secrets::get(KEY).filter(|k| !k.trim().is_empty()) else {
        return Ok(Vec::new());
    };
    let mut all: Vec<Value> = Vec::new();
    let mut page: Option<String> = None;
    // A few pages at most: Google lists a few dozen models in one.
    for _ in 0..5 {
        let mut url = Url::parse(&format!("{API}/models")).map_err(|e| e.to_string())?;
        url.query_pairs_mut().append_pair("pageSize", "1000");
        if let Some(token) = &page {
            url.query_pairs_mut().append_pair("pageToken", token);
        }
        let client = net::client(&url, Duration::from_secs(20))?;
        let response = client.get(url).header("x-goog-api-key", key.trim()).send().await.map_err(network)?;
        let status = response.status().as_u16();
        let bytes = net::read_capped(response, 4 * 1024 * 1024).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(status, &bytes));
        }
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| t("Unexpected API response."))?;
        all.extend(body.get("models").and_then(Value::as_array).cloned().unwrap_or_default());
        page = body.get("nextPageToken").and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string);
        if page.is_none() {
            break;
        }
    }
    Ok(newer_live_models(&json!({ "models": all })))
}

// ── Files ─────────────────────────────────────────────────────────────────────

/// A path the model gave: absolute, as typed, or under the home folder for `~`.
/// Never a network path (is_network): even a look at whether it exists makes
/// Windows reach that server, before any card.
pub fn full_path(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim().trim_matches('"');
    if raw.is_empty() || raw.len() > 1024 || raw.chars().any(char::is_control) || is_network(raw) {
        return None;
    }
    let path = if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        platform::home_dir().join(rest)
    } else if raw == "~" {
        platform::home_dir()
    } else {
        PathBuf::from(raw)
    };
    // `~///server/share`: the home folder gives way to a network path joined to it.
    (path.is_absolute() && !is_network(&path.to_string_lossy())).then_some(path)
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// What an image's or a document's extension says it is, for Google.
pub fn mime_for(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        _ => return None,
    })
}

fn is_image(ext: &str) -> bool {
    mime_for(ext).is_some_and(|m| m.starts_with("image/"))
}

/// Files whose text is worth reading as text, beyond what sniffing finds.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "jsonl", "xml", "html", "htm", "css", "js", "ts", "tsx", "jsx",
    "py", "rs", "go", "java", "kt", "c", "h", "cpp", "hpp", "cs", "rb", "php", "sh", "ps1", "bat", "cmd", "toml",
    "yaml", "yml", "ini", "cfg", "conf", "log", "sql", "srt", "vtt", "tex", "rtf", "svg", "swift", "lua", "r",
];

/// Text that is mostly printable, without the NULs of a binary file.
pub fn looks_like_text(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // A multi-byte character cut at the end of the sample is still text.
        Err(e) => e.error_len().is_none() && e.valid_up_to() + 4 >= head.len(),
    }
}

/// Programs, scripts and shortcuts to them: never opened by their type. The
/// same list as the chat's files (chat_files.rs runs).
pub fn is_runnable(path: &Path) -> bool {
    crate::chat_files::runs(&path.to_string_lossy())
}

/// What reading a path gives the model.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Reading {
    /// Text, cut to MAX_TEXT_CHARS (`cut`).
    #[serde(rename_all = "camelCase")]
    Text { name: String, text: String, cut: bool },
    /// An image, base64, for the page to show the model.
    #[serde(rename_all = "camelCase")]
    Image { name: String, mime: String, data: String },
    /// A folder: what is in it.
    #[serde(rename_all = "camelCase")]
    Folder { path: String, entries: Vec<FolderEntry>, omitted: usize },
    /// A PDF, or a file read only through `document` (Word, Excel…).
    #[serde(rename_all = "camelCase")]
    Document { name: String, size: u64 },
}

fn missing(path: &str) -> String {
    if is_network(path) {
        return t("Lumo doesn't open network paths for the voice, only what is on this computer.");
    }
    tf("Nothing is at {path}.", &[("path", path)])
}

/// A network path: `\\server\share`, `//server/share`, `\\?\UNC\…`, `\\.\…`,
/// `\??\…` (and `\\?\C:\…`, which the voice never needs: `on_this_pc` takes
/// it). Opening one, or only asking whether it is there, sends the server the
/// user's Windows login (SMB) or a request with the path in it (WebDAV, DNS):
/// a way out for what the voice has read, with no click.
pub fn is_network(raw: &str) -> bool {
    let start: String = raw.trim().trim_matches('"').chars().take(4).map(|c| if c == '/' { '\\' } else { c }).collect();
    start.starts_with(r"\\") || start == r"\??\"
}

/// `raw` as a path on this computer: without its quotes and the `\\?\` Windows
/// writes in front of a drive (`\\?\C:\x` is `C:\x`). None: a network path, or
/// a device's (`is_network`), which is not even looked at. The one check for
/// every path a model gives, before anything opens it.
pub fn on_this_pc(raw: &str) -> Option<&str> {
    let raw = raw.trim().trim_matches('"');
    let drive = |p: &&str| matches!(p.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic());
    let path = raw.strip_prefix(r"\\?\").filter(drive).unwrap_or(raw);
    (!is_network(path)).then_some(path)
}

fn file_name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Reads `raw` for the model: a folder's listing, a text file's text, an
/// image, or what kind of document it is. Blocking.
pub fn read(raw: &str) -> Result<Reading, String> {
    let path = full_path(raw).ok_or_else(|| missing(raw))?;
    let meta = std::fs::metadata(&path).map_err(|_| missing(raw))?;
    if meta.is_dir() {
        let (mut entries, omitted) = explorer::list_folder(&path)?;
        // Key and password files are not even named to the voice (is_sensitive).
        entries.retain(|e| !is_sensitive(&path.join(&e.name)));
        return Ok(Reading::Folder { path: path.to_string_lossy().to_string(), entries, omitted });
    }
    let name = file_name_of(&path);
    let ext = extension(&path);
    if is_image(&ext) {
        if meta.len() > MAX_IMAGE_BYTES {
            return Err(t("The image is too large."));
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let mime = mime_for(&ext).unwrap_or("image/png").to_string();
        return Ok(Reading::Image { name, mime, data: crate::claude::base64_for(&bytes) });
    }
    if ext == "pdf" {
        return Ok(Reading::Document { name, size: meta.len() });
    }
    let mut head = Vec::new();
    {
        use std::io::Read;
        let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        file.take(MAX_TEXT_BYTES as u64).read_to_end(&mut head).map_err(|e| e.to_string())?;
    }
    if TEXT_EXTENSIONS.contains(&ext.as_str()) || looks_like_text(&head) {
        let text = String::from_utf8_lossy(&head);
        let mut cut = meta.len() > MAX_TEXT_BYTES as u64;
        let text: String = if text.chars().count() > MAX_TEXT_CHARS {
            cut = true;
            text.chars().take(MAX_TEXT_CHARS).collect()
        } else {
            text.into_owned()
        };
        return Ok(Reading::Text { name, text, cut });
    }
    Ok(Reading::Document { name, size: meta.len() })
}

/// One file found by name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub modified: String,
}

/// The words of a name, lowercase, without accents' combining marks or
/// punctuation: "Fattura_2026 (1).PDF" → ["fattura", "2026", "1", "pdf"].
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// How well file `name` matches what was asked: every word of `query` must be
/// in it; a name that is the query, or starts with it, comes first. None: no match.
pub fn match_score(query: &str, name: &str) -> Option<u32> {
    let want = words(query);
    if want.is_empty() {
        return None;
    }
    let lower = name.to_lowercase();
    let have = words(name);
    if !want.iter().all(|w| lower.contains(w.as_str())) {
        return None;
    }
    let q = query.trim().to_lowercase();
    let stem = lower.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| lower.clone());
    let mut score = 10;
    if lower == q || stem == q {
        score += 100;
    } else if lower.starts_with(&q) {
        score += 50;
    }
    // Whole words beat parts of words.
    score += want.iter().filter(|w| have.contains(w)).count() as u32 * 10;
    Some(score)
}

/// Where a search by name looks when it is not told where: the user's own
/// folders, OneDrive's copies of them, and `extra` (the folder open in File Explorer).
fn search_roots(extra: Option<PathBuf>) -> Vec<PathBuf> {
    let home = platform::home_dir();
    let mut roots: Vec<PathBuf> = extra.into_iter().collect();
    for base in [home.clone(), home.join("OneDrive")] {
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
            roots.push(base.join(sub));
        }
    }
    roots.push(home);
    let mut seen = Vec::new();
    roots.retain(|r| r.is_dir() && !seen.contains(r) && {
        seen.push(r.clone());
        true
    });
    roots
}

/// Folders a search never walks into: tools' caches and system folders.
fn skipped_folder(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "node_modules" | "target" | "appdata" | "library" | "__pycache__" | "venv" | ".venv" | "$recycle.bin"
                | "windows" | "program files" | "program files (x86)" | "programdata"
        )
}

/// Files and folders whose name matches `query`, best first, in `within`
/// when given (else the user's folders). Bounded in depth, size and time.
/// Key and password files (is_sensitive) are never found, nor named: not in
/// the results, not walked into. Blocking.
pub fn find(query: &str, within: Option<&str>) -> Result<Vec<Found>, String> {
    // A folder that was named but can't be used is an error, never a search
    // of everything else.
    let roots = match within.map(str::trim).filter(|w| !w.is_empty()) {
        Some(raw) => match full_path(raw) {
            // A folder of keys (`~/.ssh`), however it is reached: nothing in it is found.
            Some(dir) if dir.is_dir() && (is_sensitive(&dir) || dir.canonicalize().is_ok_and(|real| is_sensitive(&plain(&real)))) => {
                return Ok(Vec::new())
            }
            // The walk starts from the real long-name path, so a short name
            // (`APPDAT~1`) or a `..` can't hide a folder of keys from the checks below.
            Some(dir) if dir.is_dir() => vec![dir.canonicalize().map(|r| plain(&r)).unwrap_or(dir)],
            _ => return Err(missing(raw)),
        },
        None => search_roots(explorer::peek().ok().flatten().map(|f| PathBuf::from(f.path))),
    };
    let started = Instant::now();
    let mut hits: Vec<(u32, PathBuf, std::fs::Metadata)> = Vec::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
    let mut walked = 0usize;
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    while let Some((dir, depth)) = queue.pop_front() {
        if walked >= FIND_FOLDERS || started.elapsed() > FIND_TIME {
            break;
        }
        if !seen.insert(dir.clone()) {
            continue;
        }
        walked += 1;
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(meta) = entry.metadata() else { continue };
            if is_sensitive(&entry.path()) {
                continue;
            }
            if let Some(score) = match_score(query, &name) {
                hits.push((score, entry.path(), meta.clone()));
            }
            if meta.is_dir() && depth < FIND_DEPTH && !skipped_folder(&name) {
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    // Best first; among equals, the newest.
    hits.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| {
            let when = |m: &std::fs::Metadata| m.modified().ok();
            when(&b.2).cmp(&when(&a.2))
        })
    });
    let offset = explorer::utc_offset();
    Ok(hits
        .into_iter()
        .take(FIND_RESULTS)
        .map(|(_, path, meta)| Found {
            path: path.to_string_lossy().to_string(),
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map(|d| explorer::stamp(d.as_secs() as i64, offset))
                .unwrap_or_default(),
        })
        .collect())
}

// ── Reading a document with Gemini ────────────────────────────────────────────

/// The request that asks Gemini `question` about one inline file.
pub fn document_request(mime: &str, data: &str, question: &str) -> Value {
    json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "inlineData": { "mimeType": mime, "data": data } },
                { "text": question },
            ],
        }],
        "systemInstruction": { "parts": [{ "text": "Answer the question about the attached file precisely and completely, in plain text, in the language of the question. Quote exact figures, names and dates from the file. If the file does not say, say so." }] },
        "generationConfig": { "maxOutputTokens": 8192 },
    })
}

/// The text of a generateContent answer.
pub fn answer_text(v: &Value) -> Option<String> {
    let parts = v.pointer("/candidates/0/content/parts")?.as_array()?;
    let text: String = parts
        .iter()
        .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

/// What a PDF, an image or a text file says about `question`, read by
/// Gemini's Flash model with the Google AI key. Word or Excel files are not
/// read here: the model hands those to the helper.
pub async fn document(raw: &str, question: &str) -> Result<String, String> {
    let path = full_path(raw).ok_or_else(|| missing(raw))?;
    let meta = std::fs::metadata(&path).map_err(|_| missing(raw))?;
    if !meta.is_file() {
        return Err(missing(raw));
    }
    if meta.len() > MAX_DOC_BYTES {
        return Err(t("The file is too large to read this way."));
    }
    let ext = extension(&path);
    let bytes = tauri::async_runtime::spawn_blocking({
        let path = path.clone();
        move || std::fs::read(path)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let mime = match mime_for(&ext) {
        Some(m) => m,
        None if TEXT_EXTENSIONS.contains(&ext.as_str()) || looks_like_text(&bytes) => "text/plain",
        None => return Err(t("This kind of file can't be read this way.")),
    };
    let body = document_request(mime, &crate::claude::base64_for(&bytes), question);
    let v = flash(&body, DOC_TIMEOUT).await?;
    answer_text(&v).ok_or_else(|| t("No response text."))
}

/// Asks Gemini's Flash model, with the Google AI key: its whole answer.
async fn flash(body: &Value, timeout: Duration) -> Result<Value, String> {
    let key = secrets::get(KEY).filter(|k| !k.trim().is_empty()).ok_or_else(no_key)?;
    let mut last = String::new();
    for model in [DOC_MODEL, DOC_MODEL_LATEST] {
        let url = Url::parse(&format!("{API}/models/{model}:generateContent")).map_err(|e| e.to_string())?;
        let client = net::client(&url, timeout)?;
        let response = client
            .post(url)
            .header("x-goog-api-key", key.trim())
            .json(body)
            .send()
            .await
            .map_err(network)?;
        let status = response.status().as_u16();
        let bytes = net::read_capped(response, 4 * 1024 * 1024).await?;
        if status == 404 {
            last = api_error(status, &bytes);
            continue; // that model is gone: the alias for the newest one
        }
        if !(200..300).contains(&status) {
            return Err(api_error(status, &bytes));
        }
        return serde_json::from_slice(&bytes).map_err(|_| t("Unexpected API response."));
    }
    Err(last)
}

// ── Opening ───────────────────────────────────────────────────────────────────

/// Opens a web page, a folder, or a document with the app that handles its
/// type, as a double click would. Programs and scripts are refused.
pub fn open(target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.starts_with("https://") || target.starts_with("http://") {
        if Url::parse(target).is_err() {
            return Err(missing(target));
        }
        platform::open_url(target);
        return Ok(target.to_string());
    }
    let path = full_path(target).ok_or_else(|| missing(target))?;
    if path.is_dir() {
        platform::reveal_folder(&path.to_string_lossy());
        return Ok(path.to_string_lossy().to_string());
    }
    if !path.is_file() {
        return Err(missing(target));
    }
    // The name on disk too: a short name (`SETUP~1.SET`) hides the type.
    if is_runnable(&path) || path.canonicalize().is_ok_and(|real| is_runnable(&real)) {
        return Err(t("Lumo doesn't open programs or scripts this way: ask for the app by its name instead."));
    }
    imp::open_document(&path)?;
    Ok(path.to_string_lossy().to_string())
}

/// One app the menu lists: its name and how to start it.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    /// A Start menu shortcut.
    pub launcher: PathBuf,
}

/// The app whose name best matches `query`: an exact name, else one that
/// starts with it, else one containing all its words. Shorter names first.
pub fn pick_app<'a>(apps: &'a [App], query: &str) -> Option<&'a App> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    apps.iter()
        .filter_map(|a| {
            let name = a.name.to_lowercase();
            let rank = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if words(&a.name).contains(&q) {
                2
            } else if match_score(query, &a.name).is_some() {
                3
            } else {
                return None;
            };
            Some((rank, a.name.len(), a))
        })
        .min_by_key(|(rank, len, _)| (*rank, *len))
        .map(|(_, _, a)| a)
}

/// The apps the system menu lists, by name.
pub fn apps() -> Vec<App> {
    imp::apps()
}

/// Starts the app the menu lists under `name`, as a click in the Start menu
/// (or the app menu) would. Its name, or an error saying none matched.
pub fn open_app(name: &str) -> Result<String, String> {
    let apps = apps();
    let app = pick_app(&apps, name).ok_or_else(|| tf("No app called {name} was found.", &[("name", name)]))?;
    imp::launch(&app.launcher)?;
    Ok(app.name.clone())
}

// ── Helper ────────────────────────────────────────────────────────────────────

/// The task running for Gemini, if any: Stop on it ends it.
static HELPING: Mutex<Option<Arc<Stop>>> = Mutex::new(None);

/// Who helps: "antigravity-cli", or Claude Code for anything else.
pub fn helper_name(helper: &str) -> &'static str {
    if helper == crate::antigravity_cli::PROVIDER {
        "Antigravity CLI"
    } else {
        "Claude Code"
    }
}

/// What the island shows while the helper works.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperActivity {
    helper: &'static str,
    kind: &'static str,
    detail: String,
}

/// Who helps and how, as picked in Settings → Voice.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    /// "claude-code" or "antigravity-cli".
    pub id: String,
    /// "default" or a model id; each CLI checks it before its command line.
    pub model: String,
    /// Claude Code's effort, "" for its own; Antigravity CLI takes none.
    pub effort: String,
}

impl Helper {
    pub fn of(s: &crate::settings::Settings) -> Self {
        // Gemini hands the helper its task: agy would be another AI's
        // subagent, which Google's terms don't allow with the user's Google
        // sign-in (antigravity_cli.rs HEADLESS_WITH_ACCOUNT). Claude Code
        // helps then, with its own choice of model.
        if s.live_helper == crate::antigravity_cli::PROVIDER && !crate::antigravity_cli::headless() {
            return Helper { id: crate::claude_code::PROVIDER.to_string(), model: "default".into(), effort: String::new() };
        }
        Helper { id: s.live_helper.clone(), model: s.live_helper_model.clone(), effort: s.live_helper_effort.clone() }
    }
}

/// Hands `task` to Claude Code or Antigravity CLI (Settings → Voice), in
/// `folder` when given; the island hears what it is doing as
/// `live-helper-activity`. Its answer, for the model to say.
pub async fn help(app: &AppHandle, helper: &Helper, mode: &str, task: String, folder: Option<String>) -> Result<String, String> {
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err(t("No response text."));
    }
    let stop = Arc::new(Stop::default());
    {
        let mut current = HELPING.lock().unwrap_or_else(|e| e.into_inner());
        // One task at a time: a new one ends the one before.
        if let Some(old) = current.replace(stop.clone()) {
            old.stop();
        }
    }
    let name = helper_name(&helper.id);
    let agy = helper.id == crate::antigravity_cli::PROVIDER;
    let mode = mode.to_string();
    let (model, effort) = (helper.model.clone(), helper.effort.clone());
    let mail = crate::mail::ai_tools(app);
    let app2 = app.clone();
    let stop2 = stop.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let tell = |a: &crate::claude_code::Activity| {
            let _ = app2.emit_to(
                WINDOW_LABEL,
                "live-helper-activity",
                HelperActivity { helper: name, kind: a.kind, detail: a.detail.clone() },
            );
        };
        if agy {
            crate::antigravity_cli::help(&task, folder.as_deref(), &model, &mode, mail, stop2, tell)
        } else {
            crate::claude_code::help(&task, folder.as_deref(), &model, &effort, &mode, false, stop2, tell)
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut current = HELPING.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref().is_some_and(|s| Arc::ptr_eq(s, &stop)) {
        *current = None;
    }
    result
}

/// What Gemini Live hands over to be done on the screen always goes to Claude
/// Code, on Haiku at medium effort, whoever helps otherwise (Settings → Voice):
/// it is quick, and it uses the computer well.
pub const COMPUTER_MODEL: &str = "claude-haiku-5-5";
pub const COMPUTER_EFFORT: &str = "medium";

/// Gemini Live may hand screen work over: computer use is on (Settings →
/// Chat) and Claude Code is set up for Lumo. Blocking.
pub fn computer_ready(settings: &crate::settings::Settings) -> bool {
    crate::computer::enabled(settings) && crate::claude_code::ready()
}

/// Hands `task`, something to do on the screen, to Claude Code with Lumo's
/// computer tools: the same turn as in the chat (the glow, Claude's mouse,
/// the cards, Esc to pause it and the island's Resume to go on). Its
/// answer, for Gemini to say.
pub async fn use_computer(app: &AppHandle, task: String) -> Result<String, String> {
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err(t("No response text."));
    }
    let settings = app.state::<crate::Shared>().settings.lock().unwrap().clone();
    let ready = tauri::async_runtime::spawn_blocking({
        let settings = settings.clone();
        move || computer_ready(&settings)
    })
    .await
    .unwrap_or(false);
    if !ready {
        return Err("Using the screen needs Claude Code set up in Lumo, with its hooks, and Let the AI use the computer on in Settings, under Security.".into());
    }
    let stop = Arc::new(Stop::default());
    if let Some(old) = HELPING.lock().unwrap_or_else(|e| e.into_inner()).replace(stop.clone()) {
        old.stop();
    }
    let mode = settings.chat_permission_mode.clone();
    let app2 = app.clone();
    let stop2 = stop.clone();
    // No island chat: its plan is its own ("") and shows on the island alone.
    crate::computer::begin_turn(crate::computer::Who::of(crate::claude_code::PROVIDER), "");
    let result = tauri::async_runtime::spawn_blocking(move || {
        let tell = |a: &crate::claude_code::Activity| {
            let _ = app2.emit_to(
                WINDOW_LABEL,
                "live-helper-activity",
                HelperActivity { helper: "Claude Code", kind: a.kind, detail: a.detail.clone() },
            );
        };
        crate::claude_code::help(&task, None, COMPUTER_MODEL, COMPUTER_EFFORT, &mode, true, stop2, tell)
    })
    .await
    .map_err(|e| e.to_string());
    // Gemini says the answer: the recap has nowhere to go.
    let _ = crate::computer::end_turn(app, "", stop.is_stopped());
    let mut current = HELPING.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref().is_some_and(|s| Arc::ptr_eq(s, &stop)) {
        *current = None;
    }
    result?
}

/// The conversation ended (or the user said stop): the helper's task ends too.
pub fn stop_helper() {
    if let Some(stop) = HELPING.lock().unwrap_or_else(|e| e.into_inner()).take() {
        stop.stop();
    }
}

// ── Microphone ────────────────────────────────────────────────────────────────

/// A conversation is starting: the page's next microphone request is the
/// user's own (they pressed the microphone or the shortcut).
static MIC_ARMED: AtomicBool = AtomicBool::new(false);

pub fn arm_microphone(on: bool) {
    MIC_ARMED.store(on, Ordering::SeqCst);
}

fn microphone_armed() -> bool {
    MIC_ARMED.load(Ordering::SeqCst)
}

/// Lets the island's webview use the microphone while a conversation starts,
/// without the webview's own prompt; any other request is left to it.
pub fn install(app: &AppHandle) {
    imp::install(app);
}

// ── What the voice may touch without a click ─────────────────────────────────

/// Folders and files no voice request reads, lists or opens, card or not:
/// keys, credentials, browser profiles.
pub fn is_sensitive(path: &Path) -> bool {
    // The agents' own folders too, where their sign-ins live: Codex's auth.json,
    // Gemini CLI's oauth_creds.json, Copilot CLI's and Cursor CLI's sessions.
    // Google Cloud's sign-in (`gcloud`), .NET's user secrets, Terraform's tokens.
    const DIRS: &[&str] = &[
        ".ssh", ".aws", ".azure", ".gnupg", ".claude", ".kube", ".docker", ".password-store", ".codex", ".gemini", ".copilot",
        ".cursor", "gcloud", "usersecrets", ".terraform.d",
    ];
    // Package registries' tokens (npm, PyPI, Yarn), PostgreSQL's and Vault's.
    const NAMES: &[&str] = &[
        "credentials", "credentials.json", ".credentials.json", ".netrc", "_netrc", ".git-credentials", "id_rsa", "id_ed25519",
        "id_ecdsa", "auth.json", "oauth_creds.json", ".npmrc", ".pypirc", ".yarnrc.yml", ".pgpass", ".vault-token",
    ];
    const ENDINGS: &[&str] = &[".pem", ".key", ".pfx", ".p12", ".kdbx", ".ppk", ".gpg", ".asc"];
    // Codes that open an account by themselves (GitHub's, Google's…), a wallet's words, passwords.
    const WORDS: &[&str] = &[
        "recovery-code", "recovery_code", "recovery code", "recoverycode", "backup-code", "backup_code", "backup code", "backupcode",
        "codici di recupero", "codici-di-recupero", "codici_di_recupero", "seed-phrase", "seed_phrase", "seed phrase", "mnemonic",
        "password", "passwd",
    ];
    const PLACES: &[&str] = &[
        "\\appdata\\roaming\\microsoft\\credentials",
        "\\appdata\\local\\microsoft\\credentials",
        "\\appdata\\roaming\\microsoft\\protect",
        "\\appdata\\local\\google\\chrome\\user data",
        "\\appdata\\local\\microsoft\\edge\\user data",
        "\\appdata\\local\\bravesoftware\\brave-browser\\user data",
        "\\appdata\\roaming\\mozilla\\firefox\\profiles",
        "\\appdata\\roaming\\opera software",
        // GitHub CLI's hosts.yml, with its token when no credential store holds it.
        "\\appdata\\roaming\\github cli",
        // Other browsers' and mail apps' profiles, VS Code's sign-ins and extensions' secrets.
        "\\appdata\\local\\vivaldi\\user data",
        "\\appdata\\local\\packages\\thebrowsercompany.arc",
        "\\appdata\\roaming\\thunderbird\\profiles",
        "\\appdata\\roaming\\code\\user\\globalstorage",
        "\\appdata\\roaming\\code - insiders\\user\\globalstorage",
    ];
    // Windows drops the dots and spaces a name ends with (`.ssh.` is .ssh), and
    // what follows a colon in a name is one of its streams (`id_rsa:x` is id_rsa).
    let whole = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let whole = whole
        .split('\\')
        .enumerate()
        .map(|(i, p)| {
            let p = if i == 0 { p } else { p.split(':').next().unwrap_or(p) };
            p.trim_end_matches(['.', ' ']).to_string()
        })
        .collect::<Vec<_>>()
        .join("\\");
    let parts: Vec<&str> = whole.split('\\').filter(|p| !p.is_empty()).collect();
    let name = parts.last().copied().unwrap_or_default();
    parts.iter().any(|p| DIRS.contains(p))
        || NAMES.contains(&name)
        || ENDINGS.iter().any(|e| name.ends_with(e))
        || WORDS.iter().any(|w| name.contains(w))
        || name == ".env"
        || name.starts_with(".env.")
        || PLACES.iter().any(|p| whole.contains(p))
        || in_claude_dir(&whole, &crate::hooks::claude_dir())
        || in_lumos_data(&whole, &crate::platform::config_dir(), &crate::platform::local_dir())
        // The same folders where Windows really has them (a user folder moved
        // to another drive by a link).
        || in_claude_dir(&whole, &REAL_DIRS.0)
        || in_lumos_data(&whole, &REAL_DIRS.1, &REAL_DIRS.2)
}

/// Claude Code's folder and Lumo's two, as Windows resolves them.
static REAL_DIRS: LazyLock<(PathBuf, PathBuf, PathBuf)> = LazyLock::new(|| {
    let real = |dir: PathBuf| crate::file_moves::real_path(&dir);
    (real(crate::hooks::claude_dir()), real(crate::platform::config_dir()), real(crate::platform::local_dir()))
});

/// `is_sensitive` for `path` as written and as Windows resolves it: a short
/// 8.3 name, a link or a junction leads to the same file under another name.
pub fn leads_to_sensitive(path: &Path) -> bool {
    is_sensitive(path) || is_sensitive(&crate::file_moves::real_path(path))
}

/// Whether what is in folder `dir` is sensitive whatever its name (`.ssh`,
/// Claude's folder), as written and as Windows resolves it. Not a project
/// that only has such a name (`password-manager`).
pub fn is_sensitive_folder(dir: &Path) -> bool {
    leads_to_sensitive(&dir.join("x"))
}

/// Inside Lumo's own data: its settings, chats, history and its window's
/// storage — all but the inbox of the files the user dropped and the local
/// models' workspaces, which are the user's files. `whole` is lower case
/// with backslashes, as is_sensitive makes it.
fn in_lumos_data(whole: &str, config: &Path, local: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let inside = |dir: &str| !dir.is_empty() && (whole == dir || whole.starts_with(&format!("{dir}\\")));
    let (config, local) = (norm(config), norm(local));
    if inside(&config) {
        return true;
    }
    inside(&local) && !["inbox", "workspaces"].iter().any(|own| inside(&format!("{local}\\{own}")))
}

/// Inside Claude Code's folder, wherever CLAUDE_CONFIG_DIR puts it: its
/// sign-in (`.credentials.json`) and its sessions are there. `whole` is
/// lower case with backslashes, as is_sensitive makes it.
fn in_claude_dir(whole: &str, dir: &Path) -> bool {
    let dir = dir.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    !dir.is_empty() && (whole == dir || whole.starts_with(&format!("{dir}\\")))
}

/// The files the user said yes to in this run of Lumo, so a second look at
/// the same one doesn't ask again.
static SAID_YES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn under(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (p, d) = (norm(path), norm(dir));
    !d.is_empty() && (p == d || p.starts_with(&format!("{d}\\")))
}

/// Folders the voice opened in File Explorer itself (live_open): open, but not
/// by the user, so what is in them is not given.
static VOICE_OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Given to the call already: dropped on the island, right in a folder the
/// user has open in File Explorer (not in one below it, nor in one the voice
/// opened), or said yes to before.
fn given(path: &Path) -> bool {
    if under(path, &crate::files::inbox_dir()) {
        return true;
    }
    if SAID_YES.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|p| p == path) {
        return true;
    }
    let Some(parent) = path.parent() else { return false };
    let voice = VOICE_OPENED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    given_by_explorer(parent, &explorer::open_folders(), &voice)
}

/// `parent` is one of the folders open in File Explorer, and not one the voice opened.
fn given_by_explorer(parent: &Path, open: &[PathBuf], voice: &[PathBuf]) -> bool {
    let same = |a: &Path, b: &Path| under(a, b) && under(b, a);
    open.iter().any(|dir| same(parent, dir)) && !voice.iter().any(|dir| same(parent, dir))
}

/// A canonical path as File Explorer writes it: `\\?\C:\x` is `C:\x`, and
/// `\\?\UNC\server\share` is `\\server\share` (not the relative `UNC\server\share`).
fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)),
    }
}

/// What the voice wants to do with a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Use {
    Read,
    Open,
}

/// The user's go-ahead for `path`: none for a file already given, never for
/// a sensitive one, else Lumo's own Allow / Deny card on the island.
pub async fn may_use(app: &AppHandle, path: &Path, what: Use) -> Result<(), String> {
    let real = path.canonicalize().map(|p| plain(&p)).unwrap_or_else(|_| path.to_path_buf());
    if is_sensitive(path) || is_sensitive(&real) {
        return Err(t("That file holds keys or passwords: Lumo never reads or opens it for the voice."));
    }
    if real.is_dir() {
        return Ok(());
    }
    let check = real.clone();
    if tauri::async_runtime::spawn_blocking(move || given(&check)).await.unwrap_or(false) {
        return Ok(());
    }
    let shown = real.to_string_lossy().to_string();
    let payload = json!({
        "hook_event_name": "PermissionRequest",
        "lumo_island": true,
        "tool_name": if what == Use::Read { "mcp__lumo__live_read" } else { "mcp__lumo__live_open" },
        "tool_input": { "path": shown },
        "lumo_live_file": { "action": if what == Use::Read { "read" } else { "open" } },
    });
    match crate::pipe::ask(app, payload).await.as_deref() {
        Some("allow") => {
            SAID_YES.lock().unwrap_or_else(|e| e.into_inner()).push(real);
            Ok(())
        }
        Some(_) => Err(t("The user said no: leave this file alone unless they ask again.")),
        None => Err(t("Lumo couldn't ask the user about this file (the island is busy): try again in a moment.")),
    }
}

// ── Commands ──────────────────────────────────────────────────────────────────

/// A token for one conversation: the island's page connects with it.
#[tauri::command]
pub async fn live_token() -> Result<Token, String> {
    token().await
}

#[tauri::command]
pub async fn live_models() -> Result<Vec<LiveModel>, String> {
    live_models_listed().await
}

#[tauri::command]
pub async fn live_read(app: AppHandle, path: String) -> Result<Reading, String> {
    let full = full_path(&path).ok_or_else(|| missing(&path))?;
    may_use(&app, &full, Use::Read).await?;
    tauri::async_runtime::spawn_blocking(move || read(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn live_find(query: String, within: Option<String>) -> Result<Vec<Found>, String> {
    tauri::async_runtime::spawn_blocking(move || find(&query, within.as_deref().filter(|w| !w.trim().is_empty())))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn live_document(app: AppHandle, path: String, question: String) -> Result<String, String> {
    let full = full_path(&path).ok_or_else(|| missing(&path))?;
    may_use(&app, &full, Use::Read).await?;
    document(&path, &question).await
}

/// Web pages the user said yes to in this run of Lumo: the same address
/// again doesn't ask again.
static PAGES_SAID_YES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The user's go-ahead for opening the web page `url` in the browser: Lumo's
/// Allow / Deny card on the island, with the whole address. The voice may
/// have read a file or the notifications, any app's text: a page's address
/// can carry what it read to whoever runs the site, so it is never opened on
/// the voice's say alone.
pub async fn may_open_page(app: &AppHandle, url: &str) -> Result<(), String> {
    if PAGES_SAID_YES.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u == url) {
        return Ok(());
    }
    let payload = json!({
        "hook_event_name": "PermissionRequest",
        "lumo_island": true,
        "tool_name": "mcp__lumo__live_open",
        "tool_input": { "url": url },
        "lumo_live_file": { "action": "page" },
    });
    match crate::pipe::ask(app, payload).await.as_deref() {
        Some("allow") => {
            let mut said = PAGES_SAID_YES.lock().unwrap_or_else(|e| e.into_inner());
            said.push(url.to_string());
            if said.len() > 200 {
                said.remove(0);
            }
            Ok(())
        }
        Some(_) => Err(t("The user said no: don't open this page unless they ask again.")),
        None => Err(t("Lumo couldn't ask the user about this page (the island is busy): try again in a moment.")),
    }
}

#[tauri::command]
pub async fn live_open(app: AppHandle, target: String) -> Result<String, String> {
    // A web page opens once the user allows it on a card; a file or a folder
    // of the computer is checked first.
    let page = target.trim();
    if page.starts_with("https://") || page.starts_with("http://") {
        may_open_page(&app, page).await?;
    } else if let Some(full) = full_path(&target).filter(|p| p.exists()) {
        may_use(&app, &full, Use::Open).await?;
        // A folder the voice opens is not one the user gave (`given`).
        if full.is_dir() {
            let real = full.canonicalize().map(|p| plain(&p)).unwrap_or(full);
            VOICE_OPENED.lock().unwrap_or_else(|e| e.into_inner()).push(real);
        }
    }
    tauri::async_runtime::spawn_blocking(move || open(&target)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn live_open_app(name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || open_app(&name)).await.map_err(|e| e.to_string())?
}

/// Hands a task to the helper picked in Settings → Voice (with its model and
/// effort), with the chat's permission mode: what it may not do alone is a
/// card in the island.
#[tauri::command]
pub async fn live_help(
    app: AppHandle,
    shared: tauri::State<'_, crate::Shared>,
    task: String,
    folder: Option<String>,
) -> Result<String, String> {
    let (helper, mode) = {
        let s = shared.settings.lock().unwrap();
        let helper = Helper::of(&s);
        let mode = s.permission_mode_for(&helper.id);
        (helper, mode)
    };
    help(&app, &helper, &mode, task, folder.filter(|f| !f.trim().is_empty())).await
}

/// Gemini Live's use_computer: something to do on the screen, for Claude Code.
#[tauri::command]
pub async fn live_computer(app: AppHandle, task: String) -> Result<String, String> {
    use_computer(&app, task).await
}

/// Whether Gemini Live may offer use_computer.
#[tauri::command]
pub async fn live_computer_ready(shared: tauri::State<'_, crate::Shared>) -> Result<bool, String> {
    let settings = shared.settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || computer_ready(&settings)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn live_help_stop() {
    stop_helper();
}

/// The page is about to ask for the microphone (`true`), or got its answer.
#[tauri::command]
pub fn live_microphone(on: bool) {
    arm_microphone(on);
}

mod imp {
    use super::*;

    use std::os::windows::ffi::OsStrExt;

    use ::windows::core::PCWSTR;
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::PermissionRequestedEventHandler;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// ShellExecute's "open": the app registered for the file's type, or the
    /// app a Start menu shortcut points at.
    fn shell_open(path: &Path) -> Result<(), String> {
        let file = wide(path.as_os_str());
        let verb = wide(std::ffi::OsStr::new("open"));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let code = unsafe {
            ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
        };
        // Above 32 is success.
        if code.0 as isize > 32 {
            Ok(())
        } else {
            Err(tf("Couldn't open {name}.", &[("name", &file_name_of(path))]))
        }
    }

    pub fn open_document(path: &Path) -> Result<(), String> {
        shell_open(path)
    }

    pub fn launch(launcher: &Path) -> Result<(), String> {
        shell_open(launcher)
    }

    /// The shortcuts of the Start menu, the user's and everyone's.
    pub fn apps() -> Vec<App> {
        let mut roots = Vec::new();
        if let Some(appdata) = std::env::var_os("APPDATA") {
            roots.push(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }
        if let Some(data) = std::env::var_os("ProgramData") {
            roots.push(PathBuf::from(data).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }
        let mut out = Vec::new();
        let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
        while let Some((dir, depth)) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if depth < 4 {
                        stack.push((path, depth + 1));
                    }
                } else if extension(&path) == "lnk" {
                    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    // "Uninstall X" is never the app the user asked for.
                    if !name.is_empty() && !name.to_lowercase().starts_with("uninstall") {
                        out.push(App { name, launcher: path });
                    }
                }
            }
        }
        out
    }

    pub fn install(app: &AppHandle) {
        let Some(win) = crate::island::window(app) else { return };
        let result = win.with_webview(move |webview| unsafe {
            let core = match webview.controller().CoreWebView2() {
                Ok(core) => core,
                Err(err) => {
                    crate::log::line(format!("microphone: no webview: {err}"));
                    return;
                }
            };
            let handler = PermissionRequestedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                args.PermissionKind(&mut kind)?;
                if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE && microphone_armed() {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                }
                Ok(())
            }));
            let mut token = 0i64;
            if let Err(err) = core.add_PermissionRequested(&handler, &mut token) {
                crate::log::line(format!("microphone: cannot listen: {err}"));
            }
        });
        if let Err(err) = result {
            crate::log::line(format!("microphone: {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_models_version_is_read_from_its_id() {
        assert_eq!(live_version("gemini-3.8-live"), Some((3, 8)));
        assert_eq!(live_version("gemini-3.8-live-extended-thinking"), Some((3, 8)));
        assert_eq!(live_version("gemini-4-live"), Some((4, 0)));
        assert_eq!(live_version("gemini-4.1-flash-live-preview"), Some((4, 1)));
        assert_eq!(live_version("gemini-3.10-live"), Some((3, 10)));
        assert_eq!(live_version("gemini-4-pro"), None);
        assert_eq!(live_version("gemini-4-liveliness"), None);
        assert_eq!(live_version("gemini-live"), None);
        assert_eq!(live_version("Gemini-4-Live"), None);
        assert_eq!(live_version("gemini-4-live\"},{"), None);
    }

    #[test]
    fn only_newer_models_that_take_a_live_conversation_are_offered() {
        let bidi = json!(["bidiGenerateContent"]);
        let body = json!({ "models": [
            { "name": "models/gemini-3.8-live", "displayName": "Gemini 3.8 Live", "supportedGenerationMethods": bidi },
            { "name": "models/gemini-3.1-flash-live", "displayName": "Gemini 3.1 Flash Live", "supportedGenerationMethods": bidi },
            { "name": "models/gemini-4-pro", "displayName": "Gemini 4 Pro", "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/gemini-4-live-preview", "displayName": "Gemini 4 Live Preview", "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/gemini-4-live", "displayName": "  Gemini 4 Live  ", "supportedGenerationMethods": ["generateContent", "bidiGenerateContent"] },
            { "name": "models/gemini-4-live", "displayName": "again", "supportedGenerationMethods": bidi },
            { "name": "models/gemini-4.2-live", "supportedGenerationMethods": bidi },
            { "name": "tunedModels/gemini-5-live", "supportedGenerationMethods": bidi },
        ]});
        let got = newer_live_models(&body);
        assert_eq!(
            got,
            vec![
                LiveModel { id: "gemini-4.2-live".into(), name: "gemini-4.2-live".into() },
                LiveModel { id: "gemini-4-live".into(), name: "Gemini 4 Live".into() },
            ]
        );
        assert!(newer_live_models(&json!({})).is_empty());
        assert!(newer_live_models(&json!({ "models": "none" })).is_empty());
    }

    #[test]
    fn times_are_written_the_way_google_reads_them() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_791_557_045), "2026-10-09T14:44:05Z");
        assert_eq!(rfc3339(4_107_542_399), "2100-02-28T23:59:59Z");
    }

    #[test]
    fn a_token_opens_one_conversation_soon_and_lasts_half_an_hour() {
        let r = token_request(1_791_557_045);
        assert_eq!(r["uses"], 1);
        assert_eq!(r["newSessionExpireTime"], "2026-10-09T14:46:05Z");
        assert_eq!(r["expireTime"], "2026-10-09T15:14:05Z");
        // The key goes in a header, never in the body or the page.
        assert!(!r.to_string().contains("key"));
    }

    #[test]
    fn google_errors_read_like_the_chat_s() {
        let bad = br#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#;
        assert_eq!(api_error(400, bad), "Google AI rejected the API key (400). Check it in Settings.");
        assert_eq!(api_error(403, b"{}"), "Google AI rejected the API key (403). Check it in Settings.");
        assert!(api_error(429, br#"{"error":{"message":"Quota exceeded"}}"#).contains("Quota exceeded"));
        assert_eq!(api_error(500, br#"{"error":{"message":"boom"}}"#), "Google AI 500: boom");
        assert_eq!(api_error(400, br#"{"error":{"message":"Invalid model"}}"#), "Google AI 400: Invalid model");
    }

    #[test]
    fn paths_must_be_whole_and_tilde_is_home() {
        assert!(full_path("").is_none());
        assert!(full_path("relative/file.txt").is_none());
        assert!(full_path("bad\npath").is_none());
        assert_eq!(full_path("~/Documents/a.pdf"), Some(platform::home_dir().join("Documents/a.pdf")));
        assert_eq!(full_path("C:\\Users\\me\\a.pdf"), Some(PathBuf::from("C:\\Users\\me\\a.pdf")));
        // A network path is never looked at: Windows would reach the server.
        for p in [
            r"\\attacker.example\share", r"\\data.attacker.example@SSL\DavWWWRoot\x", "//attacker.example/x", r"\\?\UNC\host\x", r"\\.\pipe\x", r"/\host\x",
            r#""\\host\x""#, r"\\?\GLOBALROOT\Device\Mup\host\x", "//?/GLOBALROOT/Device/Mup/host/x", r"\??\UNC\host\x",
        ] {
            assert!(is_network(p) && full_path(p).is_none(), "{p}");
            assert!(on_this_pc(p).is_none(), "{p}");
            assert!(missing(p).contains("network"), "{p}");
        }
        assert!(!is_network(r"C:\x") && !is_network("/home/me") && !is_network("~/x"));
        // What Windows writes in front of a drive's path is no network path.
        assert_eq!(on_this_pc(r#" "\\?\C:\x\a.txt" "#), Some(r"C:\x\a.txt"));
        assert_eq!(on_this_pc(r"C:\x"), Some(r"C:\x"));
        assert_eq!(on_this_pc("notes/a.txt"), Some("notes/a.txt"));
        // Nor one joined to the home folder, which gives way to it.
        for p in ["~///attacker.example/share/x", r"~\\\attacker.example\share"] {
            assert!(full_path(p).is_none(), "{p}");
        }
    }

    #[test]
    fn keys_and_passwords_are_never_the_voices() {
        for p in [r"C:\Users\me\.ssh\id_ed25519", r"C:\Users\me\.aws\config", r"C:\Users\me\proj\.env", r"C:\Users\me\proj\.env.local",
            r"C:\Users\me\certs\server.KEY", r"C:\Users\me\AppData\Local\Google\Chrome\User Data\Default\Login Data", r"C:\Users\me\.claude\.credentials.json",
            r"C:\Users\me\Downloads\github-recovery-codes.txt", r"C:\Users\me\Downloads\Backup Codes Google.txt", r"C:\Users\me\Documents\passwords.xlsx"] {
            assert!(is_sensitive(Path::new(p)), "{p}");
        }
        for p in [r"C:\Users\me\Documents\contratto.pdf", r"C:\Users\me\proj\environment.md", r"C:\Users\me\keys.txt"] {
            assert!(!is_sensitive(Path::new(p)), "{p}");
        }
        // As Windows reads them: a name's trailing dots and spaces dropped, a stream after a colon.
        for p in [r"C:\Users\me\.ssh.\id_rsa", r"C:\Users\me\.ssh \config", r"C:\Users\me\id_rsa.", r"C:\Users\me\proj\.env:x"] {
            assert!(is_sensitive(Path::new(p)), "{p}");
        }
        assert!(under(Path::new(r"C:\Users\Me\Downloads\a.pdf"), Path::new(r"c:\users\me\downloads\")));
        assert!(!under(Path::new(r"C:\Users\me\Downloads2\a.pdf"), Path::new(r"C:\Users\me\Downloads")));
    }

    #[test]
    fn only_what_is_right_in_a_folder_the_user_opened_is_given() {
        let open = vec![PathBuf::from(r"C:\Users\me\Downloads")];
        assert!(given_by_explorer(Path::new(r"C:\Users\me\Downloads"), &open, &[]));
        assert!(given_by_explorer(Path::new(r"c:\users\me\downloads\"), &open, &[]));
        // Not a folder below it, nor one the voice opened itself.
        assert!(!given_by_explorer(Path::new(r"C:\Users\me\Downloads\old"), &open, &[]));
        assert!(!given_by_explorer(Path::new(r"C:\Users\me\Downloads"), &open, &open));
        assert!(!given_by_explorer(Path::new(r"C:\Users\me"), &open, &[]));
    }

    #[test]
    fn other_tokens_and_lumos_own_data_are_never_the_voices() {
        for p in [r"C:\Users\me\AppData\Roaming\gcloud\credentials.db", r"C:\Users\me\AppData\Roaming\Microsoft\UserSecrets\x\secrets.json",
            r"C:\Users\me\.npmrc", r"C:\Users\me\.pypirc", r"C:\Users\me\.terraform.d\credentials.tfrc.json",
            r"C:\Users\me\AppData\Roaming\Code\User\globalStorage\state.vscdb",
            r"C:\Users\me\AppData\Roaming\Thunderbird\Profiles\a.default\logins.json",
            r"C:\Users\me\AppData\Local\Vivaldi\User Data\Default\Login Data"] {
            assert!(is_sensitive(Path::new(p)), "{p}");
        }
        let (config, local) = (Path::new(r"C:\Users\me\AppData\Roaming\com.rccrd12.lumo"), Path::new(r"C:\Users\me\AppData\Local\com.rccrd12.lumo"));
        assert!(in_lumos_data(r"c:\users\me\appdata\roaming\com.rccrd12.lumo\settings.json", config, local));
        assert!(in_lumos_data(r"c:\users\me\appdata\local\com.rccrd12.lumo\ebwebview\default\local storage", config, local));
        assert!(in_lumos_data(r"c:\users\me\appdata\local\com.rccrd12.lumo", config, local));
        assert!(!in_lumos_data(r"c:\users\me\appdata\local\com.rccrd12.lumo\inbox\report.pdf", config, local), "dropped files");
        assert!(!in_lumos_data(r"c:\users\me\appdata\local\com.rccrd12.lumo\workspaces\a\b.txt", config, local));
        assert!(!in_lumos_data(r"c:\users\me\appdata\local\com.rccrd12.lumo2\a.txt", config, local));
        assert!(!in_lumos_data(r"c:\users\me\documents\a.txt", config, local));
    }

    /// The sign-ins of the agents Lumo talks to: Codex, Gemini CLI, Copilot CLI,
    /// Cursor CLI, GitHub CLI, and Claude Code's wherever CLAUDE_CONFIG_DIR puts it.
    #[test]
    fn the_agents_sign_ins_are_never_the_voices() {
        for p in [r"C:\Users\me\.codex\auth.json", r"C:\Users\me\.gemini\oauth_creds.json", r"C:\Users\me\.copilot\config.json",
            r"C:\Users\me\.cursor\cli-config.json", r"C:\Users\me\AppData\Roaming\GitHub CLI\hosts.yml",
            r"D:\claude-cfg\.credentials.json", r"C:\Users\me\proj\auth.json"] {
            assert!(is_sensitive(Path::new(p)), "{p}");
        }
        // An inventory named hosts.yml outside GitHub CLI's folder is a plain file.
        assert!(!is_sensitive(Path::new(r"C:\Users\me\ansible\hosts.yml")));
        assert!(in_claude_dir(r"d:\claude-cfg\projects\a.jsonl", Path::new(r"D:\Claude-Cfg\")));
        assert!(in_claude_dir(r"d:\claude-cfg", Path::new(r"D:\claude-cfg")));
        assert!(!in_claude_dir(r"d:\claude-cfg2\a.txt", Path::new(r"D:\claude-cfg")));
    }

    #[test]
    fn programs_and_scripts_are_never_opened_by_their_type() {
        for name in ["setup.exe", "run.BAT", "x.ps1", "link.lnk", "page.url", "a.vbs", "s.sh", "guide.chm", "conti.XLSM", "disk.iso", "fix.diagcab",
            "a.cmd.", "a.ps1xml", "a.ws", "a.website", "box.wsb", "noext"] {
            assert!(is_runnable(Path::new(name)), "{name}");
        }
        for name in ["report.pdf", "photo.JPG", "notes.txt", "sheet.xlsx", "deck.pptx", "song.mp3"] {
            assert!(!is_runnable(Path::new(name)), "{name}");
        }
        // Windows drops the dots and spaces at the end, and opens a stream's file.
        for name in ["setup.exe.", "setup.exe ", "setup.exe. . ", "run.bat::$DATA", "x.ps1:zone", ".exe", r"C:\Users\me\setup.EXE..."] {
            assert!(is_runnable(Path::new(name)), "{name}");
        }
        // A stream, or a name with no type left, is never a document to open.
        for name in ["notes.txt::$DATA", "setup", "exe."] {
            assert!(is_runnable(Path::new(name)), "{name}");
        }
        assert!(!is_runnable(Path::new("report.pdf.")));
    }

    #[test]
    fn a_canonical_path_is_written_as_explorer_does() {
        assert_eq!(plain(Path::new(r"\\?\C:\Users\me\a.txt")), PathBuf::from(r"C:\Users\me\a.txt"));
        assert_eq!(plain(Path::new(r"\\?\UNC\server\share\a.txt")), PathBuf::from(r"\\server\share\a.txt"));
        assert_eq!(plain(Path::new(r"C:\a")), PathBuf::from(r"C:\a"));
    }

    #[test]
    fn text_is_told_from_binary() {
        assert!(looks_like_text("ciao, perché no?\n".as_bytes()));
        assert!(!looks_like_text(b"PK\x03\x04\x00\x00binary"));
        // A character cut at the end of the sample is still text.
        let cut = &"è".as_bytes()[..1];
        assert!(looks_like_text(&[b"abc".as_slice(), cut].concat()));
        assert!(!looks_like_text(b"\xff\xfe\xfdnot utf-8 at all"));
    }

    #[test]
    fn mime_types_for_what_gemini_reads() {
        assert_eq!(mime_for("pdf"), Some("application/pdf"));
        assert_eq!(mime_for("jpeg"), Some("image/jpeg"));
        assert_eq!(mime_for("docx"), None);
        assert!(is_image("webp") && !is_image("pdf"));
    }

    #[test]
    fn names_match_on_all_their_words_best_first() {
        assert_eq!(words("Fattura_2026 (1).PDF"), ["fattura", "2026", "1", "pdf"]);
        assert!(match_score("fattura", "Fattura_2026.pdf").is_some());
        assert!(match_score("fattura marzo", "Fattura_2026.pdf").is_none());
        let exact = match_score("budget.xlsx", "budget.xlsx").unwrap();
        let starts = match_score("budget", "budget 2026.xlsx").unwrap();
        let inside = match_score("budget", "old-budget.xlsx").unwrap();
        assert!(exact > starts && starts > inside, "{exact} {starts} {inside}");
        assert!(match_score("  ", "anything").is_none());
    }

    #[test]
    fn find_walks_the_folder_it_is_given() {
        let dir = std::env::temp_dir().join(format!("lumo-live-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Work/2026")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::write(dir.join("Work/2026/Fattura marzo.pdf"), b"%PDF").unwrap();
        std::fs::write(dir.join("Work/notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("node_modules/pkg/fattura.js"), b"x").unwrap();
        let found = find("fattura", Some(&dir.to_string_lossy())).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].path.ends_with("Fattura marzo.pdf"));
        assert!(!found[0].dir);
        let gone = dir.join("no such folder");
        assert!(find("fattura", Some(&gone.to_string_lossy())).is_err());
        assert!(find("fattura", Some("relative/folder")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder named by a way around (`..`, a short name) is walked as its real
    /// path, so the folders of keys inside it are still never found.
    #[test]
    fn find_walks_the_real_folder_behind_a_way_around() {
        let dir = std::env::temp_dir().join(format!("lumo-live-around-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("AppData/Roaming/Other")).unwrap();
        std::fs::create_dir_all(dir.join("AppData/Roaming/Microsoft/Protect/S-1-5")).unwrap();
        std::fs::write(dir.join("AppData/Roaming/Microsoft/Protect/S-1-5/masterkey"), b"x").unwrap();
        let around = dir.join("AppData/Roaming/Other/../Microsoft");
        let found = find("masterkey", Some(&around.to_string_lossy())).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Key and password files are never found by name, and a folder of keys
    /// lists nothing: the voice is not even told they are there.
    #[test]
    fn find_and_read_never_name_key_or_password_files() {
        let dir = std::env::temp_dir().join(format!("lumo-live-find-secret-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Documents")).unwrap();
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        std::fs::create_dir_all(dir.join("Keys/.ssh")).unwrap();
        for file in ["Documents/passwords.txt", "Documents/credentials.json", "Documents/github recovery codes.txt", "Documents/password ideas for the party.docx", ".ssh/id_rsa", "Keys/.ssh/config"] {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        std::fs::write(dir.join("Documents/credentials notes.md"), b"x").unwrap();
        let within = dir.to_string_lossy().to_string();
        for query in ["password", "credentials.json", "recovery codes", "id_rsa", "config"] {
            assert!(find(query, Some(&within)).unwrap().is_empty(), "{query}");
        }
        // A file whose name only mentions a word of a NAMES entry is found as before.
        assert_eq!(find("credentials notes", Some(&within)).unwrap().len(), 1);
        // A folder of keys, named directly: nothing.
        assert!(find("id", Some(&dir.join(".ssh").to_string_lossy())).unwrap().is_empty());
        // A folder read for the voice leaves them out of its listing.
        match read(&dir.join("Documents").to_string_lossy()).unwrap() {
            Reading::Folder { entries, .. } => {
                let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
                assert_eq!(names, ["credentials notes.md"]);
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reading_gives_text_folders_images_and_documents() {
        let dir = std::env::temp_dir().join(format!("lumo-live-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        std::fs::write(dir.join("b.pdf"), b"%PDF-1.7").unwrap();
        std::fs::write(dir.join("c.png"), b"\x89PNG").unwrap();
        std::fs::write(dir.join("d.docx"), b"PK\x03\x04\x00\x00").unwrap();
        let read_at = |name: &str| read(&dir.join(name).to_string_lossy()).unwrap();
        assert!(matches!(read_at("a.txt"), Reading::Text { ref text, cut: false, .. } if text == "hello"));
        assert!(matches!(read_at("b.pdf"), Reading::Document { .. }));
        assert!(matches!(read_at("c.png"), Reading::Image { ref mime, .. } if mime == "image/png"));
        assert!(matches!(read_at("d.docx"), Reading::Document { .. }));
        match read(&dir.to_string_lossy()).unwrap() {
            Reading::Folder { entries, .. } => assert_eq!(entries.len(), 4),
            other => panic!("{other:?}"),
        }
        assert!(read(&dir.join("missing.txt").to_string_lossy()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let dir = std::env::temp_dir().join(format!("lumo-live-long-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("long.md");
        std::fs::write(&file, "word ".repeat(MAX_TEXT_CHARS)).unwrap();
        match read(&file.to_string_lossy()).unwrap() {
            Reading::Text { text, cut, .. } => {
                assert!(cut);
                assert_eq!(text.chars().count(), MAX_TEXT_CHARS);
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_document_question_carries_the_file_inline() {
        let r = document_request("application/pdf", "JVBERi0=", "Qual è il totale?");
        assert_eq!(r.pointer("/contents/0/parts/0/inlineData/mimeType").unwrap(), "application/pdf");
        assert_eq!(r.pointer("/contents/0/parts/1/text").unwrap(), "Qual è il totale?");
        let answer = json!({ "candidates": [{ "content": { "parts": [
            { "text": "thinking…", "thought": true }, { "text": "Il totale è " }, { "text": "120 €." },
        ] } }] });
        assert_eq!(answer_text(&answer).as_deref(), Some("Il totale è 120 €."));
        assert_eq!(answer_text(&json!({ "candidates": [] })), None);
    }

    #[test]
    fn apps_are_picked_by_their_name() {
        let app = |name: &str| App { name: name.into(), launcher: PathBuf::from(format!("{name}.lnk")) };
        let apps = [app("Microsoft Word"), app("Word Pad Plus"), app("Spotify"), app("Visual Studio Code"), app("Code Writer")];
        assert_eq!(pick_app(&apps, "spotify").unwrap().name, "Spotify");
        assert_eq!(pick_app(&apps, "Word").unwrap().name, "Word Pad Plus"); // starts with it
        assert_eq!(pick_app(&apps, "visual studio").unwrap().name, "Visual Studio Code");
        assert_eq!(pick_app(&apps, "code").unwrap().name, "Code Writer");
        assert!(pick_app(&apps, "photoshop").is_none());
        assert!(pick_app(&apps, " ").is_none());
    }

    #[test]
    fn the_helper_is_claude_code_unless_antigravity_was_picked() {
        assert_eq!(helper_name("antigravity-cli"), "Antigravity CLI");
        assert_eq!(helper_name("claude-code"), "Claude Code");
        assert_eq!(helper_name("anything"), "Claude Code");
    }
}
