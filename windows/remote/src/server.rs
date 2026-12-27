// The server itself: who is calling, which device it is, what it may ask.
//
// Reading goes over one stream of events a device keeps open while its page is
// on screen (`/api/events`): what the page shows whole at first, then what
// changes. Asking goes over small POSTs, taken only from this server's own
// page. The answers come from the app through `App`: the chats and the
// permissions stay where they are, in the island.

use std::collections::HashMap;
use std::fs::File;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::{pin, Pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};

use crate::access::{self, Place};
use crate::devices::{Device, Devices};
use crate::http::{self, Body, Request, Response, Unread};
use crate::pairing::{Pairing, Tried};
use crate::passkey::Passkey;
use crate::push::Subscription;
use crate::{b64, now_ms, random};

/// The most callers answered at once.
const MAX_CALLERS: usize = 96;
/// The most pages kept up to date at once.
const MAX_STREAMS: usize = 24;
/// Changes waiting for a device that reads slowly; past this it starts again.
const WAITING: usize = 512;
/// How often a quiet stream says it is still there.
const PING: Duration = Duration::from_secs(20);
/// How long the device's own confirmation may take.
const CONFIRM_FOR: Duration = Duration::from_secs(120);
/// How long a device keeps its cookie, renewed each time its page opens.
const COOKIE_SECONDS: u64 = 180 * 24 * 60 * 60;

/// The biggest file a device sends for a message.
pub const MAX_FILE: usize = 32 * 1024 * 1024;
/// The biggest a chat's turns said on a device may be.
const MAX_MERGE: usize = 4 * 1024 * 1024;
/// The most files that go with one message.
const MAX_FILES: usize = 10;
/// The files taken at once: the others wait, on the device.
const FILES_AT_ONCE: usize = 3;
/// How long one may take to come.
const FILE_WITHIN: Duration = Duration::from_secs(600);
/// How long the address a file is saved from works, and how many at most.
const SAVE_FOR: Duration = Duration::from_secs(600);
const MAX_SAVES: usize = 64;
/// The longest address of a picture from the web.
const MAX_ADDRESS: usize = 4000;

/// Why the app did not do what a device asked.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The island isn't there to answer (Lumo is starting).
    Away,
    /// It took too long.
    Late,
    /// It can't, in words for the page.
    Said(String),
}

/// What the user lets the devices do (Settings → Other devices).
#[derive(Clone, Copy, Debug, Default)]
pub struct Rights {
    /// Answer the agents' permission requests and questions.
    pub answer: bool,
    /// Allow only after the device's own Face ID, fingerprint or Windows Hello.
    pub confirm: bool,
    /// Keep the chats, and ask the AIs by themselves while this PC is off.
    pub alone: bool,
}

pub type Asked<'a> = Pin<Box<dyn Future<Output = Result<Value, Refusal>> + Send + 'a>>;

/// The PC's screen while an AI a device set to work uses it, or what changed of it.
#[derive(Debug, Default)]
pub struct Frame {
    /// Which one it is and where it goes, for the page (src/remote/screen.ts).
    pub about: Value,
    /// A JPEG; empty when there is nothing new to see.
    pub picture: Vec<u8>,
}

pub type Shown<'a> = Pin<Box<dyn Future<Output = Frame> + Send + 'a>>;

/// A file an answer made or changed, opened to be read.
#[derive(Debug)]
pub struct Made {
    pub name: String,
    pub size: u64,
    pub file: File,
}

pub type Given<'a, T> = Pin<Box<dyn Future<Output = Result<T, Refusal>> + Send + 'a>>;

/// The app behind the server.
pub trait App: Send + Sync + 'static {
    /// A file of the page, by its path in the app's own bundle.
    fn asset(&self, path: &str) -> Option<Vec<u8>>;
    /// Asks the island for something: a snapshot, a message to send, a decision.
    fn ask<'a>(&'a self, what: &'static str, body: Value) -> Asked<'a>;
    /// Keeps a file a device sends for its next message; the answer names it
    /// for that message, and never says where it is.
    fn file<'a>(&'a self, name: String, bytes: Vec<u8>) -> Asked<'a>;
    /// The screen the AI of `chat` works on, for the page `view` of a device, which had it up to
    /// `after` when it began: answers when something changed, or after a while. The page asks for
    /// more than one at a time, and each goes on from the one before it.
    fn screen<'a>(&'a self, chat: String, view: String, after: u64) -> Shown<'a>;
    /// What a device asks the AIs with while this PC is off: the keys made
    /// for the devices, and Lumo's instructions. Asked only with `Rights::alone`.
    fn alone(&self) -> Value;
    /// The file `file` of the answers of `chat`, by the name the island gives it: only one of those, never any other.
    fn made<'a>(&'a self, chat: String, file: String) -> Given<'a, Made>;
    /// A picture of an answer that is on the web, downloaded by the PC; `asked`: with a tap on Load image.
    fn picture<'a>(&'a self, url: String, asked: bool) -> Given<'a, Vec<u8>>;
    fn rights(&self) -> Rights;
    /// This PC's name, Lumo's language and version.
    fn about(&self) -> Value;
    /// The public key a browser subscribes to notifications with.
    fn push_key(&self) -> Option<String>;
    /// The devices with their page open, and the chats they look at, changed.
    fn watched(&self, watched: Watched);
    /// The list of devices changed: it is to be written down.
    fn devices_changed(&self);
}

/// What the open pages look at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Watched {
    /// How many pages are open.
    pub pages: usize,
    /// The chats on them, each once.
    pub chats: Vec<String>,
}

struct Stream {
    id: u64,
    device: String,
    chat: Option<String>,
    to: mpsc::Sender<String>,
}

/// A file on its way to being saved: its address is the only key to it, since
/// what saves it (an iPhone's Safari, for a page opened from its icon) may not have the cookie.
struct Save {
    key: String,
    device: String,
    chat: String,
    file: String,
    until: Instant,
}

struct Challenge {
    text: String,
    /// What it confirms: a new passkey, or one decision on one request.
    about: String,
    until: Instant,
}

pub struct Server<A: App> {
    pub app: A,
    devices: Mutex<Devices>,
    pairing: Mutex<Pairing>,
    streams: Mutex<(u64, Vec<Stream>)>,
    challenges: Mutex<HashMap<String, Challenge>>,
    saves: Mutex<Vec<Save>>,
    callers: AtomicUsize,
    files: Semaphore,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One request, and who makes it.
struct Call {
    request: Request,
    /// The address the device used, with its port.
    host: String,
    /// Reached over HTTPS, through `tailscale serve`.
    secure: bool,
}

/// What a request gets: an answer, or the stream of events.
enum Reply {
    /// The caller left before it had said all.
    Nobody,
    Whole(Response),
    /// The head, then the file.
    File(Response, Made),
    Events { device: String, chat: Option<String> },
}

impl From<Response> for Reply {
    fn from(r: Response) -> Self {
        Self::Whole(r)
    }
}

fn failed(status: u16, why: &str) -> Response {
    Response::json(status, &json!({ "error": why }))
}

/// What the app said, as the page gets it.
fn answered(said: Result<Value, Refusal>) -> Response {
    match said {
        Ok(answer) => Response::json(200, &answer),
        Err(Refusal::Away) => failed(503, "away"),
        Err(Refusal::Late) => failed(504, "late"),
        Err(Refusal::Said(why)) => Response::json(409, &json!({ "error": "said", "text": why })),
    }
}

/// One of the words of an address's query, when it says something of a sane length.
fn asked_for(call: &Call, name: &str) -> Option<String> {
    call.request.query(name).filter(|v| !v.is_empty() && v.len() <= 100)
}

/// Why the app didn't, as the page gets it.
fn refused(why: Refusal) -> Response {
    answered(Err(why))
}

/// The pictures the page shows as they are; any other file is only bytes to it,
/// so nothing an answer made ever runs on this address.
fn picture_type(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn text(body: &Value, name: &str) -> Option<String> {
    body.get(name).and_then(Value::as_str).map(str::to_string)
}

/// The cookie's name: over HTTPS one a browser takes only from HTTPS, for this address alone.
fn cookie_name(secure: bool) -> &'static str {
    if secure { "__Host-lumo" } else { "lumo" }
}

fn cookie(secure: bool, token: &str, seconds: u64) -> String {
    let only = if secure { "; Secure" } else { "" };
    format!("{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}{only}", cookie_name(secure))
}

/// Where a page's file is in the app's bundle. Only the page's own: the rest
/// of the bundle is the island's.
fn asset_path(path: &str) -> Option<String> {
    match path {
        "/" | "/index.html" => Some("remote.html".into()),
        "/sw.js" | "/manifest.webmanifest" => Some(format!("remote{path}")),
        _ => {
            let name = path.strip_prefix("/assets/").map(|n| ("assets", n)).or_else(|| path.strip_prefix("/icons/").map(|n| ("remote/icons", n)));
            let (folder, name) = name?;
            let plain = !name.is_empty() && !name.starts_with('.') && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'));
            plain.then(|| format!("{folder}/{name}"))
        }
    }
}

fn asset_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

impl<A: App> Server<A> {
    pub fn new(app: A, devices: Devices) -> Self {
        Self {
            app,
            devices: Mutex::new(devices),
            pairing: Mutex::default(),
            streams: Mutex::default(),
            challenges: Mutex::default(),
            saves: Mutex::default(),
            callers: AtomicUsize::new(0),
            files: Semaphore::new(FILES_AT_ONCE),
        }
    }

    // ── What the app asks of it ──────────────────────────────────────────────

    /// Answers callers until the task that runs it ends.
    pub async fn run(self: Arc<Self>, listener: TcpListener) {
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                // Out of sockets, or the network just changed: a moment, then again.
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            };
            // Neither home nor the tailnet: not a word.
            if access::place(peer.ip(), None).is_none() || self.callers.load(Ordering::Relaxed) >= MAX_CALLERS {
                continue;
            }
            self.callers.fetch_add(1, Ordering::Relaxed);
            let me = self.clone();
            tokio::spawn(async move {
                me.answer(stream, peer).await;
                me.callers.fetch_sub(1, Ordering::Relaxed);
            });
        }
    }

    /// Closes every open page, and the number that was waiting.
    pub fn stop(&self) {
        lock(&self.streams).1.clear();
        lock(&self.pairing).stop();
        self.tell_watched();
    }

    pub fn devices<T>(&self, read: impl FnOnce(&Devices) -> T) -> T {
        read(&lock(&self.devices))
    }

    /// The devices with their page open now.
    pub fn open_now(&self) -> Vec<String> {
        lock(&self.streams).1.iter().map(|s| s.device.clone()).collect()
    }

    /// A device disconnected from this PC: out at once, its page closed.
    pub fn forget(&self, id: &str) -> bool {
        let gone = lock(&self.devices).remove(id);
        if gone {
            lock(&self.challenges).remove(id);
            lock(&self.saves).retain(|s| s.device != id);
            lock(&self.streams).1.retain(|s| s.device != id);
            self.tell_watched();
            self.app.devices_changed();
        }
        gone
    }

    /// A device's notifications no longer go: its push service said it left.
    pub fn drop_push(&self, id: &str) {
        let had = lock(&self.devices).get_mut(id).is_some_and(|d| d.push.take().is_some());
        if had {
            self.app.devices_changed();
        }
    }

    /// The number a new device types; `fresh` makes another one.
    pub fn number(&self, fresh: bool) -> (Option<(String, Duration)>, bool) {
        let mut pairing = lock(&self.pairing);
        let now = Instant::now();
        if fresh {
            pairing.start(now);
        }
        (pairing.current(now).map(|(d, left)| (d.to_string(), left)), pairing.is_locked())
    }

    /// Something changed: `name` and its JSON to every open page, or only to
    /// those looking at `chat`.
    pub fn publish(&self, name: &str, data: &str, chat: Option<&str>) {
        let piece = http::event(name, data);
        let mut dropped = false;
        lock(&self.streams).1.retain(|s| {
            if chat.is_some() && s.chat.as_deref() != chat {
                return true;
            }
            // Too far behind, or gone: its page opens the stream again, from the start.
            let kept = s.to.try_send(piece.clone()).is_ok();
            dropped |= !kept;
            kept
        });
        if dropped {
            self.tell_watched();
        }
    }

    fn tell_watched(&self) {
        let watched = {
            let streams = lock(&self.streams);
            let mut chats: Vec<String> = streams.1.iter().filter_map(|s| s.chat.clone()).collect();
            chats.sort();
            chats.dedup();
            Watched { pages: streams.1.len(), chats }
        };
        self.app.watched(watched);
    }

    // ── One caller ───────────────────────────────────────────────────────────

    async fn answer(&self, mut stream: TcpStream, peer: SocketAddr) {
        let _ = stream.set_nodelay(true);
        let (request, body) = match http::read(&mut stream).await {
            Ok(r) => r,
            Err(Unread::Gone) => return,
            Err(Unread::Bad(status)) => {
                if http::write(&mut stream, &failed(status, "request"), false).await.is_ok() {
                    http::see_off(&mut stream).await;
                }
                return;
            }
        };
        let only_head = request.method == "HEAD";
        let Some(call) = placed(request, peer.ip()) else { return };
        let reply = match call {
            Ok(call) => self.hear(&mut stream, call, body).await,
            Err(refused) => Ok(refused.into()),
        };
        match reply.unwrap_or_else(|why| match why {
            Unread::Gone => Reply::Nobody,
            Unread::Bad(status) => failed(status, "request").into(),
        }) {
            Reply::Nobody => {}
            Reply::Whole(response) => {
                let sent = http::write(&mut stream, &response, only_head).await;
                // A refusal may come before the request is all read.
                if sent.is_ok() && response.status >= 400 {
                    http::see_off(&mut stream).await;
                }
            }
            Reply::File(head, made) => {
                let _ = http::write_file(&mut stream, &head, made.file, made.size, only_head).await;
            }
            Reply::Events { device, chat } => self.events(stream, device, chat).await,
        }
    }

    /// The rest of the request, as much of it as its caller may send.
    async fn hear(&self, stream: &mut TcpStream, mut call: Call, body: Body) -> Result<Reply, Unread> {
        if call.request.method == "POST" && call.request.path == "/api/file" {
            return self.file_from(stream, &call, body).await.map(Reply::Whole);
        }
        // What was said while this PC was off comes all together.
        let most = if call.request.path == "/api/merge" { MAX_MERGE } else { http::MAX_BODY };
        call.request.body = body.read(stream, most, http::PATIENCE).await?;
        Ok(self.reply(&call).await)
    }

    /// A file for a message: not a byte of it is read before its device is known.
    async fn file_from(&self, stream: &mut TcpStream, call: &Call, body: Body) -> Result<Response, Unread> {
        if !access::is_own_origin(call.request.header("origin"), &call.host) {
            return Ok(failed(403, "origin"));
        }
        if self.device(call).is_none() {
            return Ok(failed(401, "device"));
        }
        let name = call.request.query("name").unwrap_or_default();
        let Ok(_turn) = self.files.acquire().await else { return Err(Unread::Gone) };
        let bytes = body.read(stream, MAX_FILE, FILE_WITHIN).await?;
        Ok(answered(self.app.file(name, bytes).await))
    }

    async fn reply(&self, call: &Call) -> Reply {
        let r = &call.request;
        match (r.method.as_str(), r.path.strip_prefix("/api/")) {
            ("GET" | "HEAD", None) => match r.path.strip_prefix("/save/") {
                Some(rest) => self.save(rest).await,
                None => self.file(&r.path).asking_ais(self.keeps(call)).into(),
            },
            ("GET", Some(what)) => self.read(call, what).await,
            ("POST", Some(what)) => {
                // Only the page this server gave changes anything.
                if !access::is_own_origin(r.header("origin"), &call.host) {
                    return failed(403, "origin").into();
                }
                match serde_json::from_slice::<Value>(&r.body) {
                    Ok(body) if body.is_object() && what == "picture" => self.picture(call, &body).await.into(),
                    Ok(body) if body.is_object() => self.change(call, what, body).await.into(),
                    _ => failed(400, "request").into(),
                }
            }
            _ => failed(405, "method").into(),
        }
    }

    fn file(&self, path: &str) -> Response {
        let Some((name, body)) = asset_path(path).and_then(|p| self.app.asset(&p).map(|body| (p, body))) else { return failed(404, "missing") };
        // A built file's name changes with what is in it; the others are asked again.
        let keep = if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
        Response::new(200, asset_type(&name), body).header("Cache-Control", keep)
    }

    /// Whether the chats may be kept on the device that calls: only over HTTPS,
    /// where the page opens with this PC off and nobody reads on the way.
    fn keeps(&self, call: &Call) -> bool {
        call.secure && self.app.rights().alone
    }

    /// The file an address made by `saving` is of, whoever asks: nobody else knows the address.
    async fn save(&self, rest: &str) -> Reply {
        let key = rest.split('/').next().unwrap_or("");
        let found = {
            let mut saves = lock(&self.saves);
            saves.retain(|s| s.until > Instant::now());
            saves.iter().find(|s| s.key == key).map(|s| (s.chat.clone(), s.file.clone()))
        };
        let Some((chat, file)) = found else { return failed(404, "missing").into() };
        match self.app.made(chat, file).await {
            Ok(made) => {
                let head = Response::new(200, "application/octet-stream", Vec::new());
                Reply::File(head.header("Cache-Control", "no-store").header("Content-Disposition", http::saved_as(&made.name)), made)
            }
            Err(why) => refused(why).into(),
        }
    }

    /// The address a file is saved from, for a while.
    async fn saving(&self, device: &Device, chat: String, file: String) -> Response {
        // Gone since, it is said now: the browser that follows the address has no page to say it in.
        let name = match self.app.made(chat.clone(), file.clone()).await {
            Ok(made) => made.name,
            Err(why) => return refused(why),
        };
        let key = b64::encode(&random::<32>());
        let to = format!("/save/{key}/{}", http::escape(&name));
        let mut saves = lock(&self.saves);
        saves.retain(|s| s.until > Instant::now());
        if saves.len() >= MAX_SAVES {
            saves.remove(0);
        }
        saves.push(Save { key, device: device.id.clone(), chat, file, until: Instant::now() + SAVE_FOR });
        Response::json(200, &json!({ "to": to, "seconds": SAVE_FOR.as_secs() }))
    }

    /// A picture of an answer that is on the web: the page itself asks no other site for anything.
    async fn picture(&self, call: &Call, body: &Value) -> Response {
        if self.device(call).is_none() {
            return failed(401, "device");
        }
        let Some(url) = text(body, "url").filter(|u| u.len() <= MAX_ADDRESS) else { return failed(400, "request") };
        match self.app.picture(url, body.get("asked") == Some(&Value::Bool(true))).await {
            Ok(bytes) => Response::new(200, "application/octet-stream", bytes).header("Cache-Control", "no-store"),
            Err(why) => refused(why),
        }
    }

    /// The device that calls, by its cookie.
    fn device(&self, call: &Call) -> Option<Device> {
        let token = call.request.cookie(cookie_name(call.secure))?;
        let now = now_ms();
        let mut devices = lock(&self.devices);
        let device = devices.by_token(token, call.secure, now)?.clone();
        let note = devices.used(&device.id, now);
        drop(devices);
        if note {
            self.app.devices_changed();
        }
        Some(device)
    }

    async fn read(&self, call: &Call, what: &str) -> Reply {
        let device = self.device(call);
        if what == "hello" {
            return self.hello(call, device).into();
        }
        let Some(device) = device else { return failed(401, "device").into() };
        match what {
            "events" => {
                let chat = asked_for(call, "chat");
                Reply::Events { device: device.id, chat }
            }
            "models" => {
                let provider = call.request.query("provider").filter(|p| !p.is_empty() && p.len() <= 60);
                let model = call.request.query("model").filter(|m| !m.is_empty() && m.len() <= 300);
                let chat = call.request.query("chat").filter(|c| !c.is_empty() && c.len() <= 100);
                self.asked("models", json!({ "provider": provider, "model": model, "chat": chat })).await.into()
            }
            "made" => {
                let part = |name: &str| call.request.query(name).filter(|v| !v.is_empty() && v.len() <= 100);
                let (Some(chat), Some(file)) = (part("chat"), part("file")) else { return failed(400, "request").into() };
                match self.app.made(chat, file).await {
                    Ok(made) => Reply::File(Response::new(200, picture_type(&made.name).unwrap_or("application/octet-stream"), Vec::new()).header("Cache-Control", "no-store"), made),
                    Err(why) => refused(why).into(),
                }
            }
            "screen" => {
                let chat = call.request.query("chat").filter(|c| !c.is_empty() && c.len() <= 100);
                let Some(chat) = chat else { return failed(400, "request").into() };
                let after = call.request.query("after").and_then(|n| n.parse().ok()).unwrap_or(0);
                // Each device has its own, whatever name another gives itself.
                let view = call.request.query("view").filter(|v| !v.is_empty() && v.len() <= 40).map_or_else(String::new, |v| format!("{}/{v}", device.id));
                let frame = self.app.screen(chat, view, after).await;
                Response::new(200, "image/jpeg", frame.picture).header("Cache-Control", "no-store").header("Lumo-Frame", frame.about.to_string()).into()
            }
            "keep" if self.keeps(call) => self.keep(call).await.into(),
            _ => failed(404, "missing").into(),
        }
    }

    /// The chats a device is to keep, with what it asks the AIs with; or one of them, whole.
    async fn keep(&self, call: &Call) -> Response {
        if let Some(chat) = asked_for(call, "chat") {
            return self.asked("keep", json!({ "chat": chat })).await;
        }
        let mut said = match self.app.ask("keep", json!({})).await {
            Ok(said) => said,
            Err(why) => return answered(Err(why)),
        };
        if let (Some(said), Value::Object(more)) = (said.as_object_mut(), self.app.alone()) {
            said.extend(more);
        }
        Response::json(200, &said)
    }

    /// What the page needs before anything else: whether it is connected.
    fn hello(&self, call: &Call, device: Option<Device>) -> Response {
        let about = self.app.about();
        let Some(device) = device else {
            return Response::json(200, &json!({ "paired": false, "lang": about.get("lang"), "secure": call.secure }));
        };
        let rights = self.app.rights();
        let mut said = json!({
            "paired": true,
            "secure": call.secure,
            "device": device.name,
            "answers": rights.answer,
            "confirms": rights.confirm,
            "alone": self.keeps(call),
            "push": call.secure.then(|| self.app.push_key()).flatten(),
            "pushOn": device.push.is_some(),
            "page": self.built(),
        });
        if let (Some(said), Some(about)) = (said.as_object_mut(), about.as_object()) {
            said.extend(about.clone());
        }
        let token = call.request.cookie(cookie_name(call.secure)).unwrap_or("").to_string();
        Response::json(200, &said).header("Set-Cookie", cookie(call.secure, &token, COOKIE_SECONDS))
    }

    /// The files the page is made of now, by the names in it, which change with
    /// what is in them: one opened before an update knows it by them.
    fn built(&self) -> Vec<String> {
        let page = String::from_utf8(self.app.asset("remote.html").unwrap_or_default()).unwrap_or_default();
        page.split("/assets/").skip(1).map(|rest| rest.chars().take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect()).collect()
    }

    async fn asked(&self, what: &'static str, body: Value) -> Response {
        answered(self.app.ask(what, body).await)
    }

    async fn change(&self, call: &Call, what: &str, body: Value) -> Response {
        if what == "pair" {
            return self.pair(call, &body);
        }
        let Some(device) = self.device(call) else { return failed(401, "device") };
        match what {
            "send" => {
                let files = body.get("files").and_then(Value::as_array).map_or(0, Vec::len);
                if files > MAX_FILES || (files == 0 && text(&body, "text").is_none_or(|v| v.trim().is_empty())) {
                    return failed(400, "request");
                }
                self.asked("send", body).await
            }
            "saving" => {
                let (Some(chat), Some(file)) = (text(&body, "chat"), text(&body, "file")) else { return failed(400, "request") };
                self.saving(&device, chat, file).await
            }
            "mode" => self.mode(call, &device, body).await,
            // A project's question is answered as the agents' are: only where the user lets the devices.
            "choose" if !self.app.rights().answer => failed(403, "answers"),
            "stop" | "pause" | "resume" | "model" | "discard" | "rename" | "delete" | "again" | "choose" | "mute" | "search" | "project" | "repos" | "create" | "usage" => {
                let (what, needed): (&'static str, &[&str]) = match what {
                    "stop" => ("stop", &["chat"]),
                    "pause" => ("pause", &["chat"]),
                    "resume" => ("resume", &["chat"]),
                    "discard" => ("discard", &["file"]),
                    "rename" => ("rename", &["chat", "title"]),
                    "delete" => ("delete", &["chat"]),
                    "mute" => ("mute", &["of"]),
                    "again" => ("again", &["chat", "turn"]),
                    "choose" => ("choose", &["chat", "turn"]),
                    "search" => ("search", &["text"]),
                    "project" => ("project", &[]),
                    "repos" => ("repos", &[]),
                    "usage" => ("usage", &[]),
                    "create" => ("create", &["title"]),
                    _ => ("model", &["chat", "provider", "model"]),
                };
                if needed.iter().any(|name| text(&body, name).is_none_or(|v| v.trim().is_empty())) {
                    return failed(400, "request");
                }
                self.asked(what, body).await
            }
            // What was said on the device while this PC was off, for its chat: taken
            // with the switch off again too, or it would be lost.
            "merge" if call.secure => {
                if text(&body, "chat").is_none_or(|v| v.is_empty()) || body.get("turns").and_then(Value::as_array).is_none_or(Vec::is_empty) {
                    return failed(400, "request");
                }
                self.asked("merge", json!({ "chat": body["chat"], "as": body["as"], "from": body["from"], "turns": body["turns"], "on": body["on"], "device": device.name })).await
            }
            // Why a phone's keyboard didn't come, for this PC's log.
            "keys" => {
                let Some(said) = text(&body, "text").filter(|t| !t.is_empty()) else { return failed(400, "request") };
                self.asked("keys", json!({ "text": said.chars().take(1000).collect::<String>() })).await
            }
            "decide" => self.decide(call, &device, body).await,
            "passkey" => self.passkey(call, &device, &body),
            "push" => {
                let to = body.get("subscription").filter(|s| !s.is_null());
                let made = to.and_then(Subscription::read);
                if to.is_some() && (made.is_none() || !call.secure) {
                    return failed(400, "push");
                }
                if let Some(d) = lock(&self.devices).get_mut(&device.id) {
                    d.push = made;
                }
                self.app.devices_changed();
                Response::json(200, &json!({ "on": to.is_some() }))
            }
            "leave" => {
                self.forget(&device.id);
                Response::json(200, &json!({})).header("Set-Cookie", cookie(call.secure, "", 0))
            }
            _ => failed(404, "missing"),
        }
    }

    /// The number typed on a new device.
    fn pair(&self, call: &Call, body: &Value) -> Response {
        let typed: String = text(body, "code").unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
        match lock(&self.pairing).attempt(&typed, Instant::now()) {
            Tried::Right => {}
            Tried::Wrong(left) => return Response::json(403, &json!({ "error": "wrong", "left": left })),
            Tried::Locked => return failed(429, "locked"),
            Tried::None => return failed(409, "none"),
        }
        let (_, token) = lock(&self.devices).add(&text(body, "name").unwrap_or_default(), call.secure, now_ms());
        self.app.devices_changed();
        Response::json(200, &json!({})).header("Set-Cookie", cookie(call.secure, &token, COOKIE_SECONDS))
    }

    // ── Decisions ────────────────────────────────────────────────────────────

    /// A tap on Allow, Deny or an answer: one decision on one request, never kept for another.
    async fn decide(&self, call: &Call, device: &Device, body: Value) -> Response {
        let rights = self.app.rights();
        if !rights.answer {
            return failed(403, "answers");
        }
        let (Some(request), Some(decision)) = (text(&body, "request"), text(&body, "decision")) else { return failed(400, "request") };
        if request.is_empty() || !matches!(decision.as_str(), "allow" | "deny" | "always" | "edits" | "answer") {
            return failed(400, "request");
        }
        if decision != "deny" {
            if let Some(no) = self.unconfirmed(call, device, &body, &format!("{request}\n{decision}")) {
                return no;
            }
        }
        self.asked("decide", json!({ "request": request, "decision": decision, "answers": body.get("answers"), "device": device.name })).await
    }

    /// What a chat may do without asking. A mode that lets actions through with
    /// no card is as good as their answers, given before: only where the user
    /// lets the devices answer, and with the device's own yes where one is wanted.
    async fn mode(&self, call: &Call, device: &Device, body: Value) -> Response {
        let Some(mode) = text(&body, "mode").filter(|m| !m.is_empty()) else { return failed(400, "request") };
        let chat = text(&body, "chat").unwrap_or_default();
        if !matches!(mode.as_str(), "default" | "plan") {
            if !self.app.rights().answer {
                return failed(403, "modes");
            }
            if let Some(no) = self.unconfirmed(call, device, &body, &format!("{chat}\nmode {mode}")) {
                return no;
            }
        }
        self.asked("mode", json!({ "chat": chat, "mode": mode, "provider": body.get("provider") })).await
    }

    /// Why the device's own yes to `about` is missing, where the user wants one (`Rights::confirm`).
    fn unconfirmed(&self, call: &Call, device: &Device, body: &Value, about: &str) -> Option<Response> {
        if !self.app.rights().confirm {
            return None;
        }
        // Without HTTPS a browser has no Face ID to ask.
        if !call.secure {
            return Some(failed(403, "insecure"));
        }
        let Some(key) = &device.passkey else { return Some(failed(428, "passkey")) };
        let proof = body.get("proof").cloned().unwrap_or(Value::Null);
        let confirmed = self.challenge(&device.id, about).is_some_and(|c| key.confirms(&proof, &c, &call.host));
        (!confirmed).then(|| failed(428, "confirm"))
    }

    /// The challenge made for `about` on this device, once.
    fn challenge(&self, device: &str, about: &str) -> Option<String> {
        let c = lock(&self.challenges).remove(device)?;
        (c.about == about && c.until > Instant::now()).then_some(c.text)
    }

    fn passkey(&self, call: &Call, device: &Device, body: &Value) -> Response {
        if !call.secure {
            return failed(403, "insecure");
        }
        let about = match text(body, "step").as_deref() {
            Some("new") if device.passkey.is_none() => "new".to_string(),
            Some("confirm") => format!("{}\n{}", text(body, "request").unwrap_or_default(), text(body, "decision").unwrap_or_default()),
            Some("save") if device.passkey.is_none() => {
                let made = self.challenge(&device.id, "new").and_then(|c| Passkey::from_new(body, &c, &call.host));
                let Some(made) = made else { return failed(400, "passkey") };
                if let Some(d) = lock(&self.devices).get_mut(&device.id) {
                    d.passkey = Some(made);
                }
                self.app.devices_changed();
                return Response::json(200, &json!({}));
            }
            _ => return failed(400, "passkey"),
        };
        let challenge = b64::encode(&random::<32>());
        lock(&self.challenges).insert(device.id.clone(), Challenge { text: challenge.clone(), about, until: Instant::now() + CONFIRM_FOR });
        Response::json(200, &json!({ "challenge": challenge, "device": device.id, "key": device.passkey.as_ref().map(|k| &k.id) }))
    }

    // ── The stream of events ─────────────────────────────────────────────────

    async fn events(&self, mut stream: TcpStream, device: String, chat: Option<String>) {
        let (to, mut changes) = mpsc::channel(WAITING);
        let id = {
            let mut streams = lock(&self.streams);
            if streams.1.len() >= MAX_STREAMS {
                streams.1.remove(0);
            }
            streams.0 += 1;
            let id = streams.0;
            streams.1.push(Stream { id, device, chat: chat.clone(), to });
            id
        };
        self.tell_watched();
        let _ = self.follow(&mut stream, &mut changes, chat).await;
        lock(&self.streams).1.retain(|s| s.id != id);
        self.tell_watched();
    }

    /// What the page shows, whole, then each change, until the device leaves.
    async fn follow(&self, stream: &mut TcpStream, changes: &mut mpsc::Receiver<String>, chat: Option<String>) -> std::io::Result<()> {
        http::start_events(stream).await?;
        loop {
            match self.app.ask("snapshot", json!({ "chat": chat })).await {
                Ok(whole) => {
                    http::push(stream, &http::event("whole", &whole.to_string())).await?;
                    break;
                }
                // The island is still starting: the page waits with it.
                Err(_) => {
                    http::push(stream, &http::event("wait", "{}")).await?;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
        let (mut from, mut to) = stream.split();
        loop {
            let piece = match next(changes, &mut from).await {
                Next::Change(piece) => piece,
                Next::Quiet => http::event("still", "{}"),
                Next::Over => return Ok(()),
            };
            http::push(&mut to, &piece).await?;
        }
    }
}

/// What happens next on an open page's stream.
enum Next {
    Change(String),
    /// Nothing for `PING`: the page is told it is still connected.
    Quiet,
    /// The device left, or was dropped by `forget`, `stop` or for being too far behind.
    Over,
}

async fn next(changes: &mut mpsc::Receiver<String>, from: &mut (impl AsyncRead + Unpin)) -> Next {
    let mut quiet = pin!(tokio::time::sleep(PING));
    std::future::poll_fn(|cx| {
        if let Poll::Ready(change) = changes.poll_recv(cx) {
            return Poll::Ready(change.map_or(Next::Over, Next::Change));
        }
        // The device says nothing more on this connection: what comes is it leaving.
        let mut nothing = [0u8; 64];
        let mut held = ReadBuf::new(&mut nothing);
        match Pin::new(&mut *from).poll_read(cx, &mut held) {
            Poll::Ready(Ok(())) if !held.filled().is_empty() => cx.waker().wake_by_ref(),
            Poll::Ready(_) => return Poll::Ready(Next::Over),
            Poll::Pending => {}
        }
        quiet.as_mut().poll(cx).map(|()| Next::Quiet)
    })
    .await
}

/// Where the call comes from and by which address; the refusal when it is one
/// this server doesn't answer to, None when it gets no word at all.
fn placed(request: Request, peer: IpAddr) -> Option<Result<Call, Response>> {
    let forwarded = request.header_all("x-forwarded-for");
    let place = access::place(peer, forwarded.as_deref())?;
    // Only `tailscale serve`, on this PC, speaks for someone else.
    let served = place == Place::Tailscale && peer.to_canonical().is_loopback();
    let secure = served && request.header("x-forwarded-proto") == Some("https");
    let host = if served { request.header("x-forwarded-host").or(request.header("host")) } else { request.header("host") };
    let host = host.unwrap_or("").to_string();
    if !access::is_own_host(&host) {
        return Some(Err(failed(421, "host")));
    }
    Some(Ok(Call { request, host, secure }))
}
