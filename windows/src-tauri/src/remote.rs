// Lumo from your other devices (Settings → Other devices): a phone, a tablet
// or another computer opens Lumo's own page on this PC, to chat, follow the
// agents and answer their requests. Off until the user turns it on.
//
// The server, who gets in and what a device may ask are in the lumo-remote
// crate (../../remote); this file gives it the app:
//   - the chats and the requests are the island page's, so what a device asks
//     goes there (`remote-ask`, answered with `remote_reply`) and what changes
//     comes from there (`remote_publish`), only while a page is open;
//   - the list of devices is a file sealed with a key kept in the Windows
//     Credential Manager, like the key notifications are signed with;
//   - with "Chat with the PC off" on, and only over Tailscale's HTTPS, a device
//     keeps the chats with their files, and asks Claude or Google by itself
//     while this PC is off, with a key the user made for the devices;
//   - outside home, `tailscale serve` gives the page an HTTPS address only the
//     user's own devices reach. Lumo runs it on a click in Settings, never by itself.
//
// Notifications go only to devices that asked for them, encrypted for each
// (push.rs), through the push service of its browser.

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use lumo_remote::devices::Devices;
use lumo_remote::push::{self, Sender};
use lumo_remote::server::{Asked, Given, Made, Shown, Watched, MAX_FILE};
use lumo_remote::{b64, now_ms, random, tailscale, App, Refusal, Rights, Server};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

use crate::computer::Sight;
use crate::i18n::t;
use crate::island::WINDOW_LABEL;
use crate::{chat_files, files, log, orchestra, platform, secrets, web_image};

/// The key the list of devices is sealed with, and the one notifications are signed with.
pub const LIST_KEY: &str = "remote-devices-key";
pub const PUSH_KEY: &str = "remote-push-key";
/// The keys the devices ask the AIs with while this PC is off, by provider:
/// the one the user made for them, and the one this PC uses, which goes there
/// only where the user picked it (Settings::remote_alone_pc_keys).
pub const AI_KEYS: [(&str, &str, &str); 2] =
    [("anthropic", "remote-anthropic-key", crate::claude::KEY), ("google", "remote-google-key", crate::live::KEY)];

/// The name of the key the devices ask `provider` with (providers.ts awayKey).
fn away_key(provider: &str, pcs: &[String]) -> Option<&'static str> {
    let (id, own, pc) = AI_KEYS.into_iter().find(|(id, ..)| *id == provider)?;
    Some(if pcs.iter().any(|p| p == id) { pc } else { own })
}

/// How long the island may take to answer a device.
const ISLAND_LIMIT: Duration = Duration::from_secs(12);
/// A list of models asks the providers, or a local server that is starting.
const MODELS_LIMIT: Duration = Duration::from_secs(30);
/// With somebody at this PC, a request is theirs first: the devices hear of it after this.
const AT_THE_PC: Duration = Duration::from_secs(20);
/// No key and no mouse for this long: nobody is at this PC.
const AWAY_AFTER_MS: u64 = 60_000;
/// Said to the push services: where to find who wrote the sender (RFC 8292).
const ABOUT: &str = "https://github.com/Rccrd12/Lumo";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The server while it runs, and the task that answers its callers.
struct Running {
    server: Arc<Server<Lumo>>,
    port: u16,
    task: tauri::async_runtime::JoinHandle<()>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// Why it doesn't run although it is on: another program has the port.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);
/// The island's page listens (`remote_ready`).
static READY: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Where the island's answer to one question goes: what it said, or why not.
type Reply = oneshot::Sender<Result<Value, String>>;
/// What the island was asked and hasn't answered yet.
static ASKED: Mutex<Option<HashMap<u64, Reply>>> = Mutex::new(None);
/// The chats whose answer being written was asked from a device.
static FROM_DEVICE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// The chats on the open pages.
static LOOKED_AT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn server() -> Option<Arc<Server<Lumo>>> {
    lock(&RUNNING).as_ref().map(|r| r.server.clone())
}

/// A key kept in the Credential Manager, made the first time.
fn kept(name: &str, make: impl Fn() -> Option<String>) -> Option<String> {
    if let Some(key) = secrets::get(name) {
        return Some(key);
    }
    let key = make()?;
    secrets::set(name, &key).map_err(|err| log::line(format!("remote: can't keep {name}: {err}"))).ok()?;
    Some(key)
}

fn list_key() -> Option<[u8; 32]> {
    b64::decode(&kept(LIST_KEY, || Some(b64::encode(&random::<32>())))?)?.try_into().ok()
}

fn sender() -> Option<Sender> {
    Sender::open(&kept(PUSH_KEY, Sender::make)?)
}

fn list_path() -> PathBuf {
    platform::local_dir().join("remote-devices")
}

fn load_devices() -> Devices {
    let Ok(sealed) = std::fs::read(list_path()) else { return Devices::default() };
    list_key().and_then(|key| Devices::open(&sealed, &key)).unwrap_or_else(|| {
        log::line("remote: the list of devices can't be read, they have to be connected again");
        Devices::default()
    })
}

/// One write of the list at a time.
static SAVING: Mutex<()> = Mutex::new(());

fn save_devices(server: &Server<Lumo>) -> std::io::Result<()> {
    let _one = lock(&SAVING);
    let key = list_key().ok_or_else(|| std::io::Error::other("no key"))?;
    let sealed = server.devices(|d| d.seal(&key));
    let path = list_path();
    platform::ensure_private_dir(&platform::local_dir())?;
    let temp = path.with_extension("new");
    std::fs::write(&temp, sealed)?;
    std::fs::rename(&temp, &path)
}

// What the server takes, the inbox does too.
const _: () = assert!(MAX_FILE == files::MAX_PASTE);

/// Lumo, as the server sees it.
struct Lumo {
    handle: AppHandle,
}

impl App for Lumo {
    fn asset(&self, path: &str) -> Option<Vec<u8>> {
        let asset = self.handle.asset_resolver().get(path.to_string())?;
        // Tauri gives the island's page for a file that isn't there.
        (path.ends_with(".html") || asset.mime_type != "text/html").then_some(asset.bytes)
    }

    fn ask<'a>(&'a self, what: &'static str, body: Value) -> Asked<'a> {
        Box::pin(async move {
            // Not through the island: the mouse stops now, whatever the island is doing.
            if let "pause" | "resume" = what {
                let chat = body["chat"].as_str().unwrap_or_default();
                if matches!(shows_screen(&self.handle, chat), Sight::Off) {
                    return Err(Refusal::Late);
                }
                crate::computer::pause_from_afar(&self.handle, what == "pause");
                return Ok(json!({}));
            }
            // Stop too, then the island ends the answer.
            if what == "stop" && !matches!(shows_screen(&self.handle, body["chat"].as_str().unwrap_or_default()), Sight::Off) {
                crate::computer::stop(&self.handle);
            }
            if !READY.load(Ordering::SeqCst) {
                return Err(Refusal::Away);
            }
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let (tell, told) = oneshot::channel();
            lock(&ASKED).get_or_insert_default().insert(id, tell);
            let sent = self.handle.emit_to(WINDOW_LABEL, "remote-ask", json!({ "id": id, "what": what, "body": body }));
            let limit = if matches!(what, "models" | "repos") { MODELS_LIMIT } else { ISLAND_LIMIT };
            let answer = match sent {
                Ok(()) => tokio::time::timeout(limit, told).await,
                Err(_) => Ok(Ok(Err(String::new()))),
            };
            lock(&ASKED).get_or_insert_default().remove(&id);
            match answer {
                Ok(Ok(Ok(value))) => Ok(value),
                Ok(Ok(Err(why))) if !why.is_empty() => Err(Refusal::Said(why)),
                Ok(_) => Err(Refusal::Away),
                Err(_) => Err(Refusal::Late),
            }
        })
    }

    fn file<'a>(&'a self, name: String, bytes: Vec<u8>) -> Asked<'a> {
        Box::pin(async move {
            // In the inbox, like a file dropped on the island: the message that takes it moves it to its chat's folder.
            let kept = tauri::async_runtime::spawn_blocking(move || files::write_in(&name, &bytes)).await;
            let file = kept.map_err(|_| Refusal::Late)?.map_err(Refusal::Said)?;
            let named = self.ask("file", json!({ "name": file.name, "path": file.path })).await;
            if named.is_err() {
                let _ = std::fs::remove_file(&file.path);
            }
            named
        })
    }

    fn screen<'a>(&'a self, chat: String, view: String, after: u64) -> Shown<'a> {
        Box::pin(crate::computer_live::next(move || shows_screen(&self.handle, &chat), view, after))
    }

    fn made<'a>(&'a self, chat: String, file: String) -> Given<'a, Made> {
        Box::pin(async move {
            // The island knows which file it is; where it is on this PC stays between the two.
            let told = self.ask("made", json!({ "chat": chat, "file": file })).await?;
            let path = told["path"].as_str().unwrap_or_default().to_string();
            let opened = tauri::async_runtime::spawn_blocking(move || {
                let file = chat_files::for_device(&path)?;
                let name = std::path::Path::new(&path).file_name()?.to_string_lossy().into_owned();
                Some(Made { name, size: file.metadata().ok()?.len(), file })
            });
            opened.await.ok().flatten().ok_or_else(|| Refusal::Said(t("This file is no longer on the PC.")))
        })
    }

    fn picture<'a>(&'a self, url: String, asked: bool) -> Given<'a, Vec<u8>> {
        Box::pin(async move { web_image::picture(&url, asked).await.map_err(Refusal::Said) })
    }

    fn rights(&self) -> Rights {
        let shared = self.handle.state::<crate::Shared>();
        let s = lock(&shared.settings);
        Rights { answer: s.remote_answer, confirm: s.remote_confirm, alone: s.remote_alone }
    }

    fn alone(&self) -> Value {
        let (confirm, pcs) = {
            let shared = self.handle.state::<crate::Shared>();
            let s = lock(&shared.settings);
            (s.remote_alone_confirm, s.remote_alone_pc_keys.clone())
        };
        let keys: serde_json::Map<String, Value> =
            AI_KEYS.iter().filter_map(|(provider, ..)| Some((provider.to_string(), json!(secrets::get(away_key(provider, &pcs)?)?)))).collect();
        json!({ "keys": keys, "system": crate::chat::system_prompt_away(), "confirm": confirm })
    }

    fn about(&self) -> Value {
        let images = lock(&self.handle.state::<crate::Shared>().settings).web_images;
        json!({ "pc": pc_name(), "user": platform::first_name(), "lang": crate::i18n::current(), "version": env!("CARGO_PKG_VERSION"), "images": images })
    }

    fn push_key(&self) -> Option<String> {
        sender().map(|s| s.public())
    }

    fn watched(&self, watched: Watched) {
        lock(&LOOKED_AT).clone_from(&watched.chats);
        let _ = self.handle.emit_to(WINDOW_LABEL, "remote-watched", &watched);
        changed(&self.handle);
    }

    fn devices_changed(&self) {
        let handle = self.handle.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(Err(err)) = server().map(|s| save_devices(&s)) {
                log::line(format!("remote: can't save the list of devices: {err}"));
            }
            changed(&handle);
        });
    }
}

/// Settings on screen, and the island, look again.
fn changed(app: &AppHandle) {
    let _ = app.emit("remote-changed", ());
}

fn pc_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

/// Starts or stops the server as the settings say, and keeps the PC awake
/// while devices may come in. Called when Lumo opens, when the settings
/// change, and when the PC is plugged in or not.
pub fn refresh(app: &AppHandle) {
    let (on, port, awake) = {
        let shared = app.state::<crate::Shared>();
        let s = lock(&shared.settings);
        (s.remote_on, s.remote_port, s.remote_awake)
    };
    platform::keep_awake(on && awake && !crate::energy::on_battery());
    let mut running = lock(&RUNNING);
    if running.as_ref().is_some_and(|r| on && r.port == port) {
        return;
    }
    let was = running.take();
    if let Some(old) = &was {
        old.task.abort();
        log::line("remote: off");
    }
    *lock(&PROBLEM) = None;
    if on {
        match listen(port) {
            Ok(listener) => {
                let server = Arc::new(Server::new(Lumo { handle: app.clone() }, load_devices()));
                let (me, handle) = (server.clone(), app.clone());
                let task = tauri::async_runtime::spawn(async move {
                    match tokio::net::TcpListener::from_std(listener) {
                        Ok(listener) => me.run(listener).await,
                        Err(err) => log::line(format!("remote: {err}")),
                    }
                    changed(&handle);
                });
                log::line(format!("remote: on, port {port}"));
                *running = Some(Running { server, port, task });
            }
            Err(err) => {
                log::line(format!("remote: port {port}: {err}"));
                let taken = t("Another program uses Lumo's port.");
                *lock(&PROBLEM) = Some(taken);
            }
        }
    }
    drop(running);
    // Outside the lock: it tells the island nobody looks any more.
    if let Some(old) = was {
        old.server.stop();
    }
    changed(app);
}

fn listen(port: u16) -> std::io::Result<std::net::TcpListener> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

// ── The island's side ─────────────────────────────────────────────────────────

/// The island's page listens to `remote-ask` from now on.
#[tauri::command]
pub fn remote_ready() {
    READY.store(true, Ordering::SeqCst);
}

/// What the island answers to a device: a value, or why not in words.
#[tauri::command]
pub fn remote_reply(id: u64, value: Option<Value>, error: Option<String>) {
    if let Some(tell) = lock(&ASKED).get_or_insert_default().remove(&id) {
        let _ = tell.send(match error {
            Some(why) => Err(why),
            None => Ok(value.unwrap_or(Value::Null)),
        });
    }
}

/// What changed on the island, for the open pages; with `chat`, for those that look at it.
#[tauri::command]
pub fn remote_publish(name: String, value: Value, chat: Option<String>) {
    // The names the page knows: nothing else becomes an event of the stream.
    if !matches!(name.as_str(), "home" | "chat" | "live" | "agent") {
        return;
    }
    if let Some(server) = server() {
        server.publish(&name, &value.to_string(), chat.as_deref());
    }
}

// ── Computer use ──────────────────────────────────────────────────────────────

/// The answer about to be written in `chat` was asked from a device, or not
/// (lib.rs chat_send). A project (orchestra.rs) is one chat: whoever wrote to
/// it last has all its members at work.
pub fn note_question(chat: &str, from_device: bool) {
    let mut chats = lock(&FROM_DEVICE);
    let chats = chats.get_or_insert_default();
    if from_device {
        chats.insert(chat.to_string());
    } else {
        chats.remove(chat);
    }
}

/// Whether `chat`, or the chat its part of the work belongs to, was asked from a device.
fn from_device(chat: &str) -> bool {
    let chat = orchestra::shared_folder(crate::computer_handoff::shown_chat(chat));
    lock(&FROM_DEVICE).as_ref().is_some_and(|chats| chats.contains(&chat))
}

fn may_use_computer(app: &AppHandle) -> bool {
    lock(&app.state::<crate::Shared>().settings).remote_computer
}

/// Whether `chat`'s answer may not use the computer: it was asked from a
/// device, and nobody may be in front of this PC (Settings → Other devices).
pub fn keeps_off_computer(app: &AppHandle, chat: &str) -> bool {
    from_device(chat) && !may_use_computer(app)
}

/// What a page that shows `chat` may see of the screen: only while the AI it
/// was asked from there works on it.
fn shows_screen(app: &AppHandle, chat: &str) -> Sight {
    if !from_device(chat) || !may_use_computer(app) || !lock(&LOOKED_AT).iter().any(|c| c == chat) {
        return Sight::Off;
    }
    crate::computer::sight(chat)
}

// ── Notifications ─────────────────────────────────────────────────────────────

/// A notification for the devices whose page isn't open.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// What it is about: a newer one on the same thing takes its place.
    tag: String,
    title: String,
    body: String,
    /// Where a tap on it leads in the page ("#/request/…").
    to: String,
    /// How many requests wait, for the number on the app's icon.
    waiting: u32,
    /// Somebody at this PC sees it here first: the devices hear of it only if it still waits.
    here_first: bool,
    /// Somebody at this PC has seen it: the devices hear of it only when nobody is.
    #[serde(default)]
    away_only: bool,
}

/// The notices that wait for whoever is at this PC, by tag, and which one it is.
static HELD: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

#[tauri::command]
pub fn remote_notify(notice: Notice) {
    let Some(server) = server().filter(|s| s.devices(|d| d.list().iter().any(|d| d.push.is_some()))) else { return };
    let here = platform::idle_ms() < AWAY_AFTER_MS && !platform::screen_locked();
    if notice.away_only && here {
        return;
    }
    let wait = notice.here_first && here;
    let turn = NEXT.fetch_add(1, Ordering::Relaxed);
    lock(&HELD).get_or_insert_default().insert(notice.tag.clone(), turn);
    tauri::async_runtime::spawn(async move {
        if wait {
            tokio::time::sleep(AT_THE_PC).await;
        }
        {
            // Answered meanwhile, or another took its place.
            let mut held = lock(&HELD);
            let held = held.get_or_insert_default();
            if held.get(&notice.tag) != Some(&turn) {
                return;
            }
            held.remove(&notice.tag);
        }
        deliver(&server, &notice).await;
    });
}

/// What `tag` was about is settled: its notice, if it still waits, doesn't go.
#[tauri::command]
pub fn remote_settled(tag: String) {
    lock(&HELD).get_or_insert_default().remove(&tag);
}

/// The first `max` characters of a text, on one line.
fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max { line } else { line.chars().take(max - 1).chain(Some('…')).collect() }
}

async fn deliver(server: &Server<Lumo>, notice: &Notice) {
    let Some(sender) = sender() else { return };
    let open = server.open_now();
    let devices: Vec<_> = server.devices(|d| d.list().iter().filter(|d| !open.contains(&d.id)).filter_map(|d| Some((d.id.clone(), d.push.clone()?))).collect());
    let text = json!({ "tag": notice.tag, "title": short(&notice.title, 80), "body": short(&notice.body, 200), "to": notice.to, "waiting": notice.waiting }).to_string();
    for (id, to) in devices {
        let Ok(url) = reqwest::Url::parse(&to.endpoint) else { continue };
        let (Some(body), Some(signed)) = (push::encrypt(&to, &text), sender.authorization(&to, ABOUT, now_ms() / 1000)) else { continue };
        let Ok(client) = crate::net::client(&url, Duration::from_secs(20)) else { continue };
        let sent = client
            .post(url.clone())
            .header("Authorization", signed)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", push::KEEP_SECONDS.to_string())
            .header("Urgency", "high")
            .body(body)
            .send()
            .await;
        match sent {
            Ok(r) if r.status().is_success() => {}
            // The device took its permission back, or the app was removed from it.
            Ok(r) if matches!(r.status().as_u16(), 404 | 410) => server.drop_push(&id),
            Ok(r) => log::line(format!("remote: notification refused by {}: {}", crate::net::host_for_log(&url), r.status())),
            Err(err) => log::line(format!("remote: notification not sent: {}", err.without_url())),
        }
    }
}

// ── Settings ──────────────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    id: String,
    name: String,
    /// Its page is open now.
    open: bool,
    /// When it was last used (epoch ms).
    used: u64,
    /// Connected through Tailscale.
    secure: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    running: bool,
    /// Why it doesn't run although it is on, in words.
    problem: Option<String>,
    /// The page's addresses on the home network, the likeliest first.
    addresses: Vec<String>,
    devices: Vec<DeviceRow>,
}

#[tauri::command(async)]
pub fn remote_status() -> Status {
    let (server, port) = match lock(&RUNNING).as_ref() {
        Some(r) => (Some(r.server.clone()), r.port),
        None => (None, 0),
    };
    let Some(server) = server else {
        return Status { running: false, problem: lock(&PROBLEM).clone(), addresses: Vec::new(), devices: Vec::new() };
    };
    let open = server.open_now();
    let mut devices: Vec<DeviceRow> = server.devices(|d| {
        d.list().iter().map(|d| DeviceRow { id: d.id.clone(), name: d.name.clone(), open: open.contains(&d.id), used: d.used, secure: d.secure }).collect()
    });
    devices.sort_by_key(|d| (!d.open, std::cmp::Reverse(d.used)));
    let addresses = platform::home_addresses().into_iter().map(|ip| format!("http://{ip}:{port}")).collect();
    Status { running: true, problem: None, addresses, devices }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Number {
    digits: Option<String>,
    seconds: u64,
    /// Too many wrong ones were typed: only a new one opens again.
    locked: bool,
}

/// The number that connects a device; `fresh` makes a new one.
#[tauri::command]
pub fn remote_number(fresh: bool) -> Option<Number> {
    let (number, locked) = server()?.number(fresh);
    let (digits, seconds) = number.map_or((None, 0), |(d, left)| (Some(d), left.as_secs()));
    Some(Number { digits, seconds, locked })
}

/// The models the devices' key opens at `provider`, for the ones they pick there.
#[tauri::command]
pub async fn remote_models(shared: tauri::State<'_, crate::Shared>, provider: String) -> Result<Vec<crate::chat::ModelInfo>, String> {
    let pcs = lock(&shared.settings).remote_alone_pc_keys.clone();
    let key = away_key(&provider, &pcs).and_then(secrets::get);
    let key = key.ok_or_else(|| t("No API key — add it in Settings."))?;
    crate::chat::models_of_key(&provider, &key).await
}

#[tauri::command]
pub fn remote_disconnect(id: String) {
    if let Some(server) = server() {
        server.forget(&id);
    }
}

// ── Tailscale ─────────────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tailscale {
    /// "missing", "off" (not running or signed out), "ready" or "on".
    state: &'static str,
    /// The page's HTTPS address, once it is on.
    address: Option<String>,
    /// A page Tailscale asks the user to visit first.
    visit: Option<String>,
    /// What went wrong, in Tailscale's words.
    problem: Option<String>,
}

impl Tailscale {
    fn is(state: &'static str) -> Self {
        Self { state, address: None, visit: None, problem: None }
    }
}

fn tailscale_exe() -> Option<PathBuf> {
    let installed = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("Tailscale").join("tailscale.exe")).filter(|p| p.is_file());
    installed.or_else(|| platform::find_on_path("tailscale"))
}

/// Runs the Tailscale program for at most `limit`; what it wrote, and whether
/// it ended well. It waits for the user when HTTPS isn't on for their network:
/// what it asked is in what it wrote, and it is ended.
fn run_tailscale(exe: &PathBuf, args: &[&str], limit: Duration) -> (bool, String) {
    use std::io::Read;
    let mut cmd = Command::new(exe);
    platform::no_console(&mut cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let Ok(mut child) = cmd.spawn() else { return (false, String::new()) };
    let said = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)].into_iter().flatten() {
        let said = said.clone();
        readers.push(std::thread::spawn(move || {
            let mut pipe = pipe;
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                let mut said = lock(&said);
                if said.len() < 1024 * 1024 {
                    said.extend_from_slice(&chunk[..n]);
                }
            }
        }));
    }
    let until = Instant::now() + limit;
    let well = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    for reader in readers {
        let _ = reader.join();
    }
    let text = String::from_utf8_lossy(&lock(&said)).into_owned();
    (well, text)
}

/// What Tailscale is on this PC, and the page's address on it.
fn look_at_tailscale(port: u16) -> Tailscale {
    let Some(exe) = tailscale_exe() else { return Tailscale::is("missing") };
    let (_, status) = run_tailscale(&exe, &["status", "--json"], Duration::from_secs(8));
    let Some(name) = tailscale::own_name(&status) else { return Tailscale::is("off") };
    let (_, serve) = run_tailscale(&exe, &["serve", "status", "--json"], Duration::from_secs(8));
    match tailscale::served_on(&serve, port) {
        Some(https) => Tailscale { address: Some(tailscale::address(&name, https)), ..Tailscale::is("on") },
        None => Tailscale::is("ready"),
    }
}

fn page_port(app: &AppHandle) -> u16 {
    lock(&app.state::<crate::Shared>().settings).remote_port
}

#[tauri::command(async)]
pub fn remote_tailscale(app: AppHandle) -> Tailscale {
    look_at_tailscale(page_port(&app))
}

/// The page's HTTPS address on the user's tailnet, given or taken back: a
/// click in Settings. Never on a port another program is served on.
#[tauri::command(async)]
pub fn remote_tailscale_set(app: AppHandle, on: bool) -> Tailscale {
    let port = page_port(&app);
    let Some(exe) = tailscale_exe() else { return Tailscale::is("missing") };
    let (_, serve) = run_tailscale(&exe, &["serve", "status", "--json"], Duration::from_secs(8));
    let mine = tailscale::served_on(&serve, port);
    let (well, said) = match (on, mine) {
        (true, None) => {
            let Some(https) = tailscale::free_port(&serve) else {
                return Tailscale { problem: Some(t("Every address Tailscale can give is taken.")), ..Tailscale::is("ready") };
            };
            run_tailscale(&exe, &["serve", "--bg", &format!("--https={https}"), &tailscale::target(port)], Duration::from_secs(15))
        }
        (false, Some(https)) => run_tailscale(&exe, &["serve", &format!("--https={https}"), "off"], Duration::from_secs(15)),
        _ => (true, String::new()),
    };
    let mut now = look_at_tailscale(port);
    if !well && (now.state == "on") != on {
        now.visit = tailscale::page_to_visit(&said);
        if now.visit.is_none() {
            now.problem = said.lines().map(str::trim).rfind(|l| !l.is_empty()).map(|l| short(l, 200));
        }
        log::line(format!("remote: tailscale serve: {}", short(&said, 300)));
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_keys_can_be_stored() {
        for key in [LIST_KEY, PUSH_KEY].into_iter().chain(AI_KEYS.into_iter().flat_map(|(_, own, pc)| [own, pc])) {
            assert!(secrets::KNOWN_KEYS.contains(&key), "{key}");
        }
    }

    #[test]
    fn this_pcs_key_goes_to_the_devices_only_where_it_was_picked() {
        let picked = ["anthropic".to_string(), "openai".to_string()];
        assert_eq!(away_key("anthropic", &[]), Some("remote-anthropic-key"));
        assert_eq!(away_key("anthropic", &picked), Some("anthropic-api-key"));
        assert_eq!(away_key("google", &picked), Some("remote-google-key"));
        assert_eq!(away_key("openai", &picked), None);
    }

    #[test]
    fn a_notifications_text_is_one_short_line() {
        assert_eq!(short("  a\n b  ", 10), "a b");
        assert_eq!(short("abcdef", 4), "abc…");
        assert_eq!(short("abcd", 4), "abcd");
    }

    #[test]
    fn this_pcs_addresses_are_private_ones() {
        // Whatever network the tests run on, the call is Windows' own.
        for ip in platform::home_addresses() {
            assert!(ip.is_private());
        }
    }

    #[test]
    fn a_question_from_a_device_is_the_chats_last_one() {
        note_question("chat-remote-test", true);
        assert!(from_device("chat-remote-test") && from_device("chat-remote-test#plans"));
        note_question("chat-remote-test", false);
        assert!(!from_device("chat-remote-test"));
        // A project asked from a device: whichever member works on it.
        note_question("orch-remote-test", true);
        assert!(from_device("orch-remote-test-m-coordinator") && from_device("orch-remote-test-m-t1#carries-out"));
        note_question("orch-remote-test", false);
        assert!(!from_device("orch-remote-test-m-t1"));
    }
}
