// Settings → Chat → Chat files: a backup of every chat, its conversation and
// its files, kept as the chat goes, in %LOCALAPPDATA%\com.rccrd12.lumo\backup
// (or the folder picked there), one folder per chat:
//
//   backup\<chat>\chat.json   the conversation, as the history holds it (sent
//                             by the page after each save, core/chat-backup.ts)
//   backup\<chat>\files\…     the files of the chat's folder (files.rs chat_dir)
//   backup\<chat>\files.json  what each of them was when it was copied
//   backup\<chat>\deleted.json  when the chat was deleted, and why
//
// A file is copied as soon as it comes into the chat's folder or changes
// (a watcher on inbox\chats, Windows' ReadDirectoryChangesW: it waits in the
// system and costs nothing while nothing changes), and what leaves the
// chat's folder never leaves the backup: nothing here mirrors a deletion.
// Each file of the backup is a second name of the chat's own (a hard link):
// it takes no room, and deleting the chat's file, or its whole folder, leaves
// the backup's name and the data. A file changed in place is changed in both
// at once; one written again as a new file (as most programs save) gets a new
// link. On another drive (the backups moved with "Change…") a link can't be
// made: the file is copied, in a folder NTFS compresses.
// A deleted chat's backup goes to the Recycle Bin after the days picked.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::i18n::tf;
use crate::settings;

const CHAT_FILE: &str = "chat.json";
const FILES_DIR: &str = "files";
const MANIFEST: &str = "files.json";
const DELETED: &str = "deleted.json";
/// The folder made for them in the one picked with "Change…".
const BACKUP_NAME: &str = "Lumo backup";
/// A conversation sent bigger than this is not one (the history fits in the page's storage).
const MAX_CHAT_BYTES: usize = 64 * 1024 * 1024;
/// Folders deeper than this in a chat's folder are not followed.
const MAX_DEPTH: usize = 32;
/// The watcher copies once the chat's folder has been still this long…
const QUIET: Duration = Duration::from_secs(2);
/// …or this long after the first change, while something keeps writing.
const AT_MOST: Duration = Duration::from_secs(15);

// ── Where ────────────────────────────────────────────────────────────────────

/// The folder of the backups: the one picked in Settings, or `backup` in Lumo's own.
pub fn root() -> PathBuf {
    root_of(&settings::load())
}

fn root_of(s: &settings::Settings) -> PathBuf {
    let picked = s.chat_backup_dir.trim();
    if picked.is_empty() {
        settings::local_dir().join("backup")
    } else {
        PathBuf::from(picked)
    }
}

/// Where the chats' folders are (files.rs).
fn chats_dir() -> PathBuf {
    crate::files::inbox_dir().join("chats")
}

/// The root, made if needed and compressed (new files in it are compressed too).
fn ready_root(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    crate::platform::compress_folder(root);
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn ms_of(time: std::io::Result<SystemTime>) -> u64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Writes `bytes` to `path` whole: a file next to it, then renamed over it.
/// Never written in place, so a hard link to the old one keeps the old data.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("lumo-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

// ── What each file was ───────────────────────────────────────────────────────

/// A file of the chat's folder, as it was when it was copied.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
struct Seen {
    len: u64,
    modified: u64,
}

type Manifest = BTreeMap<String, Seen>;

fn read_manifest(dir: &Path) -> Manifest {
    std::fs::read(dir.join(MANIFEST)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_manifest(dir: &Path, manifest: &Manifest) {
    if let Ok(bytes) = serde_json::to_vec(manifest) {
        let _ = write_whole(&dir.join(MANIFEST), &bytes);
    }
}

/// Every file under `dir` by its path from it ("a/b.txt", with `/`), never
/// following a link or a junction out of it.
fn walk(dir: &Path) -> Vec<(String, PathBuf, std::fs::Metadata)> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new(), 0usize)];
    while let Some((at, rel, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            let name = entry.file_name().to_string_lossy().to_string();
            // Ours, half written.
            if name.ends_with(".lumo-tmp") {
                continue;
            }
            let path_rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if meta.is_symlink() || is_junction(&meta) {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((entry.path(), path_rel, depth + 1));
                }
            } else if meta.is_file() {
                out.push((path_rel, entry.path(), meta));
            }
        }
    }
    out
}

#[cfg(windows)]
fn is_junction(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_REPARSE_POINT
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_junction(_: &std::fs::Metadata) -> bool {
    false
}

fn rel_path(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, part| p.join(part))
}

// ── Putting a file in the backup ─────────────────────────────────────────────

/// Puts `src` at `dest`, replacing what was there whole: a second name of the
/// chat's file (a hard link, which takes no room: deleting the chat's file or
/// its folder leaves this name and the data), or a copy when it can't be one
/// (the backups on another drive). True when `dest` holds it, and whether linked.
fn put(src: &Path, dest: &Path) -> Option<bool> {
    let parent = dest.parent()?;
    std::fs::create_dir_all(parent).ok()?;
    let tmp = dest.with_extension(match dest.extension() {
        Some(e) => format!("{}.lumo-tmp", e.to_string_lossy()),
        None => "lumo-tmp".into(),
    });
    let _ = std::fs::remove_file(&tmp);
    let linked = std::fs::hard_link(src, &tmp).is_ok();
    if !linked {
        let copied = std::fs::File::open(src).and_then(|mut from| {
            let mut to = std::fs::File::create(&tmp)?;
            std::io::copy(&mut from, &mut to)?;
            to.sync_all()
        });
        if copied.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
    }
    if std::fs::rename(&tmp, dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(linked)
}

// ── Copying a chat's files ───────────────────────────────────────────────────

/// One chat's folder (`src`) into its backup (`dir`): each file new or changed
/// since it was copied is copied; what is no longer in `src` stays. How many
/// were copied.
fn sync_into(src: &Path, dir: &Path) -> usize {
    if !src.is_dir() {
        return 0;
    }
    let files = walk(src);
    if files.is_empty() && !dir.exists() {
        return 0;
    }
    let mut manifest = read_manifest(dir);
    let into = dir.join(FILES_DIR);
    let mut copied = 0;
    for (rel, path, meta) in files {
        let seen = Seen { len: meta.len(), modified: ms_of(meta.modified()) };
        let dest = rel_path(&into, &rel);
        if manifest.get(&rel) == Some(&seen) && dest.is_file() {
            continue;
        }
        if let Some(linked) = put(&path, &dest) {
            // A copy keeps the time the file had, so a restored one has it too.
            if !linked {
                if let (Ok(f), Ok(t)) = (std::fs::File::options().write(true).open(&dest), meta.modified()) {
                    let _ = f.set_modified(t);
                }
            }
            manifest.insert(rel, seen);
            copied += 1;
        }
    }
    if copied > 0 {
        write_manifest(dir, &manifest);
    }
    copied
}

/// The chat's folder by its name in inbox\chats (workspace::safe_id) into its backup.
fn sync_folder(name: &str) -> usize {
    let s = settings::load();
    if !s.chat_backup || !safe_name(name) {
        return 0;
    }
    let root = root_of(&s);
    let src = chats_dir().join(name);
    if !src.is_dir() || ready_root(&root).is_err() {
        return 0;
    }
    sync_into(&src, &root.join(name))
}

/// A folder name the chats' own could be (workspace::safe_id): never `..`, never a path.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn folder_of(chat: &str) -> String {
    crate::workspace::safe_id(chat)
}

// ── The conversation ─────────────────────────────────────────────────────────

/// The page saved chat `chat` (core/chat-backup.ts): its conversation, as
/// `data` (the chat, its summary and its CLI sessions), goes in its backup
/// with its files. A chat saved is in the history: not a deleted one.
#[tauri::command(async)]
pub fn backup_chat(chat: String, data: String) -> Result<(), String> {
    let s = settings::load();
    if !s.chat_backup {
        return Ok(());
    }
    if data.len() > MAX_CHAT_BYTES || serde_json::from_str::<serde_json::Value>(&data).map(|v| !v.is_object()).unwrap_or(true) {
        return Err("not a chat".into());
    }
    let root = root_of(&s);
    ready_root(&root).map_err(|e| e.to_string())?;
    let name = folder_of(&chat);
    save_chat_in(&root.join(&name), &data).map_err(|e| e.to_string())?;
    sync_into(&chats_dir().join(&name), &root.join(&name));
    Ok(())
}

fn save_chat_in(dir: &Path, data: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join(CHAT_FILE);
    if std::fs::read(&file).is_ok_and(|b| b == data.as_bytes()) {
        let _ = std::fs::remove_file(dir.join(DELETED));
        return Ok(());
    }
    write_whole(&file, data.as_bytes())?;
    let _ = std::fs::remove_file(dir.join(DELETED));
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Deleted {
    at: u64,
    reason: String,
}

/// Chat `chat` is deleted (or left the history, `reason`): its files are
/// copied a last time and its backup remembers when, for the days it is kept.
pub fn chat_deleted(chat: &str, reason: &str) {
    let s = settings::load();
    let root = root_of(&s);
    let name = folder_of(chat);
    if s.chat_backup && ready_root(&root).is_ok() {
        sync_into(&chats_dir().join(&name), &root.join(&name));
    }
    mark_deleted(&root.join(&name), reason, now_ms());
}

fn mark_deleted(dir: &Path, reason: &str, at: u64) {
    if !dir.is_dir() || dir.join(DELETED).exists() {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(&Deleted { at, reason: reason.into() }) {
        let _ = write_whole(&dir.join(DELETED), &bytes);
    }
}

fn deleted_at(dir: &Path) -> Option<u64> {
    std::fs::read(dir.join(DELETED)).ok().and_then(|b| serde_json::from_slice::<Deleted>(&b).ok()).map(|d| d.at)
}

// ── Kept for the days picked ─────────────────────────────────────────────────

/// The backups of chats deleted more than `days` ago (never with 0), by folder.
fn expired(root: &Path, days: u32, now: u64) -> Vec<PathBuf> {
    if days == 0 {
        return Vec::new();
    }
    let limit = u64::from(days) * 24 * 60 * 60 * 1000;
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|dir| deleted_at(dir).is_some_and(|at| now.saturating_sub(at) > limit))
        .collect()
}

/// The backups past their days go to the Recycle Bin, never deleted for good.
fn prune() {
    let s = settings::load();
    for dir in expired(&root_of(&s), s.chat_backup_keep_days, now_ms()) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match crate::platform::to_recycle_bin(&dir) {
            Ok(()) => crate::log::line(format!(
                "backup: chat {name}, deleted over {} days ago: its backup went to the Recycle Bin",
                s.chat_backup_keep_days
            )),
            Err(e) => crate::log::line(format!("backup: chat {name}: its backup could not go to the Recycle Bin, kept ({e})")),
        }
    }
}

// ── The watcher ──────────────────────────────────────────────────────────────

static DIRTY: OnceLock<Sender<Option<String>>> = OnceLock::new();

/// When Lumo starts: every chat's folder is copied once, the backups past
/// their days go, and from then on a file is copied as it comes or changes.
pub fn start() {
    let (tx, rx) = channel::<Option<String>>();
    if DIRTY.set(tx.clone()).is_err() {
        return;
    }
    // The copier: waits (no CPU) until something changed, then for the folder
    // to be still a moment, then copies what changed.
    std::thread::spawn(move || {
        prune();
        sync_all();
        let mut dirty: HashSet<String> = HashSet::new();
        let mut all = false;
        let mut since: Option<Instant> = None;
        loop {
            let got = match since {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(first) => rx.recv_timeout(QUIET.min(AT_MOST.saturating_sub(first.elapsed()))),
            };
            let still = matches!(got, Err(RecvTimeoutError::Timeout));
            match got {
                Ok(Some(name)) => {
                    dirty.insert(name);
                }
                Ok(None) => all = true,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            since.get_or_insert_with(Instant::now);
            if since.is_some_and(|t| still || t.elapsed() >= AT_MOST) {
                if all {
                    sync_all();
                } else {
                    for name in dirty.drain() {
                        sync_folder(&name);
                    }
                }
                dirty.clear();
                all = false;
                since = None;
            }
        }
    });
    // The watcher: blocks in the system until something changes in a chat's folder.
    std::thread::spawn(move || {
        let dir = chats_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        // The first part of each changed path is its chat's folder; None: too
        // much changed at once to say which, every chat's is looked at.
        let result = crate::platform::watch_folder(&dir, |first| match first {
            Some(name) if safe_name(&name) => {
                let _ = tx.send(Some(name));
            }
            Some(_) => {}
            None => {
                let _ = tx.send(None);
            }
        });
        if let Err(e) = result {
            crate::log::line(format!("backup: the chats' folders can't be watched, copied when each chat is saved ({e})"));
        }
    });
}

fn sync_all() {
    let Ok(entries) = std::fs::read_dir(chats_dir()) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            sync_folder(&entry.file_name().to_string_lossy());
        }
    }
}

// ── Settings → Chat ──────────────────────────────────────────────────────────

/// A chat's backup, as Settings lists it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatBackup {
    /// Its folder's name (workspace::safe_id of the chat's id).
    pub folder: String,
    /// The conversation saved (chat.json), as the page sent it; None for a
    /// chat whose files only were saved.
    pub chat: Option<String>,
    /// When the conversation or a file was saved last, in ms.
    pub saved_at: u64,
    pub files: usize,
    pub bytes: u64,
    /// The files saved that are no longer in the chat's folder.
    pub missing: usize,
    /// When the chat was deleted, in ms.
    pub deleted_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backups {
    pub root: String,
    pub chats_dir: String,
    pub chats: Vec<ChatBackup>,
}

fn list_in(root: &Path, chats: &Path) -> Vec<ChatBackup> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out: Vec<ChatBackup> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let folder = e.file_name().to_string_lossy().to_string();
            if !safe_name(&folder) {
                return None;
            }
            let dir = e.path();
            let chat_file = dir.join(CHAT_FILE);
            let chat = std::fs::read_to_string(&chat_file).ok();
            let manifest = read_manifest(&dir);
            let files_dir = dir.join(FILES_DIR);
            let held: Vec<&String> = manifest.keys().filter(|rel| rel_path(&files_dir, rel).is_file()).collect();
            let bytes = held.iter().filter_map(|rel| manifest.get(*rel)).map(|s| s.len).sum();
            let missing = held.iter().filter(|rel| !rel_path(&chats.join(&folder), rel).exists()).count();
            let saved_at = ms_of(std::fs::metadata(&chat_file).and_then(|m| m.modified()))
                .max(ms_of(std::fs::metadata(dir.join(MANIFEST)).and_then(|m| m.modified())));
            Some(ChatBackup { folder, chat, saved_at, files: held.len(), bytes, missing, deleted_at: deleted_at(&dir) })
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.saved_at));
    out
}

#[tauri::command(async)]
pub fn backup_list() -> Backups {
    let root = root();
    Backups {
        root: root.to_string_lossy().to_string(),
        chats_dir: chats_dir().to_string_lossy().to_string(),
        chats: list_in(&root, &chats_dir()),
    }
}

/// What the backups take on the disk that the chats' files don't
/// (platform::disk_usage). Every file of every backup is opened for it, which
/// can take many seconds: asked apart, so the list never waits for it.
#[tauri::command(async)]
pub fn backup_on_disk() -> u64 {
    crate::platform::disk_usage(&walk(&root()).into_iter().map(|(_, p, _)| p).collect::<Vec<_>>())
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// How many files went back in the chat's folder.
    pub files: usize,
    /// The conversation saved, for the page to put back in Past chats.
    pub chat: Option<String>,
}

/// Each file of the backup that is not in the chat's folder goes back in it,
/// with the time it had; a file there is never written over. The chat is no
/// longer a deleted one.
fn restore_in(root: &Path, chats: &Path, folder: &str) -> Result<Restored, String> {
    if !safe_name(folder) {
        return Err("not a chat".into());
    }
    let dir = root.join(folder);
    if !dir.is_dir() {
        return Err("no backup".into());
    }
    let manifest = read_manifest(&dir);
    let to = chats.join(folder);
    let mut files = 0;
    for (rel, seen) in &manifest {
        let from = rel_path(&dir.join(FILES_DIR), rel);
        let dest = rel_path(&to, rel);
        if !from.is_file() || dest.exists() {
            continue;
        }
        let Some(parent) = dest.parent() else { continue };
        if std::fs::create_dir_all(parent).is_err() {
            continue;
        }
        // The same file under both names again, as the backup made it; a
        // copy, with the time it had, from another drive.
        if std::fs::hard_link(&from, &dest).is_ok() {
            files += 1;
        } else if std::fs::copy(&from, &dest).is_ok() {
            if let Ok(f) = std::fs::File::options().write(true).open(&dest) {
                let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(seen.modified));
            }
            files += 1;
        }
    }
    let _ = std::fs::remove_file(dir.join(DELETED));
    Ok(Restored { files, chat: std::fs::read_to_string(dir.join(CHAT_FILE)).ok() })
}

#[tauri::command(async)]
pub fn backup_restore(folder: String) -> Result<Restored, String> {
    let restored = restore_in(&root(), &chats_dir(), &folder)?;
    crate::log::line(format!("backup: chat {folder} restored, {} files back in its folder", restored.files));
    Ok(restored)
}

/// File Explorer on the backups' folder, or on one chat's.
#[tauri::command(async)]
pub fn backup_reveal(folder: Option<String>) {
    let root = root();
    let _ = ready_root(&root);
    let dir = match folder.filter(|f| safe_name(f)) {
        Some(f) if root.join(&f).is_dir() => root.join(f),
        _ => root,
    };
    crate::platform::reveal_folder(&dir.to_string_lossy());
}

/// Why `to` can't hold the backups: not a folder, or inside Lumo's inbox
/// (the chats' own folders), or the backups' current folder's inside.
fn unusable_root(to: &Path, from: &Path, inbox: &Path) -> Option<&'static str> {
    if !to.is_absolute() || !to.is_dir() {
        return Some("not a folder");
    }
    let key = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase() + "\\";
    let (t, f, i) = (key(to), key(from), key(inbox));
    if t.starts_with(&i) || i.starts_with(&t) {
        return Some("the chats' folders are in it");
    }
    if t != f && t.starts_with(&f) {
        return Some("inside the backups' folder");
    }
    None
}

/// "Change…": the backups move to `to` (picked with Windows' folder picker),
/// each chat's folder renamed there, or copied and its old one put in the
/// Recycle Bin when `to` is on another drive. The page then saves the setting.
/// All of them move or none does: on the first that can't, what moved goes
/// back, and the page is told which and why.
#[tauri::command(async)]
pub fn backup_move(to: String) -> Result<String, String> {
    let to = PathBuf::from(to.trim());
    let from = root();
    if let Some(why) = unusable_root(&to, &from, &crate::files::inbox_dir()) {
        return Err(why.into());
    }
    // The folder picked gets a folder of its own for them, once.
    let same = |a: &Path, b: &Path| a.to_string_lossy().trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']));
    if same(&to, &from) || same(&to.join(BACKUP_NAME), &from) {
        return Ok(from.to_string_lossy().to_string());
    }
    let to = to.join(BACKUP_NAME);
    let made = !to.exists();
    ready_root(&to).map_err(|e| e.to_string())?;
    let copied = move_all(&from, &to, |a, b| std::fs::rename(a, b)).map_err(|(item, e)| {
        if made {
            // Only when nothing is in it.
            let _ = std::fs::remove_dir(&to);
        }
        crate::log::line(format!("backup: not moved from {} to {}: {}: {e}", from.display(), to.display(), item.display()));
        tf("The backups stay where they were: {path} couldn't be copied ({error}).", &[("path", &item.to_string_lossy()), ("error", &e.to_string())])
    })?;
    for old in copied {
        let _ = crate::platform::to_recycle_bin(&old);
    }
    crate::log::line(format!("backup: moved from {} to {}", from.display(), to.display()));
    Ok(to.to_string_lossy().to_string())
}

/// Moves what is in `from` into `to`: each item with `rename`, or copied
/// whole where that fails (another drive). The items copied, still in `from`
/// too, for the caller to throw away. On the first that can't be moved
/// everything is put back as it was: which one, and why.
fn move_all(from: &Path, to: &Path, rename: impl Fn(&Path, &Path) -> std::io::Result<()>) -> Result<Vec<PathBuf>, (PathBuf, std::io::Error)> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        // No backups yet.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err((from.to_path_buf(), e)),
    };
    let (mut renamed, mut copied) = (Vec::new(), Vec::new());
    let mut failed = None;
    for entry in entries {
        let old = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                failed = Some((from.to_path_buf(), e));
                break;
            }
        };
        let Some(dest) = old.file_name().map(|name| to.join(name)) else { continue };
        // Already there, from an earlier move: the old one stays.
        if dest.symlink_metadata().is_ok() {
            continue;
        }
        if rename(&old, &dest).is_ok() {
            renamed.push((old, dest));
            continue;
        }
        match copy_tree(&old, &dest) {
            Ok(()) => copied.push((old, dest)),
            Err((item, e)) => {
                remove(&dest);
                failed = Some((item, e));
                break;
            }
        }
    }
    let Some(why) = failed else { return Ok(copied.into_iter().map(|(old, _)| old).collect()) };
    for (_, dest) in copied {
        remove(&dest);
    }
    for (old, dest) in renamed {
        if let Err(e) = rename(&dest, &old) {
            crate::log::line(format!("backup: {} not put back in {}: {e}", dest.display(), old.display()));
        }
    }
    Err(why)
}

/// Removes the copy `path`, a file or a folder, that a move leaves.
fn remove(path: &Path) {
    let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
}

/// Copies the file or the folder `from` to `to`, whole. Anything that can't
/// be read or copied is an error (with which one), a link too: unlike `walk`,
/// which passes over them, the one copied is about to be thrown away.
fn copy_tree(from: &Path, to: &Path) -> Result<(), (PathBuf, std::io::Error)> {
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((from, to)) = stack.pop() {
        let at = |e: std::io::Error| (from.clone(), e);
        let meta = std::fs::symlink_metadata(&from).map_err(at)?;
        if meta.is_dir() {
            std::fs::create_dir_all(&to).map_err(at)?;
            for entry in std::fs::read_dir(&from).map_err(at)? {
                let name = entry.map_err(at)?.file_name();
                stack.push((from.join(&name), to.join(&name)));
            }
        } else if meta.is_file() {
            std::fs::copy(&from, &to).map_err(at)?;
        } else {
            return Err(at(std::io::Error::new(std::io::ErrorKind::Unsupported, "a link")));
        }
    }
    Ok(())
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("lumo-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (chats, root) = (base.join("chats"), base.join("backup"));
        std::fs::create_dir_all(&chats).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        (base, chats, root)
    }

    #[test]
    fn a_files_change_is_copied_and_a_deleted_file_stays_in_the_backup() {
        let (base, chats, root) = scratch("sync");
        let src = chats.join("c1");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), b"one").unwrap();
        std::fs::write(src.join("sub").join("b.py"), b"print(1)").unwrap();
        let dir = root.join("c1");
        assert_eq!(sync_into(&src, &dir), 2);
        assert_eq!(std::fs::read(dir.join("files").join("sub").join("b.py")).unwrap(), b"print(1)");
        // Nothing changed: nothing copied.
        assert_eq!(sync_into(&src, &dir), 0);
        // Changed: copied again. Deleted: kept.
        std::fs::write(src.join("a.txt"), b"one two").unwrap();
        std::fs::remove_dir_all(src.join("sub")).unwrap();
        assert_eq!(sync_into(&src, &dir), 1);
        assert_eq!(std::fs::read(dir.join("files").join("a.txt")).unwrap(), b"one two");
        assert!(dir.join("files").join("sub").join("b.py").is_file(), "what left the chat's folder stays");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Another drive: nothing can be renamed there.
    fn other_drive(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("another drive"))
    }

    #[test]
    fn a_move_to_another_drive_copies_folders_and_loose_files_whole() {
        let (base, _, root) = scratch("move");
        let to = base.join("new");
        std::fs::create_dir_all(&to).unwrap();
        // Deeper than the chats' folders are followed.
        let deep = (0..MAX_DEPTH + 3).fold(root.join("c1"), |p, _| p.join("d"));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(root.join("c1").join("empty")).unwrap();
        std::fs::write(deep.join("a.txt"), b"deep").unwrap();
        std::fs::write(root.join("notes.txt"), b"mine").unwrap();
        let mut copied = move_all(&root, &to, other_drive).unwrap();
        copied.sort();
        assert_eq!(copied, [root.join("c1"), root.join("notes.txt")]);
        assert_eq!(std::fs::read(to.join("notes.txt")).unwrap(), b"mine", "a file stays a file");
        assert_eq!(std::fs::read(to.join(deep.strip_prefix(&root).unwrap()).join("a.txt")).unwrap(), b"deep");
        assert!(to.join("c1").join("empty").is_dir());
        // Again: what is there already is left alone, and not thrown away.
        assert!(move_all(&root, &to, other_drive).unwrap().is_empty());
        // No backups yet: nothing to move.
        assert!(move_all(&base.join("none"), &to, other_drive).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_move_that_fails_puts_everything_back() {
        let (base, _, root) = scratch("move-fails");
        let to = base.join("new");
        std::fs::create_dir_all(&to).unwrap();
        for chat in ["c1", "c2", "c3", "c4"] {
            std::fs::create_dir_all(root.join(chat).join("files")).unwrap();
            std::fs::write(root.join(chat).join("files").join("a.txt"), chat).unwrap();
        }
        // One is renamed, one copied, and the next one's copy fails: something
        // else took its file's place as it went.
        let turn = std::cell::Cell::new(0);
        let done = move_all(&root, &to, |a, b| {
            turn.set(turn.get() + 1);
            match turn.get() {
                1 => std::fs::rename(a, b),
                2 => other_drive(a, b),
                3 => {
                    std::fs::create_dir_all(b.join("files").join("a.txt")).unwrap();
                    other_drive(a, b)
                }
                _ => std::fs::rename(a, b),
            }
        });
        let (item, _) = done.unwrap_err();
        assert!(item.ends_with(Path::new("files").join("a.txt")), "{}", item.display());
        for chat in ["c1", "c2", "c3", "c4"] {
            assert_eq!(std::fs::read(root.join(chat).join("files").join("a.txt")).unwrap(), chat.as_bytes(), "{chat} is where it was");
        }
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0, "nothing half copied stays");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_backup_holds_the_chats_file_and_keeps_it_when_the_folder_goes() {
        let (base, chats, root) = scratch("link");
        let src = chats.join("c1");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("data.jsonl"), b"{}\n").unwrap();
        sync_into(&src, &root.join("c1"));
        let saved = root.join("c1").join("files").join("data.jsonl");
        // Written again as a new file (as most programs save): the backup follows.
        std::fs::remove_file(src.join("data.jsonl")).unwrap();
        std::fs::write(src.join("data.jsonl"), b"{}\n{}\n").unwrap();
        assert_eq!(sync_into(&src, &root.join("c1")), 1);
        assert_eq!(std::fs::read(&saved).unwrap(), b"{}\n{}\n");
        // The chat's whole folder deleted: the backup keeps the data.
        std::fs::remove_dir_all(&src).unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), b"{}\n{}\n");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restoring_puts_back_the_missing_files_and_never_writes_over_one() {
        let (base, chats, root) = scratch("restore");
        let src = chats.join("c1");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("gone.txt"), b"saved").unwrap();
        std::fs::write(src.join("kept.txt"), b"old").unwrap();
        sync_into(&src, &root.join("c1"));
        save_chat_in(&root.join("c1"), r#"{"chat":{"id":"c1"}}"#).unwrap();
        std::fs::remove_file(src.join("gone.txt")).unwrap();
        std::fs::write(src.join("kept.txt"), b"newer").unwrap();
        let listed = list_in(&root, &chats);
        assert_eq!((listed[0].files, listed[0].missing), (2, 1));
        let restored = restore_in(&root, &chats, "c1").unwrap();
        assert_eq!(restored.files, 1);
        assert_eq!(restored.chat.as_deref(), Some(r#"{"chat":{"id":"c1"}}"#));
        assert_eq!(std::fs::read(src.join("gone.txt")).unwrap(), b"saved");
        assert_eq!(std::fs::read(src.join("kept.txt")).unwrap(), b"newer", "never written over");
        assert_eq!(list_in(&root, &chats)[0].missing, 0);
        assert!(restore_in(&root, &chats, "..").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_deleted_chats_backup_expires_after_its_days_and_never_with_always() {
        let (base, _, root) = scratch("expire");
        let day = 24 * 60 * 60 * 1000;
        for (name, at) in [("old", 1_000 * day), ("new", 1_028 * day)] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            mark_deleted(&root.join(name), "deleted", at);
        }
        std::fs::create_dir_all(root.join("alive")).unwrap();
        let now = 1_031 * day;
        assert_eq!(expired(&root, 30, now), vec![root.join("old")]);
        assert!(expired(&root, 0, now).is_empty());
        // Saved again (restored): no longer a deleted chat.
        save_chat_in(&root.join("old"), "{}").unwrap();
        assert!(expired(&root, 30, now).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_backups_never_go_inside_the_chats_folders() {
        let (base, chats, root) = scratch("where");
        let inbox = chats.parent().unwrap();
        assert!(unusable_root(&chats.join("x"), &root, inbox).is_some());
        assert!(unusable_root(inbox, &root, inbox).is_some());
        assert!(unusable_root(&base, &root, &chats).is_some(), "the inbox is in it");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(unusable_root(&elsewhere, &root, &chats).is_none());
        assert!(unusable_root(Path::new("relative"), &root, &chats).is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_a_chats_own_folder_name_is_one() {
        assert!(safe_name("mwuxdk6g-eexiqq") && safe_name("a_b"));
        assert!(!safe_name("..") && !safe_name("a\\b") && !safe_name("") && !safe_name("a/b"));
    }
}
