// Relay server for lumo-hook.
//
// The named pipe `\\.\pipe\lumo-<sid>`, one instance per connection. Every
// hook event is forwarded to the island as a `hook` event. `PermissionRequest`
// is the only one that keeps its connection open: it waits for the island's
// decision and writes it back on the same connection, which is how approving
// from the island works.
//
// Only this account can open the pipe (its access list, platform::
// relay_pipe_attributes), and a connection known to come from another account
// is dropped unheard.
//
// Claude Code is never blocked by us. Three things guarantee it:
//   * lumo-hook gives the connection 300 ms and exits cleanly if we are closed;
//   * we only wait for a human once the island has *confirmed* the card is on
//     screen, so a paused island or a webview that is not listening costs a few
//     hundred milliseconds, not two minutes;
//   * whatever happens we drop the connection after the decision timeout, and
//     the terminal takes over.
//
// What we write back is the bare word `allow`, `always` or `deny` — or, when the request
// was Claude Code asking a question, `{"answers":{…}}` with what was picked on
// the island. Turning either into the documented hookSpecificOutput JSON is
// lumo-hook's job, so the wire format Claude Code expects lives in exactly
// one place.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::mpsc;

use crate::island::WINDOW_LABEL;
use crate::log;
use crate::session_window;

/// Slightly under lumo-hook's own 110 s wait, so we always answer first.
pub(crate) const DECISION_TIMEOUT: Duration = Duration::from_secs(108);
/// A chat CLI's own question over ACP (acp_chat.rs card, `lumo_acp`): no
/// relay counts the seconds, the CLI waits for the click as long as it takes,
/// so the card stays until the user answers, an hour at most. At 108 s, a
/// request asked while the user was elsewhere was denied before they saw it.
pub const ACP_CARD_TIMEOUT: Duration = Duration::from_secs(3600);
/// An email's card waits longer: its fields can be changed before Send
/// (mail_send.rs deliver). lumo-hook's MAIL_SEND_BUDGET counts on it.
pub const MAIL_CARD_TIMEOUT: Duration = Duration::from_secs(300);
/// How long the island gets to say "the card is up". This is the whole of B4:
/// without it, an island that is paused, hidden behind a crashed webview or
/// simply not listening would leave Claude Code staring at a prompt nobody can
/// see for nearly two minutes.
const ACK_TIMEOUT: Duration = Duration::from_millis(800);
const MAX_PAYLOAD: usize = 1 << 20;
/// How long to wait before making a fresh pipe instance again after a failure.
const REOPEN_RETRY: Duration = Duration::from_secs(1);

/// What the island can say about a permission request.
pub enum Reply {
    /// The card is on screen and a human can act on it.
    Ack,
    /// A human clicked: `allow` or `deny`.
    Decision(String),
    /// Nobody can act on it — paused, or another request already holds the card.
    Decline,
}

/// Permission requests the island has been told about.
#[derive(Default)]
pub struct Pending(pub Mutex<HashMap<String, mpsc::Sender<Reply>>>);

static COUNTER: AtomicU64 = AtomicU64::new(1);

tokio::task_local! {
    /// The island chat whose tool call is running (tools.rs `call_for_chat`
    /// sets it for the call): a card raised during the call (`ask`: a tool's
    /// Allow / Deny, a web search, an email to send) puts that chat in
    /// "waiting for your permission" while it is up, not "no signal".
    pub static CHAT: String;
    /// The chat's agent whose tool call is running (api_agents.rs, through
    /// `call_for_chat`): a card of the island's chat raised during the call
    /// names it (`agent_id`), so its row says it waits for the user and
    /// offers See request (core/chat-agents.ts permissionMatch).
    pub static AGENT: String;
}

/// Requests of the island chat's own Antigravity CLI run: the only ones Auto
/// may allow without a click (src/island/hooks.ts). Kept here so a
/// mistake in the page can never allow a Claude Code or Codex request.
static AUTO_ALLOWABLE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn with_auto_allowable<T>(f: impl FnOnce(&mut HashSet<String>) -> T) -> T {
    f(AUTO_ALLOWABLE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new))
}

/// The cards of an email Lumo itself is about to send (mail_send.rs
/// deliver): the only ones whose Send may carry the email as the user changed
/// it on the card (`answer_mail`). Never an agent's request through the relay.
static MAIL_CARDS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn with_mail_cards<T>(f: impl FnOnce(&mut HashSet<String>) -> T) -> T {
    f(MAIL_CARDS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new))
}

/// `\\.\pipe\lumo-<sid>` — must match lumo-hook's `pipe_path()` exactly.
pub fn pipe_name() -> String {
    let key = crate::platform::current_user_sid()
        .unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_else(|_| "user".into()));
    format!(r"\\.\pipe\lumo-{key}")
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let name = pipe_name();
        // first_pipe_instance also means we refuse to join a pipe somebody else
        // already owns under our name, rather than serving on top of it.
        let mut server = match create_instance(&name, true) {
            Ok(s) => s,
            Err(err) => {
                log::line(format!("cannot open the relay pipe: {err}"));
                return;
            }
        };
        loop {
            if server.connect().await.is_err() {
                // A relay that came and went before it was taken (ERROR_NO_DATA)
                // leaves the instance broken until it is disconnected: every
                // later connect on it would fail too.
                let _ = server.disconnect();
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            // Hand the connected instance to a task and listen on a fresh one.
            // A fresh instance that cannot be made now is tried again: giving
            // up would leave every hook unheard until Lumo restarts.
            let mut failed = false;
            let next = loop {
                match create_instance(&name, false) {
                    Ok(s) => break s,
                    Err(err) => {
                        if !std::mem::replace(&mut failed, true) {
                            log::line(format!("cannot reopen the relay pipe: {err} (trying again)"));
                        }
                        tokio::time::sleep(REOPEN_RETRY).await;
                    }
                }
            };
            let connected = std::mem::replace(&mut server, next);
            let app = app.clone();
            tauri::async_runtime::spawn(async move { handle(app, connected).await });
        }
    });
}

/// A pipe instance only this account can open (platform::relay_pipe_attributes),
/// or one with the default security if that cannot be made.
fn create_instance(name: &str, first: bool) -> std::io::Result<NamedPipeServer> {
    let mut options = ServerOptions::new();
    options.first_pipe_instance(first);
    match crate::platform::relay_pipe_attributes() {
        // SAFETY: a SECURITY_ATTRIBUTES made once and never freed.
        Some(attributes) => unsafe { options.create_with_security_attributes_raw(name, attributes as *mut std::ffi::c_void) },
        None => options.create(name),
    }
}

/// One accepted relay connection, whatever carries it.
trait Relay: AsyncRead + AsyncWrite + Unpin {
    /// Ends the conversation once everything has been written.
    fn finish(&mut self) {}
    /// The relay process on the other end, where the OS says.
    fn client_pid(&self) -> Option<u32> {
        None
    }
    /// False only when the process on the other end is known to run as
    /// another account. One that cannot be read (an elevated relay) passes:
    /// the pipe's access list already let only this account in.
    fn client_is_ours(&self) -> bool {
        true
    }
}

impl Relay for NamedPipeServer {
    fn finish(&mut self) {
        let _ = self.disconnect();
    }
    fn client_pid(&self) -> Option<u32> {
        use std::os::windows::io::AsRawHandle;
        crate::platform::pipe_client_pid(self.as_raw_handle())
    }
    fn client_is_ours(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        match crate::platform::pipe_client_sid(self.as_raw_handle()) {
            Some(theirs) => crate::platform::current_user_sid().is_some_and(|mine| mine == theirs),
            None => true,
        }
    }
}

async fn handle(app: AppHandle, mut pipe: impl Relay) {
    // Another account's process on our pipe gets nothing, and is heard from in nothing.
    if !pipe.client_is_ours() {
        log::line("relay connection from another account refused");
        pipe.finish();
        return;
    }
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.contains(&b'\n') || buf.len() > MAX_PAYLOAD {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let line = match buf.iter().position(|b| *b == b'\n') {
        Some(i) => &buf[..i],
        None => &buf[..],
    };
    let Ok(mut payload) = serde_json::from_slice::<Value>(line) else { return };
    // A tool call of the chat's computer use, of Lumo's email tools, of its
    // plan tool, of the island's timer and GitHub tools or of the user's own
    // tools (lumo-hook --mcp): one answer line.
    let answer = if let Some(request) = payload.get("lumo_computer") {
        // As the chat's own: a card Lumo raises for another agent's action
        // puts the chat in "waiting for your permission" (computer.rs serve).
        let out = in_chat(&app, request, Box::pin(crate::computer::serve(&app, request))).await;
        Some(with_chat_mail(&app, request, out))
    } else if let Some(request) = payload.get("lumo_handoff") {
        // The work on the screen handed to the models picked in Settings
        // (computer_handoff.rs): the chat waits on it, alive, for the whole job.
        let out = in_chat(&app, request, Box::pin(crate::computer_handoff::serve(&app, request))).await;
        Some(with_chat_mail(&app, request, out))
    } else if let Some(request) = payload.get("lumo_computer_turn") {
        // A computer tool's turn (computer_turns.rs): waited for while the
        // relay is there; gone, its place is kept a while for the next try.
        let request = request.clone();
        Some(first_of(Box::pin(crate::computer::queue(&app, &request)), async {
            client_gone(&mut pipe).await;
            "closed".to_string()
        })
        .await
        .into())
    } else if let Some(request) = payload.get("lumo_browser") {
        // A tab of Lumo's browser for agents (browser.rs), as the chat's own;
        // the card Lumo may ask for leaves the island with the relay.
        let out = while_relay_waits(&mut pipe, in_chat(&app, request, Box::pin(crate::browser::serve(&app, request)))).await;
        Some(with_chat_mail(&app, request, out))
    } else if let Some(request) = payload.get("lumo_browser_claim") {
        // The agent about to open a tab (lumo-hook --browser-claim): noted,
        // and answered at once so the relay lets Claude Code go on.
        let text = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
        crate::browser::claim(text("chat"), text("agent"), text("url"));
        Some(Value::from("ok"))
    } else if let Some(request) = payload.get("lumo_mail") {
        let out = while_relay_waits(&mut pipe, in_chat(&app, request, Box::pin(crate::mail::serve(&app, request)))).await;
        Some(with_chat_mail(&app, request, out))
    } else if let Some(request) = payload.get("lumo_tool") {
        let out = while_relay_waits(&mut pipe, in_chat(&app, request, Box::pin(crate::tools::serve_call(&app, request)))).await;
        Some(with_chat_mail(&app, request, out))
    } else if payload.get("lumo_tools").is_some() {
        Some(crate::tools::serve_list())
    } else if let Some(request) = payload.get("lumo_orchestra_mail") {
        // After a tool of Claude Code in a project or normal chat (lumo-hook
        // --step-mail): the messages that came for it meanwhile, at once.
        let chat = request.get("chat").and_then(Value::as_str).unwrap_or("");
        let mail = if crate::orchestra::parse_chat(chat).is_some() {
            let say = |context, screen| crate::claude_code::attached_text(chat, context, screen);
            crate::orchestra::step_mail(&app, chat, Some(&say))
        } else {
            crate::chat::step_mail(&app, chat)
        };
        Some(Value::from(mail))
    } else if let Some(request) = payload.get("lumo_orchestra") {
        // A CLI member of an orchestra (orchestra.rs): its role's tools.
        Some(crate::orchestra::serve(&app, request))
    } else if let Some(request) = payload.get("lumo_island").filter(|r| r.is_object()) {
        // An object: a hook event of the island's own chat carries
        // `"lumo_island": true` instead, and goes on below as an event.
        Some(with_chat_mail(&app, request, crate::island_tools::serve(request)))
    } else {
        // Routed by who sent it, never by what else runs: a lumo-hook that
        // lends the computer says so (`"computer": true`), and its plan is the
        // one the computer works by (computer.rs: no plan, no computer). Any
        // other (Antigravity CLI's, which never has the computer, or an older
        // relay) is Antigravity CLI's plan, and never lets anyone in.
        payload.get("lumo_plan").map(|request| {
            let chat = request.get("chat").and_then(Value::as_str).unwrap_or("");
            // A CLI member of an orchestra: its plan is the orchestra's (orchestra.rs), not the Plan island's.
            if crate::orchestra::parse_chat(chat).is_some() && request.get("computer").and_then(Value::as_bool) != Some(true) {
                let input = request.get("input").cloned().unwrap_or_default();
                return match crate::orchestra::call(&app, chat, crate::island_tools::UPDATE_PLAN, &input) {
                    Some((error, true)) => json!({ "error": error }),
                    _ => json!({ "ok": true }),
                };
            }
            if request.get("computer").and_then(Value::as_bool) == Some(true) {
                crate::computer::note_plan(&app, request)
            } else {
                crate::antigravity_cli::serve_plan(&app, request)
            }
        })
    };
    if let Some(answer) = answer {
        let _ = pipe.write_all(format!("{answer}\n").as_bytes()).await;
        let _ = pipe.flush().await;
        // A screenshot is bigger than the pipe's buffer, and disconnecting
        // drops what the relay has not read yet: it closes its end once it has
        // the whole line.
        let _ = tokio::time::timeout(Duration::from_secs(10), async {
            let mut rest = [0u8; 64];
            while let Ok(n) = pipe.read(&mut rest).await {
                if n == 0 {
                    break;
                }
            }
        })
        .await;
        pipe.finish();
        return;
    }
    crate::migrate::payload(&mut payload);
    if !payload.is_object() {
        return;
    }

    let event = payload
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    note_session_window(&pipe, &payload, &event);
    crate::listen_events::heard_hook(&app, &event, &payload);
    // Counts for the weekly recap — never the command, path or prompt itself.
    crate::recap::observe(&app, &payload);

    if event == "SessionEnd" {
        crate::session_rules::session_ended(&payload);
    }
    if event == "AgyQuota" {
        // agy's quotas, from its status line (agy_status_line.rs).
        crate::agy_status_line::quota_arrived();
    }
    if event != "PermissionRequest" {
        // The status line relays call in with every update: not log-worthy.
        if event != "StatusLine" && event != "AgyQuota" {
            log::line(format!("hook {event}"));
        }
        let _ = app.emit_to(WINDOW_LABEL, "hook", payload);
        pipe.finish();
        return;
    }

    let (id, mut rx) = pending_request(&app);
    crate::recap::note_request(&app, &id, &payload);
    // Allowed for this session already ("Allow for this session"): no card.
    if crate::session_rules::arrive(&id, &payload) {
        app.state::<Pending>().0.lock().unwrap().remove(&id);
        log::line(format!("hook PermissionRequest id={id} allowed for this session"));
        crate::recap::record_decision(&app, &id, "always");
        let _ = pipe.write_all(b"always\n").await;
        let _ = pipe.flush().await;
        pipe.finish();
        return;
    }
    // The card offers "Allow for this session" only where it can be kept.
    if crate::session_rules::can_remember(&id) {
        payload["lumo_session_allow"] = json!(true);
    }
    let island_agy = payload.get("lumo_island") == Some(&json!(true))
        && payload.get("lumo_agent").and_then(Value::as_str) == Some("antigravity");
    if island_agy {
        with_auto_allowable(|set| set.insert(id.clone()));
    }
    payload["request_id"] = json!(id);
    // A press on an element: its point, for the card's look at the screen.
    crate::computer::with_element_point(&mut payload);
    let payload_cut = payload.get("lumo_input_cut") == Some(&json!(true));
    // Arguments the relay couldn't read (lumo-hook normalize.rs): the agent
    // reads them one way, Lumo another, so nothing allows them from here.
    let payload_unread = payload.get("lumo_input_unread") == Some(&json!(true));
    log::line(format!("hook PermissionRequest id={id}"));
    let tool_name = payload.get("tool_name").and_then(Value::as_str).map(str::to_string);
    let tool_input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let _ = app.emit_to(WINDOW_LABEL, "hook", payload);

    // While Claude uses the computer, the hand gets its mouse back to answer.
    crate::computer::card_up(&app);
    // Answered in the terminal (or in the Claude app) instead: Claude Code ends
    // the relay, its end of the connection closes, and the island drops the
    // card at once rather than keep offering a question already settled.
    let decided = async { Some(wait_for_reply(&id, &mut rx, DECISION_TIMEOUT).await) };
    let gone = async {
        client_gone(&mut pipe).await;
        None
    };
    let reply = match first_of(decided, gone).await {
        Some(r) => r,
        None => {
            log::line(format!("hook id={id} answered elsewhere"));
            let _ = app.emit_to(WINDOW_LABEL, "hook-settled", id.clone());
            Err(Unanswered::Released)
        }
    };
    // A card of one of the computer tools: its holder kept the computer while
    // it waited, and keeps it a while from the click for the call it allowed
    // (before the card leaves the count, so nobody takes it in between).
    if tool_name.as_deref().is_some_and(crate::claude_code::is_computer_tool) {
        crate::computer_turns::card_answered();
    }
    crate::computer::card_down(&app);
    // A request the relay had to cut (lumo_input_cut) is allowed like any
    // other: its card says it shows the beginning, the user decides, and in
    // the chat's Auto nothing waits for them. Only "Allow for this session"
    // never remembers it (session_rules.rs).
    if payload_cut {
        log::line(format!("hook id={id} was cut on its way: the card showed its beginning and its end"));
    }
    // What Lumo couldn't read is never allowed from here, whatever came back
    // (a mistake in the page, a key): the agent asks in its own window, as if
    // Lumo were closed; the island chat's Antigravity run is told why.
    let reply = match reply {
        Ok(d) if payload_unread && is_allow(&d) => {
            log::line(format!("hook id={id} allow refused: Lumo couldn't read its arguments"));
            Err(Unanswered::Unread)
        }
        other => other,
    };
    let decision = reply.as_ref().ok().cloned();
    app.state::<Pending>().0.lock().unwrap().remove(&id);
    with_auto_allowable(|set| set.remove(&id));
    crate::session_rules::answered(&id, decision.as_deref().unwrap_or(""));

    // Allowed on the card for one of the user's tools: that click is the one
    // its call needs (tools.rs), not a second card.
    if matches!(decision.as_deref(), Some("allow" | "always" | "edits")) {
        if let Some(tool) = &tool_name {
            crate::tools::note_allowed(tool, &tool_input);
        }
    }
    // No decision: say nothing at all. lumo-hook then writes nothing to stdout
    // and Claude Code asks in the terminal, exactly as if Lumo were closed.
    // The island chat's Antigravity run has no terminal to ask in: it is told
    // why nobody answered, and lumo-hook passes the reason on to the model
    // (reply.rs antigravity_island) rather than a bare "nobody approved it".
    let line = match (decision, reply) {
        (Some(d), _) => Some(d),
        (None, Err(why)) if island_agy => Some(format!("{UNANSWERED} {}", why.word())),
        _ => None,
    };
    if let Some(d) = line {
        let _ = pipe.write_all(format!("{d}\n").as_bytes()).await;
        let _ = pipe.flush().await;
    }
    pipe.finish();
}

/// How the line that says why a card got no answer starts (lumo-hook reply.rs).
const UNANSWERED: &str = "unanswered";

/// Why a card got no decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unanswered {
    /// The island didn't show it: paused, or too many requests already waiting.
    NotShown,
    /// Nobody clicked before the time ran out.
    TimedOut,
    /// Taken down before anyone answered: Lumo paused, the turn moved on.
    Released,
    /// Allowed, but its arguments are ones Lumo couldn't read: refused.
    Unread,
}

/// A decision that lets the request run.
fn is_allow(decision: &str) -> bool {
    matches!(decision.trim(), "allow" | "always" | "edits")
}

impl Unanswered {
    fn word(self) -> &'static str {
        match self {
            Unanswered::NotShown => "busy",
            Unanswered::TimedOut => "timeout",
            Unanswered::Released => "released",
            Unanswered::Unread => "unread",
        }
    }
}

/// Resolves once the relay has gone (end of stream or a broken pipe). It sends
/// nothing after its one line, so any read result means it is done.
async fn client_gone(pipe: &mut impl Relay) {
    let mut probe = [0u8; 64];
    loop {
        match pipe.read(&mut probe).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

tokio::task_local! {
    /// Within a call of Lumo's email tools or the user's tools (lumo-hook
    /// --mcp): whether the relay that asked has gone (`while_relay_waits`).
    static RELAY_GONE: tokio::sync::watch::Receiver<bool>;
}

/// Serves a call that may put a card up (an email to send, one of the user's
/// tools), watching the relay that asked meanwhile. Gone (Stop ended the
/// chat's turn, and the agent with its lumo-hook), the card it asked for
/// leaves the island (`ask`): nobody hears its answer any more, and an email
/// must not go after the AI was told the turn was over. What a click already
/// started (an email being sent, a tool running) carries on to its end.
async fn while_relay_waits<T>(pipe: &mut impl Relay, served: impl std::future::Future<Output = T>) -> T {
    let (tx, rx) = tokio::sync::watch::channel(false);
    let served = RELAY_GONE.scope(rx, served);
    let watch = async {
        client_gone(pipe).await;
        let _ = tx.send(true);
        // Only says so: the call itself goes on.
        std::future::pending::<T>().await
    };
    first_of(served, watch).await
}

/// Resolves once the relay of the call being served has gone (`while_relay_waits`);
/// never outside one (a card asked by Lumo itself).
async fn relay_gone() {
    let Ok(mut rx) = RELAY_GONE.try_with(|rx| rx.clone()) else {
        return std::future::pending().await;
    };
    if rx.wait_for(|gone| *gone).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Whichever of two futures finishes first; `a` when both are ready.
pub(crate) async fn first_of<T>(a: impl std::future::Future<Output = T>, b: impl std::future::Future<Output = T>) -> T {
    use std::task::Poll;
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(v) = a.as_mut().poll(cx) {
            return Poll::Ready(v);
        }
        b.as_mut().poll(cx)
    })
    .await
}

/// `work`, a call lumo-hook --mcp makes for a CLI that answers in the
/// island's chat `request["chat"]` (its LUMO_CHAT_ID): run as that chat's
/// own (tools.rs `call_for_chat`), a card it raises puts the chat in
/// "waiting for your permission", and it says the chat is alive while it
/// runs (the CLI writes nothing meanwhile). A call that names no chat (a CLI
/// in the user's terminal, a lumo-hook from before) just runs.
async fn in_chat<T>(app: &AppHandle, request: &Value, work: impl std::future::Future<Output = T> + Unpin) -> T {
    match request.get("chat").and_then(Value::as_str).filter(|c| !c.is_empty()) {
        Some(chat) => crate::chat_agents::alive_while(app, chat, Box::pin(CHAT.scope(chat.to_string(), work))).await,
        None => work.await,
    }
}

/// Appends any pending mid-turn user messages of a normal island chat to a
/// Lumo MCP tool response (`lumo_tool`, `lumo_mail`, `lumo_browser`, `lumo_island`, `lumo_computer`).
fn with_chat_mail(app: &AppHandle, request: &Value, mut answer: Value) -> Value {
    let chat = request.get("chat").and_then(Value::as_str).unwrap_or("");
    if chat.is_empty() || crate::orchestra::is_member_chat(chat) {
        return answer;
    }
    let mail = crate::chat::step_mail(app, chat);
    if mail.is_empty() {
        return answer;
    }
    if let Some(obj) = answer.as_object_mut() {
        for key in ["text", "error"] {
            if let Some(existing) = obj.get(key).and_then(Value::as_str) {
                let joined = if existing.is_empty() { mail } else { format!("{existing}\n\n{mail}") };
                obj.insert(key.into(), Value::String(joined));
                return answer;
            }
        }
        obj.insert("text".into(), Value::String(mail));
    }
    answer
}

/// A new request id, waiting for the island's replies.
fn pending_request(app: &AppHandle) -> (String, mpsc::Receiver<Reply>) {
    let id = format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel::<Reply>(4);
    app.state::<Pending>().0.lock().unwrap().insert(id.clone(), tx);
    (id, rx)
}

/// A card of the island's chat raised by one of its agents (`agent`) names
/// it, unless it names one already.
fn name_agent(payload: &mut Value, agent: Option<&str>) {
    let Some(agent) = agent.filter(|a| !a.is_empty()) else { return };
    if payload.get("lumo_island") == Some(&json!(true)) && payload.get("agent_id").is_none() {
        payload["agent_id"] = json!(agent);
    }
}

/// A card of one of the island's chats names it, as lumo-hook's do
/// (`lumo_chat`): the user's other devices show it in that chat. `chat` is ""
/// outside a chat.
pub fn name_chat(payload: &mut Value, chat: &str) {
    if !chat.is_empty() && payload.get("lumo_island") == Some(&json!(true)) && payload.get("lumo_chat").is_none() {
        payload["lumo_chat"] = json!(chat);
    }
}

/// Lumo's own Allow / Deny card, for a call of one of the user's tools
/// (tools.rs): `payload` is shaped as a permission request, and the click
/// comes back as `allow` or `deny`. None when the island couldn't show it.
///
/// An email's card (`lumo_mail_send`) waits MAIL_CARD_TIMEOUT, and its Send
/// may come back as `{"revised": …}`: the email as the user changed it.
pub async fn ask(app: &AppHandle, payload: Value) -> Option<String> {
    // A card of Lumo's own is never kept for a session.
    ask_keeping(app, payload).await.map(|d| if d == "always" { "allow".to_string() } else { d })
}

/// `ask`, with the click as it came: `always` for "Allow for this chat" on a
/// card that offered it (`lumo_session_allow`, the terminal's: terminal.rs).
pub async fn ask_keeping(app: &AppHandle, mut payload: Value) -> Option<String> {
    let (id, mut rx) = pending_request(app);
    payload["request_id"] = json!(id);
    let mail = payload.get("lumo_mail_send").is_some_and(Value::is_object);
    let wait = card_wait(&payload);
    if wait != DECISION_TIMEOUT {
        // The island keeps the card as long (hooks.ts).
        payload["lumo_card_secs"] = json!(wait.as_secs());
    }
    if mail {
        with_mail_cards(|set| set.insert(id.clone()));
    }
    log::line(format!("tool card id={id}"));
    // "" outside a chat's tool call: signal_waiting then says nothing.
    let chat = CHAT.try_with(String::clone).unwrap_or_default();
    name_agent(&mut payload, AGENT.try_with(String::clone).ok().as_deref());
    name_chat(&mut payload, &chat);
    let _ = app.emit_to(WINDOW_LABEL, "hook", payload);
    let decision = with_card(
        // While Claude uses the computer, the hand gets its mouse back to
        // answer, as for an agent's card. The chat that asked (if any) is
        // waiting for the user, not stuck (chat_agents.rs).
        || {
            crate::computer::card_up(app);
            crate::chat_agents::signal_waiting(app, &chat, Some("permission"));
        },
        // Also when Stop drops the turn that asked, mid-wait: else the count
        // stayed up and Claude never had the mouse again until Lumo restarted.
        |answered| {
            crate::computer::card_down(app);
            crate::chat_agents::signal_waiting(app, &chat, None);
            app.state::<Pending>().0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            with_mail_cards(|set| set.remove(&id));
            // Nobody answers it any more: it leaves the island.
            if !answered {
                let _ = app.emit_to(WINDOW_LABEL, "hook-settled", id.clone());
            }
        },
        // The relay that asked for it gone: the card goes (while_relay_waits).
        first_of(wait_for_decision(&id, &mut rx, wait), async {
            relay_gone().await;
            log::line(format!("tool card id={id} withdrawn: the relay that asked has gone"));
            None
        }),
    )
    .await;
    decision
}

/// How long a card of Lumo's own waits for its click: an email's and a chat
/// CLI's question over ACP longer than the rest.
fn card_wait(payload: &Value) -> Duration {
    if payload.get("lumo_mail_send").is_some_and(Value::is_object) {
        MAIL_CARD_TIMEOUT
    } else if payload.get("lumo_acp").and_then(Value::as_bool) == Some(true) {
        ACP_CARD_TIMEOUT
    } else {
        DECISION_TIMEOUT
    }
}

/// Waits for `decision` with a card up: `up` first, then `end(answered)`
/// however the wait ends, answered or not, or dropped half way (Stop drops
/// the turn that asked, and its future with it).
async fn with_card<T>(
    up: impl FnOnce(),
    end: impl FnOnce(bool),
    decision: impl std::future::Future<Output = Option<T>>,
) -> Option<T> {
    up();
    let mut card = CardUp { end: Some(end), answered: false };
    let decision = decision.await;
    card.answered = decision.is_some();
    decision
}

/// A card's end, run when it is dropped (`with_card`).
struct CardUp<F: FnOnce(bool)> {
    end: Option<F>,
    answered: bool,
}

impl<F: FnOnce(bool)> Drop for CardUp<F> {
    fn drop(&mut self) {
        if let Some(end) = self.end.take() {
            end(self.answered);
        }
    }
}

/// Finds, once per session, the window it runs in — see session_window.rs.
///
/// Only while the session is unknown, so the process snapshot is not taken on
/// every event. The relay must still be running for its parents to be found:
/// a permission request always is (it waits for us), a quick event may already
/// have exited, and then a later event of the session tries again.
fn note_session_window(pipe: &impl Relay, payload: &Value, event: &str) {
    let Some(session) = payload.get("session_id").and_then(Value::as_str) else { return };
    if event == "SessionEnd" {
        session_window::forget(session);
        return;
    }
    if session_window::known(session) {
        return;
    }
    let Some(relay) = pipe.client_pid() else { return };
    let ancestors = crate::platform::process_ancestors(relay);
    // No ancestors: the relay was already gone, so try again next time. Some,
    // but none with a window (a classic console): settled, VS Code it is.
    if !ancestors.is_empty() {
        let owner = crate::platform::first_with_window(&ancestors);
        session_window::remember(session, owner.unwrap_or(session_window::NO_WINDOW));
    }
}

/// Two waits: a short one for "the card is up", then the long one for a human.
async fn wait_for_decision(id: &str, rx: &mut mpsc::Receiver<Reply>, wait: Duration) -> Option<String> {
    wait_for_reply(id, rx, wait).await.ok()
}

/// `wait_for_decision`, saying why there was none.
async fn wait_for_reply(id: &str, rx: &mut mpsc::Receiver<Reply>, wait: Duration) -> Result<String, Unanswered> {
    match tokio::time::timeout(ACK_TIMEOUT, rx.recv()).await {
        Ok(Some(Reply::Ack)) => {}
        // A click that beats the ack is still a click.
        Ok(Some(Reply::Decision(d))) => {
            log::line(format!("hook id={id} answered {}", loggable(&d)));
            return Ok(d);
        }
        Ok(Some(Reply::Decline)) => {
            log::line(format!("hook id={id} not shown — terminal takes over"));
            return Err(Unanswered::NotShown);
        }
        Ok(None) => return Err(Unanswered::NotShown),
        Err(_) => {
            log::line(format!("hook id={id} island never acknowledged — terminal takes over"));
            return Err(Unanswered::NotShown);
        }
    }

    let deadline = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Some(Reply::Decision(d))) => {
                log::line(format!("hook id={id} answered {}", loggable(&d)));
                return Ok(d);
            }
            // The card acknowledged again (the island saw the same request
            // twice): still up, still waiting for the click.
            Ok(Some(Reply::Ack)) => {}
            Ok(Some(Reply::Decline)) => {
                log::line(format!("hook id={id} released without a decision"));
                return Err(Unanswered::Released);
            }
            Ok(None) => return Err(Unanswered::Released),
            Err(_) => {
                log::line(format!("hook id={id} timed out — terminal takes over"));
                return Err(Unanswered::TimedOut);
            }
        }
    }
}

/// The log says a question was answered, or an email changed, never with what.
fn loggable(decision: &str) -> &str {
    if decision.starts_with(REVISED) { "send, as the user changed it" } else if decision.starts_with('{') { "a question" } else { decision }
}

/// How an email's Send changed by the user starts (`answer_mail`).
const REVISED: &str = "{\"revised\":";

fn send(app: &AppHandle, request_id: &str, reply: Reply, keep: bool) {
    let sender = {
        let pending = app.state::<Pending>();
        let mut map = pending.0.lock().unwrap();
        if keep { map.get(request_id).cloned() } else { map.remove(request_id) }
    };
    match sender {
        Some(tx) => {
            let _ = tx.try_send(reply);
        }
        None => log::line(format!("reply for id={request_id} — no pending request")),
    }
}

/// The island has the card on screen; the long wait may begin.
pub fn acknowledge(app: &AppHandle, request_id: &str) {
    send(app, request_id, Reply::Ack, true);
}

/// Nobody can act on this one — paused, or another card already holds the view.
pub fn decline(app: &AppHandle, request_id: &str) {
    log::line(format!("decline id={request_id}"));
    send(app, request_id, Reply::Decline, false);
}

/// Called by the island's buttons. Only ever a bare word — `allow`, `always`
/// (allowed for this session, session_rules.rs), `edits` (a plan approved with
/// "let it edit files without asking") or `deny`: turning it into the agent's
/// JSON is lumo-hook's job, and every agent's reply there reads `always` and
/// `edits` as an allow.
pub fn answer(app: &AppHandle, request_id: &str, decision: &str) {
    let word = match decision {
        "allow" => "allow",
        "always" => "always",
        "edits" => "edits",
        _ => "deny",
    };
    log::line(format!("decision id={request_id} {word}"));
    send(app, request_id, Reply::Decision(word.to_string()), false);
}

/// Send on an email's card the user changed (views.ts): the email as it is
/// now on the card, for mail.rs to check and send instead of the AI's. Only
/// for a card of Lumo's own email (`ask`); any other request is left as it is.
pub fn answer_mail(app: &AppHandle, request_id: &str, revised: Value) {
    if !with_mail_cards(|set| set.contains(request_id)) {
        log::line(format!("decision id={request_id} refused: not an email's card"));
        return;
    }
    log::line(format!("decision id={request_id} send, as the user changed it"));
    // One line, as every decision: serde_json escapes the text's own newlines.
    send(app, request_id, Reply::Decision(json!({ "revised": revised }).to_string()), false);
}

/// Auto in the island chat's Antigravity CLI run allows a command that only
/// looks. Refused for any other request: those always wait for a click.
pub fn auto_allow(app: &AppHandle, request_id: &str) {
    if !with_auto_allowable(|set| set.contains(request_id)) {
        log::line(format!("auto-allow refused id={request_id}: not the island chat's Antigravity CLI run"));
        return;
    }
    answer(app, request_id, "allow");
}

/// Called when an option is picked for a question Claude Code asked. `answers`
/// maps each question's text to the chosen label, which is the shape
/// AskUserQuestion takes them in.
pub fn answer_question(app: &AppHandle, request_id: &str, answers: &HashMap<String, serde_json::Value>) {
    log::line(format!("decision id={request_id} answered a question"));
    // One line: the relay reads up to the first newline.
    let line = json!({ "answers": answers }).to_string();
    send(app, request_id, Reply::Decision(line), false);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_chat_clis_question_over_acp_waits_for_the_click_an_hour_not_108_s() {
        use serde_json::json;
        assert_eq!(super::card_wait(&json!({ "lumo_acp": true, "tool_name": "Bash" })), super::ACP_CARD_TIMEOUT);
        assert_eq!(super::card_wait(&json!({ "lumo_mail_send": {} })), super::MAIL_CARD_TIMEOUT);
        assert_eq!(super::card_wait(&json!({ "tool_name": "Bash" })), super::DECISION_TIMEOUT);
        assert_eq!(super::card_wait(&json!({ "lumo_acp": "yes" })), super::DECISION_TIMEOUT);
    }

    use super::*;

    impl Relay for tokio::io::DuplexStream {}

    /// A card an API or local model's agent raises names it; the chat's own,
    /// one that names an agent already, and a terminal's do not change.
    #[test]
    fn a_card_raised_by_a_chats_agent_names_it() {
        let mut card = json!({ "hook_event_name": "PermissionRequest", "lumo_island": true, "tool_name": "fetch_page" });
        name_agent(&mut card, Some("agent-2"));
        assert_eq!(card["agent_id"], "agent-2");
        let mut own = json!({ "lumo_island": true });
        name_agent(&mut own, None);
        name_agent(&mut own, Some(""));
        assert!(own.get("agent_id").is_none(), "the chat's own card names no agent");
        let mut named = json!({ "lumo_island": true, "agent_id": "a1" });
        name_agent(&mut named, Some("agent-2"));
        assert_eq!(named["agent_id"], "a1");
        let mut terminal = json!({ "hook_event_name": "PermissionRequest" });
        name_agent(&mut terminal, Some("agent-2"));
        assert!(terminal.get("agent_id").is_none());
    }

    /// A card the app itself raises for a chat (an API provider's or a local
    /// model's command, Codex's, an email) says which, as lumo-hook's do.
    #[test]
    fn a_card_says_which_chat_it_is_of() {
        let mut card = json!({ "hook_event_name": "PermissionRequest", "lumo_island": true, "tool_name": "Bash" });
        name_chat(&mut card, "");
        assert!(card.get("lumo_chat").is_none(), "asked outside a chat");
        name_chat(&mut card, "chat-1");
        assert_eq!(card["lumo_chat"], "chat-1");
        name_chat(&mut card, "chat-2");
        assert_eq!(card["lumo_chat"], "chat-1", "the one it names already");
        let mut terminal = json!({ "hook_event_name": "PermissionRequest" });
        name_chat(&mut terminal, "chat-1");
        assert!(terminal.get("lumo_chat").is_none(), "a session's own card is of no chat");
    }

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    /// A card answered in the terminal: the relay hanging up is seen at once,
    /// and a relay that is still waiting is not mistaken for one that left.
    #[test]
    fn a_relay_that_hangs_up_is_seen_at_once() {
        block_on(async {
            let (mut ours, theirs) = tokio::io::duplex(64);
            let waiting = tokio::time::timeout(Duration::from_millis(50), client_gone(&mut ours)).await;
            assert!(waiting.is_err(), "a live relay must not count as gone");
            drop(theirs);
            let gone = tokio::time::timeout(Duration::from_millis(50), client_gone(&mut ours)).await;
            assert!(gone.is_ok(), "a closed relay must be seen at once");
        });
    }

    /// A call of Lumo's email or the user's tools whose relay hangs up while
    /// the card waits: the card hears it and gives up; the call itself is not
    /// dropped (what a click started goes on), and a relay still there is not
    /// mistaken for one that left.
    #[test]
    fn a_card_hears_its_relay_hang_up() {
        block_on(async {
            let (mut ours, theirs) = tokio::io::duplex(64);
            let card = async {
                tokio::time::timeout(Duration::from_secs(5), relay_gone()).await.is_ok()
            };
            let call = while_relay_waits(&mut ours, async {
                let heard = card.await;
                // The call carries on after the card gave up, and its answer is the one returned.
                tokio::time::sleep(Duration::from_millis(20)).await;
                heard
            });
            let hang_up = async {
                tokio::time::sleep(Duration::from_millis(30)).await;
                drop(theirs);
                std::future::pending::<bool>().await
            };
            assert!(first_of(call, hang_up).await, "the card hears the relay go");

            let (mut ours, _theirs) = tokio::io::duplex(64);
            let still = while_relay_waits(&mut ours, async { tokio::time::timeout(Duration::from_millis(50), relay_gone()).await.is_ok() }).await;
            assert!(!still, "a relay still there is not gone");
            // Outside a call (a card asked by Lumo itself): never.
            assert!(tokio::time::timeout(Duration::from_millis(20), relay_gone()).await.is_err());
        });
    }

    /// A card of Lumo's own (`ask`) that Stop drops while it waits: the hand's
    /// count goes down all the same, and the card is said to be gone.
    #[test]
    fn a_card_dropped_while_it_waits_still_ends() {
        use std::sync::atomic::AtomicIsize;
        block_on(async {
            let up = AtomicIsize::new(0);
            let ends = Mutex::new(Vec::new());
            let (tx, mut rx) = mpsc::channel::<String>(1);
            // Stop: the turn's future, and the wait in it, dropped half way.
            let waiting = with_card(
                || {
                    up.fetch_add(1, Ordering::SeqCst);
                },
                |answered| {
                    up.fetch_sub(1, Ordering::SeqCst);
                    ends.lock().unwrap().push(answered);
                },
                rx.recv(),
            );
            assert!(tokio::time::timeout(Duration::from_millis(30), waiting).await.is_err());
            assert_eq!(up.load(Ordering::SeqCst), 0, "the card count went back down");
            assert_eq!(*ends.lock().unwrap(), vec![false]);
            // Answered: the same end, once, told it was.
            tx.send("allow".into()).await.unwrap();
            let answer = with_card(
                || {
                    up.fetch_add(1, Ordering::SeqCst);
                },
                |answered| {
                    up.fetch_sub(1, Ordering::SeqCst);
                    ends.lock().unwrap().push(answered);
                },
                rx.recv(),
            )
            .await;
            assert_eq!(answer.as_deref(), Some("allow"));
            assert_eq!(up.load(Ordering::SeqCst), 0);
            assert_eq!(*ends.lock().unwrap(), vec![false, true]);
        });
    }

    #[test]
    fn first_of_takes_whichever_ends_first() {
        block_on(async {
            let slow = async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                "slow"
            };
            assert_eq!(first_of(slow, async { "fast" }).await, "fast");
            assert_eq!(first_of(async { "a" }, async { "b" }).await, "a");
        });
    }

    /// No decision says why, for the island chat's Antigravity run (lumo-hook
    /// passes it on to the model): not shown, taken down, or nobody clicked.
    #[test]
    fn a_card_with_no_answer_says_why() {
        block_on(async {
            let (tx, mut rx) = mpsc::channel::<Reply>(4);
            tx.send(Reply::Decline).await.unwrap();
            assert_eq!(wait_for_reply("t1", &mut rx, Duration::from_millis(50)).await, Err(Unanswered::NotShown));
            tx.send(Reply::Ack).await.unwrap();
            assert_eq!(wait_for_reply("t2", &mut rx, Duration::from_millis(50)).await, Err(Unanswered::TimedOut));
            tx.send(Reply::Ack).await.unwrap();
            tx.send(Reply::Decline).await.unwrap();
            assert_eq!(wait_for_reply("t3", &mut rx, Duration::from_millis(50)).await, Err(Unanswered::Released));
            tx.send(Reply::Ack).await.unwrap();
            tx.send(Reply::Decision("allow".into())).await.unwrap();
            assert_eq!(wait_for_reply("t4", &mut rx, Duration::from_millis(50)).await, Ok("allow".to_string()));
            // Acknowledged twice, then clicked: the click is the answer.
            tx.send(Reply::Ack).await.unwrap();
            tx.send(Reply::Ack).await.unwrap();
            tx.send(Reply::Decision("deny".into())).await.unwrap();
            assert_eq!(wait_for_reply("t5", &mut rx, Duration::from_millis(50)).await, Ok("deny".to_string()));
            // Acks alone never stretch the wait past its end.
            tx.send(Reply::Ack).await.unwrap();
            tx.send(Reply::Ack).await.unwrap();
            assert_eq!(wait_for_reply("t6", &mut rx, Duration::from_millis(50)).await, Err(Unanswered::TimedOut));
            assert_eq!(Unanswered::TimedOut.word(), "timeout");
            assert_eq!(Unanswered::NotShown.word(), "busy");
            assert_eq!(Unanswered::Released.word(), "released");
            assert_eq!(Unanswered::Unread.word(), "unread");
            assert!(is_allow("allow") && is_allow("always") && is_allow(" edits\n"));
            assert!(!is_allow("deny") && !is_allow(r#"{"answers":{}}"#));
        });
    }
}
