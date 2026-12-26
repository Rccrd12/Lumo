// What a project's coordinator reads itself (orchestra.rs). It never changes,
// runs or writes a file: the work is the threads'. But a quick look (what a
// thread made, what a file says, what a picture shows) needs no thread, so it
// lists, reads and searches the project's own places, read-only:
// - the threads' shared folder (workspace.rs), where they put what they make;
// - the project's folder, and its repositories where they are cloned;
// - the files the threads shared with share_file (any full path a CLI thread gave);
// - the files the user attached in the coordinator's chat (files.rs chat_dir).
// Nothing else: every path is resolved (links and junctions followed) and
// must land inside one of them. No network path is opened, no file of keys.
//
// The tools themselves are hook/src/orchestra_tools.rs `read_tools`: the API
// providers and local models get them (orchestra.rs coordinator_tools, run by
// tools.rs call_for_chat), Claude Code through lumo-hook's MCP server
// (orchestra.rs serve). A picture goes back as a picture: a model that doesn't
// see any is told so in words (local_chat.rs run_tool).

use std::path::{Path, PathBuf};

use serde_json::Value;

pub use crate::orchestra_tool_defs::{LIST_FILES, READ_FILE, READ_NAMES as NAMES, SEARCH_FILES};

/// Folders left out of a listing and a search: rebuilt, not written.
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "__pycache__", ".venv", "venv", "dist", "build", ".next"];
/// The most a read gives back, a listing names, a search finds.
const MAX_READ: usize = 20_000;
const MAX_LIST: usize = 300;
const MAX_HITS: usize = 60;
/// How many entries of each place the places' listing shows.
const MAX_TOP: usize = 25;
/// The biggest text file read, and searched.
const MAX_TEXT: u64 = 10 * 1024 * 1024;
const MAX_SEARCHED_FILE: u64 = 2 * 1024 * 1024;
/// The most files a search opens.
const MAX_SEARCHED: usize = 5_000;
/// The biggest picture: what the API providers take in a tool's answer (5 MB once in base64).
const MAX_PICTURE: u64 = 5 * 1024 * 1024 / 4 * 3;

/// Where the coordinator may read: each place with what it is, and the single
/// files the threads shared.
#[derive(Default)]
pub struct Places {
    pub places: Vec<(String, PathBuf)>,
    pub files: Vec<PathBuf>,
}

/// What a reading tool answers: its words, whether it failed, and a picture
/// (base64, its MIME type) when it read one.
pub struct Read {
    pub text: String,
    pub failed: bool,
    pub picture: Option<(String, &'static str)>,
}

/// A call of one of the coordinator's reading tools from chat `chat_id`.
/// None: not one of them, or not a coordinator's chat.
pub fn call(chat_id: &str, name: &str, input: &Value) -> Option<Read> {
    if !NAMES.contains(&name) {
        return None;
    }
    let (id, member) = crate::orchestra::parse_chat(chat_id)?;
    if member != crate::orchestra::COORDINATOR {
        return None;
    }
    let places = crate::orchestra::readable(id)?;
    Some(match run(&places, name, input) {
        Ok((text, picture)) => Read { text, failed: false, picture },
        Err(text) => Read { text, failed: true, picture: None },
    })
}

/// What the island says the coordinator is doing with one of them.
pub fn activity(name: &str, input: &Value) -> crate::claude_code::Activity {
    let field = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let named = |p: String| p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or("").to_string();
    match name {
        READ_FILE => crate::claude_code::Activity::new("read", named(field("path"))),
        SEARCH_FILES => crate::claude_code::Activity::new("search", field("text")),
        _ => crate::claude_code::Activity::new("search", named(field("path"))),
    }
}

type Answer = Result<(String, Option<(String, &'static str)>), String>;

fn run(places: &Places, name: &str, input: &Value) -> Answer {
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    match name {
        LIST_FILES => list(places, &text("path")).map(|t| (t, None)),
        READ_FILE => {
            let from = input.get("from_line").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
            let lines = input.get("lines").and_then(Value::as_u64).map(|n| n as usize);
            read(places, &text("path"), from, lines)
        }
        SEARCH_FILES => search(places, &text("text"), &text("path")).map(|t| (t, None)),
        _ => Err(crate::tools::not_offered(name)),
    }
}

/// A path as the model reads it: without Windows' `\\?\` in front.
fn shown(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or_else(|| s.to_string())
}

/// `\\server\share`, `\\?\UNC\…`, `//server`: opening one hands the server the user's Windows login.
fn is_network(path: &str) -> bool {
    let p = path.replace('/', "\\");
    (p.starts_with("\\\\") && !p.starts_with(r"\\?\") && !p.starts_with(r"\\.\")) || p.to_ascii_uppercase().starts_with(r"\\?\UNC\") || p.starts_with(r"\\.\")
}

/// The places as they are on disk (links followed), those that are there.
fn roots(places: &Places) -> Vec<PathBuf> {
    places.places.iter().filter_map(|(_, d)| std::fs::canonicalize(d).ok()).collect()
}

/// Whether the resolved `full` is inside one of the places, or is a file the threads shared.
fn allowed(places: &Places, full: &Path) -> bool {
    roots(places).iter().any(|d| full.starts_with(d)) || places.files.iter().filter_map(|f| std::fs::canonicalize(f).ok()).any(|f| f == full)
}

/// A file of keys or passwords (live.rs): inside a place, by what is under it
/// (a `.env`, a key, a `.ssh` folder), the place itself being the project's
/// (a repository cloned in Lumo's own data too); elsewhere, by its whole path.
fn is_sensitive(places: &Places, full: &Path) -> bool {
    match roots(places).iter().find_map(|d| full.strip_prefix(d).ok()) {
        Some(under) => !under.as_os_str().is_empty() && crate::live::is_sensitive(&Path::new("\\").join(under)),
        None => crate::live::is_sensitive(Path::new(&shown(full))),
    }
}

/// `path` as the model gave it, resolved: a full path inside a place (or a
/// shared file), or a path inside one of the places, the shared folder first.
fn resolve(places: &Places, path: &str) -> Result<PathBuf, String> {
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        return Err("Say which file or folder.".into());
    }
    if is_network(path) {
        return Err(format!("{path}: network paths are never opened."));
    }
    let given = Path::new(path);
    let absolute = given.is_absolute() || given.has_root();
    let tries: Vec<PathBuf> = if absolute { vec![given.to_path_buf()] } else { places.places.iter().map(|(_, d)| d.join(given)).collect() };
    for at in tries {
        let Ok(full) = std::fs::canonicalize(&at) else { continue };
        if !allowed(places, &full) {
            if absolute {
                return Err(format!("{path} is outside the project: you can read only its places (list_files says which). A thread can work on it."));
            }
            continue;
        }
        if is_sensitive(places, &full) {
            return Err(format!("{path} holds keys or passwords: Lumo never reads it."));
        }
        return Ok(full);
    }
    Err(format!("{path}: no such file or folder in the project's places (list_files lists them)."))
}

/// The files the threads shared, those of keys or passwords left out: what
/// `resolve` won't read by its path is not named or searched either.
fn shared_files(places: &Places) -> impl Iterator<Item = (&PathBuf, PathBuf)> {
    places.files.iter().filter_map(|f| Some((f, std::fs::canonicalize(f).ok()?))).filter(|(_, full)| !is_sensitive(places, full))
}

/// Whether a listing or a search goes into `name`, a folder.
fn walked(name: &str) -> bool {
    !SKIP_DIRS.contains(&name)
}

/// What is in `dir` (resolved), sorted, links and files of keys left out.
fn entries(places: &Places, dir: &Path) -> Vec<std::fs::DirEntry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut items: Vec<_> = read.flatten().filter(|i| !i.file_type().is_ok_and(|k| k.is_symlink()) && !is_sensitive(places, &i.path())).collect();
    items.sort_by_key(|i| i.file_name());
    items
}

fn list(places: &Places, path: &str) -> Result<String, String> {
    if path.trim().is_empty() {
        return Ok(list_places(places));
    }
    let start = resolve(places, path)?;
    if start.is_file() {
        return Err(format!("{path} is a file: read it with {READ_FILE}."));
    }
    let mut out = Vec::new();
    let mut stack = vec![(start.clone(), PathBuf::new())];
    while let Some((dir, rel)) = stack.pop() {
        for item in entries(places, &dir).into_iter().rev() {
            let name = item.file_name().to_string_lossy().to_string();
            let item_rel = rel.join(&name);
            let shown_rel = item_rel.to_string_lossy().replace('\\', "/");
            if item.file_type().is_ok_and(|k| k.is_dir()) {
                if walked(&name) {
                    out.push(format!("{shown_rel}/"));
                    stack.push((item.path(), item_rel));
                } else {
                    out.push(format!("{shown_rel}/ (left out)"));
                }
            } else {
                let size = item.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(format!("{shown_rel} ({size} bytes)"));
            }
            if out.len() >= MAX_LIST {
                out.sort();
                out.push("… more: list one of its folders.".to_string());
                return Ok(format!("{}:\n{}", shown(&start), out.join("\n")));
            }
        }
    }
    if out.is_empty() {
        return Ok(format!("{} is empty.", shown(&start)));
    }
    out.sort();
    Ok(format!("{}:\n{}", shown(&start), out.join("\n")))
}

/// Each place with its full path and what is at its top.
fn list_places(places: &Places) -> String {
    let mut out = Vec::new();
    for (what, dir) in &places.places {
        if !dir.is_dir() {
            out.push(format!("{what}: {} (nothing there yet)", shown(dir)));
            continue;
        }
        let items = std::fs::canonicalize(dir).map(|d| entries(places, &d)).unwrap_or_default();
        let mut top: Vec<String> = items
            .iter()
            .take(MAX_TOP)
            .map(|i| {
                let name = i.file_name().to_string_lossy().to_string();
                if i.file_type().is_ok_and(|k| k.is_dir()) {
                    format!("  {name}/")
                } else {
                    format!("  {name} ({} bytes)", i.metadata().map(|m| m.len()).unwrap_or(0))
                }
            })
            .collect();
        if items.len() > MAX_TOP {
            top.push(format!("  … {} more", items.len() - MAX_TOP));
        }
        if top.is_empty() {
            top.push("  (empty)".into());
        }
        out.push(format!("{what}: {}\n{}", shown(dir), top.join("\n")));
    }
    let shared: Vec<String> = shared_files(places).filter(|(_, full)| full.is_file()).map(|(f, _)| format!("  {}", shown(f))).collect();
    if !shared.is_empty() {
        out.push(format!("Files the threads shared:\n{}", shared.join("\n")));
    }
    out.join("\n\n")
}

/// The MIME type of a picture the models take, by its first bytes.
fn picture_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn is_picture_name(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
}

fn read(places: &Places, path: &str, from: usize, lines: Option<usize>) -> Answer {
    let full = resolve(places, path)?;
    if full.is_dir() {
        return list(places, path).map(|t| (t, None));
    }
    let len = std::fs::metadata(&full).map(|m| m.len()).map_err(|_| format!("{path}: no such file."))?;
    let name = full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if is_picture_name(&full) {
        if len > MAX_PICTURE {
            return Err(format!("{name} is a picture too big to show ({} KB, at most {} KB): a thread can look at it.", len / 1024, MAX_PICTURE / 1024));
        }
        let bytes = std::fs::read(&full).map_err(|e| format!("{path}: {e}"))?;
        let mime = picture_mime(&bytes).ok_or_else(|| format!("{name} isn't a picture that can be shown (PNG, JPEG, GIF or WebP)."))?;
        let text = format!("{name}: the picture ({} KB) comes with this answer.", len.div_ceil(1024));
        return Ok((text, Some((crate::claude::base64_for(&bytes), mime))));
    }
    let text = if full.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        crate::pdf_text::text(&full.to_string_lossy(), 2_000_000).ok_or_else(|| format!("{name}: its text can't be read (a scan, or protected): a thread can look at it."))?
    } else {
        if len > MAX_TEXT {
            return Err(format!("{name} is too big to read here ({} MB): search it with {SEARCH_FILES}, or give it to a thread.", len / 1024 / 1024));
        }
        let bytes = std::fs::read(&full).map_err(|e| format!("{path}: {e}"))?;
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return Err(format!("{name} isn't text: it can't be read here."));
        }
        String::from_utf8(bytes).map_err(|_| format!("{name} isn't text: it can't be read here."))?
    };
    numbered(&name, &text, from, lines).map(|t| (t, None))
}

/// `text` from line `from`, each line with its number, at most MAX_READ bytes.
fn numbered(name: &str, text: &str, from: usize, lines: Option<usize>) -> Result<String, String> {
    let all: Vec<&str> = text.lines().collect();
    if all.is_empty() {
        return Ok(format!("{name} is empty."));
    }
    if from > all.len() {
        return Err(format!("{name} has {} lines.", all.len()));
    }
    let mut out = String::new();
    let mut last = from - 1;
    for (i, line) in all.iter().enumerate().skip(from - 1).take(lines.unwrap_or(usize::MAX)) {
        let next = format!("{}| {line}\n", i + 1);
        if out.len() + next.len() > MAX_READ {
            // One line longer than a whole read (minified code): its start, not nothing.
            if out.is_empty() {
                let mut end = MAX_READ.min(next.len());
                while !next.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&next[..end]);
                out.push_str(&format!("\n… line {} is {} bytes long: only its start is shown.\n", i + 1, line.len()));
                last = i + 1;
            }
            break;
        }
        out.push_str(&next);
        last = i + 1;
    }
    if last < all.len() {
        out.push_str(&format!("… {} lines in all: read on from line {}.", all.len(), last + 1));
    }
    Ok(out)
}

fn search(places: &Places, words: &str, path: &str) -> Result<String, String> {
    let needle = words.trim().to_lowercase();
    if needle.is_empty() {
        return Err("Say what to find.".into());
    }
    let starts: Vec<PathBuf> = if path.trim().is_empty() {
        roots(places).into_iter().chain(shared_files(places).map(|(_, full)| full)).collect()
    } else {
        vec![resolve(places, path)?]
    };
    let mut hits = Vec::new();
    let mut opened = 0;
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = starts.into_iter().rev().collect();
    while let Some(at) = stack.pop() {
        // A place inside another (a repository in the project's folder): searched once.
        if seen.contains(&at) {
            continue;
        }
        seen.push(at.clone());
        if at.is_dir() {
            for item in entries(places, &at).into_iter().rev() {
                let name = item.file_name().to_string_lossy().to_string();
                if !item.file_type().is_ok_and(|k| k.is_dir()) || walked(&name) {
                    stack.push(item.path());
                }
            }
            continue;
        }
        if opened >= MAX_SEARCHED {
            hits.push(format!("… stopped after {MAX_SEARCHED} files: search one folder."));
            break;
        }
        if std::fs::metadata(&at).map(|m| m.len()).unwrap_or(u64::MAX) > MAX_SEARCHED_FILE || is_picture_name(&at) {
            continue;
        }
        opened += 1;
        let Ok(text) = std::fs::read_to_string(&at) else { continue };
        for (i, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                let line: String = line.trim().chars().take(200).collect();
                hits.push(format!("{}:{}: {line}", shown(&at), i + 1));
                if hits.len() >= MAX_HITS {
                    hits.push("… more: search one folder or file.".into());
                    return Ok(hits.join("\n"));
                }
            }
        }
    }
    if hits.is_empty() {
        return Ok(format!("\"{}\" is in none of the files.", words.trim()));
    }
    Ok(hits.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumo-orchestra-reads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn places_in(root: &Path) -> Places {
        let shared = root.join("shared");
        let folder = root.join("project");
        std::fs::create_dir_all(shared.join("game")).unwrap();
        std::fs::create_dir_all(folder.join("node_modules/x")).unwrap();
        std::fs::write(shared.join("game/index.html"), "<title>Snake</title>\n<canvas id=board></canvas>\n<script>let speed = 120;</script>\n").unwrap();
        std::fs::write(folder.join("README.md"), "# Project\nSpeed matters.\n").unwrap();
        std::fs::write(folder.join("node_modules/x/index.js"), "speed").unwrap();
        Places { places: vec![("The threads' shared folder".into(), shared), ("The project's folder".into(), folder)], files: Vec::new() }
    }

    #[test]
    fn it_reads_a_threads_file_by_its_place_or_its_full_path_with_line_numbers() {
        let root = temp("read");
        let places = places_in(&root);
        let (text, picture) = run(&places, READ_FILE, &json!({ "path": "game/index.html" })).unwrap();
        assert!(text.starts_with("1| <title>Snake</title>\n2| "), "{text}");
        assert!(picture.is_none());
        let full = root.join("project").join("README.md");
        let (text, _) = run(&places, READ_FILE, &json!({ "path": full.to_string_lossy(), "from_line": 2 })).unwrap();
        assert_eq!(text, "2| Speed matters.\n");
        let (text, _) = run(&places, READ_FILE, &json!({ "path": "game/index.html", "lines": 1 })).unwrap();
        assert!(text.contains("3 lines in all: read on from line 2"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_outside_the_places_is_read() {
        let root = temp("outside");
        let places = places_in(&root);
        std::fs::write(root.join("secret.txt"), "no").unwrap();
        let outside = root.join("secret.txt");
        assert!(run(&places, READ_FILE, &json!({ "path": outside.to_string_lossy() })).unwrap_err().contains("outside the project"));
        assert!(run(&places, READ_FILE, &json!({ "path": "../secret.txt" })).is_err());
        assert!(run(&places, READ_FILE, &json!({ "path": "game/../../secret.txt" })).is_err());
        assert!(run(&places, LIST_FILES, &json!({ "path": root.to_string_lossy() })).is_err());
        assert!(run(&places, READ_FILE, &json!({ "path": r"\\server\share\a.txt" })).unwrap_err().contains("network"));
        // A file of keys inside a place: neither read nor listed.
        std::fs::write(root.join("project/.env"), "KEY=1").unwrap();
        assert!(run(&places, READ_FILE, &json!({ "path": root.join("project/.env").to_string_lossy() })).unwrap_err().contains("keys"));
        assert!(!run(&places, LIST_FILES, &json!({})).unwrap().0.contains(".env"));
        // A file a thread shared from elsewhere is read, that one only.
        let mut places = places;
        places.files.push(outside.clone());
        assert_eq!(run(&places, READ_FILE, &json!({ "path": outside.to_string_lossy() })).unwrap().0, "1| no\n");
        assert!(run(&places, LIST_FILES, &json!({})).unwrap().0.contains("secret.txt"));
        assert!(run(&places, SEARCH_FILES, &json!({ "text": "no" })).unwrap().0.contains("secret.txt:1: no"));
        // One of keys, shared too: neither read, nor named, nor searched.
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        let keys = root.join("elsewhere/.env");
        std::fs::write(&keys, "TOKEN=hidden").unwrap();
        places.files.push(keys.clone());
        assert!(run(&places, READ_FILE, &json!({ "path": keys.to_string_lossy() })).unwrap_err().contains("keys"));
        assert!(!run(&places, LIST_FILES, &json!({})).unwrap().0.contains(".env"));
        assert!(run(&places, SEARCH_FILES, &json!({ "text": "hidden" })).unwrap().0.contains("none of the files"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_picture_comes_back_as_one_with_its_type_and_text_that_is_not_text_does_not() {
        let root = temp("picture");
        let places = places_in(&root);
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 16]].concat();
        std::fs::write(root.join("shared/shot.png"), &png).unwrap();
        // A JPEG named .png: its real type is said.
        std::fs::write(root.join("shared/photo.png"), [0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).unwrap();
        std::fs::write(root.join("shared/fake.jpg"), "not a picture").unwrap();
        std::fs::write(root.join("shared/data.bin"), [1u8, 0, 2, 3]).unwrap();
        let (text, picture) = run(&places, READ_FILE, &json!({ "path": "shot.png" })).unwrap();
        assert!(text.contains("comes with this answer"));
        let (data, mime) = picture.unwrap();
        assert_eq!((data.starts_with("iVBORw0KGgo"), mime), (true, "image/png"));
        assert_eq!(run(&places, READ_FILE, &json!({ "path": "photo.png" })).unwrap().1.unwrap().1, "image/jpeg");
        assert!(run(&places, READ_FILE, &json!({ "path": "fake.jpg" })).is_err());
        assert!(run(&places, READ_FILE, &json!({ "path": "data.bin" })).unwrap_err().contains("isn't text"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn it_lists_the_places_and_a_folder_and_searches_them_without_build_output() {
        let root = temp("list");
        let places = places_in(&root);
        let all = run(&places, LIST_FILES, &json!({})).unwrap().0;
        assert!(all.contains("The threads' shared folder: ") && all.contains("  game/") && all.contains("  README.md (25 bytes)"), "{all}");
        let folder = run(&places, LIST_FILES, &json!({ "path": root.join("project").to_string_lossy() })).unwrap().0;
        assert!(folder.contains("node_modules/ (left out)") && !folder.contains("index.js"), "{folder}");
        let game = run(&places, LIST_FILES, &json!({ "path": "game" })).unwrap().0;
        assert!(game.ends_with("index.html (82 bytes)"), "{game}");
        let hits = run(&places, SEARCH_FILES, &json!({ "text": "SPEED" })).unwrap().0;
        assert!(hits.contains("index.html:3: <script>let speed = 120;</script>") && hits.contains("README.md:2: Speed matters."), "{hits}");
        assert!(!hits.contains("node_modules"), "{hits}");
        assert!(run(&places, SEARCH_FILES, &json!({ "text": "speed", "path": "game" })).unwrap().0.lines().count() == 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_read_says_what_the_coordinator_is_looking_at() {
        assert_eq!(activity(READ_FILE, &json!({ "path": "C:\\p\\game\\index.html" })).detail, "index.html");
        assert_eq!(activity(SEARCH_FILES, &json!({ "text": "speed" })).kind, "search");
    }
}
