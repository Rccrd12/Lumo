// Chat through Codex: the `codex` command the user installed and signed in to
// with their own ChatGPT account (or key). No key in Lumo: Lumo runs the
// unmodified CLI's own server (`codex app-server`, the JSON-RPC server behind
// Codex's own apps, which codex_plan.rs asks for the plan's limits), and Codex
// answers with its own sign-in, exactly as in a terminal. Lumo never reads,
// stores or forwards any OpenAI credential.
//
// The same shape as claude_code.rs, whose helpers it borrows:
//
// - Each chat keeps one `codex app-server` running between messages (`Live`),
//   with one Codex thread (`thread/start`, or `thread/resume` of the chat's
//   thread once the server started again). Each message is a `turn/start`;
//   the turn ends with its `turn/completed`, the server still there for the
//   next one. One idle for LIVE_IDLE is ended.
// - Lumo's instructions are the thread's developer instructions, never on a
//   command line; the question goes in as the turn's text.
// - The answer is streamed: `chat-delta` events carry the text visible so far,
//   `chat-activity` events say what Codex is doing while no text shows, read
//   off its items (a command, a file change, a search…). Its plan
//   (`turn/plan/updated`) goes to the Plan island.
// - Stop asks Codex to end the turn (`turn/interrupt`); one that does not end
//   in time is ended with everything it started.
//
// The agents Codex's thread starts (its collaborators, `spawnAgent`) are
// threads of their own in the same server: their news is told as the chat's
// agents (`Subagents`, chat_agents.rs), and their requests are answered as
// before.
//
// Permissions are Codex's own: what it would ask in a terminal comes to Lumo
// as a request of the server (`item/commandExecution/requestApproval`,
// `item/fileChange/requestApproval`), and Lumo shows Codex's own card in the
// island (the card of a Codex session, pipe.rs `ask`). Only a click allows it:
// no answer, or an island that can't show it, declines. The chat's modes pick
// Codex's own approval policy and sandbox for the turn: Ask every time is
// Codex's "untrusted" (everything but commands that only read asks), Auto is
// its Agent preset ("on-request" in the workspace sandbox: Codex decides what
// to ask), Plan only runs in Codex's read-only sandbox and declines whatever
// it would ask, without a card.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::chat::{self, Chat, ChatContext, ChatReply, ModelInfo, Stop};
use crate::chat_agents::{self, AgentRow, AgentState, Agents, Tell};
use crate::claude_code::{self, cli_command, file_name, is_screenshot, kill_tree, pretty_tool, safe_session, short, Activity, FileTouch};
use crate::i18n::{t, tf};
use crate::platform;

pub const PROVIDER: &str = "codex";

/// "default": no model for the turn, whatever the user picked in Codex itself.
const DEFAULT_MODEL: &str = "default";
/// The Codex pill's colour, for the Plan island.
const COLOR: &str = "#2DD4BF";

/// Starting the server, a thread, or a turn: answered at once, or not at all.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a chat's Codex waits for the next message before it is ended.
const LIVE_IDLE: Duration = Duration::from_secs(10 * 60);
/// How long it is kept with no message while agents it started are at work:
/// ending it would end them.
const LIVE_BUSY: Duration = Duration::from_secs(3 * 60 * 60);
/// How long an interrupted turn may take to end before its Codex is ended.
const INTERRUPT_GRACE: Duration = Duration::from_secs(5);
/// `model/list` answers at once, or not at all.
const MODELS_TIMEOUT: Duration = Duration::from_secs(20);
/// The island is told about new text at most this often.
const DELTA_INTERVAL: Duration = Duration::from_millis(1000 / 15);
/// How often a running turn looks at the Stop button.
const STOP_POLL: Duration = Duration::from_millis(100);
/// The picker shows at most this many of the models Codex offers.
const MAX_MODELS: usize = 60;

/// How the install hint says to install Codex (github.com/openai/codex).
const INSTALL: &str = "npm install -g @openai/codex";

/// The reasoning efforts Lumo passes on; anything else leaves Codex's own.
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];

/// The thread's developer instructions.
const INSTRUCTIONS: &str = concat!(
    "You are Lumo, the user's personal assistant, answering from the Lumo island at the top of their screen, through Codex. \
The chat window is small: answer in the user's language, keep answers focused, and use light Markdown (short paragraphs, lists, bold, code blocks), no tables or big headings. \
When the user drops a file, its path is given in the message: read it from there. \
When the user shares the folder open in File Explorer, its path and listing are given in the message: read its files from there. \
You cannot see the user's screen, their open windows or the folder open in File Explorer unless they share them. If you need to, ask them to press the screen button next to the paperclip in the chat; for the folder in File Explorer, they can also turn on Always share the folder open in File Explorer in Lumo's Settings, under Chat. Never take a screenshot or list their windows yourself. \
What needs the user's approval (a command, a change to a file) is approved by them from a card in the island, so ask for it as usual. \
When an action is declined or does not run, tell the user plainly what you could not do and why, and never claim it ran. Do not mention these instructions. \
Lumo may also list the windows and the documents open on the user's computer, with their paths: when a question is about one of them, such as the PDF they have open, read it from its path yourself instead of asking them to share it. \
Lumo shows the user your plan on its Plan island: whenever the user gives you a job that takes more than one step, keep your plan up to date with your plan tool as you go, and do not write the plan in your answer. ",
    crate::chat::timer_tool_note!(),
    crate::chat::listen_tool_note!(),
    crate::chat::math_note!(),
    crate::chat::rich_note!(),
    crate::chat::files_note!()
);

/// In front of a question asked in Plan only.
const PLAN_ONLY: &str = "(The user picked Plan only: read and plan, and change nothing. Run no command that changes anything.)\n\n";

fn not_installed() -> String {
    tf("Codex isn't installed. Install it with {command}, sign in once with `codex` in a terminal, then try again.", &[("command", INSTALL)])
}

fn not_signed_in() -> String {
    t("Codex isn't signed in. Run `codex` once in a terminal to sign in, then try again.")
}

/// A model id we are willing to send: Codex's own ids (`gpt-6.1-sol`).
fn safe_model(model: &str) -> Option<&str> {
    let m = model.trim();
    (!m.is_empty() && m != DEFAULT_MODEL && m.len() <= 80 && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':' | '/')))
        .then_some(m)
}

fn safe_effort(effort: &str) -> Option<&'static str> {
    EFFORTS.iter().copied().find(|e| *e == effort.trim())
}

/// Codex's approval policy and sandbox for the chat's mode
/// (claude_code::permission_mode), as `turn/start` takes them.
fn policy(mode: &str) -> (&'static str, Value) {
    match claude_code::permission_mode(mode) {
        "auto" => ("on-request", json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false })),
        "plan" => ("untrusted", json!({ "type": "readOnly" })),
        _ => ("untrusted", json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false })),
    }
}

/// How long Codex waits for one of Lumo's tools, past the longest a call
/// can take in lumo-hook (hook/src/mcp.rs): an email waits for the user on
/// its card (pipe.rs MAIL_CARD_TIMEOUT, 300 s) and then for the mail server
/// (MAIL_SEND_BUDGET, 442 s in all); one of the user's tools waits for its
/// card and runs up to 600 s (TOOL_CALL_BUDGET, 720 s). lumo-hook then
/// answers that Lumo may still have done it; cut off sooner by Codex, the AI
/// would hear "failed" for an email that still goes. The test
/// `lumo_hook_gives_up_before_codex` reads those budgets in hook/src/mcp.rs.
const TOOL_TIMEOUT_SECS: u64 = 750;

/// The same with a hand-off tool (`carry_out`, `computer_task`), which waits
/// for the model it starts as long as the job takes, past lumo-hook's
/// HANDOFF_BUDGET (30 minutes).
const HANDOFF_TIMEOUT_SECS: u64 = 31 * 60;

/// Lumo's MCP servers for the chat's thread, as Codex configuration: the
/// island's timer and GitHub tools (`lumo`, island_tools.rs), and the user's
/// tools while one of them is on (`lumo_tools`, which ask on the island
/// themselves, tools.rs), with the email's tools as Security lets the AI have
/// them (`mail`, mail.rs ai_tools; sending and changing an email ask on Lumo's own card), and
/// the agents' browser while Security lets agents browse (`browser`; what changes a page asks on
/// Lumo's own card, browser.rs `AskTurn`), and the screen's and its hand-off's
/// while a turn may use it (in `kit` with the email's, computer_handoff.rs).
/// Codex calls Lumo's own tools without asking.
fn mcp_config(chat_id: &str, tools: bool, kit: &str, browser: bool) -> Value {
    let hands_on = kit.split(',').any(|k| matches!(k.trim(), "carryout" | "computertask"));
    let server = |args: &[&str]| {
        let mut entry = crate::computer::server_entry();
        entry["args"] = json!(args);
        if !chat_id.is_empty() {
            entry["env"]["LUMO_CHAT_ID"] = json!(chat_id);
        }
        entry["default_tools_approval_mode"] = json!("approve");
        // Longer than Codex's own minute: lumo-hook gives up first and says so.
        entry["tool_timeout_sec"] = json!(TOOL_TIMEOUT_SECS);
        entry
    };
    let mut servers = serde_json::Map::new();
    let kit = crate::browser::kit(kit, browser);
    let mut lumo = server(&["--mcp", &kit]);
    if hands_on {
        lumo["tool_timeout_sec"] = json!(HANDOFF_TIMEOUT_SECS);
    }
    servers.insert("lumo".into(), lumo);
    if tools {
        servers.insert(crate::tools::SERVER.into(), server(&["--mcp", "--tools=user"]));
    }
    json!({ "mcp_servers": servers })
}

// ── What Codex is doing ───────────────────────────────────────────────────────

/// What a command does, read off what Codex parsed it into: a file it reads,
/// a search, or a command.
fn command_activity(actions: &Value) -> Activity {
    let first = actions.as_array().and_then(|a| a.first());
    match first.and_then(|a| a["type"].as_str()) {
        Some("read") => {
            let a = first.unwrap();
            let file = file_name(a["path"].as_str().or_else(|| a["name"].as_str()).unwrap_or(""));
            if is_screenshot(&file) { Activity::new("screen", "") } else { Activity::new("read", file) }
        }
        Some("search") => Activity::new("search", short(first.unwrap()["query"].as_str().unwrap_or(""))),
        Some("listFiles") => Activity::new("search", ""),
        _ => Activity::new("command", ""),
    }
}

/// An item that calls Lumo's browser (an `mcpToolCall` of server `lumo`):
/// the tool and its input.
fn browser_call(item: &Value) -> Option<(&'static str, Value)> {
    if item["type"] != "mcpToolCall" {
        return None;
    }
    let tool = crate::browser::tool_of(item["server"].as_str().unwrap_or(""), item["tool"].as_str().unwrap_or(""))?;
    let input = match &item["arguments"] {
        Value::String(text) => serde_json::from_str::<Value>(text).unwrap_or(Value::Null),
        other => other.clone(),
    };
    Some((tool, if input.is_object() { input } else { json!({}) }))
}

/// What an item Codex started is doing, for the island; None for the items
/// that are text (its answer) or nothing to show.
fn activity_for(item: &Value) -> Option<Activity> {
    // Lumo's browser (browser.rs): the site it opens, as for Claude Code.
    if let Some((_, input)) = browser_call(item) {
        return Some(crate::browser::activity(&input));
    }
    Some(match item["type"].as_str()? {
        "reasoning" | "contextCompaction" | "sleep" => Activity::thinking(),
        "commandExecution" => command_activity(&item["commandActions"]),
        "fileChange" => Activity::new("edit", file_name(item["changes"][0]["path"].as_str().unwrap_or(""))),
        "webSearch" => Activity::new("web", ""),
        "imageView" => {
            let file = file_name(item["path"].as_str().unwrap_or(""));
            if is_screenshot(&file) { Activity::new("screen", "") } else { Activity::new("read", file) }
        }
        "collabAgentToolCall" | "subAgentActivity" => Activity::new("subtask", ""),
        "plan" => Activity::new("plan", ""),
        "mcpToolCall" | "dynamicToolCall" => match pretty_tool(item["tool"].as_str().unwrap_or("")) {
            p if p.is_empty() => Activity::thinking(),
            p => Activity::new("tool", p),
        },
        _ => return None,
    })
}

/// The files an item reads, changes or makes, for the chat's files (claude_code.rs
/// FileTouch): what a command reads, as Codex parsed it, a picture it looks
/// at, and each change of a file change (a deletion is none). A path may be
/// relative to the chat's folder (`in_dir`). Never a screenshot of the chat's.
fn touches_for(item: &Value) -> Vec<FileTouch> {
    let raw = |kind: &'static str, path: &str| {
        let path = path.trim();
        (!path.is_empty() && !is_screenshot(&file_name(path))).then(|| FileTouch { kind, path: path.to_string() })
    };
    match item["type"].as_str() {
        Some("commandExecution") => item["commandActions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|a| a["type"].as_str() == Some("read"))
            .filter_map(|a| a["path"].as_str().and_then(|p| raw("read", p)))
            .collect(),
        Some("imageView") => item["path"].as_str().and_then(|p| raw("read", p)).into_iter().collect(),
        Some("fileChange") => item["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let kind = c["kind"].as_str().or_else(|| c["kind"]["type"].as_str()).unwrap_or("update");
                let kind = match kind {
                    "add" => "created",
                    "delete" => return None,
                    _ => "edited",
                };
                c["path"].as_str().and_then(|p| raw(kind, p))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `touch` with its path made whole: a relative one is in `dir`, the chat's folder.
fn in_dir(mut touch: FileTouch, dir: &Path) -> Option<FileTouch> {
    if !claude_code::is_full_path(&touch.path) {
        touch.path = dir.join(&touch.path).to_string_lossy().to_string();
    }
    claude_code::is_full_path(&touch.path).then_some(touch)
}

/// The command a card shows: the one that will run, without the shell Codex
/// wraps it in (`bash -lc '…'`, `powershell.exe -Command …`). Codex's parse of
/// it (`commandActions`) is shown only when it is that same command: a summary
/// can leave parts out (`cat list.txt` for `cat list.txt | xargs rm -rf`), and
/// Allow allows the whole command.
fn card_command(params: &Value) -> String {
    let parsed: Vec<&str> = params["commandActions"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["command"].as_str()).filter(|c| !c.trim().is_empty()).collect())
        .unwrap_or_default();
    let parsed = parsed.join(" && ");
    let full = params["command"].as_str().unwrap_or("").trim();
    if full.is_empty() {
        return parsed;
    }
    let inner = unwrap_shell(full);
    let shown = inner.as_deref().unwrap_or(full);
    let same = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
    if !parsed.is_empty() && same(&parsed, shown) { parsed } else { shown.to_string() }
}

/// The command inside a shell's `-c`: `bash -lc 'ls | wc -l'` → `ls | wc -l`,
/// `"powershell.exe" -Command 'Remove-Item x'` → `Remove-Item x`, `cmd /c dir`
/// → `dir`. None when the line is not that shape (it is then shown whole).
fn unwrap_shell(line: &str) -> Option<String> {
    let (program, mut rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => line.split_once(char::is_whitespace)?,
    };
    let name = program.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let posix = matches!(name, "bash" | "sh" | "zsh");
    let powershell = matches!(name, "powershell" | "pwsh");
    if !(posix || powershell || name == "cmd") {
        return None;
    }
    // Options up to the one that takes the command.
    loop {
        rest = rest.trim_start();
        let (word, after) = rest.split_once(char::is_whitespace)?;
        let lower = word.to_ascii_lowercase();
        let takes_command = if posix {
            lower.starts_with('-') && !lower.starts_with("--") && lower.contains('c')
        } else if powershell {
            lower == "-command" || lower == "-c"
        } else {
            lower == "/c"
        };
        rest = after;
        if takes_command {
            break;
        }
        if !(lower.starts_with('-') || (name == "cmd" && lower.starts_with('/'))) {
            return None;
        }
    }
    let rest = rest.trim();
    // One quoted argument (bash writes a ' inside it as '\''), or the rest as it is.
    let inner = match rest.chars().next() {
        Some(q @ ('\'' | '"')) if rest.len() >= 2 && rest.ends_with(q) => {
            let body = &rest[1..rest.len() - 1];
            let body = if q == '\'' { body.replace("'\\''", "") } else { body.replace("\\\"", "") };
            // A quote that ends it early ('a' 'b'): more than one argument.
            if body.contains(q) {
                return None;
            }
            let body = &rest[1..rest.len() - 1];
            if q == '\'' { body.replace("'\\''", "'") } else { body.replace("\\\"", "\"") }
        }
        _ => rest.to_string(),
    };
    (!inner.trim().is_empty()).then_some(inner)
}

/// The island's card for a request of Codex's server, shaped as a Codex
/// session's permission request (src/island/hooks.ts): a command as `Bash`,
/// a change to files as `Edit` with their paths. `files`: the paths of each
/// file change Codex started, by item. None for any other request.
fn card(method: &str, params: &Value, files: &HashMap<String, Vec<String>>) -> Option<Value> {
    let reason = params["reason"].as_str().unwrap_or("");
    let (tool, input) = match method {
        "item/commandExecution/requestApproval" => ("Bash", json!({ "command": card_command(params), "justification": reason })),
        "item/fileChange/requestApproval" => {
            let item = params["itemId"].as_str().unwrap_or("");
            let paths = files.get(item).map(|p| p.join(", ")).unwrap_or_default();
            let paths = if paths.is_empty() { params["grantRoot"].as_str().unwrap_or("").to_string() } else { paths };
            ("Edit", json!({ "file_path": paths, "justification": reason }))
        }
        _ => return None,
    };
    Some(json!({
        "hook_event_name": "PermissionRequest",
        "lumo_island": true,
        "lumo_agent": "codex",
        "session_id": params["threadId"],
        "cwd": params["cwd"].as_str().unwrap_or(""),
        "tool_name": tool,
        "tool_input": input,
    }))
}

/// The files a change (`fileChange` item) touches.
fn change_paths(item: &Value) -> Vec<String> {
    item["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).map(str::to_string).collect()
}

/// The card for a request of one of the chat's agents: the chat's own card
/// (its thread's session), naming the agent, so the island shows it over the
/// chat and on the agent's row (core/chat-agents.ts permissionMatch).
fn agent_card(mut payload: Value, main: &str, agent: &str) -> Value {
    payload["session_id"] = json!(main);
    payload["agent_id"] = json!(agent);
    payload
}

/// Puts a card up in the island and calls back with the click (true: allowed).
type Ask = Arc<dyn Fn(Value, Box<dyn FnOnce(bool) + Send>) + Send + Sync>;

/// No card: every request declined at once (a Codex about to end, or one
/// that has not answered a chat yet).
fn declines() -> Ask {
    Arc::new(|_, answer| answer(false))
}

/// The answer to a card's request: the click as Codex's decision.
fn decision(rid: Value, allowed: bool) -> Value {
    json!({ "id": rid, "result": { "decision": if allowed { "accept" } else { "decline" } } })
}

/// What a request of an agent's thread gets between two turns (`drain_lines`).
enum Reply {
    /// An answer at once.
    Now(Value),
    /// A card (the payload), its click the answer to the request (the id).
    Card(Value, Value),
}

/// The answer to a request of Codex's server that is not a card's: an MCP
/// server's question is declined, anything else Lumo does not do is an error.
fn other_answer(method: &str) -> Value {
    match method {
        "mcpServer/elicitation/request" => json!({ "result": { "action": "decline" } }),
        _ => json!({ "error": { "code": -32601, "message": format!("Lumo does not handle {method}.") } }),
    }
}

/// Codex says it has no sign-in to use.
fn is_auth_error(text: &str) -> bool {
    let l = text.to_lowercase();
    ["401", "unauthorized", "not logged in", "not signed in", "login required", "please log in", "sign in", "authentication"]
        .iter()
        .any(|w| l.contains(w))
}

/// An error Codex reported, for the island.
fn codex_error(error: &str) -> String {
    if is_auth_error(error) {
        not_signed_in()
    } else {
        tf("Codex: {error}", &[("error", error)])
    }
}

// ── Reading a turn ────────────────────────────────────────────────────────────

/// What a turn's notifications have told us so far.
#[derive(Default, Debug)]
struct Run {
    /// Codex's messages of the turn, in order: item id and text.
    messages: Vec<(String, String)>,
    /// The turn ended: its status and, failed, why.
    done: Option<Result<(), String>>,
    /// The last error Codex gave up on (`error` without a retry).
    error: Option<String>,
    /// Commands and file changes the user (or Plan only) declined.
    denied: usize,
    /// The user pressed Stop.
    stopped: bool,
    /// What the answer is doing since the text last grew (None once it does).
    activity: Option<Activity>,
    /// `activity` changed and the island was not told yet (`take_activity`).
    activity_changed: bool,
    /// Items still running, oldest first: id and what each is doing.
    pending: Vec<(String, Activity)>,
    /// The paths of each file change, by item, for its card.
    files: HashMap<String, Vec<String>>,
    /// The files each running item reads or changes, by item: told once it ran.
    touching: HashMap<String, Vec<FileTouch>>,
    /// Files used by items that ran, not passed on yet (`take_files`).
    touched: Vec<FileTouch>,
    /// The plan Codex gave last, not yet passed on (`take_plan`).
    plan: Option<Value>,
    plan_seen: Option<Value>,
}

impl Run {
    /// The text of Codex's message being written.
    fn visible(&self) -> &str {
        self.messages.last().map(|(_, t)| t.as_str()).unwrap_or("")
    }

    /// Every message of the turn, each on its own lines (chat::keep_lumo_lines).
    fn said(&self) -> String {
        self.messages.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// Codex's last message: the supervisor's answer (tool_review.rs).
    fn answer(&self) -> String {
        self.visible().trim().to_string()
    }

    /// Every message of the turn, one paragraph each: what the island shows,
    /// and the chat's answer. The sentences written before the tools stay.
    fn shown(&self) -> String {
        chat::join_shown(self.messages.iter().map(|(_, t)| t.as_str()))
    }

    /// Message `id` now reads `text` (`append`: `text` is more of it); true
    /// when the visible text changed.
    fn message(&mut self, id: &str, text: &str, append: bool) -> bool {
        if text.is_empty() {
            return false;
        }
        match self.messages.iter_mut().find(|(i, _)| i == id) {
            Some((_, t)) if append => t.push_str(text),
            Some((_, t)) if t == text => return false,
            Some((_, t)) => *t = text.to_string(),
            None => self.messages.push((id.to_string(), text.to_string())),
        }
        // The text shows instead: a later item is news again.
        self.activity = None;
        self.activity_changed = false;
        // Every message shows (`shown`): any one that changed is news.
        true
    }

    /// One notification of the turn; true when the visible text changed.
    fn feed(&mut self, method: &str, params: &Value) -> bool {
        match method {
            "item/agentMessage/delta" => self.message(params["itemId"].as_str().unwrap_or(""), params["delta"].as_str().unwrap_or(""), true),
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let id = item["id"].as_str().unwrap_or("");
                let done = method == "item/completed";
                match item["type"].as_str() {
                    Some("agentMessage") => self.message(id, item["text"].as_str().unwrap_or(""), false),
                    Some("userMessage") | None => false,
                    Some(kind) => {
                        if kind == "fileChange" && !done {
                            self.files.insert(id.to_string(), change_paths(item));
                        }
                        if !done {
                            let touches = touches_for(item);
                            if !touches.is_empty() {
                                self.touching.insert(id.to_string(), touches);
                            }
                        }
                        if done {
                            if item["status"].as_str() == Some("declined") {
                                self.denied += 1;
                            }
                            // Only an item that ran used its files.
                            let touches = self.touching.remove(id).unwrap_or_else(|| touches_for(item));
                            if !matches!(item["status"].as_str(), Some("declined" | "failed")) {
                                self.touched.extend(touches);
                            }
                            self.finished(id);
                        } else if let Some(activity) = activity_for(item) {
                            self.started(id, activity);
                        }
                        false
                    }
                }
            }
            "turn/plan/updated" => {
                let plan = json!({ "plan": params["plan"], "explanation": params["explanation"] });
                if params["plan"].as_array().is_some_and(|p| !p.is_empty()) && self.plan_seen.as_ref() != Some(&plan) {
                    self.plan_seen = Some(plan.clone());
                    self.plan = Some(plan);
                }
                false
            }
            "error" if params["willRetry"].as_bool() != Some(true) => {
                self.error = params["error"]["message"].as_str().map(str::to_string);
                false
            }
            "turn/completed" => {
                let turn = &params["turn"];
                // Its own summary of the answer, should a message have gone unseen.
                for item in turn["items"].as_array().into_iter().flatten().filter(|i| i["type"] == "agentMessage") {
                    let id = item["id"].as_str().unwrap_or("");
                    if !self.messages.iter().any(|(i, _)| i == id) {
                        self.message(id, item["text"].as_str().unwrap_or(""), false);
                    }
                }
                self.done = Some(match turn["status"].as_str() {
                    Some("failed") => Err(turn["error"]["message"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| self.error.clone())
                        .unwrap_or_else(|| "failed".into())),
                    Some("interrupted") => {
                        self.stopped = true;
                        Ok(())
                    }
                    _ => Ok(()),
                });
                true
            }
            _ => false,
        }
    }

    fn set_activity(&mut self, activity: Activity) {
        if self.activity.as_ref() != Some(&activity) {
            self.activity = Some(activity);
            self.activity_changed = true;
        }
    }

    fn started(&mut self, id: &str, activity: Activity) {
        match self.pending.iter_mut().find(|(i, _)| i == id) {
            Some(entry) => entry.1 = activity.clone(),
            None => self.pending.push((id.to_string(), activity.clone())),
        }
        self.set_activity(activity);
    }

    /// An item is done: the one still running shows, or Codex thinks again.
    fn finished(&mut self, id: &str) {
        let was = self.pending.len();
        self.pending.retain(|(i, _)| i != id);
        if self.pending.len() != was {
            let next = self.pending.last().map(|(_, a)| a.clone()).unwrap_or_else(Activity::thinking);
            self.set_activity(next);
        }
    }

    fn take_activity(&mut self) -> Option<Activity> {
        if !self.activity_changed {
            return None;
        }
        self.activity_changed = false;
        self.activity.clone()
    }

    fn take_plan(&mut self) -> Option<Value> {
        self.plan.take()
    }

    /// The files used since the last time, oldest first.
    fn take_files(&mut self) -> Vec<FileTouch> {
        std::mem::take(&mut self.touched)
    }
}

// ── The agents it starts ──────────────────────────────────────────────────────

/// An agent writing on and on is said to be alive this often (epoch ms), not
/// on every piece of its text.
const AGENT_ALIVE_EVERY: u64 = 5_000;

/// The agents of a chat's Codex: the threads its own thread (or one of
/// them) started, by thread id, kept for as long as the server lives.
#[derive(Default, Debug)]
struct Subagents {
    agents: Agents,
    /// The threads set to work again after their turn ended (Codex's
    /// sendInput, followupTask, resumeAgent): how many times each worked, and
    /// the row of its latest work (`<thread>~2`…). A row that ended never
    /// changes, on the island too, so each new piece of work is a row of its own.
    rounds: HashMap<String, (u32, String)>,
    /// Each agent's thread at work, and the id of its turn under way: what
    /// `turn/interrupt` names to stop that agent alone (`stopper`).
    turns: Arc<Mutex<HashMap<String, String>>>,
}

/// A field's text, when there is some.
fn text_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

impl Subagents {
    /// One notification (or request) of the server: `main` is the chat's thread.
    fn feed(&mut self, main: &str, method: &str, params: &Value) {
        let item = &params["item"];
        if matches!(method, "item/started" | "item/completed") {
            match item["type"].as_str() {
                Some("collabAgentToolCall") => self.collab(main, item),
                Some("subAgentActivity") => self.activity(item),
                _ => {}
            }
        }
        if let Some(thread) = params["threadId"].as_str().filter(|t| !t.is_empty() && *t != main) {
            self.of_thread(thread, method, params);
        }
    }

    /// The row of the thread `thread`'s latest work.
    fn row_id(&self, thread: &str) -> String {
        self.rounds.get(thread).map_or_else(|| thread.to_string(), |r| r.1.clone())
    }

    /// The thread `thread` works again: when its last row ended, a new row
    /// for it, with the same task. True when one was made.
    fn again(&mut self, thread: &str) -> bool {
        let Some(last) = self.agents.get(&self.row_id(thread)).filter(|r| r.state.is_final()) else { return false };
        let (title, background) = (last.title.clone(), last.background);
        let round = self.rounds.get(thread).map_or(2, |r| r.0 + 1);
        let id = format!("{thread}~{round}");
        self.agents.upsert(&id, || AgentRow::new(id.as_str(), PROVIDER, &title)).background = background;
        self.rounds.insert(thread.to_string(), (round, id));
        true
    }

    /// The row of the agent working on the thread `thread`, while it is at work.
    fn at_work(&self, thread: &str) -> Option<String> {
        let id = self.row_id(thread);
        self.agents.get(&id).filter(|r| !r.state.is_final()).map(|_| id)
    }

    /// The agent of the thread `thread`, while it is at work, marked changed:
    /// one that ended never changes.
    fn open_row(&mut self, thread: &str) -> Option<&mut AgentRow> {
        let id = self.row_id(thread);
        if self.agents.get(&id)?.state.is_final() {
            return None;
        }
        self.agents.touch(&id)
    }

    /// A collaboration tool call: a new agent (`spawnAgent`, its prompt the
    /// title), and what any call says of the agents it names.
    fn collab(&mut self, main: &str, item: &Value) {
        let prompt = text_of(item, "prompt");
        if item["tool"].as_str() == Some("spawnAgent") {
            // Spawned by one of the chat's agents (its own thread sent it): drawn under it.
            let parent = text_of(item, "senderThreadId").filter(|t| *t != main).map(|t| self.row_id(t)).filter(|p| self.agents.get(p).is_some());
            for id in item["receiverThreadIds"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|t| !t.is_empty()) {
                let title = prompt.map(str::to_string).unwrap_or_else(|| t("Agent"));
                let row = self.agents.upsert(id, || AgentRow::new(id, PROVIDER, &title));
                if let Some(parent) = parent.as_ref().filter(|p| p.as_str() != id) {
                    row.parent = Some(parent.clone());
                }
                // First heard of on its own thread, with no title yet.
                if let (Some(prompt), false) = (prompt, row.state.is_final()) {
                    row.title = short(prompt);
                }
            }
        }
        for (id, state) in item["agentsStates"].as_object().into_iter().flatten() {
            let message = text_of(state, "message").map(str::to_string);
            let Some(row) = self.open_row(id) else { continue };
            match state["status"].as_str().unwrap_or("") {
                "completed" => {
                    if let Some(message) = &message {
                        row.summary = Some(chat_agents::summary_of(message));
                    }
                    row.end(AgentState::Done, None);
                }
                "errored" => row.end(AgentState::Failed, message),
                "interrupted" | "shutdown" | "notFound" => row.end(AgentState::Stopped, None),
                _ => {}
            }
        }
    }

    /// Codex's own word on a subagent: started, done, interrupted.
    fn activity(&mut self, item: &Value) {
        let Some(id) = text_of(item, "agentThreadId") else { return };
        match item["kind"].as_str().unwrap_or("") {
            "started" => {
                // Its name, as Codex calls it ("explorer"), until a prompt says more.
                let title = text_of(item, "agentPath")
                    .map(|p| p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string())
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| t("Agent"));
                // Set to work again after it finished: a new row; otherwise its row.
                if !self.again(id) {
                    self.agents.upsert(&self.row_id(id), || AgentRow::new(id, PROVIDER, &title));
                }
            }
            "completed" => {
                if let Some(row) = self.open_row(id) {
                    row.end(AgentState::Done, None);
                }
            }
            "interrupted" => {
                if let Some(row) = self.open_row(id) {
                    row.end(AgentState::Stopped, None);
                }
            }
            _ => {
                self.open_row(id);
            }
        }
    }

    /// A notification of a subagent's own thread.
    fn of_thread(&mut self, thread: &str, method: &str, params: &Value) {
        // A new turn of a thread that finished one: it was set to work again.
        if method == "turn/started" {
            self.again(thread);
        }
        // Its turn under way can be interrupted on its own: Stop on its row.
        let turn = text_of(&params["turn"], "id").map(str::to_string);
        match (method, turn) {
            ("turn/started", Some(turn)) => {
                self.turns.lock().unwrap_or_else(|e| e.into_inner()).insert(thread.to_string(), turn);
                if let Some(row) = self.open_row(thread) {
                    row.can_stop = true;
                }
            }
            ("turn/completed", _) => {
                self.turns.lock().unwrap_or_else(|e| e.into_inner()).remove(thread);
            }
            _ => {}
        }
        let id = self.row_id(thread);
        let thread = id.as_str();
        if self.agents.get(thread).is_some_and(|r| r.state.is_final()) {
            return;
        }
        let item = &params["item"];
        match method {
            "item/started" => {
                // Its call of Lumo's browser: the tab it opens or uses is its own.
                if let Some((tool, input)) = browser_call(item) {
                    self.agents.browsed(thread, tool, input);
                }
                let row = self.agents.upsert(thread, || AgentRow::new(thread, PROVIDER, &t("Agent")));
                if let Some(now) = activity_for(item) {
                    if now.kind != "thinking" {
                        row.steps += 1;
                    }
                    row.now = Some(now);
                }
            }
            // Its own plan (its update_plan): its row shows how far along it is.
            "turn/plan/updated" => {
                let plan = chat_agents::plan_of(params);
                if let Some(row) = self.agents.touch(thread) {
                    row.plan = plan;
                }
            }
            "item/completed" if item["type"] == "agentMessage" => {
                if let (Some(text), Some(row)) = (text_of(item, "text"), self.agents.touch(thread)) {
                    row.summary = Some(chat_agents::summary_of(text));
                }
            }
            "turn/completed" => {
                let turn = &params["turn"];
                let Some(row) = self.agents.touch(thread) else { return };
                match turn["status"].as_str() {
                    Some("failed") => row.end(AgentState::Failed, text_of(&turn["error"], "message").map(str::to_string)),
                    Some("interrupted") => row.end(AgentState::Stopped, None),
                    _ => row.end(AgentState::Done, None),
                }
            }
            "thread/closed" => {
                if let Some(row) = self.agents.touch(thread) {
                    row.end(AgentState::Done, None);
                }
            }
            "thread/status/changed" if params["status"]["type"] == "systemError" => {
                if let Some(row) = self.agents.touch(thread) {
                    row.end(AgentState::Failed, None);
                }
            }
            // Anything else it writes is a sign it is alive, now and then.
            _ => {
                let due = self.agents.get(thread).is_some_and(|r| chat_agents::now_ms().saturating_sub(r.last_signal_at) >= AGENT_ALIVE_EVERY);
                if due {
                    self.agents.touch(thread);
                }
            }
        }
    }
}

// ── One Codex per chat ────────────────────────────────────────────────────────

/// A line for Codex's server, written whole.
type Writer = Arc<Mutex<std::process::ChildStdin>>;

/// Stops one agent of the chat's Codex: its thread's turn under way is
/// interrupted (`turn/interrupt`, which Codex takes for a subagent's thread
/// too), the agent's row ending when that turn says it was. Codex lets no
/// message reach a subagent's thread directly: its rows have no Ask.
fn stopper<W: Write + Send + 'static>(stdin: &Arc<Mutex<W>>, turns: &Arc<Mutex<HashMap<String, String>>>) -> chat_agents::StopAgent {
    let stdin = Arc::downgrade(stdin);
    let turns = Arc::downgrade(turns);
    let asked = std::sync::atomic::AtomicU64::new(1);
    Box::new(move |id: &str| {
        let gone = || tf("{agent} ended", &[("agent", "Codex")]);
        let turns = turns.upgrade().ok_or_else(gone)?;
        // A row of the thread's later work is `<thread>~2`.
        let thread = id.split('~').next().unwrap_or(id);
        let Some(turn) = turns.lock().unwrap_or_else(|e| e.into_inner()).get(thread).cloned() else {
            // Its turn is over already: nothing to stop.
            return Ok(());
        };
        let stdin = stdin.upgrade().ok_or_else(gone)?;
        let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let line = json!({ "id": format!("lumo-stop-{n}"), "method": "turn/interrupt", "params": { "threadId": thread, "turnId": turn } });
        let mut pipe = stdin.lock().unwrap_or_else(|e| e.into_inner());
        pipe.write_all(format!("{line}\n").as_bytes()).and_then(|_| pipe.flush()).map_err(|_| gone())
    })
}

fn write_line(stdin: &Writer, message: &Value) -> bool {
    let mut pipe = stdin.lock().unwrap_or_else(|e| e.into_inner());
    pipe.write_all(format!("{message}\n").as_bytes()).and_then(|_| pipe.flush()).is_ok()
}

/// A chat's Codex, between two turns.
struct Live {
    child: std::process::Child,
    stdin: Writer,
    rx: mpsc::Receiver<Vec<u8>>,
    stderr: Arc<Mutex<String>>,
    /// What it was started with: the same key, the same server can answer.
    key: String,
    /// The thread it has open, once started or resumed.
    thread: Option<String>,
    next_id: u64,
    used: Instant,
    /// The agents its thread started, over all its turns, and who hears of them.
    agents: Subagents,
    tell: Tell,
    /// The chat its Stop of one agent comes from, and the number its stopper has there.
    stopper: Option<(String, u64)>,
    /// How its agents' requests become cards between two turns, as during
    /// the last one, and whether that turn only planned (they are declined).
    ask: Ask,
    plan_only: bool,
    /// The paths of each file change its agents started, by item, for their cards.
    files: HashMap<String, Vec<String>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some((chat, n)) = &self.stopper {
            chat_agents::forget_stopper_of(chat, *n);
        }
        // What it wrote last may say an agent finished: read before the rest
        // end with it. Its agents end with it: what they ask now gets no card.
        self.ask = declines();
        self.drain();
        if matches!(self.child.try_wait(), Ok(None)) {
            kill_tree(&mut self.child);
        }
        // Its agents end with it.
        if self.agents.agents.open() > 0 {
            self.agents.agents.end_open(AgentState::Failed, &tf("{agent} ended", &[("agent", "Codex")]));
        }
        (self.tell)(&mut self.agents.agents, false);
    }
}

impl Live {
    /// Reads what the server wrote since the last turn, or since it was last
    /// read, without waiting. No turn of the chat is running: what it says is
    /// for its agents only (one finished, one is at work), and a request of an
    /// agent's thread is answered as during a turn: a permission is the
    /// chat's card naming the agent (its click answers it, whenever it comes),
    /// anything else an answer at once (`other_answer`), so it never waits on
    /// Lumo. False once its output closed.
    fn drain(&mut self) -> bool {
        let main = self.thread.clone().unwrap_or_default();
        let stdin = self.stdin.clone();
        let ask = self.ask.clone();
        drain_lines(&self.rx, &mut self.agents, &main, &mut self.files, self.plan_only, |reply| match reply {
            Reply::Now(answer) => {
                write_line(&stdin, &answer);
            }
            Reply::Card(payload, rid) => {
                let stdin = stdin.clone();
                ask(payload, Box::new(move |allowed| {
                    write_line(&stdin, &decision(rid, allowed));
                }));
            }
        })
    }

    /// How long it may wait for the next message: longer while agents it
    /// started are at work.
    fn idle_limit(&self) -> Duration {
        if self.agents.agents.open() > 0 {
            LIVE_BUSY
        } else {
            LIVE_IDLE
        }
    }

    /// Starts `codex app-server` in `dir` and says hello.
    fn start(exe: &Path, dir: &Path, key: &str) -> Result<Live, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut cmd = cli_command(exe);
        cmd.arg("app-server").current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Tells lumo-hook (Lumo's Codex hooks, if installed) this is the island's chat.
        cmd.env("LUMO_ISLAND_RUN", "1");
        platform::no_console(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| tf("Cannot start Codex: {error}", &[("error", &e.to_string())]))?;
        platform::chat_ends_with_lumo(&child);
        let stdin = Arc::new(Mutex::new(child.stdin.take().ok_or("no stdin")?));
        let stderr = claude_code::read_stderr(&mut child);
        let rx = claude_code::read_lines(&mut child, usize::MAX)?;
        let mut live = Live {
            child,
            stdin,
            rx,
            stderr,
            key: key.to_string(),
            thread: None,
            next_id: 1,
            used: Instant::now(),
            agents: Subagents::default(),
            tell: chat_agents::silent(),
            stopper: None,
            ask: declines(),
            plan_only: false,
            files: HashMap::new(),
        };
        live.call("initialize", json!({ "clientInfo": { "name": "lumo", "title": "Lumo", "version": env!("CARGO_PKG_VERSION") } }))?;
        write_line(&live.stdin, &json!({ "method": "initialized" }));
        Ok(live)
    }

    /// Asks `method` and waits for its answer, for START_TIMEOUT at most.
    /// What comes in meanwhile (no turn is running) is not ours to read.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        if !write_line(&self.stdin, &json!({ "id": id, "method": method, "params": params })) {
            return Err(self.ended());
        }
        let started = Instant::now();
        loop {
            let left = START_TIMEOUT.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(t("Codex took too long to answer."));
            }
            let line = match self.rx.recv_timeout(left) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(self.ended()),
            };
            let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
            if message.get("method").is_some() {
                // A request of its own before any turn: nothing Lumo was asked.
                if let Some(rid) = message.get("id") {
                    let mut answer = other_answer(message["method"].as_str().unwrap_or(""));
                    answer["id"] = rid.clone();
                    write_line(&self.stdin, &answer);
                }
                continue;
            }
            if message["id"].as_u64() != Some(id) {
                continue;
            }
            return match message.get("error") {
                Some(e) => Err(e["message"].as_str().unwrap_or("error").to_string()),
                None => Ok(message["result"].clone()),
            };
        }
    }

    /// Why the server is gone: what it wrote on stderr.
    fn ended(&mut self) -> String {
        let status = self.child.try_wait().ok().flatten();
        std::thread::sleep(Duration::from_millis(50));
        let stderr = self.stderr.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if is_auth_error(&stderr) {
            return not_signed_in();
        }
        let detail = stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        if detail.is_empty() {
            let code = status.and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_default();
            tf("Codex stopped without an answer (exit {code}). Is it signed in? Run `codex` once in a terminal.", &[("code", &code)])
        } else {
            tf("Codex: {error}", &[("error", detail)])
        }
    }

    /// The chat's thread, open in this server: `wanted` resumed when it is not
    /// open yet, a new one when there is none or it can't be resumed. True
    /// when the thread is new, and has not seen the chat's turns.
    fn open_thread(&mut self, wanted: Option<&str>, cwd: &Path, config: &Value) -> Result<bool, String> {
        if wanted.is_some() && self.thread.as_deref() == wanted {
            return Ok(false);
        }
        let base = json!({ "cwd": cwd.to_string_lossy(), "developerInstructions": format!("{INSTRUCTIONS}{}", crate::chat::language_note()), "config": config });
        if let Some(id) = wanted {
            let mut params = base.clone();
            params["threadId"] = json!(id);
            match self.call("thread/resume", params) {
                Ok(result) => {
                    self.thread = result["thread"]["id"].as_str().and_then(safe_session).map(str::to_string).or(Some(id.to_string()));
                    return Ok(false);
                }
                Err(e) => crate::log::line(format!("codex: thread not resumed: {e}")),
            }
        }
        let result = match self.call("thread/start", base.clone()) {
            Ok(r) => r,
            // A Codex older than Lumo's MCP settings: the thread without them
            // (the island's lines are the fallback).
            Err(e) => {
                crate::log::line(format!("codex: thread/start with Lumo's tools refused: {e}"));
                let mut plain = base;
                plain["config"] = Value::Null;
                self.call("thread/start", plain).map_err(|e| codex_error(&e))?
            }
        };
        let id = result["thread"]["id"].as_str().and_then(safe_session).ok_or_else(|| t("Codex gave no conversation to answer in."))?;
        self.thread = Some(id.to_string());
        Ok(true)
    }
}

/// Every chat's Codex, by chat id, while it waits for a message.
static LIVES: Mutex<Option<HashMap<String, Live>>> = Mutex::new(None);
static REAPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn lives<T>(f: impl FnOnce(&mut HashMap<String, Live>) -> T) -> T {
    f(LIVES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// The agents at work that answering with `key` would end: the chat's Codex
/// is alive with another key, so a new one would take its place and end
/// them. None when none would end, or the user said to send all the same.
fn agents_in_the_way(chat_id: &str, key: &str) -> Option<usize> {
    let open = lives(|all| {
        let live = all.get_mut(chat_id)?;
        let other = live.key != key && matches!(live.child.try_wait(), Ok(None));
        Some(if other { live.agents.agents.open() } else { 0 })
    })?;
    chat_agents::in_the_way(chat_id, open)
}

/// A request of a thread that is not `main` (an agent's).
fn is_other_thread(params: &Value, main: &str) -> bool {
    params["threadId"].as_str().is_some_and(|t| t != main)
}

/// The file changes an agent's thread starts, kept for its cards (`card`).
fn note_agent_files(method: &str, params: &Value, files: &mut HashMap<String, Vec<String>>) {
    if method == "item/started" && params["item"]["type"] == "fileChange" {
        if let Some(id) = params["item"]["id"].as_str() {
            // A long-lived server: the oldest changes have long had their card.
            if files.len() >= MAX_AGENT_FILES {
                files.clear();
            }
            files.insert(id.to_string(), change_paths(&params["item"]));
        }
    }
}

/// The file changes kept for the agents' cards, at most.
const MAX_AGENT_FILES: usize = 256;

/// `Live::drain`: the lines waiting in `rx` told to `agents` (`main` is the
/// chat's thread), and `reply` given what each request of an agent's
/// thread gets: a permission of an agent at work is a card naming it
/// (declined at once when the last turn only planned), anything else an
/// answer at once. False once the output closed.
fn drain_lines(
    rx: &mpsc::Receiver<Vec<u8>>,
    agents: &mut Subagents,
    main: &str,
    files: &mut HashMap<String, Vec<String>>,
    plan_only: bool,
    mut reply: impl FnMut(Reply),
) -> bool {
    loop {
        let line = match rx.try_recv() {
            Ok(line) => line,
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(mpsc::TryRecvError::Disconnected) => return false,
        };
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        agents.feed(main, method, params);
        if !is_other_thread(params, main) {
            continue;
        }
        note_agent_files(method, params, files);
        let Some(rid) = message.get("id").cloned() else { continue };
        let sub = params["threadId"].as_str().unwrap_or("");
        match (card(method, params, files), agents.at_work(sub)) {
            (Some(_), _) if plan_only => reply(Reply::Now(decision(rid, false))),
            (Some(payload), Some(agent)) => reply(Reply::Card(agent_card(payload, main, &agent), rid)),
            _ => {
                let mut answer = other_answer(method);
                answer["id"] = rid;
                reply(Reply::Now(answer));
            }
        }
    }
}

/// How often the chats' Codex servers are read between two turns while
/// agents they started are at work: their rows move this often.
const AGENTS_READ_EVERY: Duration = Duration::from_secs(5);

/// The thread that ends idle ones, while it runs: woken when a chat's Codex
/// starts waiting, so agents still at work are read from then on.
static REAPER: Mutex<Option<std::thread::Thread>> = Mutex::new(None);

/// Ends the chats' Codex servers idle for too long (`Live::idle_limit`), or
/// ended already, once a minute while there is one; the thread goes when
/// none is left. Between two turns nothing else reads them: it reads what
/// they wrote for their agents and tells the island, every AGENTS_READ_EVERY
/// while agents are at work (once a minute otherwise).
fn reap_idle() {
    if REAPING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        if let Some(reaper) = REAPER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            reaper.unpark();
        }
        return;
    }
    std::thread::spawn(|| {
        // Known before LIVES is read: a chat's Codex that starts waiting from
        // now on wakes this thread, not one that ended.
        *REAPER.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::thread::current());
        // The one that just started waiting may have agents at work already.
        let mut wait = if lives(|all| all.values().any(|l| l.agents.agents.open() > 0)) { AGENTS_READ_EVERY } else { Duration::from_secs(60) };
        loop {
            std::thread::park_timeout(wait);
            let (gone, working): (Vec<Live>, bool) = lives(|all| {
                let ids: Vec<String> = all
                    .iter_mut()
                    .filter_map(|(id, l)| {
                        let open = l.drain();
                        let working = l.agents.agents.open() > 0;
                        (l.tell)(&mut l.agents.agents, working);
                        (!open || l.used.elapsed() > l.idle_limit() || !matches!(l.child.try_wait(), Ok(None))).then(|| id.clone())
                    })
                    .collect();
                let gone = ids.iter().filter_map(|id| all.remove(id)).collect();
                (gone, all.values().any(|l| l.agents.agents.open() > 0))
            });
            wait = if working { AGENTS_READ_EVERY } else { Duration::from_secs(60) };
            // Ended here, out of the lock (Drop ends each).
            drop(gone);
            let empty = lives(|all| {
                let empty = all.is_empty();
                if empty {
                    REAPING.store(false, std::sync::atomic::Ordering::SeqCst);
                }
                empty
            });
            if empty {
                return;
            }
        }
    });
}

/// The chat's Codex started with `key`, or a new one.
fn live_for(chat_id: &str, key: &str, exe: &Path, dir: &Path) -> Result<Live, String> {
    if let Some(mut live) = lives(|all| all.remove(chat_id)) {
        let alive = matches!(live.child.try_wait(), Ok(None));
        let same = alive && live.key == key;
        // Not the one to answer: its agents end with it, what they ask gets no card.
        if !same {
            live.ask = declines();
        }
        // Lines left from the turn before (after an interrupt), or written
        // since the reaper last read, are not this turn's, but what they say
        // of its agents (one that ended meanwhile) is.
        let open = live.drain();
        if same && open {
            return Ok(live);
        }
        // Another model, effort or mode the user said to send all the same
        // (WOULD_STOP): its agents still at work are stopped, not failed
        // under it (Drop then finds none open).
        if alive && open {
            live.agents.agents.end_open(AgentState::Stopped, "");
        }
    }
    Live::start(exe, dir, key)
}

/// Ends the chat's Codex, if one waits between two turns (the chat starts afresh).
pub fn close(chat_id: &str) {
    // Ending it waits for taskkill: never on the caller's thread, which is
    // the window's for a new chat or an edited message.
    if let Some(mut gone) = lives(|all| all.remove(chat_id)) {
        std::thread::spawn(move || {
            // The user ended it (a new chat, an edited question, the chat
            // closed): its agents still at work are stopped, not failed under
            // it. What it wrote last is read first: one may have finished.
            gone.ask = declines();
            gone.drain();
            gone.agents.agents.end_open(AgentState::Stopped, "");
            drop(gone)
        });
    }
}

/// What one turn needs besides the question.
struct TurnSpec {
    exe: PathBuf,
    dir: PathBuf,
    chat_id: String,
    /// The chat's thread, to resume.
    thread: Option<String>,
    config: Value,
    model: String,
    effort: String,
    mode: String,
}

/// How a turn ended.
enum Ended {
    Completed,
    /// The server's output closed first.
    Closed,
    /// Stopped, and not ended in time: the server must go.
    Stopped,
}

/// One turn of the chat through its own Codex (started, or started again, as
/// needed), blocking. `text(fresh)` is the question: `fresh` when the thread
/// is new and has not seen the chat's turns. `ask` puts a card up and calls
/// back with the click (true: allowed). `tell` hears of every line (a sign of
/// life) and of the agents Codex starts. The thread is returned with the run.
#[allow(clippy::too_many_arguments)]
fn live_turn(
    spec: TurnSpec,
    text: impl FnOnce(bool) -> String,
    stop: Arc<Stop>,
    ask: Ask,
    mut on_text: impl FnMut(&str),
    mut on_activity: impl FnMut(&Activity),
    mut on_file: impl FnMut(&FileTouch),
    mut on_plan: impl FnMut(&Value),
    mut on_steer: impl FnMut(&[String]),
    tell: Tell,
) -> Result<(Run, Option<String>), String> {
    let key = format!("{}\n{}", spec.exe.to_string_lossy(), spec.config);
    // Another model, effort or mode would end the agents it left at work:
    // not without the user (chat_agents.rs WOULD_STOP).
    if let Some(open) = agents_in_the_way(&spec.chat_id, &key) {
        return Err(chat_agents::would_stop(open));
    }
    let mut live = live_for(&spec.chat_id, &key, &spec.exe, &spec.dir)?;
    let fresh = match live.open_thread(spec.thread.as_deref(), &spec.dir, &spec.config) {
        Ok(fresh) => fresh,
        // It ended between two messages: once more, with a new one.
        Err(_) if !matches!(live.child.try_wait(), Ok(None)) => {
            drop(live);
            live = Live::start(&spec.exe, &spec.dir, &key)?;
            live.open_thread(spec.thread.as_deref(), &spec.dir, &spec.config)?
        }
        Err(e) => return Err(e),
    };
    live.tell = tell;
    // Stop on one agent's row interrupts that agent's own turn, in this turn or between two.
    let n = chat_agents::register_stopper(&spec.chat_id, PROVIDER, stopper(&live.stdin, &live.agents.turns));
    if let Some((chat, old)) = live.stopper.replace((spec.chat_id.clone(), n)) {
        if old != n {
            chat_agents::forget_stopper_of(&chat, old);
        }
    }
    // What came between two turns, told now.
    (live.tell)(&mut live.agents.agents, false);
    let thread = live.thread.clone().unwrap_or_default();
    let plan_only = claude_code::permission_mode(&spec.mode) == "plan";
    // Its agents' requests after this turn are cards as during it.
    live.ask = ask.clone();
    live.plan_only = plan_only;
    let question = if plan_only { format!("{PLAN_ONLY}{}", text(fresh)) } else { text(fresh) };
    let (approval, sandbox) = policy(&spec.mode);
    let mut params = json!({
        "threadId": thread,
        "input": [{ "type": "text", "text": question }],
        "approvalPolicy": approval,
        "sandboxPolicy": sandbox,
    });
    if let Some(m) = safe_model(&spec.model) {
        params["model"] = json!(m);
    }
    if let Some(e) = safe_effort(&spec.effort) {
        params["effort"] = json!(e);
    }
    let start_id = live.next_id;
    live.next_id += 1;
    if !write_line(&live.stdin, &json!({ "id": start_id, "method": "turn/start", "params": params })) {
        return Err(live.ended());
    }

    let mut state = Run::default();
    let mut turn_id: Option<String> = None;
    let mut interrupted: Option<Instant> = None;
    let mut asked_interrupt = false;
    let mut steer_inflight: Option<(u64, Vec<String>)> = None;
    let mut steer_unsupported = false;
    let mut last_emit = Instant::now() - DELTA_INTERVAL;
    let mut unsent = false;
    let started = Instant::now();
    let ended = loop {
        if stop.is_stopped() && interrupted.is_none() {
            state.stopped = true;
            interrupted = Some(Instant::now());
        }
        // Interrupted once the turn has an id to name.
        if interrupted.is_some() && !asked_interrupt {
            if let Some(turn) = &turn_id {
                asked_interrupt = true;
                let id = live.next_id;
                live.next_id += 1;
                if !write_line(&live.stdin, &json!({ "id": id, "method": "turn/interrupt", "params": { "threadId": thread, "turnId": turn } })) {
                    break Ended::Stopped;
                }
            }
        }
        // Mid-turn user messages: try Codex's native `turn/steer` (falls back
        // cleanly to the next turn if this Codex version does not support it).
        if !steer_unsupported && steer_inflight.is_none() && interrupted.is_none() && !state.stopped {
            if let Some(turn) = &turn_id {
                let pending = crate::chat::peek_mid_turn(&spec.chat_id);
                if !pending.is_empty() {
                    let ids: Vec<String> = pending.iter().map(|m| m.id.clone()).collect();
                    let body = pending.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n\n");
                    let id = live.next_id;
                    live.next_id += 1;
                    let req = json!({
                        "id": id,
                        "method": "turn/steer",
                        "params": {
                            "threadId": thread,
                            "expectedTurnId": turn,
                            "input": [{ "type": "text", "text": body }],
                        }
                    });
                    if write_line(&live.stdin, &req) {
                        steer_inflight = Some((id, ids));
                    } else {
                        steer_unsupported = true;
                    }
                }
            }
        }
        if interrupted.is_some_and(|at| at.elapsed() > INTERRUPT_GRACE) {
            break Ended::Stopped;
        }
        if turn_id.is_none() && interrupted.is_none() && started.elapsed() > START_TIMEOUT {
            break Ended::Stopped;
        }
        let line = match live.rx.recv_timeout(STOP_POLL) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ended::Closed,
        };
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        // Every line is a sign of life; a subagent's tells its row too.
        live.agents.feed(&thread, method, params);
        (live.tell)(&mut live.agents.agents, true);
        // An answer to Lumo: the turn's id, a mid-turn steer result, or why it could not start.
        if method.is_empty() {
            if message["id"].as_u64() == Some(start_id) {
                if let Some(e) = message.get("error") {
                    live.used = Instant::now();
                    let old = lives(|all| all.insert(spec.chat_id.clone(), live));
                    drop(old);
                    reap_idle();
                    return Err(codex_error(e["message"].as_str().unwrap_or("error")));
                }
                turn_id = message["result"]["turn"]["id"].as_str().map(str::to_string);
            } else if let Some((sid, ids)) = steer_inflight.as_ref().filter(|(sid, _)| message["id"].as_u64() == Some(*sid)).cloned() {
                let _ = sid;
                steer_inflight = None;
                if message.get("error").is_some() {
                    steer_unsupported = true;
                } else {
                    on_steer(&ids);
                }
            }
            continue;
        }
        // Another thread's (a subagent's) news is not this answer's; its
        // request is the user's to answer, as the answer's own are.
        if let Some(sub) = params["threadId"].as_str().filter(|t| *t != thread) {
            note_agent_files(method, params, &mut live.files);
            if let Some(rid) = message.get("id").cloned() {
                // live.files: a change it started between turns is only there.
                match (card(method, params, &live.files), live.agents.at_work(sub)) {
                    (Some(_), _) if plan_only => {
                        write_line(&live.stdin, &json!({ "id": rid, "result": { "decision": "decline" } }));
                    }
                    (Some(payload), Some(agent)) => {
                        let stdin = live.stdin.clone();
                        ask(
                            agent_card(payload, &thread, &agent),
                            Box::new(move |allowed| {
                                let decision = if allowed { "accept" } else { "decline" };
                                write_line(&stdin, &json!({ "id": rid, "result": { "decision": decision } }));
                            }),
                        );
                    }
                    _ => {
                        let mut answer = other_answer(method);
                        answer["id"] = rid;
                        write_line(&live.stdin, &answer);
                    }
                }
            }
            continue;
        }
        // A request of Codex's: a card, or an answer of Lumo's at once.
        if let Some(rid) = message.get("id").cloned() {
            match card(method, params, &state.files) {
                Some(_) if plan_only => {
                    state.denied += 1;
                    write_line(&live.stdin, &json!({ "id": rid, "result": { "decision": "decline" } }));
                }
                Some(payload) => {
                    let stdin = live.stdin.clone();
                    ask(
                        payload,
                        Box::new(move |allowed| {
                            let decision = if allowed { "accept" } else { "decline" };
                            write_line(&stdin, &json!({ "id": rid, "result": { "decision": decision } }));
                        }),
                    );
                }
                None => {
                    let mut answer = other_answer(method);
                    answer["id"] = rid;
                    write_line(&live.stdin, &answer);
                }
            }
            continue;
        }
        unsent |= state.feed(method, params);
        let activity = state.take_activity();
        if unsent && (activity.is_some() || last_emit.elapsed() >= DELTA_INTERVAL || state.done.is_some()) && !state.stopped {
            unsent = false;
            last_emit = Instant::now();
            on_text(&state.shown());
        }
        if let Some(activity) = activity.filter(|_| !state.stopped) {
            on_activity(&activity);
        }
        for touch in state.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)) {
            on_file(&touch);
        }
        if let Some(plan) = state.take_plan() {
            on_plan(&plan);
        }
        if method == "turn/completed" {
            break Ended::Completed;
        }
    };
    let thread = Some(thread).filter(|t| !t.is_empty());
    match ended {
        Ended::Completed => {
            live.used = Instant::now();
            let old = lives(|all| all.insert(spec.chat_id.clone(), live));
            drop(old);
            reap_idle();
            Ok((state, thread))
        }
        // Not interrupted in time: ended (Drop), the run so far kept. The
        // user asked for it: its agents stopped with it, not failed.
        Ended::Stopped | Ended::Closed if state.stopped => {
            live.drain();
            live.agents.agents.end_open(AgentState::Stopped, "");
            (live.tell)(&mut live.agents.agents, false);
            Ok((state, thread))
        }
        Ended::Stopped => Err(t("Codex took too long to answer.")),
        Ended::Closed => Err(live.ended()),
    }
}

// ── Models ────────────────────────────────────────────────────────────────────

/// The models of a `model/list` answer that the picker shows: id and name.
fn parse_models(result: &Value) -> Vec<(String, String)> {
    result["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"].as_bool() != Some(true))
        .filter_map(|m| {
            let id = m["model"].as_str().or_else(|| m["id"].as_str()).and_then(safe_model)?;
            let name = m["displayName"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(id);
            Some((id.to_string(), name.trim().to_string()))
        })
        .take(MAX_MODELS)
        .collect()
}

/// Asks a short-lived server for its models. Nothing on any failure.
fn list_models(exe: PathBuf) -> Vec<(String, String)> {
    let dir = claude_code::work_dir();
    let (tx, rx) = mpsc::channel();
    // The server ends with its Live, once answered or given up on.
    std::thread::spawn(move || {
        let listed = Live::start(&exe, &dir, "").and_then(|mut live| live.call("model/list", json!({})));
        let _ = tx.send(listed.map(|r| parse_models(&r)).unwrap_or_default());
    });
    rx.recv_timeout(MODELS_TIMEOUT).unwrap_or_default()
}

/// The models for the picker: "Default" (Codex's own choice), then those
/// Codex offers. Asked only when the user opens the picker on this provider.
pub async fn models() -> Result<Vec<ModelInfo>, String> {
    let exe = platform::codex_candidates().into_iter().next().ok_or_else(not_installed)?;
    let listed = tauri::async_runtime::spawn_blocking(move || list_models(exe)).await.map_err(|e| e.to_string())?;
    let mut out = vec![ModelInfo { id: DEFAULT_MODEL.into(), label: t("Default"), ..Default::default() }];
    out.extend(listed.into_iter().map(|(id, label)| ModelInfo { id, label, ..Default::default() }));
    Ok(out)
}

/// Codex is on this computer.
pub fn ready() -> bool {
    !platform::codex_candidates().is_empty()
}

// ── One turn ──────────────────────────────────────────────────────────────────

/// One chat turn through Codex. `computer`: Lumo's computer use, each
/// action asked for by Lumo (computer.rs OtherTurn).
#[allow(clippy::too_many_arguments)]
pub async fn send(
    app: &AppHandle,
    chat: &Chat,
    model: &str,
    effort: &str,
    mode: &str,
    computer: bool,
    browser: bool,
    query: String,
    context: Option<ChatContext>,
    folder: Option<String>,
) -> Result<ChatReply, String> {
    let computer = computer && cfg!(windows);
    let grid = crate::computer::uses_grid(PROVIDER, model);
    // The computer usable while this turn runs; what it did there goes under the answer.
    let screen = computer.then(|| crate::computer::OtherTurn::begin(app, PROVIDER, chat.id(), "codex", mode, grid));
    let reply = Box::pin(send_turn(app, chat, model, effort, mode, computer.then_some(grid), browser, query, context, folder)).await;
    crate::computer::with_recap(screen, reply)
}

/// `send`'s turn; `screen`: whether it may use the computer, with points on a grid or not.
#[allow(clippy::too_many_arguments)]
async fn send_turn(
    app: &AppHandle,
    chat: &Chat,
    model: &str,
    effort: &str,
    mode: &str,
    screen: Option<bool>,
    browser: bool,
    query: String,
    context: Option<ChatContext>,
    folder: Option<String>,
) -> Result<ChatReply, String> {
    let exe = platform::codex_candidates().into_iter().next().ok_or_else(not_installed)?;

    let turn = chat.begin(PROVIDER);
    // Only a Codex thread: never another CLI's session.
    let thread = chat.cli_session_for(PROVIDER);
    // The folders shared in this chat: Codex reads anywhere it may, so they
    // are only remembered for the chat.
    chat.cli_dirs(folder);
    let history = turn.history.clone();
    let room = claude_code::carried_room(PROVIDER, model);
    let catch_up = claude_code::catch_up(&chat.cli_unseen(PROVIDER), room);
    let files = chat.files();
    let workshop = chat.is_workshop();
    let tools = tauri::async_runtime::spawn_blocking(crate::tools::any_enabled).await.unwrap_or(false);
    // Lumo's email tools, usable only while this turn runs.
    let mail = crate::mail::ai_tools(app);
    let _mail = (!mail.is_empty()).then(crate::mail::agent_turn);
    // Lumo's browser: what changes a page asks on Lumo's card while this turn runs.
    let _browser = browser.then(|| crate::browser::AskTurn::begin(PROVIDER, chat.id(), "codex", mode));
    // Computer use: the note in front of the question, whole the first time
    // this thread hears it, then a short reminder; the work handed to the
    // models picked for it (computer_handoff.rs).
    let note_full = screen.is_some_and(|grid| !crate::computer::note_heard(chat.id(), thread.as_deref(), grid));
    let hands = if screen.is_some() { crate::computer_handoff::hands_now(app, chat.id(), PROVIDER) } else { crate::computer_handoff::Hands::Own };
    let handoff = crate::computer_handoff::note(chat.id(), hands);
    let kit = if screen.is_some() { crate::computer_handoff::kits("computer", crate::computer_handoff::cli_kit(hands)) } else { String::new() };
    let kit = crate::computer_handoff::kits(&kit, mail);
    let spec = TurnSpec {
        exe,
        dir: claude_code::work_dir(),
        chat_id: chat.id().to_string(),
        thread,
        config: mcp_config(chat.id(), tools, &kit, browser),
        model: model.to_string(),
        effort: effort.to_string(),
        mode: mode.to_string(),
    };
    let context2 = context.clone();
    let query2 = query.clone();
    // A new thread gets the chat's turns once, as text; the tool workshop's
    // instructions go with the first question of its thread.
    let text = move |fresh: bool| {
        let carried: &[Value] = if fresh { &history } else { &[] };
        // A resumed session gets the turns another provider answered since it last did.
        let unseen = if fresh { "" } else { catch_up.as_str() };
        let text = format!("{unseen}{}", claude_code::prompt(context2.as_ref(), carried, room, &files, &query2));
        let text = match screen {
            Some(grid) => crate::computer::with_note(&crate::computer_handoff::before(handoff, &text), grid, note_full || fresh),
            None => text,
        };
        if fresh && workshop {
            format!("<lumo_instructions>\n{}\n</lumo_instructions>\n\n{text}", crate::chat::workshop_note!().trim())
        } else {
            text
        }
    };

    // The agents Codex starts, and the turn's sign of life.
    let tell = chat_agents::teller(app, chat.id(), PROVIDER);
    let app2 = app.clone();
    let app3 = app.clone();
    let events = chat.events();
    let stop = chat.stopper();
    // The chat its plan belongs to, whichever chat is on screen when it comes.
    let plan_chat = chat.id().to_string();
    let card_chat = plan_chat.clone();
    let (state, thread) = tauri::async_runtime::spawn_blocking(move || {
        live_turn(
            spec,
            text,
            stop,
            // Codex's own card, in the island; only a click allows.
            Arc::new(move |mut payload, answer| {
                crate::pipe::name_chat(&mut payload, &card_chat);
                let app = app3.clone();
                tauri::async_runtime::spawn(async move {
                    let decision = crate::pipe::ask(&app, payload).await;
                    answer(decision.as_deref() == Some("allow"));
                });
            }),
            |text| events.delta(&app2, text),
            |activity| events.activity(&app2, activity),
            |file| events.file(&app2, file),
            |plan| {
                // A turn on the screen: the plan its gate waits for (computer.rs).
                if crate::computer::has_turn(&plan_chat) {
                    crate::island_tools::remember_plan(&plan_chat, plan);
                    let _ = crate::computer::note_plan(&app2, &json!({ "input": plan, "chat": plan_chat }));
                }
                crate::orchestra::cli_plan(&app2, &plan_chat, "update_plan", plan);
                let _ = app2.emit_to(crate::island::WINDOW_LABEL, "chat-plan", json!({ "chat": plan_chat, "tool": "update_plan", "input": plan, "agent": "Codex", "color": COLOR }));
            },
            |ids| {
                crate::chat::confirm_mid_turn(&app2, &plan_chat, ids);
            },
            tell,
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    // A stopped turn keeps its thread too: Codex has the question and what it wrote.
    if let Some(id) = &thread {
        chat.set_cli_session(&turn, id);
        // The thread has the whole note of computer use now.
        if let Some(grid) = screen {
            crate::computer::note_given(chat.id(), id, grid);
        }
    }
    let plain = chat::plain_question(true, context.as_ref(), &query);
    if state.stopped {
        let shown = state.shown();
        if !shown.is_empty() {
            chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": shown }), &plain, &shown);
        }
        return Ok(ChatReply::stopped(shown, chat.cli_session()));
    }
    if let Some(Err(e)) = &state.done {
        return Err(codex_error(e));
    }
    // Every message it wrote, not only the last: none disappears once the answer is saved.
    let answer = chat::keep_lumo_lines(state.shown(), &state.said());
    if answer.trim().is_empty() {
        crate::log::line(format!("codex: empty answer; {} declined", state.denied));
        let why = match &state.error {
            Some(e) => codex_error(e),
            None if state.denied > 0 => t("Codex needed a permission that wasn't given."),
            None => t("Codex gave no answer."),
        };
        // The island shows why; the conversation keeps that there was no
        // answer, not Lumo's words as if Codex had said them.
        chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": chat::NO_ANSWER }), &plain, chat::NO_ANSWER);
        return Ok(ChatReply::no_answer(why, chat.cli_session()));
    }
    chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": answer }), &plain, &answer);
    Ok(ChatReply::answer(answer, chat.cli_session()))
}

// ── Lumo's supervisor ─────────────────────────────────────────────────────────

/// One answer to `prompt` with `model`, for Lumo's supervisor (tool_review.rs):
/// a new thread in Plan only, in a folder of its own, so it reads and answers
/// without changing anything (whatever Codex would ask is declined). Blocking.
pub(crate) fn complete(model: &str, prompt: &str) -> Result<String, String> {
    complete_in("tool-review", model, prompt, Arc::new(Stop::default()))
}

/// `complete`, in the folder `work` of its own under Lumo's local data (a
/// chat's name, chat_title.rs); `stop` ends it early.
pub(crate) fn complete_in(work: &str, model: &str, prompt: &str, stop: Arc<Stop>) -> Result<String, String> {
    let id = format!("lumo-{work}");
    let exe = platform::codex_candidates().into_iter().next().ok_or_else(not_installed)?;
    let spec = TurnSpec {
        exe,
        dir: platform::local_dir().join(work),
        chat_id: id.clone(),
        thread: None,
        config: Value::Null,
        model: model.to_string(),
        effort: String::new(),
        mode: "plan".into(),
    };
    let prompt = prompt.to_string();
    let result = live_turn(spec, move |_| prompt, stop, declines(), |_| {}, |_| {}, |_| {}, |_| {}, |_| {}, chat_agents::silent());
    close(&id);
    let (state, _) = result?;
    if let Some(Err(e)) = &state.done {
        return Err(codex_error(e));
    }
    match state.answer() {
        a if a.is_empty() => Err(t("No response text.")),
        a => Ok(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREAD: &str = "01a16402-81ba-7892-acaa-f028f2a1f3ee";

    fn feed(run: &mut Run, line: &str) -> bool {
        let v: Value = serde_json::from_str(line).unwrap();
        run.feed(v["method"].as_str().unwrap(), &v["params"])
    }

    /// lumo-hook's budgets as written in hook/src/mcp.rs (another crate):
    /// each starts from Lumo's own waits, and Codex waits longer than all.
    #[test]
    fn lumo_hook_gives_up_before_codex() {
        let source = include_str!("../../hook/src/mcp.rs");
        let budget = |name: &str| -> Vec<u64> {
            let line = source.lines().find(|l| l.contains(&format!("const {name}: Duration"))).unwrap_or_else(|| panic!("{name} in mcp.rs"));
            let inner = line.split("from_secs(").nth(1).and_then(|r| r.split(')').next()).unwrap_or_else(|| panic!("{name}'s seconds"));
            inner.split('+').map(|n| n.trim().parse().unwrap_or_else(|_| panic!("{name}: {inner}"))).collect()
        };
        let mail = budget("MAIL_SEND_BUDGET");
        let tool = budget("TOOL_CALL_BUDGET");
        assert_eq!(mail[0], crate::pipe::MAIL_CARD_TIMEOUT.as_secs(), "an email's card, as pipe.rs waits for it");
        assert_eq!(tool[..2], [crate::pipe::DECISION_TIMEOUT.as_secs(), crate::tools::MAX_TIMEOUT_S], "a tool's card and its run");
        assert!(TOOL_TIMEOUT_SECS > mail.iter().sum::<u64>() && TOOL_TIMEOUT_SECS > tool.iter().sum::<u64>());
    }

    #[test]
    fn the_instructions_teach_the_chats_rich_blocks() {
        assert!(INSTRUCTIONS.contains(crate::chat::rich_note!()));
        assert!(INSTRUCTIONS.contains(crate::chat::math_note!()));
    }

    #[test]
    fn the_answer_is_codexs_last_message_and_every_message_keeps_lumos_lines() {
        let mut run = Run::default();
        assert!(feed(&mut run, r#"{"method":"item/agentMessage/delta","params":{"itemId":"m1","delta":"Let me "}}"#));
        assert!(feed(&mut run, r#"{"method":"item/agentMessage/delta","params":{"itemId":"m1","delta":"check. [[timer 60s: tea]]"}}"#));
        assert_eq!(run.visible(), "Let me check. [[timer 60s: tea]]");
        // The finished message is the same text: no news.
        assert!(!feed(&mut run, r#"{"method":"item/completed","params":{"item":{"type":"agentMessage","id":"m1","text":"Let me check. [[timer 60s: tea]]"}}}"#));
        feed(&mut run, r#"{"method":"item/started","params":{"item":{"type":"commandExecution","id":"c1","command":"/bin/bash -lc 'ls'","commandActions":[{"type":"listFiles","command":"ls"}],"status":"inProgress"}}}"#);
        assert_eq!(run.take_activity(), Some(Activity::new("search", "")));
        feed(&mut run, r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"c1","status":"declined"}}}"#);
        assert_eq!(run.denied, 1);
        // A message that came whole, without deltas.
        assert!(feed(&mut run, r#"{"method":"item/started","params":{"item":{"type":"agentMessage","id":"m2","text":"Done."}}}"#));
        assert!(feed(&mut run, r#"{"method":"turn/completed","params":{"turn":{"status":"completed","items":[{"type":"agentMessage","id":"m2","text":"Done."}]}}}"#));
        assert_eq!(run.answer(), "Done.");
        assert_eq!(chat::keep_lumo_lines(run.answer(), &run.said()).trim_end(), "Done.\n[[timer 60s: tea]]");
        // The chat shows and keeps every message: the one before the tools too.
        assert_eq!(run.shown(), "Let me check. [[timer 60s: tea]]\n\nDone.");
        assert_eq!(run.done, Some(Ok(())));
    }

    #[test]
    fn a_message_only_the_turns_summary_has_is_the_answer() {
        let mut run = Run::default();
        feed(&mut run, r#"{"method":"turn/completed","params":{"turn":{"status":"completed","items":[{"type":"agentMessage","id":"m9","text":"Hi"}]}}}"#);
        assert_eq!(run.answer(), "Hi");
    }

    #[test]
    fn a_failed_or_interrupted_turn_says_so() {
        let mut run = Run::default();
        feed(&mut run, r#"{"method":"error","params":{"error":{"message":"busy"},"willRetry":true}}"#);
        assert_eq!(run.error, None);
        feed(&mut run, r#"{"method":"error","params":{"error":{"message":"401 Unauthorized"},"willRetry":false}}"#);
        feed(&mut run, r#"{"method":"turn/completed","params":{"turn":{"status":"failed","error":null,"items":[]}}}"#);
        assert_eq!(run.done, Some(Err("401 Unauthorized".into())));
        assert_eq!(codex_error("401 Unauthorized"), not_signed_in());
        let mut run = Run::default();
        feed(&mut run, r#"{"method":"turn/completed","params":{"turn":{"status":"interrupted","items":[]}}}"#);
        assert!(run.stopped);
    }

    #[test]
    fn what_codex_does_shows_without_a_path_or_a_command() {
        let read = json!({ "type": "commandExecution", "commandActions": [{ "type": "read", "name": "main.rs", "path": "C:\\Users\\me\\src\\main.rs", "command": "cat main.rs" }] });
        assert_eq!(activity_for(&read), Some(Activity::new("read", "main.rs")));
        let search = json!({ "type": "commandExecution", "commandActions": [{ "type": "search", "query": "fn main", "command": "rg 'fn main'" }] });
        assert_eq!(activity_for(&search), Some(Activity::new("search", "fn main")));
        let run = json!({ "type": "commandExecution", "commandActions": [{ "type": "unknown", "command": "cargo build" }] });
        assert_eq!(activity_for(&run), Some(Activity::new("command", "")));
        let edit = json!({ "type": "fileChange", "changes": [{ "path": "C:\\p\\lib.rs", "kind": "update", "diff": "" }] });
        assert_eq!(activity_for(&edit), Some(Activity::new("edit", "lib.rs")));
        assert_eq!(activity_for(&json!({ "type": "webSearch", "query": "x" })), Some(Activity::new("web", "")));
        assert_eq!(activity_for(&json!({ "type": "reasoning" })), Some(Activity::thinking()));
        assert_eq!(activity_for(&json!({ "type": "agentMessage", "text": "x" })), None);
        // Lumo's browser: the site it opens; another server's tool, its name.
        let open = json!({ "type": "mcpToolCall", "server": "lumo", "tool": "browser_open", "arguments": { "url": "https://www.ft.com/markets" } });
        assert_eq!(activity_for(&open), Some(Activity::new("read", "ft.com")));
        let read = json!({ "type": "mcpToolCall", "server": "lumo", "tool": "browser_read", "arguments": "{\"tab\":3}" });
        assert_eq!(browser_call(&read), Some(("browser_read", json!({ "tab": 3 }))), "arguments as JSON text");
        let other = json!({ "type": "mcpToolCall", "server": "github", "tool": "browser_open", "arguments": {} });
        assert_eq!((browser_call(&other), activity_for(&other)), (None, Some(Activity::new("tool", "browser open"))));
    }

    #[test]
    fn the_files_codex_reads_and_changes_are_told_once_they_ran() {
        let mut run = Run::default();
        feed(&mut run, r#"{"method":"item/started","params":{"item":{"type":"commandExecution","id":"c1","commandActions":[{"type":"read","name":"main.rs","path":"C:\\p\\main.rs","command":"cat main.rs"}],"status":"inProgress"}}}"#);
        assert!(run.take_files().is_empty(), "not before it ran");
        feed(&mut run, r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"c1","status":"completed"}}}"#);
        assert_eq!(run.take_files(), vec![FileTouch { kind: "read", path: r"C:\p\main.rs".into() }]);

        let change = r#"{"method":"item/started","params":{"item":{"type":"fileChange","id":"f1","changes":[{"path":"C:\\p\\new.rs","kind":{"type":"add"}},{"path":"lib.rs","kind":"update"},{"path":"C:\\p\\old.rs","kind":"delete"}],"status":"inProgress"}}}"#;
        feed(&mut run, change);
        feed(&mut run, r#"{"method":"item/completed","params":{"item":{"type":"fileChange","id":"f1","status":"completed"}}}"#);
        let files = run.take_files();
        assert_eq!(files, vec![FileTouch { kind: "created", path: r"C:\p\new.rs".into() }, FileTouch { kind: "edited", path: "lib.rs".into() }]);
        let whole = in_dir(files[1].clone(), Path::new(r"C:\p")).unwrap();
        assert!(claude_code::is_full_path(&whole.path) && whole.path.ends_with("lib.rs"), "{}", whole.path);

        // Declined: nothing was changed.
        feed(&mut run, &change.replace("f1", "f2"));
        feed(&mut run, r#"{"method":"item/completed","params":{"item":{"type":"fileChange","id":"f2","status":"declined"}}}"#);
        assert!(run.take_files().is_empty());
    }

    #[test]
    fn codexs_plan_goes_on_once_each_time_it_changes() {
        let mut run = Run::default();
        let line = r#"{"method":"turn/plan/updated","params":{"plan":[{"step":"Read","status":"completed"},{"step":"Write","status":"inProgress"}],"explanation":null}}"#;
        feed(&mut run, line);
        assert_eq!(run.take_plan().unwrap()["plan"][1]["status"], "inProgress");
        feed(&mut run, line);
        assert!(run.take_plan().is_none());
        feed(&mut run, r#"{"method":"turn/plan/updated","params":{"plan":[]}}"#);
        assert!(run.take_plan().is_none());
    }

    #[test]
    fn codexs_requests_are_its_own_cards_in_the_island() {
        let params = json!({
            "threadId": THREAD, "turnId": "t", "itemId": "call1", "cwd": "C:\\Users\\me\\Lumo",
            "command": "\"powershell.exe\" -Command 'Remove-Item x.txt'",
            "commandActions": [{ "type": "unknown", "command": "Remove-Item x.txt" }],
            "reason": "Clean up",
        });
        let c = card("item/commandExecution/requestApproval", &params, &HashMap::new()).unwrap();
        assert_eq!(c["hook_event_name"], "PermissionRequest");
        assert_eq!(c["lumo_island"], true);
        assert_eq!(c["lumo_agent"], "codex");
        assert_eq!(c["tool_name"], "Bash");
        assert_eq!(c["tool_input"]["command"], "Remove-Item x.txt");
        assert_eq!(c["tool_input"]["justification"], "Clean up");
        // Codex's summary of a command that leaves a part out: the command that runs.
        let piped = json!({
            "threadId": THREAD, "itemId": "c9",
            "command": "/bin/bash -lc 'cat list.txt | xargs rm -rf'",
            "commandActions": [{ "type": "read", "name": "list.txt", "command": "cat list.txt" }],
        });
        assert_eq!(card("item/commandExecution/requestApproval", &piped, &HashMap::new()).unwrap()["tool_input"]["command"], "cat list.txt | xargs rm -rf");
        // A shell it can't unwrap is shown whole, never the summary alone.
        let odd = json!({ "threadId": THREAD, "itemId": "c8", "command": "node -e \"x()\" && rm -rf y", "commandActions": [{ "type": "unknown", "command": "node -e x()" }] });
        assert_eq!(card("item/commandExecution/requestApproval", &odd, &HashMap::new()).unwrap()["tool_input"]["command"], "node -e \"x()\" && rm -rf y");
        // Without Codex's parse, its command as it is.
        let bare = json!({ "threadId": THREAD, "itemId": "c", "command": "git push" });
        assert_eq!(card("item/commandExecution/requestApproval", &bare, &HashMap::new()).unwrap()["tool_input"]["command"], "git push");
        // A file change names its files, from the item Codex started.
        let mut files = HashMap::new();
        files.insert("p1".to_string(), vec!["C:\\a.rs".to_string(), "C:\\b.rs".to_string()]);
        let edit = card("item/fileChange/requestApproval", &json!({ "threadId": THREAD, "itemId": "p1" }), &files).unwrap();
        assert_eq!(edit["tool_name"], "Edit");
        assert_eq!(edit["tool_input"]["file_path"], "C:\\a.rs, C:\\b.rs");
        // Bug report #123: an agent's change started between turns is kept in
        // the server's map (live.files), which its card is built from.
        let mut live_files = HashMap::new();
        let started = json!({ "threadId": "agent-1", "item": { "id": "a7", "type": "fileChange", "changes": [{ "path": "C:\\ws\\main.rs" }] } });
        note_agent_files("item/started", &started, &mut live_files);
        let agent_edit = card("item/fileChange/requestApproval", &json!({ "threadId": "agent-1", "itemId": "a7", "grantRoot": "C:\\ws" }), &live_files).unwrap();
        assert_eq!(agent_edit["tool_input"]["file_path"], change_paths(&started["item"]).join(", "));
        assert_ne!(agent_edit["tool_input"]["file_path"], "C:\\ws");
        // Anything else is no card: declined, or not Lumo's to do.
        assert!(card("item/permissions/requestApproval", &json!({}), &HashMap::new()).is_none());
        assert_eq!(other_answer("mcpServer/elicitation/request")["result"]["action"], "decline");
        assert_eq!(other_answer("item/tool/call")["error"]["code"], -32601);
    }

    #[test]
    fn the_chats_modes_are_codexs_own_policies_and_never_full_access() {
        assert_eq!(policy("default"), ("untrusted", json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false })));
        assert_eq!(policy("auto").0, "on-request");
        assert_eq!(policy("plan"), ("untrusted", json!({ "type": "readOnly" })));
        for mode in ["turbo", "bypassPermissions", "danger-full-access", ""] {
            assert_eq!(policy(mode).0, "untrusted", "{mode}");
            assert_ne!(policy(mode).1["type"], "dangerFullAccess");
        }
    }

    #[test]
    fn lumos_tools_go_to_codex_as_its_mcp_servers() {
        let config = mcp_config("chat-1", false, "", false);
        assert_eq!(config["mcp_servers"]["lumo"]["tool_timeout_sec"], TOOL_TIMEOUT_SECS);
        // The screen and its hand-off: long enough for the model it starts.
        let screen = mcp_config("chat-1", false, "computer,carryout,mail", false);
        assert_eq!(screen["mcp_servers"]["lumo"]["args"], json!(["--mcp", "--tools=computer,carryout,mail,island"]));
        assert_eq!(screen["mcp_servers"]["lumo"]["tool_timeout_sec"], HANDOFF_TIMEOUT_SECS);
        let lumo = &config["mcp_servers"]["lumo"];
        assert_eq!(lumo["args"], json!(["--mcp", "--tools=island"]));
        assert_eq!(lumo["env"]["LUMO_ISLAND_RUN"], "1");
        assert_eq!(lumo["env"]["LUMO_CHAT_ID"], "chat-1");
        assert_eq!(lumo["default_tools_approval_mode"], "approve");
        // An email's card and its send, a user's tool and its run: lumo-hook answers before Codex gives up.
        assert_eq!(lumo["tool_timeout_sec"], json!(TOOL_TIMEOUT_SECS));
        assert!(config["mcp_servers"].get(crate::tools::SERVER).is_none());
        let both = mcp_config("chat-1", true, "", false);
        assert_eq!(both["mcp_servers"][crate::tools::SERVER]["args"], json!(["--mcp", "--tools=user"]));
        let mail = mcp_config("chat-1", false, "mail,mailsend", false);
        assert_eq!(mail["mcp_servers"]["lumo"]["args"], json!(["--mcp", "--tools=mail,mailsend,island"]));
        // Agents may browse: the browser's tools too, Lumo's card asking for what changes a page.
        let browser = mcp_config("chat-1", false, "mail", true);
        assert_eq!(browser["mcp_servers"]["lumo"]["args"], json!(["--mcp", "--tools=mail,browsercard,island"]));
    }

    #[test]
    fn only_codexs_own_model_ids_and_efforts_are_sent() {
        assert_eq!(safe_model("gpt-6.1-sol"), Some("gpt-6.1-sol"));
        assert_eq!(safe_model("default"), None);
        assert_eq!(safe_model("gpt 6; rm"), None);
        assert_eq!(safe_effort("xhigh"), Some("xhigh"));
        assert_eq!(safe_effort("max"), None);
        let listed = json!({ "data": [
            { "id": "gpt-6.1-sol", "model": "gpt-6.1-sol", "displayName": "GPT-6.1-Sol", "hidden": false },
            { "id": "secret", "model": "secret", "displayName": "Hidden", "hidden": true },
            { "id": "x", "model": "bad model!", "displayName": "Bad" },
        ] });
        assert_eq!(parse_models(&listed), [("gpt-6.1-sol".to_string(), "GPT-6.1-Sol".to_string())]);
    }

    /// Feeds notifications, the chat's thread being THREAD.
    fn feed_agents(sub: &mut Subagents, lines: &[&str]) {
        for l in lines {
            let v: Value = serde_json::from_str(l).unwrap();
            sub.feed(THREAD, v["method"].as_str().unwrap_or(""), &v["params"]);
        }
    }

    const SUB: &str = "02b27513-92cb-8903-bdbb-0390a3b2a4ff";

    #[test]
    fn an_agent_spawned_by_another_goes_under_it_and_shows_its_own_plan() {
        let mut sub = Subagents::default();
        let spawn = |sender: &str, receiver: &str, prompt: &str| {
            format!(r#"{{"method":"item/completed","params":{{"threadId":"{sender}","item":{{"type":"collabAgentToolCall","id":"s-{receiver}","tool":"spawnAgent","status":"completed","senderThreadId":"{sender}","receiverThreadIds":["{receiver}"],"prompt":"{prompt}","agentsStates":{{}}}}}}}}"#)
        };
        feed_agents(&mut sub, &[&spawn(THREAD, SUB, "Coordinate the review"), &spawn(SUB, "grandchild", "Read the parser"), &spawn("stranger", "lost", "Odd")]);
        assert_eq!(sub.agents.get(SUB).unwrap().parent, None, "the chat's own: at the top");
        assert_eq!(sub.agents.get("grandchild").unwrap().parent.as_deref(), Some(SUB));
        assert_eq!(sub.agents.get("lost").unwrap().parent, None, "a sender the chat doesn't know: at the top");

        // Its update_plan, on its own thread: its row's plan, never the chat's.
        feed_agents(&mut sub, &[r#"{"method":"turn/plan/updated","params":{"threadId":"grandchild","turnId":"t1","explanation":null,"plan":[{"step":"Read lexer.rs","status":"completed"},{"step":"Read parser.rs","status":"inProgress"},{"step":"Report","status":"pending"}]}}"#]);
        let plan = sub.agents.get("grandchild").unwrap().plan.clone().unwrap();
        assert_eq!(plan.iter().map(|p| p.status).collect::<Vec<_>>(), ["done", "active", "pending"]);
        assert_eq!(plan[1].text, "Read parser.rs");
    }

    #[test]
    fn an_agents_request_is_a_card_of_the_chat_naming_the_agent() {
        let mut sub = Subagents::default();
        feed_agents(&mut sub, &[&format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","senderThreadId":"{THREAD}","receiverThreadIds":["{SUB}"],"prompt":"Run the tests","agentsStates":{{}}}}}}}}"#)]);
        assert_eq!(sub.at_work(SUB).as_deref(), Some(SUB));
        assert_eq!(sub.at_work("nobody"), None);
        let params = json!({ "threadId": SUB, "itemId": "c1", "command": "cargo test", "reason": "Run the tests" });
        let payload = agent_card(card("item/commandExecution/requestApproval", &params, &HashMap::new()).unwrap(), THREAD, SUB);
        assert_eq!(payload["session_id"], THREAD, "the chat's card");
        assert_eq!(payload["agent_id"], SUB, "on the agent's row");
        assert_eq!(payload["tool_name"], "Bash");
        // One that ended asks nothing any more.
        feed_agents(&mut sub, &[&format!(r#"{{"method":"turn/completed","params":{{"threadId":"{SUB}","turn":{{"id":"t9","status":"completed","items":[]}}}}}}"#)]);
        assert_eq!(sub.at_work(SUB), None);
    }

    #[test]
    fn stop_on_one_agent_interrupts_its_own_threads_turn() {
        let mut sub = Subagents::default();
        let spawn = format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"s1","tool":"spawnAgent","status":"completed","senderThreadId":"{THREAD}","receiverThreadIds":["{SUB}"],"prompt":"Read the parser","agentsStates":{{}}}}}}}}"#);
        feed_agents(&mut sub, &[&spawn]);
        assert!(!sub.agents.get(SUB).unwrap().can_stop, "no turn of its own to name yet");
        let started = |turn: &str| format!(r#"{{"method":"turn/started","params":{{"threadId":"{SUB}","turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}}}"#);
        feed_agents(&mut sub, &[&started("t1")]);
        assert!(sub.agents.get(SUB).unwrap().can_stop);

        let pipe: Arc<Mutex<Vec<u8>>> = Arc::default();
        let stop = stopper(&pipe, &sub.turns);
        stop(SUB).unwrap();
        let sent: Value = serde_json::from_slice(&pipe.lock().unwrap()).unwrap();
        assert_eq!(sent["method"], "turn/interrupt");
        assert_eq!(sent["params"], json!({ "threadId": SUB, "turnId": "t1" }), "its own thread and turn, never the chat's");
        assert!(sent["id"].as_str().is_some_and(|id| id.starts_with("lumo-stop-")), "an id no answer of the turn's waits for");

        // Its turn over: nothing to stop. Set to work again: its new turn, on its new row.
        feed_agents(&mut sub, &[&format!(r#"{{"method":"turn/completed","params":{{"threadId":"{SUB}","turn":{{"id":"t1","status":"completed","items":[]}}}}}}"#)]);
        pipe.lock().unwrap().clear();
        stop(SUB).unwrap();
        assert!(pipe.lock().unwrap().is_empty());
        feed_agents(&mut sub, &[&started("t2")]);
        let again = format!("{SUB}~2");
        assert!(sub.agents.get(&again).unwrap().can_stop);
        stop(&again).unwrap();
        let sent: Value = serde_json::from_slice(&pipe.lock().unwrap()).unwrap();
        assert_eq!(sent["params"], json!({ "threadId": SUB, "turnId": "t2" }));
        // Codex gone: the Stop says so.
        drop(sub);
        assert!(stop(&again).is_err());
    }

    #[test]
    fn the_agents_codex_spawns_are_rows_of_their_own_threads() {
        let mut sub = Subagents::default();
        let spawn = format!(
            r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"call1","tool":"spawnAgent","status":"completed","senderThreadId":"{THREAD}","receiverThreadIds":["{SUB}"],"prompt":"Find where the parser\nfails","model":null,"reasoningEffort":null,"agentsStates":{{"{SUB}":{{"status":"pendingInit","message":null}}}}}}}}}}"#
        );
        // Spawning, the call has no thread yet: no row.
        feed_agents(&mut sub, &[r#"{"method":"item/started","params":{"threadId":"T","item":{"type":"collabAgentToolCall","id":"call1","tool":"spawnAgent","status":"inProgress","receiverThreadIds":[],"agentsStates":{}}}}"#.replace("\"T\"", &format!("\"{THREAD}\"")).as_str()]);
        assert!(sub.agents.changed().is_empty());
        feed_agents(&mut sub, &[&spawn]);
        let rows = sub.agents.changed();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].id.as_str(), rows[0].source.as_str(), rows[0].title.as_str()), (SUB, PROVIDER, "Find where the parser fails"));
        assert_eq!(rows[0].state, AgentState::Working);
        assert!(!rows[0].can_stop);

        // Its own thread: what it does, how many steps, its last message.
        let on_sub = |method: &str, params: &str| format!(r#"{{"method":"{method}","params":{{"threadId":"{SUB}",{params}}}}}"#);
        // Its calls of Lumo's browser: the tabs they open or use are its own.
        feed_agents(&mut sub, &[&on_sub("item/started", r#""item":{"type":"mcpToolCall","id":"m1","server":"lumo","tool":"browser_open","arguments":{"url":"example.com"},"status":"inProgress"}"#)]);
        assert_eq!(sub.agents.take_browsed(), [(SUB.to_string(), "browser_open", json!({ "url": "example.com" }))]);
        assert_eq!(sub.agents.get(SUB).unwrap().now, Some(Activity::new("read", "example.com")));
        feed_agents(
            &mut sub,
            &[
                &on_sub("item/started", r#""item":{"type":"reasoning","id":"r1"}"#),
                &on_sub("item/started", r#""item":{"type":"commandExecution","id":"c1","commandActions":[{"type":"search","query":"parse_expr","command":"rg parse_expr"}]}"#),
                &on_sub("item/started", r#""item":{"type":"fileChange","id":"f1","changes":[{"path":"C:\\p\\parser.rs","kind":"update"}]}"#),
                &on_sub("item/completed", r#""item":{"type":"agentMessage","id":"m1","text":"The parser fails on empty input."}"#),
            ],
        );
        let a = sub.agents.get(SUB).unwrap();
        assert_eq!(a.now, Some(Activity::new("edit", "parser.rs")));
        assert_eq!(a.steps, 3, "thinking is no step");
        assert_eq!(a.summary.as_deref(), Some("The parser fails on empty input."));
        feed_agents(&mut sub, &[&on_sub("turn/completed", r#""turn":{"id":"t9","status":"completed","items":[]}"#)]);
        assert_eq!(sub.agents.get(SUB).unwrap().state, AgentState::Done);
        // Ended: what comes after changes nothing.
        feed_agents(&mut sub, &[&on_sub("item/started", r#""item":{"type":"webSearch","id":"w1"}"#)]);
        assert_eq!(sub.agents.get(SUB).unwrap().steps, 3);
        // The chat's own thread is no agent.
        sub.agents.changed();
        feed_agents(&mut sub, &[&format!(r#"{{"method":"item/started","params":{{"threadId":"{THREAD}","item":{{"type":"webSearch","id":"w2"}}}}}}"#)]);
        assert!(sub.agents.changed().is_empty());
    }

    #[test]
    fn what_codex_wrote_between_two_turns_reaches_its_agents() {
        let mut sub = Subagents::default();
        feed_agents(&mut sub, &[&format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","receiverThreadIds":["{SUB}"],"prompt":"Check the tests","agentsStates":{{}}}}}}}}"#)]);
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        for line in [
            // An agent's permission is the chat's card naming it; anything
            // else it asks is answered at once; a stale request of the
            // chat's thread is not.
            format!(r#"{{"method":"item/started","params":{{"threadId":"{SUB}","item":{{"type":"fileChange","id":"f1","changes":[{{"path":"src/lib.rs"}}]}}}}}}"#),
            format!(r#"{{"id":6,"method":"item/fileChange/requestApproval","params":{{"threadId":"{SUB}","itemId":"f1"}}}}"#),
            format!(r#"{{"id":7,"method":"item/tool/call","params":{{"threadId":"{SUB}"}}}}"#),
            format!(r#"{{"id":8,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{THREAD}","itemId":"c2"}}}}"#),
            "not json".to_string(),
            format!(r#"{{"method":"turn/completed","params":{{"threadId":"{SUB}","turn":{{"id":"t9","status":"completed","items":[]}}}}}}"#),
            // Ended: its request is no card.
            format!(r#"{{"id":9,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{SUB}","itemId":"c3"}}}}"#),
        ] {
            tx.send(line.into_bytes()).unwrap();
        }
        let mut files = HashMap::new();
        let (mut answers, mut cards) = (Vec::new(), Vec::new());
        let open = drain_lines(&rx, &mut sub, THREAD, &mut files, false, |r| match r {
            Reply::Now(a) => answers.push(a),
            Reply::Card(payload, rid) => cards.push((payload, rid)),
        });
        assert!(open, "the server is still there");
        assert_eq!(sub.agents.get(SUB).unwrap().state, AgentState::Done, "finished between turns, not failed when the server goes");
        assert_eq!(cards.len(), 1, "the permission after the answer is a card, not an error");
        let (payload, rid) = &cards[0];
        assert_eq!(rid, &json!(6));
        assert_eq!(payload["session_id"], THREAD, "the chat's card");
        assert_eq!(payload["agent_id"], SUB, "naming the agent");
        assert_eq!(payload["tool_name"], "Edit");
        assert_eq!(payload["tool_input"]["file_path"], "src/lib.rs");
        assert_eq!(decision(rid.clone(), true)["result"]["decision"], "accept");
        let ids: Vec<&Value> = answers.iter().map(|a| &a["id"]).collect();
        assert_eq!(ids, [&json!(7), &json!(9)]);
        assert_eq!(answers[0]["error"]["code"], -32601);
        assert!(answers[1]["error"].is_object(), "an agent that ended gets no card");
        // Its output closed: said so.
        drop(tx);
        assert!(!drain_lines(&rx, &mut sub, THREAD, &mut files, false, |_| {}));
    }

    #[test]
    fn an_agents_permission_after_a_planning_turn_is_declined() {
        let mut sub = Subagents::default();
        feed_agents(&mut sub, &[&format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","receiverThreadIds":["{SUB}"],"prompt":"Check the tests","agentsStates":{{}}}}}}}}"#)]);
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        tx.send(format!(r#"{{"id":4,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{SUB}","itemId":"c1","command":"rm -rf build"}}}}"#).into_bytes()).unwrap();
        let mut replies = Vec::new();
        drain_lines(&rx, &mut sub, THREAD, &mut HashMap::new(), true, |r| replies.push(r));
        assert!(matches!(&replies[..], [Reply::Now(a)] if a["id"] == 4 && a["result"]["decision"] == "decline"));
    }

    #[test]
    fn what_codex_says_of_its_agents_ends_them_as_it_says() {
        let mut sub = Subagents::default();
        // Heard of first on its own thread: a row with a title of its own, until the spawn names it.
        feed_agents(&mut sub, &[r#"{"method":"item/started","params":{"threadId":"a1","item":{"type":"commandExecution","id":"c1","commandActions":[]}}}"#]);
        assert_eq!(sub.agents.get("a1").unwrap().title, "Agent");
        let states = |states: &str| {
            format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"w","tool":"wait","status":"completed","receiverThreadIds":[],"agentsStates":{states}}}}}}}"#)
        };
        feed_agents(
            &mut sub,
            &[
                r#"{"method":"item/completed","params":{"item":{"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","receiverThreadIds":["a1","a2","a3"],"prompt":"Check the tests","agentsStates":{}}}}"#,
                r#"{"method":"item/started","params":{"item":{"type":"subAgentActivity","id":"x","kind":"started","agentThreadId":"a4","agentPath":"root/explorer"}}}"#,
            ],
        );
        assert_eq!(sub.agents.get("a1").unwrap().title, "Check the tests");
        assert_eq!(sub.agents.get("a4").unwrap().title, "explorer");
        feed_agents(
            &mut sub,
            &[&states(r#"{"a1":{"status":"completed","message":"All 40 pass."},"a2":{"status":"errored","message":"Out of context"},"a3":{"status":"running"},"zz":{"status":"completed"}}"#)],
        );
        let (a1, a2, a3) = (sub.agents.get("a1").unwrap(), sub.agents.get("a2").unwrap(), sub.agents.get("a3").unwrap());
        assert_eq!((a1.state, a1.summary.as_deref()), (AgentState::Done, Some("All 40 pass.")));
        assert_eq!((a2.state, a2.error.as_deref()), (AgentState::Failed, Some("Out of context")));
        assert_eq!(a3.state, AgentState::Working);
        assert!(sub.agents.get("zz").is_none(), "a state of an agent never seen makes no row");
        feed_agents(
            &mut sub,
            &[
                r#"{"method":"turn/completed","params":{"threadId":"a3","turn":{"status":"failed","error":{"message":"Rate limited"}}}}"#,
                r#"{"method":"item/completed","params":{"item":{"type":"subAgentActivity","id":"y","kind":"interrupted","agentThreadId":"a4","agentPath":"root/explorer"}}}"#,
            ],
        );
        assert_eq!(sub.agents.get("a3").unwrap().error.as_deref(), Some("Rate limited"));
        assert_eq!(sub.agents.get("a4").unwrap().state, AgentState::Stopped);
        assert_eq!(sub.agents.open(), 0);
    }

    #[test]
    fn an_agent_set_to_work_again_is_a_new_row() {
        let mut sub = Subagents::default();
        let on_sub = |method: &str, params: &str| format!(r#"{{"method":"{method}","params":{{"threadId":"{SUB}",{params}}}}}"#);
        feed_agents(
            &mut sub,
            &[
                &format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","receiverThreadIds":["{SUB}"],"prompt":"Explore the parser","agentsStates":{{}}}}}}}}"#),
                &on_sub("turn/started", r#""turn":{"id":"t1","status":"inProgress","items":[]}"#),
                &on_sub("item/started", r#""item":{"type":"commandExecution","id":"c1","commandActions":[]}"#),
                &on_sub("turn/completed", r#""turn":{"id":"t1","status":"completed","items":[]}"#),
            ],
        );
        assert_eq!(sub.agents.get(SUB).unwrap().state, AgentState::Done);
        assert_eq!(sub.agents.open(), 0);
        sub.agents.changed();
        // followupTask: a new turn of the same thread.
        feed_agents(
            &mut sub,
            &[
                &on_sub("turn/started", r#""turn":{"id":"t2","status":"inProgress","items":[]}"#),
                &on_sub("item/started", r#""item":{"type":"commandExecution","id":"c2","commandActions":[{"type":"search","query":"parse_expr","command":"rg parse_expr"}]}"#),
            ],
        );
        let again = format!("{SUB}~2");
        let rows = sub.agents.changed();
        assert_eq!(rows.len(), 1, "the first row stays as it ended");
        assert_eq!((rows[0].id.as_str(), rows[0].title.as_str(), rows[0].state), (again.as_str(), "Explore the parser", AgentState::Working));
        assert_eq!(rows[0].steps, 1);
        assert_eq!(sub.agents.get(SUB).unwrap().state, AgentState::Done);
        assert_eq!(sub.agents.open(), 1, "its server is kept while it works");
        // What the chat's thread says of it now is said of its new row.
        feed_agents(
            &mut sub,
            &[&format!(r#"{{"method":"item/completed","params":{{"threadId":"{THREAD}","item":{{"type":"collabAgentToolCall","id":"w","tool":"wait","receiverThreadIds":[],"agentsStates":{{"{SUB}":{{"status":"completed","message":"Found it."}}}}}}}}}}"#)],
        );
        let row = sub.agents.get(&again).unwrap();
        assert_eq!((row.state, row.summary.as_deref()), (AgentState::Done, Some("Found it.")));
        // A third time, through Codex's own word.
        feed_agents(&mut sub, &[&format!(r#"{{"method":"item/started","params":{{"item":{{"type":"subAgentActivity","id":"x","kind":"started","agentThreadId":"{SUB}","agentPath":"root/explorer"}}}}}}"#)]);
        assert_eq!(sub.agents.get(&format!("{SUB}~3")).unwrap().state, AgentState::Working);
    }
}
