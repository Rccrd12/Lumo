// A folder of its own for each chat with a local model, where the model works
// on copies: it copies a file or a folder of the computer in (the original is
// only read), then reads, searches, writes, edits and deletes what is in there,
// and nothing outside it. Every path a model names is checked to stay inside:
// no "..", no drive or root, no link or junction on the way.
//
// The user finds what changed in the chat's files (`chat-file` events), and
// writes a copy over its original with a click (`workspace_put_back`), its
// differences seen first.
//
// %LOCALAPPDATA%\com.rccrd12.lumo\workspaces\<chat>; deleted with the chat.
// What was copied from where (the manifest) is kept beside it, in
// workspaces\<chat>.copies.json: outside the folder, where no tool reaches,
// so a model can't change where "Write it over the original" writes.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const COPY: &str = "workspace_copy";
pub const LIST: &str = "workspace_list";
pub const READ: &str = "workspace_read";
pub const SEARCH: &str = "workspace_search";
pub const WRITE: &str = "workspace_write";
pub const EDIT: &str = "workspace_edit";
pub const DELETE: &str = "workspace_delete";

pub const NAMES: [&str; 7] = [COPY, LIST, READ, SEARCH, WRITE, EDIT, DELETE];
/// The ones that change nothing in the folder but what is copied in: Plan only keeps them.
pub const READS: [&str; 4] = [COPY, LIST, READ, SEARCH];

/// The biggest file copied in, and the most a folder copies.
const MAX_FILE: u64 = 50 * 1024 * 1024;
const MAX_FILES: usize = 2_000;
const MAX_BYTES: u64 = 300 * 1024 * 1024;
/// Folders a copy of a project leaves out: rebuilt, not written.
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "__pycache__", ".venv", "venv", "dist", "build", ".next"];
/// The most a read gives back, a listing names, a search finds.
const MAX_READ: usize = 20_000;
const MAX_LIST: usize = 300;
const MAX_HITS: usize = 60;
/// The name the manifest had inside the folder before it moved beside it:
/// still never listed nor touched by the model.
const MANIFEST: &str = ".lumo-copies.json";
/// The manifest beside the folder: `<chat>` + this.
const MANIFEST_SUFFIX: &str = ".copies.json";

/// What the model is told the folder is for, in each tool's words.
const ABOUT: &str = "Your own folder for this chat: you can't read or change the user's files, only copies of them here.";

/// The tools, as the chat's API providers take them: id, the words the model
/// reads, and the schema of the input.
pub fn api_tools() -> Vec<(String, String, Value)> {
    let path = |what: &str| json!({ "type": "string", "description": what });
    vec![
        (
            COPY.into(),
            format!("{ABOUT} Copies a file or a folder of the user's computer into it, by its full path (C:\\Users\\…), and says where the copy is. The original is only read. A folder leaves out .git, node_modules and build output. Copy before you read or change anything; a file already copied is not copied again."),
            json!({ "type": "object", "properties": { "path": path("The full path of the file or folder on the computer.") }, "required": ["path"] }),
        ),
        (
            LIST.into(),
            format!("{ABOUT} Lists what is in it (or in one of its folders), with sizes, and which copies you changed."),
            json!({ "type": "object", "properties": { "path": path("A folder in it; empty for all of it.") } }),
        ),
        (
            READ.into(),
            format!("{ABOUT} Reads a file in it, with line numbers. A long file is read in parts: give the line to start from."),
            json!({ "type": "object", "properties": {
                "path": path("The file, as workspace_copy or workspace_list name it."),
                "from_line": { "type": "integer", "description": "The first line to read (1 is the first)." },
                "lines": { "type": "integer", "description": "How many lines." }
            }, "required": ["path"] }),
        ),
        (
            SEARCH.into(),
            format!("{ABOUT} Finds the lines of its text files that hold some words (any case)."),
            json!({ "type": "object", "properties": {
                "text": { "type": "string", "description": "The words to find." },
                "path": path("Only in this file or folder of it.")
            }, "required": ["text"] }),
        ),
        (
            WRITE.into(),
            format!("{ABOUT} Writes a whole file in it, new or over a copy. After changing a copy, tell the user that the copy changed, not their file, and that the chat's files list it with a button to put it back."),
            json!({ "type": "object", "properties": {
                "path": path("The file, in the folder."),
                "content": { "type": "string", "description": "All of the file's text." }
            }, "required": ["path", "content"] }),
        ),
        (
            EDIT.into(),
            format!("{ABOUT} Replaces a piece of a file in it: `old` must be found once, exactly as written (read the file first). Tell the user afterwards that the copy changed, not their file."),
            json!({ "type": "object", "properties": {
                "path": path("The file, in the folder."),
                "old": { "type": "string", "description": "The text there now." },
                "new": { "type": "string", "description": "What it becomes." },
                "all": { "type": "boolean", "description": "Every time it is found, not once." }
            }, "required": ["path", "old", "new"] }),
        ),
        (
            DELETE.into(),
            format!("{ABOUT} Deletes a file or a folder in it (never the user's own)."),
            json!({ "type": "object", "properties": { "path": path("The file or folder, in the folder.") }, "required": ["path"] }),
        ),
    ]
}

/// What the island says the model is doing with a tool of the folder.
pub fn activity(id: &str, input: &Value) -> crate::claude_code::Activity {
    let named = |key: &str| {
        let p = input.get(key).and_then(Value::as_str).unwrap_or("");
        p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or("").to_string()
    };
    match id {
        COPY | READ => crate::claude_code::Activity::new("read", named("path")),
        WRITE | EDIT => crate::claude_code::Activity::new("edit", named("path")),
        SEARCH => crate::claude_code::Activity::new("search", input.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
        _ => crate::claude_code::Activity::new("tool", crate::claude_code::pretty_tool(id)),
    }
}

/// The user's own folders as they are on this computer (OneDrive's when it
/// holds them), for the model's instructions.
pub fn folders_note() -> String {
    let home = crate::platform::home_dir();
    let mut found = vec![format!("home {}", home.display())];
    for name in ["Desktop", "Documents", "Downloads", "Pictures"] {
        let at = [home.join("OneDrive").join(name), home.join(name)].into_iter().find(|p| p.is_dir());
        if let Some(at) = at {
            found.push(format!("{name} {}", at.display()));
        }
    }
    format!(" The user's folders on this computer: {}. Use these paths as they are; never guess one from the user's name.", found.join(", "))
}

/// A path that isn't there: what its folder holds instead, so the model can
/// pick the right name (or what the nearest folder that is there holds).
fn not_found(path: &Path) -> String {
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.is_dir() {
            let mut names: Vec<String> = std::fs::read_dir(d)
                .map(|r| r.flatten().map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if e.file_type().is_ok_and(|k| k.is_dir()) { format!("{n}\\") } else { n }
                }).collect())
                .unwrap_or_default();
            names.sort_by_key(|n| n.to_lowercase());
            let more = names.len().saturating_sub(80);
            names.truncate(80);
            let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
            return format!("{} doesn't exist. {} holds: {}{tail}.", path.display(), d.display(), if names.is_empty() { "nothing".into() } else { names.join(", ") });
        }
        dir = d.parent();
    }
    format!("{} doesn't exist, or can't be read.", path.display())
}

/// The chat's folder: an orchestra's members share one (orchestra.rs).
pub fn dir(chat: &str) -> PathBuf {
    root().join(safe_id(&crate::orchestra::shared_folder(chat)))
}

fn root() -> PathBuf {
    crate::platform::local_dir().join("workspaces")
}

/// What a change to `path` is, for chat `chat`: in its own folder of copies,
/// "edited" is a copy of a file of the computer, which can be shown against
/// its original and put back; a file made there stays "created" whoever
/// changes it later (a CLI's edit, a command), as `touched_kind` says for the
/// folder's own tools. A project's shared folder (orchestra.rs) and the rest
/// of the computer keep the kind they were told.
pub fn kind_for(chat: &str, kind: &'static str, path: &str) -> &'static str {
    if kind != "edited" || crate::orchestra::shared_folder(chat) != chat {
        return kind;
    }
    Workspace::new(dir(chat)).kind_of_change(kind, path)
}

/// `path` inside `dir`, with forward slashes, as the manifest writes it:
/// letter case (ASCII, so the lengths hold) and slashes aside, as Windows
/// reads a path.
fn rel_in(dir: &Path, path: &str) -> Option<String> {
    let norm = |p: &str| p.trim().replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
    let base = norm(&dir.to_string_lossy());
    let full = path.trim().replace('\\', "/").trim_end_matches('/').to_string();
    let rest = norm(&full).strip_prefix(&base)?.strip_prefix('/')?.len();
    (rest > 0).then(|| full[full.len() - rest..].to_string())
}

pub(crate) fn safe_id(chat: &str) -> String {
    let id: String = chat.chars().take(80).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if id.is_empty() { "chat".into() } else { id }
}

/// A call from the chat `chat`: what goes back to the model, whether it
/// failed, and the file it touched (the chat lists it: "read" for a copy,
/// "edited" or "created").
pub fn call(chat: &str, id: &str, input: &Value) -> (String, bool, Vec<(&'static str, PathBuf)>) {
    let ws = Workspace::new(dir(chat));
    match ws.run(id, input) {
        Ok((text, touched)) => (text, false, touched),
        Err(e) => (e, true, Vec::new()),
    }
}

/// The chat's folder goes with the chat.
pub fn delete(chat: &str) {
    let d = dir(chat);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_file(manifest_of(&d));
}

/// Where the manifest of the folder `dir` is: beside it, never in it.
fn manifest_of(dir: &Path) -> PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "chat".into());
    dir.with_file_name(format!("{name}{MANIFEST_SUFFIX}"))
}

/// Windows reads some names as something else: a stream ("a.txt:x"), a
/// device ("con", "nul.txt", "com1"), the same name without its trailing dots
/// or spaces ("notes.txt."), a short 8.3 name ("NOTES~1.TXT"), characters a
/// file name can't have.
fn plain_name(s: &str) -> bool {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| matches!(c, '0'..='9' | '¹' | '²' | '³')));
    let short = s.char_indices().any(|(i, c)| c == '~' && s[i + 1..].starts_with(|d: char| d.is_ascii_digit()));
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.chars().any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        && !DEVICES.contains(&stem.as_str())
        && !numbered("com")
        && !numbered("lpt")
        && !short
}

/// `name` as copy_in gives it in the folder: one `inside` accepts, so the
/// copy can be read and changed. `Report~2023.docx` is `Report-2023.docx`
/// (a `~` and a digit read as a short name), `proj.` is `proj`.
fn reachable_name(name: &str) -> String {
    if plain_name(name) {
        return name.to_string();
    }
    let name = name.replace('~', "-");
    let name = name.trim_end_matches(['.', ' ']);
    if plain_name(name) {
        name.to_string()
    } else {
        format!("_{name}")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Entry {
    /// In the folder, with forward slashes.
    copy: String,
    /// Where it came from.
    original: String,
    /// The copy as it came in (FNV-1a of its bytes), to tell what changed.
    hash: u64,
}

/// A copy that is no longer what was copied, or a file the model made (what
/// the tests check the manifest against).
#[cfg(test)]
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// The copy, its full path.
    pub path: String,
    /// The file it came from; None for one the model made.
    pub original: Option<String>,
}

struct Workspace {
    dir: PathBuf,
    manifest: PathBuf,
}

/// Text a model copied from workspace_read with its line numbers on every
/// line (`    7| text`, counting up): the text without them. None for any other.
fn without_line_numbers(content: &str) -> Option<String> {
    if content.lines().count() < 2 {
        return None;
    }
    numbered_lines(content)
}

/// The text without the `N| ` of workspace_read at the start of every line
/// (numbered one after the other), if each has one: one line is enough.
fn numbered_lines(content: &str) -> Option<String> {
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return None;
    }
    let mut plain = Vec::with_capacity(lines.len());
    let mut next: Option<u64> = None;
    for line in lines {
        let line = line.trim_start();
        let bar = line.find('|')?;
        let n: u64 = line[..bar].parse().ok()?;
        if next.is_some_and(|want| want != n) {
            return None;
        }
        next = Some(n + 1);
        // workspace_read writes `7| text`: data separated by `|` (`7|Anna|30`)
        // has no space after it, and keeps its first column.
        let rest = &line[bar + 1..];
        if !rest.is_empty() && !rest.starts_with(' ') {
            return None;
        }
        plain.push(rest.strip_prefix(' ').unwrap_or(rest));
    }
    let mut text = plain.join("\n");
    if content.ends_with('\n') {
        text.push('\n');
    }
    Some(text)
}

/// What a copy made in the folder, taken away again when the copy doesn't
/// finish (dropped while it still holds it).
struct Undo(Option<PathBuf>);

impl Drop for Undo {
    fn drop(&mut self) {
        if let Some(at) = self.0.take() {
            let _ = if at.is_dir() { std::fs::remove_dir_all(&at) } else { std::fs::remove_file(&at) };
        }
    }
}

/// What a tool says, and the files it touched (their kind, for the chat's files).
type Done = (String, Vec<(&'static str, PathBuf)>);

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

fn hash_of(path: &Path) -> Option<u64> {
    std::fs::read(path).ok().map(|b| fnv(&b))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn rel_string(rel: &Path) -> String {
    rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/")
}

impl Workspace {
    fn new(dir: PathBuf) -> Self {
        Workspace { manifest: manifest_of(&dir), dir }
    }

    fn manifest(&self) -> Vec<Entry> {
        std::fs::read_to_string(&self.manifest).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save_manifest(&self, entries: &[Entry]) -> Result<(), String> {
        let text = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
        std::fs::write(&self.manifest, text).map_err(|e| e.to_string())
    }

    /// `path`, as a model names it, inside the folder: relative, or the
    /// folder's own full path before it. None for anything that leaves it.
    fn inside(&self, path: &str) -> Result<(PathBuf, PathBuf), String> {
        let path = path.trim().trim_matches('"');
        let given = Path::new(path);
        let rel: PathBuf = if given.is_absolute() || given.has_root() {
            let own = given.strip_prefix(&self.dir).ok().or_else(|| {
                // The folder written another way (case, / for \\): where it ends in
                // `path` itself, which lowercasing may make longer or shorter, and
                // only at a separator (`chat10` is not inside `chat1`).
                let dir = self.dir.to_string_lossy().replace('/', "\\").to_lowercase();
                let dir = dir.trim_end_matches('\\');
                (1..=path.len())
                    .filter(|&i| path.is_char_boundary(i))
                    .find(|&i| path[..i].replace('/', "\\").to_lowercase() == dir)
                    .map(|i| &path[i..])
                    .filter(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
                    .map(Path::new)
            });
            match own {
                Some(rel) => rel.components().filter(|c| !matches!(c, Component::RootDir)).collect(),
                None => return Err(format!("{path} is outside your folder: copy it in first with {COPY}.")),
            }
        } else {
            given.to_path_buf()
        };
        let mut clean = PathBuf::new();
        for c in rel.components() {
            match c {
                Component::Normal(part) => {
                    let s = part.to_string_lossy();
                    if !plain_name(&s) || s.eq_ignore_ascii_case(MANIFEST) {
                        return Err(format!("{path}: not a name in your folder."));
                    }
                    clean.push(part);
                }
                Component::CurDir => {}
                _ => return Err(format!("{path} is outside your folder.")),
            }
        }
        // No link or junction on the way, to anywhere.
        let mut at = self.dir.clone();
        for part in clean.components() {
            at.push(part);
            if is_link(&at) {
                return Err(format!("{path} goes through a link: not followed."));
            }
        }
        Ok((self.dir.join(&clean), clean))
    }

    fn run(&self, id: &str, input: &Value) -> Result<Done, String> {
        let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        match id {
            COPY => self.copy_in(&text("path")),
            LIST => self.list(&text("path")).map(|t| (t, Vec::new())),
            READ => {
                let from = input.get("from_line").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
                let lines = input.get("lines").and_then(Value::as_u64).map(|n| n as usize);
                self.read(&text("path"), from, lines).map(|t| (t, Vec::new()))
            }
            SEARCH => self.search(&text("text"), &text("path")).map(|t| (t, Vec::new())),
            WRITE => self.write(&text("path"), &text("content")),
            EDIT => self.edit(&text("path"), &text("old"), &text("new"), input.get("all").and_then(Value::as_bool).unwrap_or(false)),
            DELETE => self.delete(&text("path")).map(|t| (t, Vec::new())),
            _ => Err(format!("Unknown tool: {id}")),
        }
    }

    fn copy_in(&self, source: &str) -> Result<Done, String> {
        let source = source.trim().trim_matches('"');
        let from = Path::new(source);
        // A network path (\\server\share, \\?\UNC\…, \\.\device) is not
        // even looked at: opening it hands the server the user's Windows login.
        if source.chars().take(2).filter(|c| matches!(c, '\\' | '/')).count() == 2 {
            return Err(format!("{source}: only files on this computer can be copied, not network paths."));
        }
        if !from.is_absolute() {
            return Err(format!("{source}: give the full path of the file or folder on the computer."));
        }
        // Keys, passwords, recovery codes, browser profiles: never copied (live.rs).
        // As written, and where Windows takes it (a link, a junction, `.ssh.`).
        let real = crate::file_moves::real_path(from);
        if crate::live::is_sensitive(from) || crate::live::is_sensitive(&real) {
            return Err(format!("{source} holds keys or passwords: Lumo never copies it."));
        }
        let meta = std::fs::metadata(from).map_err(|_| not_found(from))?;
        let mut entries = self.manifest();
        // Copied already: the copy, perhaps changed, stays as it is.
        // For a folder, a file of it copied with it (`proj (2)/src/a.rs` from
        // `proj/src/a.rs`), not one copied on its own (`a.rs`): the folder's
        // copy, where it is.
        let copied = |e: &Entry| -> Option<String> {
            if Path::new(&e.original) == from {
                return Some(e.copy.clone());
            }
            if !meta.is_dir() {
                return None;
            }
            let inner = rel_string(Path::new(&e.original).strip_prefix(from).ok()?);
            let top = e.copy.strip_suffix(&inner)?.strip_suffix('/')?;
            (!top.is_empty()).then(|| top.to_string())
        };
        if let Some(top) = entries.iter().find_map(copied) {
            return Ok((format!("Already copied: {top} (your changes to it are kept)."), Vec::new()));
        }
        let name = from.file_name().map(|n| reachable_name(&n.to_string_lossy())).unwrap_or_else(|| "copy".into());
        let mut top = PathBuf::from(&name);
        let mut fresh = false;
        for n in 2..1000 {
            if !self.dir.join(&top).exists() {
                fresh = true;
                break;
            }
            let p = Path::new(&name);
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            top = PathBuf::from(match p.extension() {
                Some(ext) if !meta.is_dir() => format!("{stem} ({n}).{}", ext.to_string_lossy()),
                _ => format!("{name} ({n})"),
            });
        }
        // A copy that stops halfway (too big, a file that can't be read) leaves
        // nothing behind: no copy the manifest doesn't know, no `proj (2)` next time.
        let mut undo = Undo(fresh.then(|| self.dir.join(&top)));
        let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
        if meta.is_dir() {
            let mut total = 0u64;
            let mut stack = vec![(from.to_path_buf(), top.clone())];
            while let Some((src, rel)) = stack.pop() {
                let Ok(read) = std::fs::read_dir(&src) else { continue };
                std::fs::create_dir_all(self.dir.join(&rel)).map_err(|e| e.to_string())?;
                for item in read.flatten() {
                    let path = item.path();
                    let Ok(kind) = item.file_type() else { continue };
                    let item_name = item.file_name().to_string_lossy().to_string();
                    let item_name = if SKIP_DIRS.contains(&item_name.as_str()) { item_name } else { reachable_name(&item_name) };
                    // Two names that become one (`a~1`, `a-1`): the second isn't copied over the first.
                    if files.iter().any(|(_, r)| *r == rel.join(&item_name)) || stack.iter().any(|(_, r)| *r == rel.join(&item_name)) {
                        continue;
                    }
                    if kind.is_symlink() || crate::live::is_sensitive(&path) {
                        continue;
                    }
                    if kind.is_dir() {
                        if !SKIP_DIRS.contains(&item_name.as_str()) {
                            stack.push((path, rel.join(&item_name)));
                        }
                        continue;
                    }
                    let len = item.metadata().map(|m| m.len()).unwrap_or(0);
                    if len > MAX_FILE {
                        continue;
                    }
                    total += len;
                    if files.len() >= MAX_FILES || total > MAX_BYTES {
                        return Err(format!("{source} is too big to copy whole (past {MAX_FILES} files or {} MB): copy the folders or files you need.", MAX_BYTES / 1024 / 1024));
                    }
                    files.push((path, rel.join(&item_name)));
                }
            }
        } else {
            if meta.len() > MAX_FILE {
                return Err(format!("{source} is too big to copy (past {} MB).", MAX_FILE / 1024 / 1024));
            }
            files.push((from.to_path_buf(), top.clone()));
        }
        for (src, rel) in &files {
            let to = self.dir.join(rel);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(src, &to).map_err(|e| format!("{}: {e}", src.display()))?;
            entries.push(Entry { copy: rel_string(rel), original: src.to_string_lossy().to_string(), hash: hash_of(&to).unwrap_or(0) });
        }
        self.save_manifest(&entries)?;
        undo.0 = None;
        let top_name = rel_string(&top);
        let what = if meta.is_dir() { format!("{} files", files.len()) } else { "the file".into() };
        let touched = if meta.is_dir() { Vec::new() } else { vec![("read", self.dir.join(&top))] };
        Ok((format!("Copied {what} to {top_name} in your folder. Work on it there: {source} stays as it was. Read it (workspace_read, or workspace_list for a folder) before you answer about it or change it."), touched))
    }

    fn changed(&self, entries: &[Entry], rel: &str, full: &Path) -> Option<bool> {
        entries.iter().find(|e| e.copy == rel).map(|e| hash_of(full) != Some(e.hash))
    }

    fn list(&self, path: &str) -> Result<String, String> {
        let (start, rel) = if path.trim().is_empty() { (self.dir.clone(), PathBuf::new()) } else { self.inside(path)? };
        if !start.is_dir() {
            return Err(format!("{path}: no such folder in your folder."));
        }
        let entries = self.manifest();
        let mut out = Vec::new();
        let mut stack = vec![(start, rel)];
        while let Some((dir, rel)) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            let mut items: Vec<_> = read.flatten().collect();
            items.sort_by_key(|i| i.file_name());
            for item in items.into_iter().rev() {
                let name = item.file_name().to_string_lossy().to_string();
                if name == MANIFEST || item.file_type().is_ok_and(|k| k.is_symlink()) {
                    continue;
                }
                let item_rel = rel.join(&name);
                if item.file_type().is_ok_and(|k| k.is_dir()) {
                    out.push(format!("{}/", rel_string(&item_rel)));
                    stack.push((item.path(), item_rel));
                } else {
                    let size = item.metadata().map(|m| m.len()).unwrap_or(0);
                    let note = match self.changed(&entries, &rel_string(&item_rel), &item.path()) {
                        Some(true) => " (changed)",
                        Some(false) => "",
                        None => " (new)",
                    };
                    out.push(format!("{} ({size} bytes){note}", rel_string(&item_rel)));
                }
                if out.len() >= MAX_LIST {
                    out.push("…".into());
                    return Ok(out.join("\n"));
                }
            }
        }
        if out.is_empty() {
            return Ok(format!("Your folder is empty: copy a file or a folder in with {COPY}."));
        }
        out.sort();
        Ok(out.join("\n"))
    }

    fn read(&self, path: &str, from: usize, lines: Option<usize>) -> Result<String, String> {
        let (full, _) = self.inside(path)?;
        if full.is_dir() {
            return self.list(path);
        }
        let text = if full.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            crate::pdf_text::text(&full.to_string_lossy(), 2_000_000).ok_or_else(|| format!("{path}: its text can't be read (a scan, or protected)."))?
        } else {
            let bytes = std::fs::read(&full).map_err(|_| format!("{path}: no such file in your folder."))?;
            String::from_utf8(bytes).map_err(|_| format!("{path} isn't text: it can't be read here."))?
        };
        let all: Vec<&str> = text.lines().collect();
        if from > all.len().max(1) {
            return Err(format!("{path} has {} lines.", all.len()));
        }
        let mut out = String::new();
        let mut last = from - 1;
        for (i, line) in all.iter().enumerate().skip(from - 1).take(lines.unwrap_or(usize::MAX)) {
            // Unpadded: a model that copies the text back drops "7| " and keeps no spaces.
            let next = format!("{}| {line}\n", i + 1);
            if out.len() + next.len() > MAX_READ {
                // A line longer than a whole read (minified code, JSON on one
                // line): its start, rather than nothing and the same read again.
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

    fn search(&self, words: &str, path: &str) -> Result<String, String> {
        let needle = words.trim().to_lowercase();
        if needle.is_empty() {
            return Err("Say what to find.".into());
        }
        let (start, rel) = if path.trim().is_empty() { (self.dir.clone(), PathBuf::new()) } else { self.inside(path)? };
        let mut hits = Vec::new();
        let mut stack = vec![(start, rel)];
        while let Some((at, rel)) = stack.pop() {
            if at.is_file() {
                let Ok(text) = std::fs::read_to_string(&at) else { continue };
                for (i, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        let line: String = line.trim().chars().take(200).collect();
                        hits.push(format!("{}:{}: {line}", rel_string(&rel), i + 1));
                        if hits.len() >= MAX_HITS {
                            hits.push("…".into());
                            return Ok(hits.join("\n"));
                        }
                    }
                }
                continue;
            }
            let Ok(read) = std::fs::read_dir(&at) else { continue };
            for item in read.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                if name != MANIFEST && !item.file_type().is_ok_and(|k| k.is_symlink()) {
                    stack.push((item.path(), rel.join(name)));
                }
            }
        }
        Ok(if hits.is_empty() { format!("\"{words}\" is nowhere in your folder.") } else { hits.join("\n") })
    }

    /// `kind_for` in this folder.
    fn kind_of_change(&self, kind: &'static str, path: &str) -> &'static str {
        match rel_in(&self.dir, path) {
            Some(rel) if kind == "edited" && !self.manifest().iter().any(|e| e.copy.eq_ignore_ascii_case(&rel)) => "created",
            _ => kind,
        }
    }

    fn touched_kind(&self, rel: &Path) -> &'static str {
        if self.manifest().iter().any(|e| e.copy == rel_string(rel)) { "edited" } else { "created" }
    }

    fn write(&self, path: &str, content: &str) -> Result<Done, String> {
        let (full, rel) = self.inside(path)?;
        if rel.as_os_str().is_empty() || full.is_dir() {
            return Err(format!("{path} is a folder: name a file."));
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // The line numbers of workspace_read copied into the text go.
        let (content, numbered) = match without_line_numbers(content) {
            Some(plain) => (plain, true),
            None => (content.to_string(), false),
        };
        std::fs::write(&full, &content).map_err(|e| e.to_string())?;
        let kind = self.touched_kind(&rel);
        let note = if numbered { ", the line numbers of workspace_read left out" } else { "" };
        Ok((format!("Wrote {} in your folder ({} bytes{note}).", rel_string(&rel), content.len()), vec![(kind, full)]))
    }

    fn edit(&self, path: &str, old: &str, new: &str, all: bool) -> Result<Done, String> {
        let (full, rel) = self.inside(path)?;
        let text = std::fs::read_to_string(&full).map_err(|_| format!("{path}: no such text file in your folder."))?;
        if old.is_empty() {
            return Err("Say the text to replace.".into());
        }
        let mut found = text.matches(old).count();
        // The line numbers of workspace_read copied into the text to replace
        // (and so likely into the new one): without them.
        let plain = if found == 0 { numbered_lines(old).map(|o| (o, numbered_lines(new).unwrap_or_else(|| new.to_string()))) } else { None };
        let (old, new) = match &plain {
            Some((o, n)) if !o.is_empty() && text.contains(o.as_str()) => {
                found = text.matches(o.as_str()).count();
                (o.as_str(), n.as_str())
            }
            _ => (old, new),
        };
        if found == 0 {
            return Err(format!("{path} doesn't hold that text: read it again and copy it exactly, without the line numbers."));
        }
        if found > 1 && !all {
            return Err(format!("{path} holds that text {found} times: give more of it around, or all: true."));
        }
        let changed = if all { text.replace(old, new) } else { text.replacen(old, new, 1) };
        std::fs::write(&full, changed).map_err(|e| e.to_string())?;
        let kind = self.touched_kind(&rel);
        Ok((format!("Changed {} in your folder ({} {}).", rel_string(&rel), found.min(if all { found } else { 1 }), if found == 1 || !all { "place" } else { "places" }), vec![(kind, full)]))
    }

    fn delete(&self, path: &str) -> Result<String, String> {
        let (full, rel) = self.inside(path)?;
        if rel.as_os_str().is_empty() {
            return Err("Name what to delete in your folder.".into());
        }
        if full.is_dir() {
            std::fs::remove_dir_all(&full).map_err(|e| e.to_string())?;
        } else {
            std::fs::remove_file(&full).map_err(|_| format!("{path}: no such file in your folder."))?;
        }
        let gone = rel_string(&rel);
        let entries: Vec<Entry> = self.manifest().into_iter().filter(|e| e.copy != gone && !e.copy.starts_with(&format!("{gone}/"))).collect();
        self.save_manifest(&entries)?;
        Ok(format!("Deleted {gone} from your folder (never the user's own)."))
    }

    #[cfg(test)]
    fn changes(&self) -> Vec<Change> {
        let entries = self.manifest();
        let mut out = Vec::new();
        let mut stack = vec![(self.dir.clone(), PathBuf::new())];
        while let Some((at, rel)) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&at) else { continue };
            for item in read.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                if name == MANIFEST || item.file_type().is_ok_and(|k| k.is_symlink()) {
                    continue;
                }
                let item_rel = rel.join(&name);
                if item.file_type().is_ok_and(|k| k.is_dir()) {
                    stack.push((item.path(), item_rel));
                    continue;
                }
                let key = rel_string(&item_rel);
                match entries.iter().find(|e| e.copy == key) {
                    Some(e) if hash_of(&item.path()) != Some(e.hash) => out.push(Change { path: item.path().to_string_lossy().to_string(), original: Some(e.original.clone()) }),
                    Some(_) => {}
                    None => out.push(Change { path: item.path().to_string_lossy().to_string(), original: None }),
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn entry_of(&self, copy: &Path) -> Option<(Entry, PathBuf)> {
        let rel = copy.strip_prefix(&self.dir).ok()?;
        let key = rel_string(rel);
        self.manifest().into_iter().find(|e| e.copy == key).map(|e| (e, rel.to_path_buf()))
    }

    /// The copy against its original, as the user is shown them; None for a
    /// file with no original.
    fn diff(&self, copy: &Path) -> Result<Option<Diff>, String> {
        let Some((entry, _)) = self.entry_of(copy) else { return Ok(None) };
        let was = std::fs::read(&entry.original).ok();
        let now = std::fs::read(copy).map_err(|e| e.to_string())?;
        let seen = seen_mark(was.as_deref(), &now);
        let before = was.and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        let after = String::from_utf8(now).map_err(|_| crate::i18n::t("This copy isn't text: its changes can't be shown."))?;
        let (lines, numbers) = diff_numbered(&before, &after);
        let mut text: String = after.chars().take(DIFF_TEXT).collect();
        if text.len() < after.len() {
            text.push('…');
        }
        let mut was: String = before.chars().take(DIFF_TEXT).collect();
        if was.len() < before.len() {
            was.push('…');
        }
        Ok(Some(Diff { original: entry.original, lines, numbers, before_lines: before.lines().count(), after_lines: after.lines().count(), text, before: was, seen }))
    }

    /// The copy over its original, after the user's click. `seen` is the mark
    /// of the differences they clicked under: with either file changed since,
    /// nothing is written, and they look at them again first.
    fn put_back(&self, copy: &Path, seen: &str) -> Result<(), String> {
        let (entry, _) = self.entry_of(copy).ok_or_else(|| crate::i18n::t("This file wasn't copied from the computer: there's nowhere to put it back."))?;
        let original = Path::new(&entry.original);
        let bytes = std::fs::read(copy).map_err(|e| e.to_string())?;
        if seen_mark(std::fs::read(original).ok().as_deref(), &bytes) != seen {
            return Err(crate::i18n::t(CHANGED_SINCE));
        }
        if let Some(parent) = original.parent().filter(|_| !original.exists()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(original, &bytes).map_err(|e| e.to_string())?;
        // In place again: no longer a change.
        let key = entry.copy.clone();
        let entries: Vec<Entry> = self.manifest().into_iter().map(|mut e| {
            if e.copy == key {
                e.hash = fnv(&bytes);
            }
            e
        }).collect();
        self.save_manifest(&entries)?;
        Ok(())
    }
}

/// The copy and its original, line by line, for the user to see before
/// putting it back: `-` the original's lines, `+` the copy's.
/// None for a file the model made: there is no original to show it against.
#[tauri::command(async)]
pub fn workspace_diff(chat: String, path: String) -> Result<Option<Diff>, String> {
    Workspace::new(dir(&chat)).diff(Path::new(&path))
}

/// Writes the copy over its original, after the user's click on the
/// differences marked `seen`.
#[tauri::command(async)]
pub fn workspace_put_back(chat: String, path: String, seen: String) -> Result<(), String> {
    Workspace::new(dir(&chat)).put_back(Path::new(&path), &seen)
}

/// The chat is deleted, or left Past chats (`reason` "left"): its folder too.
#[tauri::command(async)]
pub fn workspace_delete(chat: String, reason: Option<String>) {
    delete(&chat);
    // "Allow for this chat" of its commands goes with it (terminal.rs), and
    // what it was allowed on this PC and of the user's tools, its commands
    // left running in the background too (pc_tools.rs, tools.rs).
    crate::terminal::forget(&chat);
    crate::pc_tools::forget(&chat);
    crate::tools::forget_chat(&chat);
    crate::outside::forget(&chat);
    let reason = if reason.as_deref() == Some("left") { "left Past chats" } else { "chat deleted" };
    // Its files are saved a last time in its backup, kept for the days picked (backup.rs)…
    crate::backup::chat_deleted(&chat, reason);
    // …and its folder in the inbox goes to the Recycle Bin, with what it was
    // sent and its AI wrote (files.rs).
    crate::files::delete_chat_folder(&chat, reason);
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub original: String,
    /// " line", "-line", "+line", or "…" where unchanged lines are left out.
    pub lines: Vec<String>,
    /// Each line's number: in the original for "-", in the copy otherwise (0 for "…").
    pub numbers: Vec<usize>,
    /// How many lines the original and the copy have.
    pub before_lines: usize,
    pub after_lines: usize,
    /// The copy's text and the original's, at most DIFF_TEXT characters each:
    /// what is shown when the copy is rewritten.
    pub text: String,
    pub before: String,
    /// Which original and which copy these are (`seen_mark`), given back with the click.
    pub seen: String,
}

/// Said instead of writing over an original that isn't the one shown.
const CHANGED_SINCE: &str = crate::i18n::n_("The file changed in the meantime. These are the differences now.");

/// The mark of an original (None when it is gone) and of its copy, as they
/// are now: another one means the user hasn't seen these.
fn seen_mark(original: Option<&[u8]>, copy: &[u8]) -> String {
    format!("{}-{:x}", original.map_or_else(|| "gone".to_string(), |b| format!("{:x}", fnv(b))), fnv(copy))
}

/// The most lines compared line by line; past it, the whole of each is shown.
const DIFF_MAX: usize = 3_000;
/// The most characters of the copy's text sent along with its differences.
const DIFF_TEXT: usize = 20_000;

#[cfg(test)]
fn diff_lines(before: &str, after: &str) -> Vec<String> {
    diff_numbered(before, after).0
}

fn diff_numbered(before: &str, after: &str) -> (Vec<String>, Vec<usize>) {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    if a.len() > DIFF_MAX || b.len() > DIFF_MAX {
        let lines = a.iter().map(|l| format!("-{l}")).chain(b.iter().map(|l| format!("+{l}"))).take(2 * DIFF_MAX).collect();
        let numbers = (1..=a.len()).chain(1..=b.len()).take(2 * DIFF_MAX).collect();
        return (lines, numbers);
    }
    // The longest common lines (LCS), then the edit script.
    let mut lcs = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1].saturating_add(1) } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut script = Vec::new();
    let mut numbers = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            script.push(format!(" {}", a[i]));
            i += 1;
            j += 1;
            numbers.push(j);
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            // What goes, before what comes in its place.
            script.push(format!("-{}", a[i]));
            i += 1;
            numbers.push(i);
        } else {
            script.push(format!("+{}", b[j]));
            j += 1;
            numbers.push(j);
        }
    }
    // Three lines of context around each change; the rest is "…".
    let near: Vec<bool> = (0..script.len()).map(|k| {
        let lo = k.saturating_sub(3);
        let hi = (k + 4).min(script.len());
        script[lo..hi].iter().any(|l| !l.starts_with(' '))
    }).collect();
    let mut out = Vec::new();
    let mut nums = Vec::new();
    for (k, line) in script.into_iter().enumerate() {
        if near[k] {
            out.push(line);
            nums.push(numbers[k]);
        } else if out.last().map(String::as_str) != Some("…") {
            out.push("…".into());
            nums.push(0);
        }
    }
    (out, nums)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_numbers_copied_from_a_read_are_left_out() {
        assert_eq!(without_line_numbers("    1| Lista\n    2| \n    3| il cane\n").as_deref(), Some("Lista\n\nil cane\n"));
        assert_eq!(without_line_numbers("   10| a\n   11| b").as_deref(), Some("a\nb"));
        assert_eq!(without_line_numbers("1| a\n3| b"), None);
        assert_eq!(without_line_numbers("a | b\nc | d"), None);
        assert_eq!(without_line_numbers("    1| sola"), None);
    }

    #[test]
    fn an_edit_with_the_line_numbers_of_a_read_finds_its_text() {
        let base = temp("numbered-edit");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        std::fs::write(ws.dir.join("notes.txt"), "uno\ndue\nfine della lista\n").unwrap();
        ws.run(EDIT, &json!({ "path": "notes.txt", "old": "3| fine della lista\n", "new": "3| fine della lista\n4| controllato\n" })).unwrap();
        assert_eq!(std::fs::read_to_string(ws.dir.join("notes.txt")).unwrap(), "uno\ndue\nfine della lista\ncontrollato\n");
        // A text the file doesn't hold, numbered or not, is still refused.
        assert!(ws.run(EDIT, &json!({ "path": "notes.txt", "old": "9| altro", "new": "x" })).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lumo-ws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_model_works_on_copies_inside_its_folder_only() {
        let base = temp("copies");
        let computer = base.join("computer");
        std::fs::create_dir_all(computer.join("proj/src")).unwrap();
        std::fs::create_dir_all(computer.join("proj/node_modules/x")).unwrap();
        std::fs::write(computer.join("notes.txt"), "uno\ndue\ntre\n").unwrap();
        std::fs::write(computer.join("proj/src/main.rs"), "fn main() {\n    println!(\"ciao\");\n}\n").unwrap();
        std::fs::write(computer.join("proj/node_modules/x/big.js"), "skip").unwrap();
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();

        let notes = computer.join("notes.txt").to_string_lossy().to_string();
        let (said, touched) = ws.run(COPY, &json!({ "path": notes })).unwrap();
        assert!(said.contains("notes.txt"), "{said}");
        assert_eq!(touched[0].0, "read");
        assert!(ws.run(COPY, &json!({ "path": notes })).unwrap().0.starts_with("Already copied"));
        let proj = computer.join("proj").to_string_lossy().to_string();
        assert!(ws.run(COPY, &json!({ "path": proj })).unwrap().0.contains("1 files"), "node_modules left out");

        let listed = ws.run(LIST, &json!({})).unwrap().0;
        assert!(listed.contains("notes.txt (12 bytes)") && listed.contains("proj/src/main.rs") && !listed.contains("node_modules"), "{listed}");
        assert_eq!(ws.run(READ, &json!({ "path": "notes.txt", "from_line": 2, "lines": 1 })).unwrap().0, "2| due\n… 3 lines in all: read on from line 3.");
        assert_eq!(ws.run(SEARCH, &json!({ "text": "CIAO" })).unwrap().0, "proj/src/main.rs:2: println!(\"ciao\");");

        // Changing a copy never touches the original.
        let (_, touched) = ws.run(EDIT, &json!({ "path": "notes.txt", "old": "due", "new": "DUE" })).unwrap();
        assert_eq!(touched[0].0, "edited");
        assert_eq!(std::fs::read_to_string(computer.join("notes.txt")).unwrap(), "uno\ndue\ntre\n");
        assert!(ws.run(EDIT, &json!({ "path": "notes.txt", "old": "nope", "new": "x" })).is_err());
        let (_, touched) = ws.run(WRITE, &json!({ "path": "out/summary.md", "content": "# Sum" })).unwrap();
        assert_eq!(touched[0].0, "created");
        assert!(ws.run(LIST, &json!({})).unwrap().0.contains("notes.txt (12 bytes) (changed)"));

        // What changed: the edited copy (with its original), the new file.
        let changes = ws.changes();
        assert_eq!(changes.len(), 2);
        assert!(changes.iter().any(|c| c.path.ends_with("notes.txt") && c.original.as_deref() == Some(notes.as_str())));
        assert!(changes.iter().any(|c| c.path.ends_with("summary.md") && c.original.is_none()));

        // Written over the original, with nothing left beside it.
        let copy = ws.dir.join("notes.txt");
        ws.put_back(&copy, &ws.diff(&copy).unwrap().unwrap().seen).unwrap();
        assert_eq!(std::fs::read_dir(&computer).unwrap().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().contains(".bak")).count(), 0);
        assert_eq!(std::fs::read_to_string(computer.join("notes.txt")).unwrap(), "uno\nDUE\ntre\n");
        assert_eq!(ws.changes().len(), 1, "back in place, no longer a change");
        assert!(ws.put_back(&ws.dir.join("out/summary.md"), "").is_err());

        assert!(ws.run(DELETE, &json!({ "path": "proj" })).is_ok());
        assert!(!ws.dir.join("proj").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_copy_goes_back_only_over_the_original_the_user_was_shown() {
        let base = temp("put-back-seen");
        let computer = base.join("computer");
        std::fs::create_dir_all(&computer).unwrap();
        let notes = computer.join("notes.txt");
        std::fs::write(&notes, "uno\ndue\n").unwrap();
        let ws = Workspace::new(base.join("ws"));
        ws.run(COPY, &json!({ "path": notes.to_string_lossy() })).unwrap();
        let copy = ws.dir.join("notes.txt");
        std::fs::write(&copy, "uno\nDUE\n").unwrap();
        let shown = ws.diff(&copy).unwrap().unwrap();

        // The user went on writing in their file: it stays as they left it.
        std::fs::write(&notes, "uno\ndue\ntre\n").unwrap();
        assert_eq!(ws.put_back(&copy, &shown.seen).unwrap_err(), crate::i18n::t(CHANGED_SINCE));
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "uno\ndue\ntre\n");

        // The model changed the copy after the user looked: not written either.
        let shown = ws.diff(&copy).unwrap().unwrap();
        assert!(shown.lines.contains(&"-tre".to_string()));
        std::fs::write(&copy, "altro\n").unwrap();
        assert!(ws.put_back(&copy, &shown.seen).is_err());

        // Seen as they are now, it goes.
        let shown = ws.diff(&copy).unwrap().unwrap();
        ws.put_back(&copy, &shown.seen).unwrap();
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "altro\n");

        // An original deleted since the copy was made comes back when the user saw it was gone.
        std::fs::remove_file(&notes).unwrap();
        assert!(ws.put_back(&copy, &shown.seen).is_err());
        ws.put_back(&copy, &ws.diff(&copy).unwrap().unwrap().seen).unwrap();
        assert!(notes.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_copied_name_that_reads_as_a_short_name_can_still_be_reached() {
        // Bug report #116: copied as it was, then refused by every other tool.
        let base = temp("short-names");
        let computer = base.join("computer");
        std::fs::create_dir_all(computer.join("v~2")).unwrap();
        std::fs::write(computer.join("Report~2023.docx"), "report").unwrap();
        std::fs::write(computer.join("v~2/file~1.txt"), "uno").unwrap();
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        let report = computer.join("Report~2023.docx").to_string_lossy().to_string();
        let said = ws.run(COPY, &json!({ "path": report })).unwrap().0;
        assert!(said.contains("Report-2023.docx"), "{said}");
        assert!(ws.run(READ, &json!({ "path": "Report-2023.docx" })).unwrap().0.contains("1| report"));
        let folder = computer.join("v~2").to_string_lossy().to_string();
        assert!(ws.run(COPY, &json!({ "path": folder })).unwrap().0.contains("v-2"));
        assert!(ws.run(READ, &json!({ "path": "v-2/file-1.txt" })).unwrap().0.contains("1| uno"));
        assert!(ws.run(EDIT, &json!({ "path": "v-2/file-1.txt", "old": "uno", "new": "due" })).is_ok());
        // Still never a short name of the folder's own.
        assert!(ws.inside("REPORT~1.DOC").is_err());
        assert_eq!(reachable_name("proj."), "proj");
        assert_eq!(reachable_name("notes.txt"), "notes.txt");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn no_path_leaves_the_folder() {
        let base = temp("escape");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        std::fs::write(base.join("secret.txt"), "no").unwrap();
        let names = ["notes.txt.", "a/notes.txt /b", "con", "NUL.txt", "com1", "Lpt9.log", "conout$", "LUMO-C~1.JSO", "a<b", "what?"];
        for bad in ["../secret.txt", "a/../../secret.txt", "C:\\Windows\\win.ini", "/etc/passwd", "notes.txt:hidden", MANIFEST].into_iter().chain(names) {
            assert!(ws.inside(bad).is_err(), "{bad}");
            assert!(ws.run(READ, &json!({ "path": bad })).is_err(), "{bad}");
            assert!(ws.run(WRITE, &json!({ "path": bad, "content": "x" })).is_err(), "{bad}");
        }
        assert!(ws.run(DELETE, &json!({ "path": "" })).is_err());
        // A sibling whose name starts with the folder's is not inside it,
        // written as it is or another way (case, slashes).
        let sibling = format!("{}0", ws.dir.to_string_lossy());
        for p in [format!("{sibling}/notes.txt"), format!("{}/notes.txt", sibling.to_uppercase().replace('\\', "/"))] {
            assert!(ws.inside(&p).is_err(), "{p}");
        }
        // The folder's own path in other case still is.
        let upper = ws.dir.join("b.txt").to_string_lossy().to_uppercase();
        assert_eq!(ws.inside(&upper).map(|(_, rel)| rel).ok(), Some(PathBuf::from("B.TXT")));
        // Its own full path is inside.
        let own = ws.dir.join("a.txt").to_string_lossy().to_string();
        assert!(ws.run(WRITE, &json!({ "path": own, "content": "ok" })).is_ok());
        assert!(ws.dir.join("a.txt").exists());
        assert_eq!(std::fs::read_to_string(base.join("secret.txt")).unwrap(), "no");
        assert!(ws.run(COPY, &json!({ "path": "relative.txt" })).is_err());
        // A path that isn't there says what its folder holds.
        let missing = base.join("Anna").join("file.txt").to_string_lossy().to_string();
        let said = ws.run(COPY, &json!({ "path": missing })).unwrap_err();
        assert!(said.contains("doesn't exist") && said.contains("secret.txt") && said.contains("ws"), "{said}");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn windows_names_that_mean_something_else_are_refused() {
        for ok in ["notes.txt", "report v2.md", ".gitignore", "console.log", "com10.txt", "a~b.txt", "lpt.txt"] {
            assert!(plain_name(ok), "{ok}");
        }
        for bad in ["notes.txt.", "notes.txt ", "..", "con", "CON.txt", "nul", "con.d", "aux.json", "prn", "com1", "COM9.txt", "lpt1", "com\u{b9}", "conin$", "NOTES~1.TXT", "a:b", "a|b", "a*b", "a\u{1}b", ""] {
            assert!(!plain_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_manifest_is_out_of_the_models_reach() {
        let base = temp("manifest");
        let computer = base.join("notes.txt");
        std::fs::write(&computer, "uno\n").unwrap();
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        ws.run(COPY, &json!({ "path": computer.to_string_lossy() })).unwrap();
        // Beside the folder, never in it.
        assert_eq!(ws.manifest, base.join("ws.copies.json"));
        assert!(ws.manifest.is_file());
        assert!(!ws.dir.join(MANIFEST).exists());
        // What the model writes can't stand for it: not under the old name,
        // with a dot or a space after it, nor under its short name.
        let forged = json!([{ "copy": "notes.txt", "original": base.join("elsewhere.txt").to_string_lossy(), "hash": 0 }]).to_string();
        for name in [MANIFEST.to_string(), format!("{MANIFEST}."), format!("{MANIFEST} "), "LUMO-C~1.JSO".to_string()] {
            assert!(ws.run(WRITE, &json!({ "path": name, "content": forged })).is_err(), "{name}");
        }
        assert_eq!(ws.entry_of(&ws.dir.join("notes.txt")).unwrap().0.original, computer.to_string_lossy());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_network_path_is_never_opened() {
        let base = temp("unc");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        for unc in [r"\\attacker.example\share\x.txt", "//attacker.example/share/x.txt", r"\\?\UNC\host\s\x", r"\\.\pipe\x"] {
            let said = ws.run(COPY, &json!({ "path": unc })).unwrap_err();
            assert!(said.contains("network"), "{unc}: {said}");
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_folder_is_copied_even_after_one_of_its_files() {
        let base = temp("folder-after-file");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(base.join("proj/src")).unwrap();
        std::fs::create_dir_all(&ws.dir).unwrap();
        std::fs::write(base.join("proj/src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(base.join("proj/README.md"), "# proj\n").unwrap();
        ws.run(COPY, &json!({ "path": base.join("proj/README.md").to_string_lossy() })).unwrap();
        let said = ws.run(COPY, &json!({ "path": base.join("proj").to_string_lossy() })).unwrap().0;
        assert!(said.starts_with("Copied 2 files to proj"), "{said}");
        assert!(ws.dir.join("proj/src/main.rs").is_file());
        // The folder, and a folder in it, are copied already now.
        assert_eq!(ws.run(COPY, &json!({ "path": base.join("proj").to_string_lossy() })).unwrap().0, "Already copied: proj (your changes to it are kept).");
        assert_eq!(ws.run(COPY, &json!({ "path": base.join("proj/src").to_string_lossy() })).unwrap().0, "Already copied: proj/src (your changes to it are kept).");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_copy_that_stops_halfway_leaves_nothing_behind() {
        let base = temp("halfway");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(base.join("proj")).unwrap();
        std::fs::create_dir_all(&ws.dir).unwrap();
        for n in 0..=MAX_FILES {
            std::fs::write(base.join("proj").join(format!("{n}.txt")), "x").unwrap();
        }
        let proj = base.join("proj").to_string_lossy().to_string();
        assert!(ws.run(COPY, &json!({ "path": proj })).unwrap_err().contains("too big"));
        assert!(!ws.dir.join("proj").exists());
        assert!(ws.manifest().is_empty());
        std::fs::remove_file(base.join("proj").join("0.txt")).unwrap();
        let said = ws.run(COPY, &json!({ "path": proj })).unwrap().0;
        assert!(said.contains(" to proj in your folder"), "{said}");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_line_longer_than_a_read_shows_its_start() {
        let base = temp("long-line");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        std::fs::write(ws.dir.join("app.min.js"), format!("{}\nsecond\n", "é".repeat(MAX_READ))).unwrap();
        let first = ws.run(READ, &json!({ "path": "app.min.js" })).unwrap().0;
        assert!(first.starts_with("1| éé") && first.len() < MAX_READ + 200, "{}", first.len());
        assert!(first.contains("only its start is shown") && first.ends_with("read on from line 2."), "{first}");
        assert_eq!(ws.run(READ, &json!({ "path": "app.min.js", "from_line": 2 })).unwrap().0, "2| second\n");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn data_separated_by_bars_keeps_its_first_column() {
        assert_eq!(without_line_numbers("1|Anna|30\n2|Bruno|41\n"), None);
        assert_eq!(without_line_numbers("1| Anna\n2|\n3| fine").as_deref(), Some("Anna\n\nfine"));
        let base = temp("bars");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        ws.run(WRITE, &json!({ "path": "people.txt", "content": "1|Anna|30\n2|Bruno|41\n" })).unwrap();
        assert_eq!(std::fs::read_to_string(ws.dir.join("people.txt")).unwrap(), "1|Anna|30\n2|Bruno|41\n");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn keys_passwords_and_recovery_codes_are_never_copied() {
        let base = temp("sensitive");
        let ws = Workspace::new(base.join("ws"));
        let src = base.join("src");
        std::fs::create_dir_all(src.join(".ssh")).unwrap();
        std::fs::create_dir_all(&ws.dir).unwrap();
        std::fs::write(src.join(".ssh").join("id_ed25519"), "key").unwrap();
        std::fs::write(src.join("github-recovery-codes.txt"), "codes").unwrap();
        std::fs::write(src.join("notes.txt"), "notes").unwrap();
        let said = ws.run(COPY, &json!({ "path": src.join("github-recovery-codes.txt").to_string_lossy() })).unwrap_err();
        assert!(said.contains("passwords"), "{said}");
        ws.run(COPY, &json!({ "path": src.to_string_lossy() })).unwrap();
        assert!(ws.dir.join("src").join("notes.txt").exists());
        assert!(!ws.dir.join("src").join("github-recovery-codes.txt").exists());
        assert!(!ws.dir.join("src").join(".ssh").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn the_differences_show_what_changed_with_a_little_around_it() {
        let before = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let after = before.replace("10", "dieci");
        assert_eq!(diff_lines(&before, &after), ["…", " 7", " 8", " 9", "-10", "+dieci", " 11", " 12", " 13", "…"]);
        assert_eq!(diff_lines("a", "a\nb"), [" a", "+b"]);
        assert_eq!(diff_numbered("a\nb\nc", "a\nB\nc").1, [1, 2, 2, 3]);
        assert_eq!(safe_id("chat-1/../x"), "chat-1____x");
    }

    #[test]
    fn untracked_copy_errors_go_through_i18n() {
        let base = temp("untracked-i18n");
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(&ws.dir).unwrap();
        let file = ws.dir.join("note.txt");
        std::fs::write(&file, "hi\n").unwrap();
        assert_eq!(
            ws.put_back(&file, "").unwrap_err(),
            crate::i18n::t("This file wasn't copied from the computer: there's nowhere to put it back."),
        );
        // Nothing to show it against: no line under its card.
        assert!(workspace_diff("nonexistent-chat-untracked-i18n".into(), file.to_string_lossy().into()).unwrap().is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_file_the_ai_made_stays_made_whoever_changes_it() {
        let base = temp("kind-of-change");
        let computer = base.join("computer");
        std::fs::create_dir_all(&computer).unwrap();
        std::fs::write(computer.join("notes.txt"), "one\n").unwrap();
        let ws = Workspace::new(base.join("ws"));
        std::fs::create_dir_all(ws.dir.join("src")).unwrap();
        ws.run(COPY, &json!({ "path": computer.join("notes.txt").to_string_lossy() })).unwrap();
        std::fs::write(ws.dir.join("src").join("map.js"), "let m;\n").unwrap();
        let at = |rel: &str| ws.dir.join(rel).to_string_lossy().to_string();
        // A CLI's edit of a file made in the folder: made, nothing to put back.
        assert_eq!(ws.kind_of_change("edited", &at("src/map.js")), "created");
        // Written as Windows may, another letter case and slashes.
        let shouted = at("src/map.js").to_uppercase().replace('\\', "/");
        assert_eq!(ws.kind_of_change("edited", &shouted), "created");
        // A copy of the computer's file changed: edited, it can be put back.
        assert_eq!(ws.kind_of_change("edited", &at("notes.txt")), "edited");
        assert_eq!(ws.kind_of_change("read", &at("src/map.js")), "read");
        assert_eq!(ws.kind_of_change("created", &at("src/map.js")), "created");
        // Outside the folder, as it was told.
        assert_eq!(ws.kind_of_change("edited", &computer.join("notes.txt").to_string_lossy()), "edited");
        assert_eq!(ws.kind_of_change("edited", &format!("{}-other/map.js", ws.dir.to_string_lossy())), "edited");
        let _ = std::fs::remove_dir_all(base);
    }
}
