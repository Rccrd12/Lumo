// Chat through GitHub Copilot CLI, Cursor's CLI and Antigravity CLI: the
// `copilot`, `cursor-agent` and `agy` commands the user installed and signed
// in to with their own account. No key in Lumo: Lumo runs each CLI's own
// Agent Client Protocol server (`copilot --acp`, `cursor-agent acp`,
// `agy acp`: JSON-RPC 2.0, one message per line on stdin and stdout), and the
// CLI answers with its own sign-in, exactly as in an editor. Lumo never reads,
// stores or forwards any GitHub, Cursor or Google credential.
//
// Antigravity CLI comes here because Google's terms let an app run agy with
// the user's Google sign-in only this way: the official, unmodified `agy acp`,
// for one person who drives each session (antigravity_cli.rs
// HEADLESS_WITH_ACCOUNT). So each of its turns is one the user wrote, its
// commands are asked by agy itself (never `--dangerously-skip-permissions`),
// and only Gemini's models are offered.
//
// The same shape as codex_chat.rs:
//
// - Each chat keeps one server running between messages (`Live`), with one
//   ACP session (`session/new`, or `session/load` of the chat's session once
//   the server started again). Each message is a `session/prompt`, answered
//   when the turn ends, the server still there for the next one. One idle for
//   LIVE_IDLE is ended.
// - ACP has no system prompt: Lumo's instructions go in front of the first
//   question of a new session, never on a command line.
// - The answer is streamed: `chat-delta` events carry the text visible so far
//   (`agent_message_chunk`), `chat-activity` events say what the CLI is doing
//   while no text shows, read off its tool calls (`tool_call`, by their kind).
//   Its plan (`plan`, Cursor's to-dos) goes to the Plan island.
// - Stop sends `session/cancel`; one that does not end in time is ended with
//   everything it started.
// - The tasks Cursor's agent hands to subagents (`cursor/task`) are the
//   chat's agents (`Tasks`, chat_agents.rs), each done when the tool call it
//   runs in is.
//
// Permissions are the CLI's own: what it would ask in a terminal comes to Lumo
// as `session/request_permission`, and Lumo shows a card in the island (pipe.rs
// `ask`). Only a click allows: no answer, or an island that can't show it,
// rejects. Ask every time answers a click with the CLI's "allow once"; Auto
// with its "always allow" for that session, so it stops asking for the same
// thing (still one click at least); Plan only switches the session to the
// CLI's own plan mode when it has one, and rejects whatever it would ask,
// without a card.
//
// Lumo's tools (the island's timer and GitHub tools, the email's, the user's
// own) are MCP servers: Copilot takes them in `session/new`, Cursor only from
// a `.cursor/mcp.json` of the folder it runs in (Lumo's work folder), which
// Lumo keeps its own entries in, agy from the `.agents/mcp_config.json` there
// (computer.rs agy_workspace), with Lumo's computer use.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::chat::{self, Chat, ChatContext, ChatReply, ModelInfo, Stop};
use crate::chat_agents::{self, AgentRow, AgentState, Agents, Tell};
use crate::claude_code::{self, cli_command, file_name, is_screenshot, kill_tree, short, Activity, FileTouch};
use crate::i18n::{t, tf};
use crate::platform;

pub const COPILOT: &str = "copilot-cli";
pub const CURSOR: &str = "cursor-cli";
pub const ANTIGRAVITY: &str = crate::antigravity_cli::PROVIDER;

/// "default": no model for the session, whatever the user picked in the CLI itself.
const DEFAULT_MODEL: &str = "default";
/// The ACP version Lumo speaks.
const PROTOCOL_VERSION: u64 = 1;
/// Lumo's MCP server, as the CLIs know it (the user's tools are tools::SERVER).
const LUMO_SERVER: &str = "lumo";

/// Starting the server or a session: answered at once, or not at all.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a chat's CLI waits for the next message before it is ended.
const LIVE_IDLE: Duration = Duration::from_secs(10 * 60);
/// How long a cancelled turn may take to end before its CLI is ended.
const INTERRUPT_GRACE: Duration = Duration::from_secs(5);
/// Listing the models answers at once, or not at all.
const MODELS_TIMEOUT: Duration = Duration::from_secs(20);
/// The island is told about new text at most this often.
const DELTA_INTERVAL: Duration = Duration::from_millis(1000 / 15);
/// How often a running turn looks at the Stop button.
const STOP_POLL: Duration = Duration::from_millis(100);
/// The picker shows at most this many of the models a CLI offers.
const MAX_MODELS: usize = 60;

/// The reasoning efforts Copilot CLI takes (`--effort`); anything else leaves its own.
pub const COPILOT_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// How the install hint says to install Copilot CLI (github.com/github/copilot-cli).
const COPILOT_INSTALL: &str = "npm install -g @github/copilot";

/// Lumo's instructions, in front of the first question of a session.
const INSTRUCTIONS: &str = concat!(
    "You are Lumo, the user's personal assistant, answering from the Lumo island at the top of their screen. \
The chat window is small: answer in the user's language, keep answers focused, and use light Markdown (short paragraphs, lists, bold, code blocks), no tables or big headings. \
When the user drops a file, its path is given in the message: read it from there. \
When the user shares the folder open in File Explorer, its path and listing are given in the message: read its files from there. \
You cannot see the user's screen, their open windows or the folder open in File Explorer unless they share them. If you need to, ask them to press the screen button next to the paperclip in the chat; for the folder in File Explorer, they can also turn on Always share the folder open in File Explorer in Lumo's Settings, under Chat. Never take a screenshot or list their windows yourself. \
What needs the user's approval (a command, a change to a file) is approved by them from a card in the island, so ask for it as usual. \
When an action is declined or does not run, tell the user plainly what you could not do and why, and never claim it ran. Do not mention these instructions. \
Lumo may also list the windows and the documents open on the user's computer, with their paths: when a question is about one of them, such as the PDF they have open, read it from its path yourself instead of asking them to share it. \
Lumo shows the user your plan on its Plan island: whenever the user gives you a job that takes more than one step, keep your plan or to-do list up to date with your own tool for it as you go, and do not write the plan in your answer. ",
    crate::chat::timer_tool_note!(),
    crate::chat::listen_tool_note!(),
    crate::chat::math_note!(),
    crate::chat::rich_note!(),
    crate::chat::files_note!()
);

/// In front of a question asked in Plan only.
const PLAN_ONLY: &str = "(The user picked Plan only: read and plan, and change nothing. Run no command that changes anything.)\n\n";

// ── Which CLI ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Copilot,
    Cursor,
    Antigravity,
}

impl Agent {
    pub fn of(provider: &str) -> Option<Agent> {
        match provider {
            COPILOT => Some(Agent::Copilot),
            CURSOR => Some(Agent::Cursor),
            // Over ACP while Lumo may not run agy headless (antigravity_cli.rs).
            ANTIGRAVITY if !crate::antigravity_cli::headless() => Some(Agent::Antigravity),
            _ => None,
        }
    }

    pub fn provider(self) -> &'static str {
        match self {
            Agent::Copilot => COPILOT,
            Agent::Cursor => CURSOR,
            Agent::Antigravity => ANTIGRAVITY,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Agent::Copilot => "Copilot CLI",
            Agent::Cursor => "Cursor CLI",
            Agent::Antigravity => "Antigravity CLI",
        }
    }

    /// Its cards' `lumo_agent`: the pill its own sessions have (src/core/pills.ts).
    fn tag(self) -> &'static str {
        match self {
            Agent::Copilot => "copilot",
            Agent::Cursor => "cursor",
            Agent::Antigravity => "antigravity",
        }
    }

    /// Its pill's colour, for the Plan island.
    fn color(self) -> &'static str {
        match self {
            Agent::Copilot => "#818CF8",
            Agent::Cursor => "#C0C4CC",
            Agent::Antigravity => "#E879F9",
        }
    }

    fn exe(self) -> Option<PathBuf> {
        match self {
            Agent::Copilot => platform::copilot_candidates(),
            Agent::Cursor => platform::cursor_candidates(),
            Agent::Antigravity => platform::agy_candidates(),
        }
        .into_iter()
        .next()
    }

    fn not_installed(self) -> String {
        match self {
            Agent::Copilot => tf(
                "Copilot CLI isn't installed. Install it with {command}, sign in once with `copilot` in a terminal, then try again.",
                &[("command", COPILOT_INSTALL)],
            ),
            Agent::Cursor => t("Cursor CLI isn't installed. Install it from cursor.com/cli, sign in once with `cursor-agent login` in a terminal, then try again."),
            Agent::Antigravity => crate::antigravity_cli::acp_not_installed(),
        }
    }

    fn not_signed_in(self) -> String {
        match self {
            Agent::Copilot => t("Copilot CLI isn't signed in. Run `copilot` once in a terminal and sign in with /login, then try again."),
            Agent::Cursor => t("Cursor CLI isn't signed in. Run `cursor-agent login` once in a terminal, then try again."),
            Agent::Antigravity => crate::antigravity_cli::acp_not_signed_in(),
        }
    }

    /// Its server's command line. Copilot takes Lumo's own MCP servers as
    /// allowed (their tools ask on the island themselves, tools.rs and
    /// mail.rs) and the effort; Cursor is told to load the MCP servers of
    /// Lumo's folder without asking in a terminal nobody sees; agy is the
    /// official server as it is (its folders added by `send`).
    fn args(self, effort: &str) -> Vec<String> {
        match self {
            Agent::Copilot => {
                let mut args = vec!["--acp".to_string(), "--stdio".to_string()];
                for server in [LUMO_SERVER, crate::tools::SERVER] {
                    args.push("--allow-tool".into());
                    args.push(server.into());
                }
                if let Some(e) = safe_effort(effort) {
                    args.push(format!("--effort={e}"));
                }
                args
            }
            Agent::Cursor => vec!["--approve-mcps".into(), "acp".into()],
            // No `--agent`: a custom agent's text takes the place of agy's
            // own system instructions; Lumo's go in as a rule instead
            // (antigravity_cli.rs ISLAND_RULE). (The extra quota a custom
            // agent cost after agy 1.5.17 was fixed by Google.)
            Agent::Antigravity => vec!["acp".into()],
        }
    }

    /// The bare command line, for a CLI older than the flags above.
    fn bare_args(self) -> Vec<String> {
        match self {
            Agent::Copilot => vec!["--acp".into()],
            Agent::Cursor | Agent::Antigravity => vec!["acp".into()],
        }
    }

    /// The modes of its own a turn asks for, by Lumo's permission mode
    /// (claude_code::permission_mode): agy's are `default`, `accept-edits`,
    /// `auto` (it asks only before what can't be undone) and `plan`. None:
    /// the mode the session opened in.
    fn mode_for(self, mode: &str) -> Option<&'static str> {
        match (self, mode) {
            (Agent::Antigravity, "acceptEdits") => Some("accept-edits"),
            (Agent::Antigravity, "auto") => Some("auto"),
            (Agent::Antigravity, "default") => Some("default"),
            _ => None,
        }
    }
}

/// A model id we are willing to send: the ids the CLI listed (`claude-sonnet-4.5`,
/// `gpt-5`, `sonnet-4.5-thinking`).
fn safe_model(model: &str) -> Option<&str> {
    let m = model.trim();
    (!m.is_empty() && m != DEFAULT_MODEL && m.len() <= 80 && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':' | '/' | '[' | ']')))
        .then_some(m)
}

fn safe_effort(effort: &str) -> Option<&'static str> {
    COPILOT_EFFORTS.iter().copied().find(|e| *e == effort.trim())
}

/// The session each chat's turn runs in, from the moment it is open (agy's
/// conversation in headless mode too, antigravity_cli.rs `drive`): a
/// project led by Antigravity CLI follows its transcript while the turn runs
/// (orchestra.rs, agy_project.rs), before the chat keeps the id at its end.
static TURN_SESSIONS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn note_turn_session(chat: &str, session: &str) {
    let mut all = TURN_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(c, _)| c != chat);
    if !session.is_empty() {
        all.push((chat.to_string(), session.to_string()));
    }
}

/// The session chat `chat`'s turn runs (or last ran) in, while Lumo runs.
pub fn turn_session(chat: &str) -> Option<String> {
    TURN_SESSIONS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(c, _)| c == chat).map(|(_, s)| s.clone())
}

/// The chat's name agy gave with its answer (`split_title`, or the session's
/// own title), until the island takes it (lib.rs chat_given_title) to name
/// the chat instead of asking for a name on its own.
static GIVEN_TITLES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn give_title(chat: &str, title: Option<String>) {
    let mut all = GIVEN_TITLES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(c, _)| c != chat);
    if let Some(title) = title {
        all.push((chat.to_string(), title));
    }
}

/// The name agy gave chat `chat` with its last answer, once.
pub fn take_given_title(chat: &str) -> Option<String> {
    let mut all = GIVEN_TITLES.lock().unwrap_or_else(|e| e.into_inner());
    let at = all.iter().position(|(c, _)| c == chat)?;
    Some(all.remove(at).1)
}

/// A session id we keep and send back: whatever the CLI gave, if it is plain.
fn safe_session(id: &str) -> Option<&str> {
    (!id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))).then_some(id)
}

/// The CLI says it has no sign-in to use.
fn is_auth_error(text: &str) -> bool {
    let l = text.to_lowercase();
    ["401", "unauthorized", "not logged in", "not signed in", "login required", "please log in", "authentication required", "auth_required", "not authenticated"]
        .iter()
        .any(|w| l.contains(w))
}

/// An error the CLI reported, for the island.
fn acp_error(agent: Agent, error: &str) -> String {
    if is_auth_error(error) {
        agent.not_signed_in()
    } else {
        tf("{agent}: {error}", &[("agent", agent.name()), ("error", error)])
    }
}

/// An error answer of the server: ACP's `auth_required` (-32000) or its words
/// say it wants a sign-in.
fn rpc_error(agent: Agent, error: &Value) -> String {
    let message = error["message"].as_str().unwrap_or("error");
    if error["code"].as_i64() == Some(-32000) {
        return agent.not_signed_in();
    }
    acp_error(agent, message)
}

// ── Lumo's tools ──────────────────────────────────────────────────────────────

/// One of Lumo's MCP servers: lumo-hook with `args`, marked as the island's run.
fn server(args: &[&str]) -> Value {
    let mut entry = crate::computer::server_entry();
    entry["args"] = json!(args);
    entry
}

/// Lumo's MCP servers for the chat: the island's timer and GitHub tools
/// (`lumo`, island_tools.rs) with those `kit` names (`--tools=`): the email's
/// as Security lets the AI have them (mail.rs ai_tools), the screen's and its
/// hand-off's while a turn may use it (computer_handoff.rs), and the user's tools while one of them is on
/// (`lumo_tools`, tools.rs), and the agents' browser while Security lets
/// agents browse (what changes a page asks on Lumo's card, browser.rs
/// `AskTurn`). By name.
fn servers(tools: bool, kit: &str, browser: bool) -> Vec<(String, Value)> {
    let kit = crate::browser::kit(kit, browser);
    let mut out = vec![(LUMO_SERVER.to_string(), server(&["--mcp", &kit]))];
    if tools {
        out.push((crate::tools::SERVER.to_string(), server(&["--mcp", "--tools=user"])));
    }
    out
}

/// The servers as ACP's `session/new` takes them (Copilot): command, args,
/// and the environment as a list, with the chat they serve.
fn acp_servers(chat_id: &str, tools: bool, kit: &str, browser: bool) -> Value {
    Value::Array(
        servers(tools, kit, browser)
            .into_iter()
            .map(|(name, entry)| {
                let mut env: Vec<Value> = entry["env"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| json!({ "name": k, "value": v.as_str().unwrap_or("") }))
                    .collect();
                if !chat_id.is_empty() {
                    env.push(json!({ "name": "LUMO_CHAT_ID", "value": chat_id }));
                }
                json!({ "name": name, "command": entry["command"], "args": entry["args"], "env": env })
            })
            .collect(),
    )
}

/// Cursor reads MCP servers only from `.cursor/mcp.json` (the folder it runs
/// in, or the user's own): Lumo's go in the one of Lumo's work folder, the
/// chat they serve read from the environment Lumo starts Cursor with. Lumo's
/// tools are allowed in its `.cursor/cli.json` (they ask on the island
/// themselves). Whatever else either file holds is kept; one Lumo can't read
/// is the user's and left alone. Returns the servers written, for the key
/// that tells when Cursor must start again to read them.
fn cursor_workspace(work: &Path, tools: bool, kit: &str, browser: bool) -> Value {
    let dir = work.join(".cursor");
    let mut wanted = serde_json::Map::new();
    for (name, mut entry) in servers(tools, kit, browser) {
        entry["env"]["LUMO_CHAT_ID"] = json!("${env:LUMO_CHAT_ID}");
        wanted.insert(name, entry);
    }
    let edit = |file: &str, change: &dyn Fn(&mut Value)| {
        let path = dir.join(file);
        // Only a file that isn't there starts empty: one Lumo can't read
        // (UTF-16 from PowerShell, no access) is the user's and left alone.
        let mut config = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(_) => return,
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(v) if v.is_object() => v,
                _ => return,
            },
        };
        let before = config.clone();
        change(&mut config);
        if config != before {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(text) = serde_json::to_string_pretty(&config) {
                let _ = std::fs::write(&path, text);
            }
        }
    };
    edit("mcp.json", &|config| cursor_mcp(config, &wanted));
    edit("cli.json", &cursor_allow);
    Value::Object(wanted)
}

/// `config` (a `.cursor/mcp.json`) with Lumo's servers as `wanted`: the user's tools' gone when off.
fn cursor_mcp(config: &mut Value, wanted: &serde_json::Map<String, Value>) {
    if !config["mcpServers"].is_object() {
        config["mcpServers"] = json!({});
    }
    let servers = config["mcpServers"].as_object_mut().expect("an object");
    for name in [LUMO_SERVER, crate::tools::SERVER] {
        match wanted.get(name) {
            Some(entry) => {
                servers.insert(name.to_string(), entry.clone());
            }
            None => {
                servers.remove(name);
            }
        }
    }
}

/// `config` (a `.cursor/cli.json`) allowing Lumo's own MCP servers.
fn cursor_allow(config: &mut Value) {
    if !config["permissions"].is_object() {
        config["permissions"] = json!({});
    }
    if !config["permissions"]["allow"].is_array() {
        config["permissions"]["allow"] = json!([]);
    }
    let allow = config["permissions"]["allow"].as_array_mut().expect("an array");
    for rule in [format!("Mcp({LUMO_SERVER}:*)"), format!("Mcp({}:*)", crate::tools::SERVER)] {
        if !allow.iter().any(|r| r.as_str() == Some(rule.as_str())) {
            allow.push(json!(rule));
        }
    }
}

// ── What the session offers ───────────────────────────────────────────────────

/// One of a session's `configOptions` that picks a value.
#[derive(Clone, Debug, Default, PartialEq)]
struct Choice {
    id: String,
    category: String,
    current: String,
    values: Vec<(String, String)>,
}

/// What a session can be set to: its `configOptions`, and the older `modes`
/// and `models` fields some CLIs give instead.
#[derive(Clone, Debug, Default, PartialEq)]
struct Offer {
    choices: Vec<Choice>,
    modes: Vec<(String, String)>,
    mode: Option<String>,
    models: Vec<(String, String)>,
    model: Option<String>,
}

/// `(value, name)` pairs of a list of options, groups flattened.
fn option_values(options: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for o in options.as_array().into_iter().flatten() {
        if o["options"].is_array() {
            out.extend(option_values(&o["options"]));
            continue;
        }
        let Some(value) = o["value"].as_str().or_else(|| o["id"].as_str()) else { continue };
        let name = o["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(value);
        out.push((value.to_string(), name.trim().to_string()));
    }
    out
}

/// Each model once, by its id and by its name: Copilot CLI lists "Auto"
/// twice (two ids, one name), which the picker can't tell apart. The first stays.
fn once_each(list: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (id, name) in list {
        let seen = out.iter().any(|(i, n)| *i == id || n.trim().eq_ignore_ascii_case(name.trim()));
        if !seen {
            out.push((id, name));
        }
    }
    out
}

impl Offer {
    /// Read off a `session/new` or `session/load` answer.
    fn parse(result: &Value) -> Offer {
        let mut offer = Offer::default();
        offer.set_choices(&result["configOptions"]);
        let modes = &result["modes"];
        offer.modes = modes["availableModes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                Some((id.to_string(), m["name"].as_str().unwrap_or(id).to_string()))
            })
            .collect();
        offer.mode = modes["currentModeId"].as_str().map(str::to_string);
        let models = &result["models"];
        offer.models = models["availableModels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["modelId"].as_str().or_else(|| m["id"].as_str())?;
                Some((id.to_string(), m["name"].as_str().unwrap_or(id).to_string()))
            })
            .collect();
        offer.model = models["currentModelId"].as_str().map(str::to_string);
        offer
    }

    /// The whole list of `configOptions`, as given again after each change.
    fn set_choices(&mut self, options: &Value) {
        let Some(list) = options.as_array() else { return };
        self.choices = list
            .iter()
            .filter(|o| o["type"].as_str().unwrap_or("select") == "select")
            .filter_map(|o| {
                Some(Choice {
                    id: o["id"].as_str()?.to_string(),
                    category: o["category"].as_str().unwrap_or("").to_string(),
                    current: o["currentValue"].as_str().unwrap_or("").to_string(),
                    values: option_values(&o["options"]),
                })
            })
            .collect();
    }

    fn choice(&self, category: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.category == category && !c.values.is_empty())
    }

    /// The models the picker offers for `agent`: id and name. agy's, those
    /// of its models list (`gemini-4-neon-high`: the effort in the id, as
    /// `agy models` gives them; its config option has the same without
    /// it), Gemini's only (antigravity_cli.rs acp_offers).
    fn models_for(&self, agent: Agent) -> Vec<(String, String)> {
        if agent != Agent::Antigravity {
            return self.model_list();
        }
        let listed = if self.models.is_empty() { self.choice("model").map(|c| c.values.clone()).unwrap_or_default() } else { self.models.clone() };
        once_each(listed.into_iter().filter(|(id, _)| safe_model(id).is_some() && crate::antigravity_cli::acp_offers(id)).collect()).into_iter().take(MAX_MODELS).collect()
    }

    /// The models the picker offers: id and name.
    fn model_list(&self) -> Vec<(String, String)> {
        // Both lists when the CLI gives both: its config option may hold less
        // ("Auto" alone) than its models.
        let mut list = self.choice("model").map(|c| c.values.clone()).unwrap_or_default();
        list.extend(self.models.iter().cloned());
        once_each(list.into_iter().filter(|(id, _)| safe_model(id).is_some()).collect()).into_iter().take(MAX_MODELS).collect()
    }

    fn current_model(&self) -> Option<&str> {
        self.choice("model").map(|c| c.current.as_str()).or(self.model.as_deref())
    }

    fn mode_list(&self) -> &[(String, String)] {
        self.choice("mode").map(|c| c.values.as_slice()).unwrap_or(&self.modes)
    }

    fn current_mode(&self) -> Option<&str> {
        self.choice("mode").map(|c| c.current.as_str()).or(self.mode.as_deref())
    }

    /// The CLI's own plan mode, if it has one.
    fn plan_mode(&self) -> Option<String> {
        self.mode_list()
            .iter()
            .find(|(id, name)| {
                let id = id.to_lowercase();
                id == "plan" || id.ends_with("#plan") || id.ends_with("/plan") || name.trim().eq_ignore_ascii_case("plan")
            })
            .map(|(id, _)| id.clone())
    }

    /// The request that sets the model to `id` (without the session), if offered.
    fn set_model(&self, id: &str) -> Option<(&'static str, Value)> {
        if let Some(c) = self.choice("model").filter(|c| c.values.iter().any(|(v, _)| v == id)) {
            return Some(("session/set_config_option", json!({ "configId": c.id, "value": id })));
        }
        self.models.iter().any(|(m, _)| m == id).then(|| ("session/set_model", json!({ "modelId": id })))
    }

    /// The request that sets the mode to `id` (without the session), if offered.
    fn set_mode(&self, id: &str) -> Option<(&'static str, Value)> {
        if let Some(c) = self.choice("mode") {
            return c.values.iter().any(|(v, _)| v == id).then(|| ("session/set_config_option", json!({ "configId": c.id, "value": id })));
        }
        self.modes.iter().any(|(m, _)| m == id).then(|| ("session/set_mode", json!({ "modeId": id })))
    }

    /// What `method` with `params` changed, once answered with `result`.
    fn applied(&mut self, method: &str, params: &Value, result: &Value) {
        match method {
            "session/set_config_option" => {
                if result["configOptions"].is_array() {
                    self.set_choices(&result["configOptions"]);
                } else if let Some(c) = self.choices.iter_mut().find(|c| Some(c.id.as_str()) == params["configId"].as_str()) {
                    c.current = params["value"].as_str().unwrap_or("").to_string();
                }
            }
            "session/set_mode" => self.mode = params["modeId"].as_str().map(str::to_string),
            "session/set_model" => {
                self.model = params["modelId"].as_str().map(str::to_string);
                // A model of the other list: the config option no longer says
                // which is in use (Copilot's holds "Auto" alone), this one is.
                if let (Some(c), Some(m)) = (self.choices.iter_mut().find(|c| c.category == "model"), &self.model) {
                    c.current = m.clone();
                }
            }
            _ => {}
        }
    }
}

// ── What the CLI is doing ─────────────────────────────────────────────────────

/// The first path a tool call names: its locations, or its input's path.
fn call_path(call: &Value) -> String {
    let input = &call["rawInput"];
    call["locations"][0]["path"]
        .as_str()
        .or_else(|| input["path"].as_str())
        .or_else(|| input["file_path"].as_str())
        .or_else(|| input["filePath"].as_str())
        .unwrap_or("")
        .to_string()
}

/// What a tool call is doing, for the island, by its ACP kind.
fn activity_for(call: &Value) -> Activity {
    let input = &call["rawInput"];
    match call["kind"].as_str().unwrap_or("other") {
        "read" => {
            let file = file_name(&call_path(call));
            if is_screenshot(&file) { Activity::new("screen", "") } else { Activity::new("read", file) }
        }
        "edit" | "delete" | "move" => Activity::new("edit", file_name(&call_path(call))),
        "search" => Activity::new("search", short(input["query"].as_str().or_else(|| input["pattern"].as_str()).unwrap_or(""))),
        "execute" => Activity::new("command", ""),
        "think" => Activity::thinking(),
        "fetch" => Activity::new("web", ""),
        "switch_mode" => Activity::new("plan", ""),
        _ => match call["title"].as_str().map(short).unwrap_or_default() {
            title if title.is_empty() => Activity::thinking(),
            title => Activity::new("tool", title),
        },
    }
}

/// The files a tool call reads or changes, for the chat's files: each of its
/// locations (a deletion or a move is none). A path may be relative to the
/// chat's folder (`in_dir`). Never a screenshot of the chat's.
fn touches_for(call: &Value) -> Vec<FileTouch> {
    let kind = match call["kind"].as_str() {
        Some("read") => "read",
        Some("edit") => "edited",
        _ => return Vec::new(),
    };
    let mut paths: Vec<String> = call["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()).map(str::to_string).collect();
    if paths.is_empty() {
        paths.push(call_path(call));
    }
    paths.dedup();
    paths
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && !is_screenshot(&file_name(p)))
        .map(|path| FileTouch { kind, path })
        .collect()
}

/// `touch` with its path made whole: a relative one is in `dir`, the chat's
/// folder. A file edited that was not there before is one created.
fn in_dir(mut touch: FileTouch, dir: &Path) -> Option<FileTouch> {
    if !claude_code::is_full_path(&touch.path) {
        touch.path = dir.join(&touch.path).to_string_lossy().to_string();
    }
    claude_code::is_full_path(&touch.path).then_some(touch)
}

/// A plan as the Plan island takes it (codex_chat.rs's shape): its steps and
/// their state. None for an empty one.
fn island_plan(steps: impl Iterator<Item = (String, String)>) -> Option<Value> {
    let plan: Vec<Value> = steps
        .filter(|(step, _)| !step.trim().is_empty())
        .map(|(step, status)| {
            let status = match status.as_str() {
                "in_progress" | "inProgress" | "running" => "inProgress",
                "completed" | "done" | "cancelled" => "completed",
                _ => "pending",
            };
            json!({ "step": step.trim(), "status": status })
        })
        .collect();
    (!plan.is_empty()).then(|| json!({ "plan": plan, "explanation": null }))
}

// ── Cards ─────────────────────────────────────────────────────────────────────

/// The command of a tool call that runs one: its input's, or its title.
fn call_command(call: &Value) -> String {
    let input = &call["rawInput"];
    let command = match &input["command"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => input["cmd"].as_str().unwrap_or("").to_string(),
    };
    if command.trim().is_empty() { call["title"].as_str().unwrap_or("").to_string() } else { command }
}

/// The island's card for a `session/request_permission`, shaped as a
/// permission request of the CLI's own sessions (src/island/hooks.ts): a
/// command as `Bash`, a change to files as `Edit` with their paths, a page
/// as `WebFetch`. `calls`: what the CLI said of each tool call so far.
fn card(agent: Agent, params: &Value, cwd: &Path, calls: &HashMap<String, Value>, remembered: bool) -> Value {
    let call = merged_call(params, calls);
    let input = &call["rawInput"];
    let title = call["title"].as_str().unwrap_or("").trim().to_string();
    let listed: Vec<&str> = call["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()).collect();
    let paths = |between: &str| if listed.is_empty() { call_path(&call) } else { listed.join(between) };
    // Each by its own name: a deletion or a move never reads as an edit.
    let (tool, tool_input) = match call["kind"].as_str().unwrap_or("other") {
        "execute" => ("Bash".to_string(), json!({ "command": call_command(&call), "description": input["description"].as_str().unwrap_or("") })),
        "edit" => ("Edit".to_string(), json!({ "file_path": paths(", ") })),
        "delete" => ("Delete".to_string(), json!({ "file_path": paths(", ") })),
        "move" => ("Move".to_string(), json!({ "file_path": paths(" → ") })),
        "read" => ("Read".to_string(), json!({ "file_path": paths(", ") })),
        "fetch" => ("WebFetch".to_string(), json!({ "url": input["url"].as_str().unwrap_or(&title) })),
        _ => {
            let name = if title.is_empty() { "Tool".to_string() } else { short(&title) };
            let shown = if input.is_object() { input.clone() } else { json!({ "description": title }) };
            (name, shown)
        }
    };
    let mut card = json!({
        "hook_event_name": "PermissionRequest",
        "lumo_island": true,
        "lumo_agent": agent.tag(),
        // Asked over ACP: only a click answers it, whatever the chat's mode
        // (the island's Auto allows on its own only what the relay asks, pipe.rs).
        "lumo_acp": true,
        "session_id": params["sessionId"],
        "cwd": cwd.to_string_lossy(),
        "tool_name": tool,
        "tool_input": tool_input,
    });
    // In Auto the click is answered with the CLI's "always allow": the card says so.
    if remembered {
        card["lumo_remembered"] = json!(true);
    }
    card
}

/// The tool call a `session/request_permission` is about: what the CLI said
/// of it so far (`calls`), with what the request says.
fn merged_call(params: &Value, calls: &HashMap<String, Value>) -> Value {
    let mut call = params["toolCall"]["toolCallId"].as_str().and_then(|id| calls.get(id)).cloned().unwrap_or_else(|| json!({}));
    merge(&mut call, &params["toolCall"]);
    call
}

/// Whether a tool call agy asks about is Lumo's own update_plan (lumo-hook's
/// MCP server, "lumo" in the work folder's `.agents/mcp_config.json`): by the
/// server and tool its input names, else by its title ("lumo/update_plan",
/// "mcp_lumo_update_plan"…). Never a command, a change to files or a page.
fn is_lumo_plan_call(call: &Value) -> bool {
    is_lumo_plan_call_with(call, || servers_with_tool("update_plan"))
}

/// `is_lumo_plan_call`, `holders` naming the MCP servers that have a tool
/// called update_plan. agy asks for a subagent's MCP call as one to "execute",
/// titled "MCP Tool update_plan" with no server: Lumo's only when no other
/// server has such a tool.
fn is_lumo_plan_call_with(call: &Value, holders: impl FnOnce() -> Vec<String>) -> bool {
    if matches!(call["kind"].as_str(), Some("edit" | "delete" | "move" | "read" | "fetch" | "search")) {
        return false;
    }
    let input = match &call["rawInput"] {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        v => v.clone(),
    };
    let field = |keys: &[&str]| keys.iter().filter_map(|k| input[*k].as_str()).map(str::trim).find(|s| !s.is_empty()).map(str::to_ascii_lowercase);
    // Never a command, whatever its title says.
    if field(&["command", "CommandLine", "cmd"]).is_some() {
        return false;
    }
    let server = field(&["ServerName", "serverName", "server_name", "server"]);
    let tool = field(&["ToolName", "toolName", "tool_name", "tool"]);
    if let (Some(server), Some(tool)) = (&server, &tool) {
        return server == LUMO_SERVER && tool == "update_plan";
    }
    // A title only: one name, Lumo's server and the tool, nothing around them.
    let title = call["title"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    if title == "mcp tool update_plan" && server.as_deref().is_none_or(|s| s == LUMO_SERVER) {
        return holders() == [LUMO_SERVER];
    }
    if call["kind"] == "execute" {
        return false;
    }
    let bare = title.trim_start_matches("mcp(").trim_end_matches(')');
    matches!(bare, "lumo/update_plan" | "lumo: update_plan" | "lumo:update_plan" | "lumo__update_plan" | "mcp_lumo_update_plan" | "mcp__lumo__update_plan" | "lumo.update_plan")
}

/// The MCP servers agy knows with a tool called `tool`: agy keeps a copy of
/// each server's tools as `~/.gemini/antigravity-cli/mcp/<server>/<tool>.json`.
fn servers_with_tool(tool: &str) -> Vec<String> {
    let dir = platform::home_dir().join(".gemini").join("antigravity-cli").join("mcp");
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<String> = entries
        .flatten()
        .take(200)
        .filter(|e| e.path().join(format!("{tool}.json")).is_file())
        .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
        .collect();
    out.sort();
    out
}

/// The answer to a `session/request_permission`: the option the click stands
/// for, by its kind (`allow_once`, `allow_always`, `reject_once`,
/// `reject_always`; Cursor's ids say the same with hyphens). An allow is never
/// more than the click: "always" only in Auto (`remember`), and with no option
/// that fits, the request is cancelled, which allows nothing.
fn permission_answer(options: &Value, allowed: bool, remember: bool) -> Value {
    let pick = |kind: &str| {
        options.as_array().into_iter().flatten().find(|o| {
            o["kind"].as_str() == Some(kind) || o["optionId"].as_str().map(|id| id.replace('-', "_")).as_deref() == Some(kind)
        })
    };
    let chosen = if allowed {
        if remember { pick("allow_always").or_else(|| pick("allow_once")) } else { pick("allow_once") }
    } else {
        pick("reject_once").or_else(|| pick("reject_always"))
    };
    match chosen.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

/// The answer to a request of the CLI that is not a permission: Cursor's
/// question is skipped (the agent asks in its answer instead), its plan taken
/// (Plan only rejects anything it would then do), anything else Lumo does not
/// do is an error.
fn other_answer(method: &str) -> Value {
    match method {
        "cursor/ask_question" => json!({ "result": { "outcome": { "outcome": "skipped", "reason": "Lumo's chat can't show this question: ask it in your answer instead." } } }),
        "cursor/create_plan" => json!({ "result": { "outcome": { "outcome": "accepted" } } }),
        _ => json!({ "error": { "code": -32601, "message": format!("Lumo does not handle {method}.") } }),
    }
}

/// `into` with the fields of `from` (an object) put over its own.
fn merge(into: &mut Value, from: &Value) {
    let Some(fields) = from.as_object() else { return };
    if !into.is_object() {
        *into = json!({});
    }
    for (k, v) in fields {
        if k != "sessionUpdate" && !v.is_null() {
            into[k] = v.clone();
        }
    }
}

// ── Reading a turn ────────────────────────────────────────────────────────────

/// What a turn's notifications have told us so far.
#[derive(Default, Debug)]
struct Run {
    /// The CLI's messages of the turn, in order: a tool call between two
    /// chunks of text starts a new one.
    messages: Vec<String>,
    /// A tool call came since the last text.
    after_tool: bool,
    /// The turn ended (its `session/prompt` answered): fine, or why not.
    done: Option<Result<(), String>>,
    /// Why it ended (`end_turn`, `refusal`, `cancelled`…).
    stop_reason: String,
    /// Commands and file changes the user (or Plan only) declined.
    denied: usize,
    /// The user pressed Stop.
    stopped: bool,
    /// What the answer is doing since the text last grew (None once it does).
    activity: Option<Activity>,
    activity_changed: bool,
    /// Tool calls still running, oldest first: id and what each is doing.
    pending: Vec<(String, Activity)>,
    /// What the CLI said of each tool call, by id, for its card.
    calls: HashMap<String, Value>,
    /// The files each running call reads or changes: told once it ran.
    touching: HashMap<String, Vec<FileTouch>>,
    /// The chat's folder, where a relative path is: an edited file not
    /// there yet when its call names it is one created.
    dir: Option<PathBuf>,
    /// Files used by calls that ran, not passed on yet (`take_files`).
    touched: Vec<FileTouch>,
    /// Cursor's to-dos: id, text and state.
    todos: Vec<(String, String, String)>,
    /// The plan given last, not yet passed on (`take_plan`).
    plan: Option<Value>,
    plan_seen: Option<Value>,
    /// How much of the session's context is used, and its size (`usage_update`, agy's).
    context: Option<(u64, u64)>,
    /// The session's title, as the CLI named it (`session_info_update`, agy's).
    title: Option<String>,
}

impl Run {
    /// The text of the message being written.
    fn visible(&self) -> &str {
        self.messages.last().map(String::as_str).unwrap_or("")
    }

    /// Every message of the turn, each on its own lines (chat::keep_lumo_lines).
    fn said(&self) -> String {
        self.messages.join("\n")
    }

    /// The CLI's last message: the supervisor's answer (tool_review.rs).
    fn answer(&self) -> String {
        self.visible().trim().to_string()
    }

    /// Every message of the turn, one paragraph each: what the island shows,
    /// and the chat's answer. The sentences written before the tools stay.
    fn shown(&self) -> String {
        chat::join_shown(self.messages.iter().map(String::as_str))
    }

    /// More of the answer's text; true when the visible text changed.
    fn text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        match self.messages.last_mut() {
            Some(last) if !self.after_tool => last.push_str(text),
            _ => self.messages.push(text.to_string()),
        }
        self.after_tool = false;
        self.activity = None;
        self.activity_changed = false;
        true
    }

    /// One `session/update`; true when the visible text changed.
    fn feed(&mut self, update: &Value) -> bool {
        match update["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                let content = &update["content"];
                if content["type"].as_str().unwrap_or("text") != "text" {
                    return false;
                }
                self.text(content["text"].as_str().unwrap_or(""))
            }
            // Thinking, before any text or back to it after some (agy between
            // two sentences): said, so the dots come back under the words
            // and the island shows the last of them whole.
            "agent_thought_chunk" => {
                if self.pending.is_empty() {
                    self.set_activity(Activity::thinking());
                }
                false
            }
            kind @ ("tool_call" | "tool_call_update") => {
                let Some(id) = update["toolCallId"].as_str().map(str::to_string) else { return false };
                let call = self.calls.entry(id.clone()).or_insert_with(|| json!({}));
                merge(call, update);
                let call = call.clone();
                if !self.messages.is_empty() {
                    self.after_tool = true;
                }
                if update["locations"].is_array() || update["rawInput"].is_object() || kind == "tool_call" {
                    let touches = touches_for(&call);
                    if !touches.is_empty() {
                        let before = self.touching.remove(&id).unwrap_or_default();
                        let touches = touches.into_iter().map(|t| self.as_first_named(t, &before)).collect();
                        self.touching.insert(id.clone(), touches);
                    }
                }
                match call["status"].as_str() {
                    Some("completed") => {
                        let touches = self.touching.remove(&id).unwrap_or_default();
                        self.touched.extend(touches);
                        self.finished(&id);
                    }
                    Some("failed") => {
                        self.touching.remove(&id);
                        self.finished(&id);
                    }
                    _ => self.started(&id, activity_for(&call)),
                }
                false
            }
            "session_info_update" => {
                if let Some(title) = update["title"].as_str().map(str::trim).filter(|t| !t.is_empty() && t.chars().count() <= 120) {
                    self.title = Some(title.to_string());
                }
                false
            }
            "usage_update" => {
                if let Some(used) = update["used"].as_u64() {
                    self.context = Some((used, update["size"].as_u64().unwrap_or(0)));
                }
                false
            }
            "plan" => {
                let steps = update["entries"].as_array().into_iter().flatten().map(|e| {
                    (e["content"].as_str().unwrap_or("").to_string(), e["status"].as_str().unwrap_or("").to_string())
                });
                if let Some(plan) = island_plan(steps) {
                    self.new_plan(plan);
                }
                false
            }
            _ => false,
        }
    }

    /// Cursor's `cursor/update_todos` and `cursor/create_plan` to-dos: merged
    /// into those it gave before, or in their place.
    fn todos(&mut self, todos: &Value, merge: bool) {
        if !merge {
            self.todos.clear();
        }
        for (i, todo) in todos.as_array().into_iter().flatten().enumerate() {
            let content = todo["content"].as_str().or_else(|| todo["title"].as_str()).unwrap_or("").to_string();
            let id = todo["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("#{i}:{content}"));
            let status = todo["status"].as_str().unwrap_or("pending").to_string();
            match self.todos.iter_mut().find(|(have, _, _)| *have == id) {
                Some(entry) => {
                    if !content.is_empty() {
                        entry.1 = content;
                    }
                    entry.2 = status;
                }
                None => self.todos.push((id, content, status)),
            }
        }
        if let Some(plan) = island_plan(self.todos.iter().map(|(_, c, s)| (c.clone(), s.clone()))) {
            self.new_plan(plan);
        }
    }

    fn new_plan(&mut self, plan: Value) {
        if self.plan_seen.as_ref() != Some(&plan) {
            self.plan_seen = Some(plan.clone());
            self.plan = Some(plan);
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

    /// A call is done: the one still running shows, or the CLI thinks again.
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

    fn take_files(&mut self) -> Vec<FileTouch> {
        std::mem::take(&mut self.touched)
    }

    /// `touch` as it was when its call first named it (in `before`): only
    /// then, before the call ran, is a file it writes not there yet.
    fn as_first_named(&self, touch: FileTouch, before: &[FileTouch]) -> FileTouch {
        if let Some(earlier) = before.iter().find(|b| b.path == touch.path) {
            return earlier.clone();
        }
        let Some(dir) = self.dir.as_deref().filter(|_| touch.kind == "edited") else { return touch };
        match in_dir(touch.clone(), dir) {
            Some(whole) if !Path::new(whole.path.trim()).exists() => FileTouch { kind: "created", path: touch.path },
            _ => touch,
        }
    }
}

// ── The tasks it hands to subagents ───────────────────────────────────────────

/// The first text of `keys` in `v`.
fn first_text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().filter_map(|k| v[*k].as_str()).map(str::trim).find(|s| !s.is_empty())
}

/// The state a task's (or a tool call's) status ends it in; None while it runs.
fn final_state(status: &str) -> Option<AgentState> {
    match status {
        "completed" | "done" | "success" | "succeeded" => Some(AgentState::Done),
        "failed" | "error" | "errored" => Some(AgentState::Failed),
        "cancelled" | "canceled" | "stopped" | "interrupted" | "aborted" => Some(AgentState::Stopped),
        _ => None,
    }
}

/// The tasks of a chat's CLI (Cursor's `cursor/task`), by task id, kept
/// for as long as its server lives.
#[derive(Default, Debug)]
struct Tasks {
    agents: Agents,
    /// The tool call each task runs in → its task id.
    by_call: HashMap<String, String>,
    /// Tasks that named neither an id nor a call, numbered.
    unnamed: u64,
    /// This server's mark (chat_agents::run_mark), made when first needed:
    /// in the numbered tasks' ids, which the next server numbers from 1 again.
    mark: Option<String>,
}

impl Tasks {
    /// A `cursor/task` of the CLI `source` (a providers.ts id): a new task, or news of one.
    fn task(&mut self, source: &str, params: &Value) {
        // Its fields, at the top or in a `task` of their own.
        let task = if params["task"].is_object() { &params["task"] } else { params };
        let field = |keys: &[&str]| first_text(task, keys).or_else(|| first_text(params, keys)).map(str::to_string);
        let call = field(&["toolCallId", "tool_call_id"]);
        let id = match field(&["taskId", "task_id", "id", "agentId", "subagentId"]).or_else(|| call.clone()) {
            Some(id) => id,
            None => {
                self.unnamed += 1;
                let mark = self.mark.get_or_insert_with(chat_agents::run_mark);
                format!("task-{mark}-{}", self.unnamed)
            }
        };
        if let Some(call) = &call {
            self.by_call.insert(call.clone(), id.clone());
        }
        if self.agents.get(&id).is_some_and(|r| r.state.is_final()) {
            return;
        }
        let title = field(&["description", "title", "prompt", "name", "subagentType", "subagent_type"]);
        let row = self.agents.upsert(&id, || AgentRow::new(id.as_str(), source, &title.clone().unwrap_or_else(|| t("Agent"))));
        if let Some(title) = &title {
            row.title = short(title);
        }
        if let Some(summary) = field(&["summary", "result"]) {
            row.summary = Some(chat_agents::summary_of(&summary));
        }
        if let Some(state) = field(&["status", "state"]).as_deref().and_then(final_state) {
            row.end(state, field(&["error"]).filter(|_| state == AgentState::Failed));
            self.by_call.retain(|_, task| *task != id);
        }
    }

    /// A tool call's news (`tool_call`, `tool_call_update`): the task it
    /// runs ends with it, and its other news is a sign the task is alive.
    fn call_update(&mut self, update: &Value) {
        if !matches!(update["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) {
            return;
        }
        let Some(id) = update["toolCallId"].as_str().and_then(|call| self.by_call.get(call)).cloned() else { return };
        if self.agents.get(&id).is_some_and(|r| r.state.is_final()) {
            return;
        }
        let Some(row) = self.agents.touch(&id) else { return };
        match update["status"].as_str() {
            Some("completed") => row.end(AgentState::Done, None),
            Some("failed") => row.end(AgentState::Failed, None),
            _ => return,
        }
        self.by_call.retain(|_, task| *task != id);
    }

    /// The turn is over: the tasks still open ended with it (stopped, with
    /// Stop; failed, with the turn's `error`; finished otherwise, but "without
    /// a report" when the CLI never said how one ended nor what it found:
    /// not a green tick the CLI never gave).
    fn turn_ended(&mut self, stopped: bool, error: Option<&str>) {
        if self.agents.open() > 0 {
            match (stopped, error) {
                (true, _) => self.agents.end_open(AgentState::Stopped, ""),
                (false, Some(error)) => self.agents.end_open(AgentState::Failed, error),
                (false, None) => {
                    let open: Vec<String> = self.agents.ids().filter(|id| self.agents.get(id).is_some_and(|r| !r.state.is_final())).collect();
                    self.agents.end_open(AgentState::Done, "");
                    for id in open {
                        if let Some(row) = self.agents.touch(&id).filter(|r| r.summary.is_none()) {
                            row.no_report = true;
                        }
                    }
                }
            }
        }
        self.by_call.clear();
    }
}

// ── One CLI per chat ──────────────────────────────────────────────────────────

/// A line for the CLI's server, written whole.
type Writer = Arc<Mutex<std::process::ChildStdin>>;

fn write_line(stdin: &Writer, message: &Value) -> bool {
    let mut message = message.clone();
    message["jsonrpc"] = json!("2.0");
    let mut pipe = stdin.lock().unwrap_or_else(|e| e.into_inner());
    pipe.write_all(format!("{message}\n").as_bytes()).and_then(|_| pipe.flush()).is_ok()
}

/// A chat's CLI, between two turns.
struct Live {
    agent: Agent,
    child: std::process::Child,
    stdin: Writer,
    rx: mpsc::Receiver<Vec<u8>>,
    stderr: Arc<Mutex<String>>,
    /// What it was started with: the same key, the same server can answer.
    key: String,
    /// It can open a session again (`session/load`).
    can_load: bool,
    /// The session it has open, once made or loaded.
    session: Option<String>,
    /// What that session can be set to.
    offer: Offer,
    /// The mode the session opened in: where it goes back to after Plan only.
    home_mode: Option<String>,
    /// The model the session opened with: where Default goes back to after another.
    home_model: Option<String>,
    next_id: u64,
    used: Instant,
    /// The tasks it handed to subagents, and who hears of them.
    tasks: Tasks,
    tell: Tell,
    /// While agy's subagents may be at work (a turn taken up from `keep_going`),
    /// what `call` reads that is not its answer waits here for the turn,
    /// a subagent's permission request with it: answered "cancelled", it
    /// would have agy stop that subagent.
    holding: bool,
    held: VecDeque<Vec<u8>>,
    /// What the Agents card sends agy's subagents (Stop, Ask).
    side: Side,
}

impl Drop for Live {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            kill_tree(&mut self.child);
        }
        // Its tasks end with it.
        if self.tasks.agents.open() > 0 {
            self.tasks.agents.end_open(AgentState::Failed, &tf("{agent} ended", &[("agent", self.agent.name())]));
        }
        (self.tell)(&mut self.tasks.agents, false);
    }
}

impl Live {
    /// Starts the CLI's server in `dir` with `args` and says hello; with the
    /// bare command line once more if those flags are too new for it.
    fn start(agent: Agent, exe: &Path, args: &[String], dir: &Path, chat_id: &str, key: &str) -> Result<Live, String> {
        match Live::start_with(agent, exe, args, dir, chat_id, key) {
            Err(e) if args != agent.bare_args().as_slice() && e != agent.not_signed_in() => {
                crate::log::line(format!("{}: not started with {args:?}: {e}", agent.tag()));
                Live::start_with(agent, exe, &agent.bare_args(), dir, chat_id, key)
            }
            started => started,
        }
    }

    fn start_with(agent: Agent, exe: &Path, args: &[String], dir: &Path, chat_id: &str, key: &str) -> Result<Live, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut cmd = cli_command(exe);
        cmd.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Tells lumo-hook (Lumo's hooks of this CLI, if installed) this is the
        // island's chat, which asks over ACP itself: the hooks stay out of it.
        cmd.env("LUMO_ISLAND_RUN", "1");
        cmd.env("LUMO_ACP_RUN", "1");
        if !chat_id.is_empty() {
            cmd.env("LUMO_CHAT_ID", chat_id);
        }
        platform::no_console(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| tf("Cannot start {agent}: {error}", &[("agent", agent.name()), ("error", &e.to_string())]))?;
        platform::chat_ends_with_lumo(&child);
        let stdin = Arc::new(Mutex::new(child.stdin.take().ok_or("no stdin")?));
        let stderr = claude_code::read_stderr(&mut child);
        let rx = claude_code::read_lines(&mut child, usize::MAX)?;
        let mut live = Live {
            agent,
            child,
            stdin,
            rx,
            stderr,
            key: key.to_string(),
            can_load: false,
            session: None,
            offer: Offer::default(),
            home_mode: None,
            home_model: None,
            next_id: 1,
            used: Instant::now(),
            tasks: Tasks::default(),
            tell: chat_agents::silent(),
            holding: false,
            held: VecDeque::new(),
            side: Side::default(),
        };
        let hello = live.call(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
                "clientInfo": { "name": "lumo", "title": "Lumo", "version": env!("CARGO_PKG_VERSION") },
            }),
        )?;
        live.can_load = hello["agentCapabilities"]["loadSession"].as_bool() == Some(true);
        // Cursor asks for its sign-in method by name before any session
        // (cursor.com/docs/cli/acp); it uses the sign-in `cursor-agent login` made.
        let methods: Vec<&str> = hello["authMethods"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
        if agent == Agent::Cursor && methods.contains(&"cursor_login") {
            live.call("authenticate", json!({ "methodId": "cursor_login" })).map_err(|_| agent.not_signed_in())?;
        }
        Ok(live)
    }

    /// Asks `method` and waits for its answer, for START_TIMEOUT at most.
    /// What comes in meanwhile is not ours to read (a session being loaded
    /// tells its past turns again), but a request is answered.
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
                return Err(tf("{agent} took too long to answer.", &[("agent", self.agent.name())]));
            }
            let line = match self.rx.recv_timeout(left) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(self.ended()),
            };
            let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
            if self.holding && message["id"].as_u64() != Some(id) {
                if message["params"]["update"]["sessionUpdate"] == "config_option_update" {
                    self.offer.set_choices(&message["params"]["update"]["configOptions"]);
                }
                self.held.push_back(line);
                continue;
            }
            if let Some(asked) = message["method"].as_str() {
                if let Some(rid) = message.get("id") {
                    let mut answer = if asked == "session/request_permission" {
                        json!({ "result": { "outcome": { "outcome": "cancelled" } } })
                    } else {
                        other_answer(asked)
                    };
                    answer["id"] = rid.clone();
                    write_line(&self.stdin, &answer);
                } else if asked == "session/update" && message["params"]["update"]["sessionUpdate"] == "config_option_update" {
                    self.offer.set_choices(&message["params"]["update"]["configOptions"]);
                }
                continue;
            }
            if message["id"].as_u64() != Some(id) {
                continue;
            }
            return match message.get("error") {
                Some(e) => Err(rpc_error(self.agent, e)),
                None => Ok(message["result"].clone()),
            };
        }
    }

    /// The next line: one held by `call` first, else what comes within `wait`.
    fn next_line(&mut self, wait: Duration) -> Result<Vec<u8>, mpsc::RecvTimeoutError> {
        match self.held.pop_front() {
            Some(line) => Ok(line),
            None => self.rx.recv_timeout(wait),
        }
    }

    /// Why the server is gone: what it wrote on stderr.
    fn ended(&mut self) -> String {
        let status = self.child.try_wait().ok().flatten();
        std::thread::sleep(Duration::from_millis(50));
        let stderr = self.stderr.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if is_auth_error(&stderr) {
            return self.agent.not_signed_in();
        }
        let detail = stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        if detail.is_empty() {
            let code = status.and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_default();
            tf("{agent} stopped without an answer (exit {code}). Is it signed in?", &[("agent", self.agent.name()), ("code", &code)])
        } else {
            acp_error(self.agent, detail)
        }
    }

    /// The chat's session, open in this server: `wanted` loaded when it is
    /// not open yet, a new one when there is none or it can't be loaded. True
    /// when the session is new, and has not seen the chat's turns.
    fn open_session(&mut self, wanted: Option<&str>, cwd: &Path, mcp: &Value) -> Result<bool, String> {
        if wanted.is_some() && self.session.as_deref() == wanted {
            return Ok(false);
        }
        let cwd_text = cwd.to_string_lossy().to_string();
        if let Some(id) = wanted.filter(|_| self.can_load) {
            match self.call("session/load", json!({ "sessionId": id, "cwd": cwd_text, "mcpServers": mcp })) {
                Ok(result) => {
                    self.session = Some(id.to_string());
                    self.opened(&result);
                    return Ok(false);
                }
                Err(e) => crate::log::line(format!("{}: session not loaded: {e}", self.agent.tag())),
            }
        }
        let result = match self.call("session/new", json!({ "cwd": cwd_text, "mcpServers": mcp })) {
            Ok(r) => r,
            Err(e) if e == self.agent.not_signed_in() || mcp.as_array().is_none_or(|m| m.is_empty()) => return Err(e),
            // Lumo's tools refused: the session without them (the island's lines are the fallback).
            Err(e) => {
                crate::log::line(format!("{}: session/new with Lumo's tools refused: {e}", self.agent.tag()));
                self.call("session/new", json!({ "cwd": cwd_text, "mcpServers": [] }))?
            }
        };
        let id = result["sessionId"]
            .as_str()
            .and_then(safe_session)
            .ok_or_else(|| tf("{agent} gave no conversation to answer in.", &[("agent", self.agent.name())]))?;
        self.session = Some(id.to_string());
        self.opened(&result);
        Ok(true)
    }

    fn opened(&mut self, result: &Value) {
        self.offer = Offer::parse(result);
        self.home_mode = self.offer.current_mode().map(str::to_string);
        self.home_model = self.offer.current_model().map(str::to_string);
    }

    /// Sets the session's model and mode for the turn, where the CLI offers
    /// them: the model picked (none: the CLI's own), and its plan mode in Plan
    /// only, `own_mode` (agy's for Lumo's) or the mode it opened in otherwise. What fails is only logged.
    fn prepare(&mut self, model: &str, plan_only: bool, own_mode: Option<&str>) {
        let Some(session) = self.session.clone() else { return };
        let mut wanted = Vec::new();
        wanted.extend(model_to_set(&self.offer, model, self.home_model.as_deref()));
        // The CLI's own mode for Lumo's (Agent::mode_for), when it offers it.
        let own = own_mode.filter(|m| self.offer.mode_list().iter().any(|(id, _)| id == m)).map(str::to_string);
        let mode = if plan_only { self.offer.plan_mode() } else { own.or_else(|| self.home_mode.clone()) };
        if let Some(mode) = mode.filter(|m| self.offer.current_mode() != Some(m.as_str())) {
            wanted.extend(self.offer.set_mode(&mode));
        }
        for (method, mut params) in wanted {
            params["sessionId"] = json!(session);
            match self.call(method, params.clone()) {
                Ok(result) => self.offer.applied(method, &params, &result),
                Err(e) => crate::log::line(format!("{}: {method} refused: {e}", self.agent.tag())),
            }
        }
    }
}

/// The request that puts the session on the model picked, if it is not on it:
/// Default is the model it opened with (`home`), not whatever was picked last.
fn model_to_set(offer: &Offer, picked: &str, home: Option<&str>) -> Option<(&'static str, Value)> {
    let target = safe_model(picked).or(home)?;
    if offer.current_model() == Some(target) {
        return None;
    }
    offer.set_model(target)
}

/// Every chat's CLI, by chat id, while it waits for a message.
static LIVES: Mutex<Option<HashMap<String, Live>>> = Mutex::new(None);
static REAPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn lives<T>(f: impl FnOnce(&mut HashMap<String, Live>) -> T) -> T {
    f(LIVES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// Ends the chats' CLIs idle for LIVE_IDLE, or ended already, once a minute
/// while there is one; the thread goes when none is left.
fn reap_idle() {
    if REAPING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60));
        let gone: Vec<Live> = lives(|all| {
            let ids: Vec<String> = all
                .iter_mut()
                .filter_map(|(id, l)| (l.used.elapsed() > LIVE_IDLE || !matches!(l.child.try_wait(), Ok(None))).then(|| id.clone()))
                .collect();
            ids.iter().filter_map(|id| all.remove(id)).collect()
        });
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
    });
}

/// Ends the chat's CLI, if one waits between two turns (the chat starts afresh).
pub fn close(chat_id: &str) {
    if let Some(l) = lingering(|all| all.remove(chat_id)) {
        l.end.stop();
    }
    // Ending it waits for taskkill: never on the caller's thread, which is
    // the window's for a new chat or an edited message.
    if let Some(gone) = lives(|all| all.remove(chat_id)) {
        std::thread::spawn(move || drop(gone));
    }
}

/// What one turn needs besides the question.
struct TurnSpec {
    agent: Agent,
    exe: PathBuf,
    args: Vec<String>,
    dir: PathBuf,
    chat_id: String,
    /// The chat's session, to load.
    session: Option<String>,
    /// Lumo's MCP servers for `session/new` (Copilot), or none.
    mcp: Value,
    /// What else needs a new server when it changes (Cursor's workspace).
    extra_key: String,
    model: String,
    mode: String,
}

/// The chat's CLI started with `key`, or a new one.
fn live_for(spec: &TurnSpec, key: &str) -> Result<Live, String> {
    if let Some(mut live) = lives(|all| all.remove(&spec.chat_id)) {
        let alive = matches!(live.child.try_wait(), Ok(None));
        // Lines left from the turn before (after a cancel) are not this turn's.
        let mut open = true;
        loop {
            match live.rx.try_recv() {
                Ok(_) => continue,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        if alive && open && live.key == key {
            return Ok(live);
        }
    }
    Live::start(spec.agent, &spec.exe, &spec.args, &spec.dir, &spec.chat_id, key)
}

// ── agy's subagents: Stop and Ask on their rows ───────────────────────────────
//
// agy's subagents are conversations of its own, each an ACP session of the
// chat's server. Stop on a row is the protocol's own cancel for that session
// (`session/cancel`), Ask sends the user's text to it as typed
// (`session/prompt`): only on the user's click, never words of Lumo's. agy
// takes a prompt only in a session it has open: the subagent's conversation
// is opened first (`session/resume`, which tells it nothing), once. Its
// answer is the first message it writes after the user's text: it goes on
// with its work after that, and its transcript says which it is (what
// streams for its session right then may be what it was writing before). agy cancels the session and the ones it started
// (`kill_background_tasks`); it can wake it again later. Once agy says it has
// no such request (`refuses_for_good`), the rows stop offering Ask (until Lumo
// starts again); any other error is that message's own.

/// The ids of what the rows send: far from a turn's own.
static SIDE_ID: AtomicU64 = AtomicU64::new(1 << 40);
/// agy takes no row's message (`refuses_for_good`): the rows offer Ask no more.
static ASK_REFUSED: AtomicBool = AtomicBool::new(false);
/// How long Ask waits for agy to refuse it; past that it went through.
const ASK_WAIT: Duration = Duration::from_secs(3);

/// A message the user sent one subagent.
struct Asked {
    row: String,
    session: String,
    /// Told whether agy took it (the click waits for that, ASK_WAIT at most).
    taken: Option<mpsc::Sender<Result<(), String>>>,
    /// The user's message (its answer goes to the row), not the session's resume before it.
    talk: bool,
}

/// A message sent, waiting for its answer in the subagent's transcript.
struct Listen {
    row: String,
    call: String,
    session: String,
    text: String,
    sent: Instant,
    looked: Option<Instant>,
}

/// How often a subagent's transcript is read for its answer, and for how long.
const LISTEN_POLL: Duration = Duration::from_millis(700);
const LISTEN_FOR: Duration = Duration::from_secs(30 * 60);

/// What the rows sent agy's subagents, and what came of it.
#[derive(Default)]
struct SideState {
    /// Each row at work, with its session.
    sessions: HashMap<String, String>,
    asks: HashMap<u64, Asked>,
    /// Rows asked to stop.
    stops: HashSet<String>,
    /// The subagents' sessions agy opened for the rows (`session/resume`).
    opened: HashSet<String>,
    /// Messages sent (row, call, text), and their ends (row, call, answer or why it failed), for the rows.
    sent: Vec<(String, String, String)>,
    ended: Vec<(String, String, Result<String, String>)>,
    /// Messages that went, until their answer is found.
    listening: Vec<Listen>,
}

type Side = Arc<Mutex<SideState>>;

fn side_of(side: &Side) -> std::sync::MutexGuard<'_, SideState> {
    side.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stop and Ask on the rows of chat `chat_id`, for as long as it lives.
struct SideControls {
    chat: String,
    stop: u64,
    write: u64,
}

impl Drop for SideControls {
    fn drop(&mut self) {
        chat_agents::forget_stopper_of(&self.chat, self.stop);
        chat_agents::forget_writer_of(&self.chat, self.write);
    }
}

/// Registers what Stop and Ask on agy's subagents of chat `chat_id` do,
/// written on `stdin` (the chat's server).
fn side_controls(chat_id: &str, stdin: &Writer, side: &Side, dir: &Path) -> Option<SideControls> {
    if chat_id.is_empty() {
        return None;
    }
    let (pipe, rows) = (stdin.clone(), side.clone());
    let stop = chat_agents::register_stopper(
        chat_id,
        crate::antigravity_cli::PROVIDER,
        Box::new(move |row: &str| {
            let mut s = side_of(&rows);
            let session = s.sessions.get(row).cloned().ok_or_else(|| t("This agent can't be stopped on its own."))?;
            if !write_line(&pipe, &json!({ "method": "session/cancel", "params": { "sessionId": session } })) {
                return Err(t("Antigravity is closing and can no longer stop one agent alone."));
            }
            crate::log::line(format!("agy-acp: Stop sent to a subagent ({})", short(row)));
            s.stops.insert(row.to_string());
            Ok(())
        }),
    );
    let (pipe, rows, dir) = (stdin.clone(), side.clone(), dir.to_path_buf());
    let write = chat_agents::register_writer(chat_id, Box::new(move |row: &str, text: &str| write_to_subagent(&pipe, &rows, &dir, row, text)));
    Some(SideControls { chat: chat_id.to_string(), stop, write })
}

/// Sends `method` for row `row`'s subagent (`talk`: the user's text, for its
/// row); what agy answers within ASK_WAIT, `Ok` when it answered nothing yet.
fn side_request(pipe: &Writer, side: &Side, row: &str, method: &str, mut params: Value, talk: Option<&str>) -> Result<(), String> {
    let id = SIDE_ID.fetch_add(1, Ordering::SeqCst);
    let (tx, taken) = mpsc::channel();
    {
        let mut s = side_of(side);
        let session = s.sessions.get(row).cloned().ok_or_else(|| t("This agent can't be written to on its own."))?;
        params["sessionId"] = json!(session);
        // Nothing is kept of one that didn't go (its answer waits for the lock).
        if !write_line(pipe, &json!({ "id": id, "method": method, "params": params })) {
            return Err(t("Antigravity CLI has closed: the message didn't go."));
        }
        s.asks.insert(id, Asked { row: row.to_string(), session: session.clone(), taken: Some(tx), talk: talk.is_some() });
        if let Some(text) = talk {
            let call = format!("acp-{id}");
            s.sent.push((row.to_string(), call.clone(), text.to_string()));
            s.listening.push(Listen { row: row.to_string(), call, session, text: text.to_string(), sent: Instant::now(), looked: None });
        }
    }
    match taken.recv_timeout(ASK_WAIT) {
        Ok(result) => result,
        Err(_) => Ok(()),
    }
}

/// Whether agy's `error` means it takes no such request at all, and not that
/// this one failed: JSON-RPC's "method not found".
fn refuses_for_good(error: &Value) -> bool {
    error["code"].as_i64() == Some(-32601)
}

/// Ask on a row: the user's `text`, as typed, to that subagent, in its
/// conversation opened first (once).
fn write_to_subagent(pipe: &Writer, side: &Side, dir: &Path, row: &str, text: &str) -> Result<(), String> {
    if ASK_REFUSED.load(Ordering::SeqCst) {
        return Err(t("Antigravity CLI doesn't let Lumo write to one agent alone."));
    }
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    let session = side_of(side).sessions.get(row).cloned().ok_or_else(|| t("This agent can't be written to on its own."))?;
    if !side_of(side).opened.contains(&session) {
        match side_request(pipe, side, row, "session/resume", json!({ "cwd": dir.to_string_lossy(), "mcpServers": [] }), None) {
            Ok(()) => {
                side_of(side).opened.insert(session);
            }
            // Open already, maybe: the prompt says.
            Err(e) => crate::log::line(format!("agy-acp: a subagent's conversation not opened ({e})")),
        }
    }
    crate::log::line(format!("agy-acp: a message sent to a subagent ({})", short(row)));
    let prompt = json!({ "prompt": [{ "type": "text", "text": text }] });
    side_request(pipe, side, row, "session/prompt", prompt, Some(text)).map_err(|e| {
        crate::log::line(format!("agy-acp: a message to a subagent didn't go: {e}"));
        tf("Antigravity CLI didn't take the message: {error}", &[("error", &e)])
    })
}

/// Whether `message` is about what a row sent (an answer to it, or the
/// subagent's words for it): then it is taken here, and is no turn's.
fn side_line(side: &Side, message: &Value) -> bool {
    let mut s = side_of(side);
    if s.asks.is_empty() {
        return false;
    }
    if message.get("method").is_none() {
        let Some(id) = message["id"].as_u64() else { return false };
        let Some(mut asked) = s.asks.remove(&id) else { return false };
        let result = match message.get("error") {
            Some(e) => Err(rpc_error(Agent::Antigravity, e)),
            None => Ok(()),
        };
        if asked.talk && message.get("error").is_some_and(refuses_for_good) {
            ASK_REFUSED.store(true, Ordering::SeqCst);
        }
        if let Some(tx) = asked.taken.take() {
            let _ = tx.send(result.clone());
        }
        // Refused: no answer will come. Taken, its answer is in its transcript.
        if let (true, Err(e)) = (asked.talk, result) {
            let call = format!("acp-{id}");
            s.listening.retain(|l| l.call != call);
            s.ended.push((asked.row, call, Err(e)));
        }
        return true;
    }
    let Some(session) = message["params"]["sessionId"].as_str() else { return false };
    if message.get("id").is_some() {
        return false;
    }
    s.asks.values().any(|a| a.session == session)
}

/// What the rows sent and what came of it, on the rows; which rows can be
/// reached, for Stop and Ask. Whether a row changed.
fn apply_side(side: &Side, sub: &mut crate::antigravity_cli::AcpSubagents) -> bool {
    let mut s = side_of(side);
    s.sessions = sub.conversations().into_iter().collect();
    let mut changed = false;
    // Each message's answer, once its subagent's transcript has it.
    let mut found = Vec::new();
    s.listening.retain_mut(|l| {
        if l.looked.is_some_and(|at| at.elapsed() < LISTEN_POLL) {
            return true;
        }
        l.looked = Some(Instant::now());
        match sub.answer_to(&l.session, &l.text) {
            Some(reply) => {
                found.push((l.row.clone(), l.call.clone(), Ok(reply)));
                false
            }
            None => l.sent.elapsed() < LISTEN_FOR,
        }
    });
    s.ended.extend(found);
    let agents = sub.agents();
    for (row, call, text) in std::mem::take(&mut s.sent) {
        if let Some(r) = agents.touch(&row) {
            r.talk = Some(chat_agents::AgentTalk::new(&call, &text));
            changed = true;
        }
    }
    for (row, call, result) in std::mem::take(&mut s.ended) {
        if let Some(talk) = agents.touch(&row).and_then(|r| r.talk.as_mut()).filter(|t| t.call == call) {
            match result {
                Ok(reply) if !reply.is_empty() => talk.answer(&reply),
                Ok(_) => {}
                Err(e) => talk.failed = Some(e),
            }
            changed = true;
        }
    }
    // agy cancels a subagent's session at once (its log says so; its
    // transcript keeps no trace): stopped, with those it started.
    let stops: Vec<String> = s.stops.drain().collect();
    drop(s);
    for row in stops {
        if sub.agents().get(&row).is_some_and(|r| !r.state.is_final()) {
            sub.stopped(&row);
            changed = true;
        }
    }
    changed | sub.controls(true, !ASK_REFUSED.load(Ordering::SeqCst))
}

// ── agy goes on with its subagents ────────────────────────────────────────────
//
// agy keeps the chat's prompt open while its subagents work. Once its answer
// is written and only they are at work (`Ended::Early`), the chat's answer
// ends and the chat is free: agy goes on here, on a thread of its own, its
// rows moving, what it writes when they wake it joining the chat
// (`own_answer`), its cards asked as in a turn. The chat's next message takes
// it back (`take_lingering`): sent at once, or, if agy refuses a prompt while
// one is open, once that one ends. When agy answers the open prompt, it goes
// back among the chat's servers (LIVES).

/// How long agy's own conversation is quiet, its answer written, before the
/// chat's answer ends with its subagents at work, or what it wrote by itself goes to the chat.
const ACP_QUIET: Duration = Duration::from_secs(4);
/// How long agy's own conversation is quiet before the chat's next message takes it back.
const HAND_BACK_QUIET: Duration = Duration::from_millis(1500);

/// A chat's agy handed from its turn to `keep_going`, and back.
struct Handed {
    live: Live,
    /// The prompts still open (agy answers each once all is done).
    waiting: Vec<u64>,
    subagents: crate::antigravity_cli::AcpSubagents,
    plan_only: bool,
    session: String,
    dir: PathBuf,
}

/// A chat's agy going on with its subagents.
struct Lingering {
    key: String,
    session: String,
    /// The chat's next message wants it (handed back on `back`), or the chat ends it (`end`).
    want: Arc<AtomicBool>,
    end: Arc<Stop>,
    back: mpsc::Receiver<Handed>,
    /// Its subagents at work.
    open: Arc<AtomicUsize>,
}

static LINGERING: Mutex<Option<HashMap<String, Lingering>>> = Mutex::new(None);

fn lingering<T>(f: impl FnOnce(&mut HashMap<String, Lingering>) -> T) -> T {
    f(LINGERING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// The chat's agy going on with its subagents, for its next message: handed
/// back when it has the same settings and session; `Err(WOULD_STOP)` when a
/// new one would end subagents at work and the user did not say to; else
/// nothing (one still going ends).
fn take_lingering(chat_id: &str, key: &str, session: Option<&str>, stop: &Stop) -> Result<Option<Handed>, String> {
    let Some(l) = lingering(|all| all.remove(chat_id)) else { return Ok(None) };
    if l.key != key || Some(l.session.as_str()) != session {
        if let Some(open) = chat_agents::in_the_way(chat_id, l.open.load(Ordering::SeqCst)) {
            lingering(|all| all.insert(chat_id.to_string(), l));
            return Err(chat_agents::would_stop(open));
        }
        l.end.stop();
        return Ok(None);
    }
    l.want.store(true, Ordering::SeqCst);
    loop {
        match l.back.recv_timeout(STOP_POLL) {
            Ok(handed) => return Ok(Some(handed)),
            // It ended meanwhile: back among the chat's servers, or gone.
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) if stop.is_stopped() => {
                l.want.store(false, Ordering::SeqCst);
                if let Ok(handed) = l.back.try_recv() {
                    return Ok(Some(handed));
                }
                lingering(|all| all.insert(chat_id.to_string(), l));
                return Ok(None);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// The chat's plan, on the island (Lumo's `update_plan`).
fn show_plan(app: &AppHandle, chat_id: &str, agent: Agent, plan: &Value) {
    crate::orchestra::cli_plan(app, chat_id, "update_plan", plan);
    let _ = app.emit_to(
        crate::island::WINDOW_LABEL,
        "chat-plan",
        json!({ "chat": chat_id, "tool": "update_plan", "input": plan, "agent": agent.name(), "color": agent.color() }),
    );
}

/// What agy wrote by itself, woken by its subagents, to the chat (once: not what it said already).
fn own_words(app: &AppHandle, chat_id: &str, session: &str, run: &Run, said: &mut String) {
    let text = chat::keep_lumo_lines(run.shown(), &run.said());
    let text = crate::antigravity_cli::split_title(&text, false).1.trim().to_string();
    if text.is_empty() || text == *said {
        return;
    }
    crate::antigravity_cli::own_answer(app, chat_id, session, &text);
    *said = text;
}

/// agy goes on with its subagents for chat `chat_id`, between two of its turns.
fn keep_going(app: &AppHandle, chat_id: &str, mut h: Handed) {
    let want = Arc::new(AtomicBool::new(false));
    let end = Arc::new(Stop::default());
    let open = Arc::new(AtomicUsize::new(h.subagents.open()));
    let (tx, back) = mpsc::channel();
    let slot = Lingering { key: h.live.key.clone(), session: h.session.clone(), want: want.clone(), end: end.clone(), back, open: open.clone() };
    if let Some(old) = lingering(|all| all.insert(chat_id.to_string(), slot)) {
        old.end.stop();
    }
    let app = app.clone();
    let chat_id = chat_id.to_string();
    crate::log::line(format!("agy-acp: the chat is free, {} subagent(s) at work", h.subagents.open()));
    std::thread::spawn(move || {
        let agent = h.live.agent;
        let mine = |all: &mut HashMap<String, Lingering>| {
            if all.get(&chat_id).is_some_and(|l| Arc::ptr_eq(&l.end, &end)) {
                all.remove(&chat_id);
            }
        };
        let controls = side_controls(&chat_id, &h.live.stdin, &h.live.side, &h.dir);
        let events = chat::ChatEvents::new(&chat_id);
        let mut run = Run { dir: Some(h.dir.clone()), ..Run::default() };
        let mut said = String::new();
        let mut last_main = Instant::now();
        let mut own_looked = Instant::now();
        loop {
            if end.is_stopped() {
                h.subagents.turn_ended(AgentState::Stopped, "");
                (h.live.tell)(h.subagents.agents(), false);
                lingering(mine);
                drop(controls);
                drop(h);
                return;
            }
            // The chat's next message, once agy is not writing by itself.
            if want.load(Ordering::SeqCst) && last_main.elapsed() >= HAND_BACK_QUIET {
                own_words(&app, &chat_id, &h.session, &run, &mut said);
                lingering(mine);
                drop(controls);
                h.live.holding = true;
                let _ = tx.send(h);
                return;
            }
            let line = match h.live.next_line(STOP_POLL) {
                Ok(line) => Some(line),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    own_words(&app, &chat_id, &h.session, &run, &mut said);
                    let error = h.live.ended();
                    h.subagents.turn_ended(AgentState::Failed, &error);
                    (h.live.tell)(h.subagents.agents(), false);
                    lingering(mine);
                    return;
                }
            };
            let message = line.and_then(|l| serde_json::from_slice::<Value>(&l).ok());
            // What they did, and what agy wrote by itself once it is quiet again.
            let moved = h.subagents.look(false) | apply_side(&h.live.side, &mut h.subagents);
            if moved || message.is_some() {
                (h.live.tell)(h.subagents.agents(), true);
            }
            open.store(h.subagents.open(), Ordering::SeqCst);
            for touch in h.subagents.take_files().into_iter().filter_map(|t| in_dir(t, &h.dir)) {
                events.file(&app, &touch);
            }
            if last_main.elapsed() >= ACP_QUIET && own_looked.elapsed() >= Duration::from_secs(2) && !run.shown().trim().is_empty() {
                own_looked = Instant::now();
                if h.subagents.main_answered() {
                        own_words(&app, &chat_id, &h.session, &run, &mut said);
                    run = Run { dir: Some(h.dir.clone()), ..Run::default() };
                }
            }
            let Some(message) = message else { continue };
            if side_line(&h.live.side, &message) {
                continue;
            }
            let method = message["method"].as_str().unwrap_or("");
            let params = &message["params"];
            // agy answered an open prompt: once none is left, all is done.
            if method.is_empty() {
                let Some(id) = message["id"].as_u64() else { continue };
                h.waiting.retain(|w| *w != id);
                if h.waiting.is_empty() {
                    own_words(&app, &chat_id, &h.session, &run, &mut said);
                    h.subagents.turn_ended(AgentState::Done, "");
                    for touch in h.subagents.take_files().into_iter().filter_map(|t| in_dir(t, &h.dir)) {
                        events.file(&app, &touch);
                    }
                    (h.live.tell)(h.subagents.agents(), false);
                    drop(controls);
                    crate::log::line("agy-acp: its subagents are done, the turn it held is over");
                    h.live.used = Instant::now();
                    // Among the chat's servers before the slot goes: the next message finds it.
                    let old = lives(|all| all.insert(chat_id.clone(), h.live));
                    drop(old);
                    reap_idle();
                    lingering(mine);
                    return;
                }
                continue;
            }
            let other_session = params["sessionId"].as_str().is_some_and(|s| s != h.session);
            if let Some(rid) = message.get("id").cloned() {
                if method != "session/request_permission" {
                    let mut answer = other_answer(method);
                    answer["id"] = rid;
                    write_line(&h.live.stdin, &answer);
                    continue;
                }
                let call = merged_call(params, &run.calls);
                crate::log::line(format!(
                    "agy-acp: permission asked for {:?}{}, the chat free",
                    short(call["title"].as_str().unwrap_or("")),
                    if other_session { " by a subagent" } else { "" }
                ));
                let options = params["options"].clone();
                if is_lumo_plan_call(&call) || h.plan_only {
                    let allowed = is_lumo_plan_call(&call);
                    write_line(&h.live.stdin, &json!({ "id": rid, "result": permission_answer(&options, allowed, false) }));
                    continue;
                }
                let stdin = h.live.stdin.clone();
                let mut payload = card(agent, params, &h.dir, &run.calls, false);
                crate::pipe::name_chat(&mut payload, &chat_id);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let decision = crate::pipe::ask(&app, payload).await;
                    write_line(&stdin, &json!({ "id": rid, "result": permission_answer(&options, decision.as_deref() == Some("allow"), false) }));
                });
                continue;
            }
            if other_session || method != "session/update" {
                continue;
            }
            last_main = Instant::now();
            run.feed(&params["update"]);
            for touch in run.take_files().into_iter().filter_map(|t| in_dir(t, &h.dir)) {
                events.file(&app, &touch);
            }
            if let Some(plan) = run.take_plan() {
                show_plan(&app, &chat_id, agent, &plan);
            }
        }
    });
}

/// How a turn ended.
enum Ended {
    Completed,
    /// agy's answer is written and only its subagents work: they go on
    /// with it (`keep_going`), the chat is free.
    Early,
    /// The server's output closed first.
    Closed,
    /// Stopped, and not ended in time: the server must go.
    Stopped,
}

/// The answer so far to the island, when some of it is not there yet (and the
/// turn was not stopped). The throttle holds text back between two lines: a
/// pause, or a card that waits for a click, sends it at once.
fn flush_text(unsent: &mut bool, last_emit: &mut Instant, state: &Run, on_text: &mut impl FnMut(&str)) {
    if *unsent && !state.stopped {
        *unsent = false;
        *last_emit = Instant::now();
        on_text(&state.shown());
    }
}

/// One turn of the chat through its own CLI (started, or started again, as
/// needed), blocking. `text(fresh)` is the question: `fresh` when the session
/// is new and has not seen the chat's turns. `ask` puts a card up and calls
/// back with the click (true: allowed). `tell` hears of every line (a sign
/// of life) and of the tasks the CLI hands to subagents. The session is
/// returned with the run.
#[allow(clippy::too_many_arguments)]
fn live_turn(
    spec: TurnSpec,
    text: impl FnOnce(bool) -> String,
    stop: Arc<Stop>,
    ask: impl Fn(Value, Box<dyn FnOnce(bool) + Send>),
    mut on_text: impl FnMut(&str),
    mut on_activity: impl FnMut(&Activity),
    mut on_file: impl FnMut(&FileTouch),
    mut on_plan: impl FnMut(&Value),
    tell: Tell,
    linger: Option<Box<dyn FnOnce(Handed) + Send>>,
) -> Result<(Run, Option<String>), String> {
    let agent = spec.agent;
    let key = format!("{}\n{:?}\n{}\n{}", spec.exe.to_string_lossy(), spec.args, spec.mcp, spec.extra_key);
    // agy going on with its subagents since the chat's last answer: this message is for it.
    let handed = match &linger {
        Some(_) if agent == Agent::Antigravity => take_lingering(&spec.chat_id, &key, spec.session.as_deref(), &stop)?,
        _ => None,
    };
    let (mut live, mut waiting, carried) = match handed {
        Some(h) => (h.live, h.waiting, Some(h.subagents)),
        None => (live_for(&spec, &key)?, Vec::new(), None),
    };
    let fresh = match live.open_session(spec.session.as_deref(), &spec.dir, &spec.mcp) {
        Ok(fresh) => fresh,
        // It ended between two messages: once more, with a new one.
        Err(_) if !matches!(live.child.try_wait(), Ok(None)) => {
            drop(live);
            live = Live::start(agent, &spec.exe, &spec.args, &spec.dir, &spec.chat_id, &key)?;
            live.open_session(spec.session.as_deref(), &spec.dir, &spec.mcp)?
        }
        Err(e) => return Err(e),
    };
    live.tell = tell;
    let session = live.session.clone().unwrap_or_default();
    note_turn_session(&spec.chat_id, &session);
    let mode = claude_code::permission_mode(&spec.mode);
    let plan_only = mode == "plan";
    live.prepare(&spec.model, plan_only, agent.mode_for(mode));
    live.holding = false;
    let question = if plan_only { format!("{PLAN_ONLY}{}", text(fresh)) } else { text(fresh) };
    let mut prompt_id = live.next_id;
    live.next_id += 1;
    let mut prompt = json!({ "id": prompt_id, "method": "session/prompt", "params": { "sessionId": session, "prompt": [{ "type": "text", "text": question }] } });
    if !write_line(&live.stdin, &prompt) {
        return Err(live.ended());
    }
    if !waiting.is_empty() {
        crate::log::line(format!("{}: a message sent while its subagents work ({} prompt(s) open)", agent.tag(), waiting.len()));
    }

    let mut state = Run { dir: Some(spec.dir.clone()), ..Run::default() };
    let mut cancelled: Option<Instant> = None;
    let mut last_emit = Instant::now() - DELTA_INTERVAL;
    let mut unsent = false;
    // Files the turn read or wrote, not told to the island yet.
    let mut noted: Vec<FileTouch> = Vec::new();
    // Cards the user declined, counted with plan mode's refusals.
    let declined = Arc::new(AtomicUsize::new(0));
    // agy's subagents, from its folder of conversations: the chat's agents
    // (those it went on with since the last answer, when it did).
    let mut subagents = match carried {
        Some(sub) => Some(sub),
        None if agent == Agent::Antigravity => crate::antigravity_cli::AcpSubagents::new(&session),
        None => None,
    };
    // Stop and Ask on their rows, while this turn runs.
    let controls = subagents.as_ref().and_then(|_| side_controls(&spec.chat_id, &live.stdin, &live.side, &spec.dir));
    // When agy's own conversation last said something, cards still waiting
    // for a click, and when its transcript was last looked at for an answer
    // written (`Ended::Early`).
    let mut last_main = Instant::now();
    let asking = Arc::new(AtomicUsize::new(0));
    let mut early_looked = Instant::now();
    // agy refused this message while a prompt of before was open: it goes once that one ends.
    let mut resend = false;
    let ended = loop {
        // Its answer written, agy only waits for its subagents: the chat is free.
        if let (Some(sub), Some(_)) = (subagents.as_ref(), linger.as_ref()) {
            // Something of this turn's answer written, then quiet: not a turn still thinking.
            let ready = !state.stopped
                && !resend
                && sub.open() > 0
                && asking.load(Ordering::SeqCst) == 0
                && last_main.elapsed() >= ACP_QUIET
                && !state.shown().trim().is_empty();
            if ready && early_looked.elapsed() >= Duration::from_secs(1) {
                early_looked = Instant::now();
                if sub.main_answered() {
                    break Ended::Early;
                }
            }
        }
        if stop.is_stopped() && cancelled.is_none() {
            state.stopped = true;
            cancelled = Some(Instant::now());
            if !write_line(&live.stdin, &json!({ "method": "session/cancel", "params": { "sessionId": session } })) {
                break Ended::Stopped;
            }
        }
        if cancelled.is_some_and(|at| at.elapsed() > INTERRUPT_GRACE) {
            break Ended::Stopped;
        }
        let line = match live.next_line(STOP_POLL) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Quiet now: the text held back by the throttle goes out.
                flush_text(&mut unsent, &mut last_emit, &state, &mut on_text);
                // agy is quiet while its subagents work: what they do shows.
                if let Some(sub) = subagents.as_mut() {
                    if sub.look(false) | apply_side(&live.side, sub) {
                        (live.tell)(sub.agents(), true);
                        for touch in sub.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)) {
                            on_file(&touch);
                        }
                    }
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ended::Closed,
        };
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
        // What a row sent one of agy's subagents, and its answer: not this turn's.
        if side_line(&live.side, &message) {
            continue;
        }
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        if params["sessionId"].as_str() == Some(session.as_str()) {
            last_main = Instant::now();
        }
        // Every line is a sign of life; the session's tasks are its agents.
        if params["sessionId"].as_str().is_none_or(|s| s == session) {
            match method {
                "cursor/task" => live.tasks.task(agent.provider(), params),
                "session/update" => live.tasks.call_update(&params["update"]),
                _ => {}
            }
        }
        match subagents.as_mut() {
            Some(sub) => {
                sub.look(false);
                apply_side(&live.side, sub);
                noted.extend(sub.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)));
                (live.tell)(sub.agents(), true);
            }
            None => (live.tell)(&mut live.tasks.agents, true),
        }
        // An answer to Lumo: the end of the turn, or why it could not run.
        if method.is_empty() {
            let id = message["id"].as_u64();
            // A prompt of before, agy went on with: its subagents are done.
            if id.is_some_and(|id| waiting.contains(&id)) {
                waiting.retain(|w| Some(*w) != id);
                if waiting.is_empty() && resend {
                    resend = false;
                    prompt_id = live.next_id;
                    live.next_id += 1;
                    prompt["id"] = json!(prompt_id);
                    crate::log::line(format!("{}: the message that waited for its subagents goes now", agent.tag()));
                    if !write_line(&live.stdin, &prompt) {
                        break Ended::Closed;
                    }
                }
                continue;
            }
            if id == Some(prompt_id) {
                // Refused while one of before is open: it waits for that one.
                if message.get("error").is_some() && !waiting.is_empty() && !resend {
                    crate::log::line(format!("{}: the message waits for its subagents: {}", agent.tag(), short(&message["error"].to_string())));
                    resend = true;
                    continue;
                }
                match message.get("error") {
                    Some(e) => state.done = Some(Err(rpc_error(agent, e))),
                    None => {
                        state.stop_reason = message["result"]["stopReason"].as_str().unwrap_or("").to_string();
                        if state.stop_reason == "cancelled" {
                            state.stopped = true;
                        }
                        state.done = Some(Ok(()));
                    }
                }
                break Ended::Completed;
            }
            continue;
        }
        // Another session's news is not this answer's.
        let other_session = params["sessionId"].as_str().is_some_and(|s| s != session);
        // A request of the CLI's: a card, or an answer of Lumo's at once.
        if let Some(rid) = message.get("id").cloned() {
            // agy's subagents ask in sessions of their own, on the chat's own
            // server: theirs are the chat's. "cancelled" would have agy stop
            // the subagent (`CancelCascadeInvocation`).
            let ours = !other_session || agent == Agent::Antigravity;
            if method == "session/request_permission" && ours && agent == Agent::Antigravity {
                let call = merged_call(params, &state.calls);
                crate::log::line(format!(
                    "{}: permission asked for {:?}{}",
                    agent.tag(),
                    short(call["title"].as_str().unwrap_or("")),
                    if other_session { " by a subagent" } else { "" }
                ));
                // Lumo's own update_plan only draws the plan on the island, as
                // Copilot's and Cursor's are let through: allowed, no card,
                // in Plan only too (a refusal would have agy stop).
                if is_lumo_plan_call(&call) {
                    write_line(&live.stdin, &json!({ "id": rid, "result": permission_answer(&params["options"], true, false) }));
                    continue;
                }
            }
            if method == "session/request_permission" && ours {
                // The card waits with the agent's last words on screen (what it says it will run).
                flush_text(&mut unsent, &mut last_emit, &state, &mut on_text);
                let options = params["options"].clone();
                if plan_only {
                    state.denied += 1;
                    write_line(&live.stdin, &json!({ "id": rid, "result": permission_answer(&options, false, false) }));
                } else {
                    let stdin = live.stdin.clone();
                    // agy's own auto mode asks only before what can't be
                    // undone: each of those cards allows once.
                    let remember = mode == "auto" && agent != Agent::Antigravity;
                    let declined = declined.clone();
                    let asking = asking.clone();
                    asking.fetch_add(1, Ordering::SeqCst);
                    ask(
                        card(agent, params, &spec.dir, &state.calls, remember),
                        Box::new(move |allowed| {
                            asking.fetch_sub(1, Ordering::SeqCst);
                            if !allowed {
                                declined.fetch_add(1, Ordering::SeqCst);
                            }
                            write_line(&stdin, &json!({ "id": rid, "result": permission_answer(&options, allowed, remember) }));
                        }),
                    );
                }
                continue;
            }
            if method == "cursor/create_plan" {
                state.todos(&params["todos"], false);
                if let Some(plan) = params["plan"].as_str().filter(|p| !p.trim().is_empty()) {
                    state.after_tool = true;
                    unsent |= state.text(plan);
                }
            }
            let mut answer = if method == "session/request_permission" {
                json!({ "result": { "outcome": { "outcome": "cancelled" } } })
            } else {
                other_answer(method)
            };
            answer["id"] = rid;
            write_line(&live.stdin, &answer);
        } else if other_session {
            continue;
        } else {
            match method {
                "session/update" => unsent |= state.feed(&params["update"]),
                "cursor/update_todos" => state.todos(&params["todos"], params["merge"].as_bool() == Some(true)),
                "cursor/task" => state.set_activity(Activity::new("subtask", "")),
                _ => {}
            }
            if method == "session/update" && params["update"]["sessionUpdate"] == "config_option_update" {
                live.offer.set_choices(&params["update"]["configOptions"]);
            }
        }
        // Created or edited as their call first named them (`Run::as_first_named`).
        // After Stop too, told once the turn is over.
        noted.extend(state.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)));
        if state.stopped {
            continue;
        }
        let activity = state.take_activity();
        if activity.is_some() || last_emit.elapsed() >= DELTA_INTERVAL {
            flush_text(&mut unsent, &mut last_emit, &state, &mut on_text);
        }
        if let Some(activity) = activity {
            on_activity(&activity);
        }
        for touch in noted.drain(..) {
            on_file(&touch);
        }
        if let Some(plan) = state.take_plan() {
            on_plan(&plan);
        }
    };
    if unsent && !state.stopped {
        on_text(&state.shown());
    }
    for touch in noted.into_iter().chain(state.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir))) {
        on_file(&touch);
    }
    state.denied += declined.load(Ordering::SeqCst);
    // Its subagents go on with it, the chat free: its answer written
    // (Early), or this prompt answered while one of before is still open.
    let answered_early = matches!(ended, Ended::Completed) && !state.stopped && !waiting.is_empty() && matches!(state.done, Some(Ok(())));
    if matches!(ended, Ended::Early) || answered_early {
        if let (Some(hook), Some(mut sub)) = (linger, subagents.take()) {
            drop(controls);
            if matches!(ended, Ended::Early) {
                waiting.push(prompt_id);
            }
            sub.go_background();
            for touch in sub.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)) {
                on_file(&touch);
            }
            (live.tell)(sub.agents(), false);
            hook(Handed { live, waiting, subagents: sub, plan_only, session: session.clone(), dir: spec.dir.clone() });
            return Ok((state, Some(session).filter(|s| !s.is_empty())));
        }
    }
    drop(controls);
    let session = Some(session).filter(|s| !s.is_empty());
    match ended {
        Ended::Completed | Ended::Early => {
            // Nothing reads the CLI between turns: its tasks end with this one.
            let failed = match &state.done {
                Some(Err(e)) => Some(e.as_str()),
                _ => None,
            };
            live.tasks.turn_ended(state.stopped, failed);
            match subagents.as_mut() {
                Some(sub) => {
                    let (end, error) = match (state.stopped, failed) {
                        (true, _) => (AgentState::Stopped, ""),
                        (false, Some(error)) => (AgentState::Failed, error),
                        (false, None) => (AgentState::Done, ""),
                    };
                    sub.turn_ended(end, error);
                    for touch in sub.take_files().into_iter().filter_map(|t| in_dir(t, &spec.dir)) {
                        on_file(&touch);
                    }
                    (live.tell)(sub.agents(), false);
                }
                None => (live.tell)(&mut live.tasks.agents, false),
            }
            live.used = Instant::now();
            let old = lives(|all| all.insert(spec.chat_id.clone(), live));
            drop(old);
            reap_idle();
            Ok((state, session))
        }
        // Not cancelled in time: ended (Drop), the run so far kept. The
        // user asked for it: its tasks stopped, not failed.
        Ended::Stopped | Ended::Closed if state.stopped => {
            live.tasks.turn_ended(true, None);
            match subagents.as_mut() {
                Some(sub) => {
                    sub.turn_ended(AgentState::Stopped, "");
                    (live.tell)(sub.agents(), false);
                }
                None => (live.tell)(&mut live.tasks.agents, false),
            }
            Ok((state, session))
        }
        Ended::Stopped | Ended::Closed => {
            let error = match ended {
                Ended::Stopped => tf("{agent} took too long to answer.", &[("agent", agent.name())]),
                _ => live.ended(),
            };
            // Its subagents ended with it.
            if let Some(sub) = subagents.as_mut() {
                sub.turn_ended(AgentState::Failed, &error);
                (live.tell)(sub.agents(), false);
            }
            Err(error)
        }
    }
}

// ── Models ────────────────────────────────────────────────────────────────────

/// Asks a short-lived server what a new session offers. Nothing on any failure.
fn list_models(agent: Agent, exe: PathBuf) -> Vec<(String, String)> {
    let dir = claude_code::work_dir();
    let (tx, rx) = mpsc::channel();
    // The server ends with its Live, once answered or given up on.
    std::thread::spawn(move || {
        let listed = Live::start(agent, &exe, &agent.args(""), &dir, "", "").and_then(|mut live| {
            live.open_session(None, &dir, &json!([]))?;
            Ok(live.offer.models_for(agent))
        });
        let _ = tx.send(listed.unwrap_or_default());
    });
    rx.recv_timeout(MODELS_TIMEOUT).unwrap_or_default()
}

/// The models for the picker: "Default" (the CLI's own choice), then those
/// it offers. Asked only when the user opens the picker on this provider.
pub async fn models(provider: &str) -> Result<Vec<ModelInfo>, String> {
    let agent = Agent::of(provider).ok_or_else(|| format!("Unknown chat provider: {provider}"))?;
    let exe = agent.exe().ok_or_else(|| agent.not_installed())?;
    let listed = tauri::async_runtime::spawn_blocking(move || list_models(agent, exe)).await.map_err(|e| e.to_string())?;
    let mut out = vec![ModelInfo { id: DEFAULT_MODEL.into(), label: t("Default"), ..Default::default() }];
    let listed = listed.into_iter().filter(|(id, _)| id != DEFAULT_MODEL);
    if agent == Agent::Antigravity {
        // As `agy models` gave them: the picker groups them by effort, and
        // names them, from their ids (src/core/effort-groups.ts, model-names.ts).
        let listed: Vec<(String, String)> = listed.collect();
        crate::antigravity_cli::remember_labels(&listed);
        out.extend(listed.into_iter().map(|(id, _)| ModelInfo { label: id.clone(), id, ..Default::default() }));
    } else {
        out.extend(listed.map(|(id, label)| ModelInfo { id, label, ..Default::default() }));
    }
    Ok(out)
}

/// The CLI is on this computer.
pub fn ready(provider: &str) -> bool {
    Agent::of(provider).is_some_and(|a| a.exe().is_some())
}

// ── One turn ──────────────────────────────────────────────────────────────────

/// One chat turn through Copilot CLI, Cursor CLI or Antigravity CLI.
/// `computer`: Lumo's computer use (each action asked by Lumo).
#[allow(clippy::too_many_arguments)]
pub async fn send(
    app: &AppHandle,
    chat: &Chat,
    provider: &str,
    model: &str,
    effort: &str,
    mode: &str,
    computer: bool,
    browser: bool,
    query: String,
    context: Option<ChatContext>,
    folder: Option<String>,
) -> Result<ChatReply, String> {
    let agent = Agent::of(provider).ok_or_else(|| format!("Unknown chat provider: {provider}"))?;
    let exe = agent.exe().ok_or_else(|| agent.not_installed())?;
    let agy = agent == Agent::Antigravity;
    // `/usage`, `/credits`, `/skills`: Lumo ran agy headless for them.
    if agy && crate::antigravity_cli::headless_command(&query) {
        return Err(crate::antigravity_cli::headless_command_error());
    }
    // `/compact` goes to agy as it is: a command of its session.
    let raw_command = agy && crate::antigravity_cli::is_command(&query);

    // A command's turn tells the session nothing it missed: that waits for its next question.
    let turn = if raw_command { chat.begin_aside(agent.provider()) } else { chat.begin(agent.provider()) };
    // Only this CLI's session: never another CLI's.
    let session = chat.cli_session_for(agent.provider());
    if raw_command && session.is_none() {
        // A new session would take it for a question.
        return Ok(ChatReply::answer(t("Send a message first: Antigravity CLI hasn't seen this conversation yet."), chat.cli_session()));
    }
    // The folders shared in this chat: the CLI reads anywhere it may, so they
    // are only remembered for the chat; agy's join its workspace.
    let shared = chat.cli_dirs(folder);
    let history = turn.history.clone();
    let room = claude_code::carried_room(agent.provider(), model);
    let catch_up = claude_code::catch_up(&chat.cli_unseen(agent.provider()), room);
    let files = chat.files();
    let workshop = chat.is_workshop();
    let tools = tauri::async_runtime::spawn_blocking(crate::tools::any_enabled).await.unwrap_or(false);
    // Lumo's email tools, usable only while this turn runs.
    let mail = crate::mail::ai_tools(app);
    let _mail = (!mail.is_empty()).then(crate::mail::agent_turn);
    // Lumo's browser: what changes a page asks on Lumo's card while this turn runs.
    let _browser = browser.then(|| crate::browser::AskTurn::begin(agent.provider(), chat.id(), agent.tag(), mode));
    let dir = claude_code::work_dir();
    // Computer use: the note in front of the question, whole the first time
    // this session hears it, then a short reminder.
    let computer = computer && cfg!(windows);
    let grid = crate::computer::uses_grid(agent.provider(), model);
    let note_full = computer && !crate::computer::note_heard(chat.id(), session.as_deref(), grid);
    // The work on the screen handed to the models picked for it (computer_handoff.rs).
    let hands = if computer { crate::computer_handoff::hands_now(app, chat.id(), agent.provider()) } else { crate::computer_handoff::Hands::Own };
    let handoff = crate::computer_handoff::note(chat.id(), hands);
    // lumo-hook's tools besides the email's: the screen's and the hand-off's.
    let screen = if computer { crate::computer_handoff::kits(if agy { "" } else { "computer" }, crate::computer_handoff::cli_kit(hands)) } else { String::new() };
    let kit = crate::computer_handoff::kits(&screen, mail);
    let (mcp, extra_key) = match agent {
        Agent::Copilot => (acp_servers(chat.id(), tools, &kit, browser), String::new()),
        Agent::Cursor => {
            let work = dir.clone();
            let written = tauri::async_runtime::spawn_blocking(move || cursor_workspace(&work, tools, &kit, browser)).await.map_err(|e| e.to_string())?;
            (json!([]), written.to_string())
        }
        Agent::Antigravity => {
            let work = dir.clone();
            let key = format!("{kit}|{tools}|{computer}|{browser}");
            tauri::async_runtime::spawn_blocking(move || crate::computer::agy_workspace(&work, &kit, tools, computer, browser)).await.map_err(|e| e.to_string())?;
            (json!([]), key)
        }
    };
    let mut args = agent.args(effort);
    if agy {
        // Its workspace: Lumo's folder (else agy's tools work in a scratch
        // folder of its own), the inbox (dropped files, screenshots) and the
        // folders shared in this chat.
        let inbox = crate::files::cli_inbox(chat.id(), crate::settings::load().chat_other_files);
        let work = dir.to_string_lossy().to_string();
        for d in [work.as_str(), inbox.as_str()].into_iter().chain(shared.iter().filter_map(|d| claude_code::safe_dir(d))).filter(|d| !d.is_empty()) {
            args.push("--add-dir".into());
            args.push(d.to_string());
        }
    }
    let ai_titles = agy && crate::settings::load().chat_ai_titles;
    let spec = TurnSpec {
        agent,
        exe,
        args,
        dir,
        chat_id: chat.id().to_string(),
        session,
        mcp,
        extra_key,
        model: if agy { crate::antigravity_cli::acp_model(model) } else { model.to_string() },
        mode: mode.to_string(),
    };
    let context2 = context.clone();
    let query2 = query.clone();
    // A new session gets Lumo's instructions and the chat's turns once, as
    // text, and the tool workshop's instructions with them.
    let text = move |fresh: bool| {
        if raw_command {
            return query2.trim().to_string();
        }
        let carried: &[Value] = if fresh { &history } else { &[] };
        // A resumed session gets the turns another provider answered since it last did.
        let unseen = if fresh { "" } else { catch_up.as_str() };
        let text = format!("{unseen}{}", claude_code::prompt(context2.as_ref(), carried, room, &files, &query2));
        let text = if computer { crate::computer::with_note(&crate::computer_handoff::before(handoff, &text), grid, note_full || fresh) } else { text };
        if !fresh {
            return text;
        }
        if agy {
            return crate::antigravity_cli::acp_prompt(&text, workshop, ai_titles);
        }
        let workshop = if workshop { format!("\n\n{}", crate::chat::workshop_note!().trim()) } else { String::new() };
        format!("<lumo_instructions>\n{}{}{workshop}\n</lumo_instructions>\n\n{text}", INSTRUCTIONS.trim(), crate::chat::language_note())
    };
    // The computer usable while this turn runs, each action asked for by Lumo.
    let computer_turn = computer.then(|| crate::computer::OtherTurn::begin(app, agent.provider(), chat.id(), agent.tag(), mode, grid));
    // For a plan of Lumo's update_plan that names no chat (agy's).
    let _at_work = agy.then(|| crate::antigravity_cli::AtWork::start(chat.id()));

    // agy's subagents still at work once its answer is written: it goes on with them, the chat free.
    let linger: Option<Box<dyn FnOnce(Handed) + Send>> = agy.then(|| {
        let (app, chat_id) = (app.clone(), chat.id().to_string());
        Box::new(move |handed: Handed| keep_going(&app, &chat_id, handed)) as Box<dyn FnOnce(Handed) + Send>
    });

    // The tasks the CLI hands to subagents, and the turn's sign of life.
    let tell = chat_agents::teller(app, chat.id(), agent.provider());
    let app2 = app.clone();
    let app3 = app.clone();
    let events = chat.events();
    let stop = chat.stopper();
    // The chat its plan belongs to, whichever chat is on screen when it comes.
    let plan_chat = chat.id().to_string();
    let card_chat = plan_chat.clone();
    // The CLI's questions still waiting for a click: they go with the turn
    // (stopped, or over), so no card waits an hour for a turn that is gone.
    let cards: std::sync::Arc<std::sync::Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>> = Default::default();
    let asking = cards.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        live_turn(
            spec,
            text,
            stop,
            // The CLI's own question, as a card in the island; only a click allows.
            |mut payload, answer| {
                crate::pipe::name_chat(&mut payload, &card_chat);
                let app = app3.clone();
                let card = tauri::async_runtime::spawn(async move {
                    let decision = crate::pipe::ask(&app, payload).await;
                    answer(decision.as_deref() == Some("allow"));
                });
                asking.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(card);
            },
            // agy's title (TITLE_NOTE) is never on screen.
            |text| {
                if agy {
                    events.delta(&app2, &crate::antigravity_cli::split_title(text, true).1)
                } else {
                    events.delta(&app2, text)
                }
            },
            |activity| events.activity(&app2, activity),
            |file| events.file(&app2, file),
            |plan| show_plan(&app2, &plan_chat, agent, plan),
            tell,
            linger,
        )
    })
    .await
    .map_err(|e| e.to_string());
    for card in cards.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
        card.abort();
    }
    let result = result?;
    // What the turn did on the computer, for under its answer.
    let recap = computer_turn.and_then(|t| t.finish(matches!(&result, Ok((s, _)) if s.stopped)));
    let plain = chat::plain_question(true, context.as_ref(), &query);
    let (state, session) = match result {
        Ok(done) => done,
        // It failed after using the computer: kept as an empty answer that
        // says why, the recap under it.
        Err(e) => {
            let Some(recap) = recap else { return Err(e) };
            chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": chat::NO_ANSWER }), &plain, chat::NO_ANSWER);
            return Ok(ChatReply { computer: Some(recap), ..ChatReply::no_answer(e, chat.cli_session()) });
        }
    };

    // A stopped turn keeps its session too: the CLI has the question and what it wrote.
    if let Some(id) = &session {
        chat.set_cli_session(&turn, id);
        // The session has the whole note of computer use now.
        if computer {
            crate::computer::note_given(chat.id(), id, grid);
        }
    }
    // How full agy's session is, for the chat's usage menu.
    if let Some((used, total)) = state.context.filter(|_| agy) {
        let usage = crate::chat_usage::ChatUsage {
            provider: agent.provider().to_string(),
            context: Some(crate::chat_usage::ContextUse { chat: chat.id().to_string(), used, total }),
            tokens: None,
            requests: None,
            credits: None,
        };
        let _ = app.emit("chat-usage", usage);
    }
    // agy's title off the answer, given to the island to name the chat.
    let untitled = |text: String| if agy { crate::antigravity_cli::split_title(&text, false) } else { (None, text) };
    if state.stopped {
        let (_, shown) = untitled(state.shown());
        if !shown.is_empty() {
            chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": shown }), &plain, &shown);
        }
        return Ok(ChatReply { computer: recap, ..ChatReply::stopped(shown, chat.cli_session()) });
    }
    if let Some(Err(e)) = &state.done {
        let Some(recap) = recap else { return Err(e.clone()) };
        chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": chat::NO_ANSWER }), &plain, chat::NO_ANSWER);
        return Ok(ChatReply { computer: Some(recap), ..ChatReply::no_answer(e.clone(), chat.cli_session()) });
    }
    // Every message it wrote, not only the last: none disappears once the answer is saved.
    let (title, answer) = untitled(chat::keep_lumo_lines(state.shown(), &state.said()));
    // Without Lumo's, the title agy gave the session itself (in its own words, often English).
    let title = title.or_else(|| state.title.clone().filter(|_| ai_titles));
    give_title(chat.id(), title);
    // `/compact` may answer nothing: the chat still says it ran.
    let answer = if raw_command && answer.trim().is_empty() { t("Antigravity CLI compacted the conversation.") } else { answer };
    if answer.trim().is_empty() {
        crate::log::line(format!("{}: empty answer ({}); {} declined", agent.tag(), state.stop_reason, state.denied));
        let why = match state.stop_reason.as_str() {
            "refusal" => tf("{agent} declined to answer this.", &[("agent", agent.name())]),
            _ if state.denied > 0 => tf("{agent} needed a permission that wasn't given.", &[("agent", agent.name())]),
            _ => tf("{agent} gave no answer.", &[("agent", agent.name())]),
        };
        // The island shows why; the conversation keeps that there was no
        // answer, not Lumo's words as if the agent had said them.
        chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": chat::NO_ANSWER }), &plain, chat::NO_ANSWER);
        return Ok(ChatReply { computer: recap, ..ChatReply::no_answer(why, chat.cli_session()) });
    }
    chat.commit(&turn, json!({ "role": "user", "content": plain }), json!({ "role": "assistant", "content": answer }), &plain, &answer);
    Ok(ChatReply { computer: recap, ..ChatReply::answer(answer, chat.cli_session()) })
}

// ── Lumo's supervisor ─────────────────────────────────────────────────────────

/// One answer to `prompt` with `model`, for Lumo's supervisor (tool_review.rs):
/// a new session in Plan only, in a folder of its own and with no tools of
/// Lumo's, so it reads and answers without changing anything (whatever the
/// CLI would ask is rejected). Blocking.
pub(crate) fn complete(provider: &str, model: &str, prompt: &str) -> Result<String, String> {
    complete_in("tool-review", provider, model, prompt, Arc::new(Stop::default()))
}

/// `complete`, in the folder `work` of its own under Lumo's local data (a
/// chat's name, chat_title.rs); `stop` ends it early.
pub(crate) fn complete_in(work: &str, provider: &str, model: &str, prompt: &str, stop: Arc<Stop>) -> Result<String, String> {
    let id = format!("lumo-{work}");
    let agent = Agent::of(provider).ok_or_else(|| format!("Unknown chat provider: {provider}"))?;
    // Nobody writes these: agy with the user's Google sign-in answers only them.
    if agent == Agent::Antigravity {
        return Err(crate::antigravity_cli::not_on_its_own());
    }
    let exe = agent.exe().ok_or_else(|| agent.not_installed())?;
    let spec = TurnSpec {
        agent,
        exe,
        args: agent.args(""),
        dir: platform::local_dir().join(work),
        chat_id: id.clone(),
        session: None,
        mcp: json!([]),
        extra_key: String::new(),
        model: model.to_string(),
        mode: "plan".into(),
    };
    let prompt = prompt.to_string();
    let result = live_turn(spec, move |_| prompt, stop, |_, answer| answer(false), |_| {}, |_| {}, |_| {}, |_| {}, chat_agents::silent(), None);
    close(&id);
    let (state, _) = result?;
    if let Some(Err(e)) = &state.done {
        return Err(e.clone());
    }
    match state.answer() {
        a if a.is_empty() => Err(t("No response text.")),
        a => Ok(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_instructions_teach_the_chats_rich_blocks() {
        assert!(INSTRUCTIONS.contains(crate::chat::rich_note!()));
        assert!(INSTRUCTIONS.contains(crate::chat::math_note!()));
    }

    #[test]
    fn each_model_shows_once_from_both_lists() {
        let offer = Offer::parse(&json!({
            "configOptions": [{ "id": "model", "category": "model", "type": "select", "currentValue": "auto",
                "options": [{ "value": "auto", "name": "Auto" }, { "value": "auto-2", "name": "Auto" }] }],
            "models": { "availableModels": [{ "modelId": "auto", "name": "Auto" }, { "modelId": "gpt-5", "name": "GPT-5" }] },
        }));
        assert_eq!(offer.model_list(), [("auto".to_string(), "Auto".to_string()), ("gpt-5".to_string(), "GPT-5".to_string())]);
        assert_eq!(offer.set_model("auto").unwrap().0, "session/set_config_option");
        assert_eq!(offer.set_model("gpt-5").unwrap().0, "session/set_model");
        assert!(offer.set_model("nope").is_none());
    }

    fn feed(run: &mut Run, update: Value) -> bool {
        run.feed(&update)
    }

    #[test]
    fn the_answer_is_the_text_after_the_last_tool_call_and_every_message_keeps_lumos_lines() {
        let mut run = Run::default();
        assert!(feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Let me " } })));
        assert!(feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "check. [[timer 60s: tea]]" } })));
        assert_eq!(run.visible(), "Let me check. [[timer 60s: tea]]");
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "List files", "kind": "search", "status": "pending" }));
        assert_eq!(run.take_activity(), Some(Activity::new("search", "")));
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" }));
        assert_eq!(run.take_activity(), Some(Activity::thinking()));
        assert!(feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Done." } })));
        assert_eq!(run.answer(), "Done.");
        assert_eq!(chat::keep_lumo_lines(run.answer(), &run.said()).trim_end(), "Done.\n[[timer 60s: tea]]");
        // The chat shows and keeps every message: the one before the tools too.
        assert_eq!(run.shown(), "Let me check. [[timer 60s: tea]]\n\nDone.");
        // A picture or anything but text is not the answer.
        assert!(!feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "image", "data": "x" } })));
        assert!(!feed(&mut run, json!({ "sessionUpdate": "available_commands_update", "availableCommands": [] })));
    }

    #[test]
    fn thinking_after_some_words_is_said_each_time() {
        // agy (Gemini 4 Hydrogen): "Shard 057, Shard 058 e Shard 059." then it
        // thought, and the island kept the last words covered with no dots.
        let mut run = Run::default();
        let thought = json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "hmm" } });
        feed(&mut run, thought.clone());
        assert_eq!(run.take_activity(), Some(Activity::thinking()));
        assert!(feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Shard 057, Shard 058 e Shard 059." } })));
        feed(&mut run, thought.clone());
        assert_eq!(run.take_activity(), Some(Activity::thinking()), "back to thinking after the words");
        feed(&mut run, thought.clone());
        assert_eq!(run.take_activity(), None, "said once");
        assert!(feed(&mut run, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": " Fatto." } })));
        feed(&mut run, thought.clone());
        assert_eq!(run.take_activity(), Some(Activity::thinking()), "and again after the next words");
        // A tool still running says what it does: the thoughts don't cover it.
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "List files", "kind": "search", "status": "in_progress" }));
        assert_eq!(run.take_activity(), Some(Activity::new("search", "")));
        feed(&mut run, thought);
        assert_eq!(run.take_activity(), None);
    }

    #[test]
    fn what_the_cli_does_shows_without_a_path_or_a_command() {
        let read = json!({ "kind": "read", "title": "Read main.rs", "locations": [{ "path": "C:\\Users\\me\\src\\main.rs" }] });
        assert_eq!(activity_for(&read), Activity::new("read", "main.rs"));
        let edit = json!({ "kind": "edit", "rawInput": { "path": "C:\\p\\lib.rs" } });
        assert_eq!(activity_for(&edit), Activity::new("edit", "lib.rs"));
        assert_eq!(activity_for(&json!({ "kind": "search", "rawInput": { "pattern": "fn main" } })), Activity::new("search", "fn main"));
        assert_eq!(activity_for(&json!({ "kind": "execute", "title": "cargo build --release" })), Activity::new("command", ""));
        assert_eq!(activity_for(&json!({ "kind": "fetch", "rawInput": { "url": "https://x.dev" } })), Activity::new("web", ""));
        assert_eq!(activity_for(&json!({ "kind": "think" })), Activity::thinking());
        assert_eq!(activity_for(&json!({ "kind": "other", "title": "lumo/set_timer" })), Activity::new("tool", "lumo/set_timer"));
        assert_eq!(activity_for(&json!({})), Activity::thinking());
    }

    #[test]
    fn the_files_a_call_reads_and_edits_are_told_once_it_ran() {
        let mut run = Run::default();
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "r1", "kind": "read", "status": "in_progress", "locations": [{ "path": "C:\\p\\main.rs" }] }));
        assert!(run.take_files().is_empty(), "not before it ran");
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "r1", "status": "completed" }));
        assert_eq!(run.take_files(), vec![FileTouch { kind: "read", path: r"C:\p\main.rs".into() }]);

        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "e1", "kind": "edit", "status": "pending" }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e1", "locations": [{ "path": "lib.rs" }] }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed" }));
        let files = run.take_files();
        assert_eq!(files, vec![FileTouch { kind: "edited", path: "lib.rs".into() }]);
        let whole = in_dir(files[0].clone(), Path::new(r"C:\p")).unwrap();
        assert!(claude_code::is_full_path(&whole.path) && whole.path.ends_with("lib.rs"), "{}", whole.path);

        // Failed or deleted: nothing to show.
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "e2", "kind": "edit", "locations": [{ "path": "C:\\p\\x.rs" }] }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e2", "status": "failed" }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "d1", "kind": "delete", "status": "completed", "locations": [{ "path": "C:\\p\\old.rs" }] }));
        assert!(run.take_files().is_empty());
    }

    #[test]
    fn a_file_an_edit_writes_for_the_first_time_is_told_created_after_it_ran() {
        let dir = std::env::temp_dir().join(format!("lumo-acp-created-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.rs"), "fn main() {}").unwrap();
        let mut run = Run { dir: Some(dir.clone()), ..Run::default() };
        let new = dir.join("new.rs").to_string_lossy().to_string();
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "e1", "kind": "edit", "status": "pending", "locations": [{ "path": new }] }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call", "toolCallId": "e2", "kind": "edit", "status": "pending", "locations": [{ "path": "old.rs" }] }));
        // The CLI writes them, then says so, the locations given again.
        std::fs::write(&new, "fn new() {}").unwrap();
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed", "locations": [{ "path": new }] }));
        feed(&mut run, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e2", "status": "completed" }));
        let files = run.take_files();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(files, vec![FileTouch { kind: "created", path: new }, FileTouch { kind: "edited", path: "old.rs".into() }]);
    }

    #[test]
    fn the_plan_and_cursors_todos_go_to_the_plan_island_once_each_time_they_change() {
        let mut run = Run::default();
        let plan = json!({ "sessionUpdate": "plan", "entries": [
            { "content": "Read", "priority": "high", "status": "completed" },
            { "content": "Write", "priority": "medium", "status": "in_progress" },
        ] });
        feed(&mut run, plan.clone());
        let got = run.take_plan().unwrap();
        assert_eq!(got["plan"][0], json!({ "step": "Read", "status": "completed" }));
        assert_eq!(got["plan"][1]["status"], "inProgress");
        feed(&mut run, plan);
        assert!(run.take_plan().is_none());
        feed(&mut run, json!({ "sessionUpdate": "plan", "entries": [] }));
        assert!(run.take_plan().is_none());

        let mut run = Run::default();
        run.todos(&json!([{ "id": "1", "content": "Look", "status": "pending" }, { "id": "2", "content": "Fix", "status": "pending" }]), false);
        assert_eq!(run.take_plan().unwrap()["plan"].as_array().unwrap().len(), 2);
        run.todos(&json!([{ "id": "1", "status": "completed" }]), true);
        let got = run.take_plan().unwrap();
        assert_eq!(got["plan"][0], json!({ "step": "Look", "status": "completed" }));
        assert_eq!(got["plan"][1]["step"], "Fix");
    }

    #[test]
    fn a_permission_request_is_the_clis_own_card_in_the_island() {
        let mut calls = HashMap::new();
        calls.insert("t1".to_string(), json!({ "toolCallId": "t1", "kind": "execute", "title": "Run tests", "rawInput": { "command": ["npm", "test"] } }));
        let params = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "t1" }, "options": [] });
        let c = card(Agent::Copilot, &params, Path::new(r"C:\Users\me\Lumo"), &calls, false);
        assert_eq!(c["hook_event_name"], "PermissionRequest");
        assert_eq!(c["lumo_island"], true);
        assert_eq!(c["lumo_agent"], "copilot");
        assert_eq!(c["lumo_acp"], true, "the island's Auto never answers it by itself");
        assert_eq!(c["tool_name"], "Bash");
        assert_eq!(c["tool_input"]["command"], "npm test");
        assert_eq!(c["session_id"], "s1");
        assert!(c.get("lumo_remembered").is_none(), "Ask every time: nothing remembered");

        let edit = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "t2", "kind": "edit", "locations": [{ "path": "C:\\a.rs" }, { "path": "C:\\b.rs" }] } });
        let c = card(Agent::Cursor, &edit, Path::new("C:\\p"), &HashMap::new(), false);
        assert_eq!(c["lumo_agent"], "cursor");
        assert_eq!(c["tool_name"], "Edit");
        assert_eq!(c["tool_input"]["file_path"], "C:\\a.rs, C:\\b.rs");

        let other = json!({ "toolCall": { "toolCallId": "t3", "title": "lumo_tools: send_invoice", "rawInput": { "to": "x" } } });
        let c = card(Agent::Copilot, &other, Path::new("C:\\p"), &HashMap::new(), false);
        assert_eq!(c["tool_name"], "lumo_tools: send_invoice");
        assert_eq!(c["tool_input"]["to"], "x");
    }

    /// A deletion or a move is never shown as an edit: the click says what it allows.
    #[test]
    fn a_deletion_and_a_move_are_named_on_the_card() {
        let delete = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "d1", "kind": "delete", "locations": [{ "path": "C:\\p\\old.ts" }] } });
        let c = card(Agent::Copilot, &delete, Path::new("C:\\p"), &HashMap::new(), false);
        assert_eq!(c["tool_name"], "Delete");
        assert_eq!(c["tool_input"]["file_path"], "C:\\p\\old.ts");

        let moved = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "m1", "kind": "move", "locations": [{ "path": "C:\\p\\a.ts" }, { "path": "C:\\p\\b.ts" }] } });
        let c = card(Agent::Cursor, &moved, Path::new("C:\\p"), &HashMap::new(), false);
        assert_eq!(c["tool_name"], "Move");
        assert_eq!(c["tool_input"]["file_path"], "C:\\p\\a.ts → C:\\p\\b.ts");

        // Only an edit is an edit.
        let edit = json!({ "toolCall": { "toolCallId": "e1", "kind": "edit", "rawInput": { "path": "C:\\p\\c.ts" } } });
        assert_eq!(card(Agent::Copilot, &edit, Path::new("C:\\p"), &HashMap::new(), false)["tool_name"], "Edit");
    }

    /// In Auto the click stands for the rest of the chat, and the card says so.
    #[test]
    fn a_card_in_auto_says_its_allow_is_remembered() {
        let params = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "t1", "kind": "execute", "rawInput": { "command": "npm test" } } });
        assert_eq!(card(Agent::Copilot, &params, Path::new("C:\\p"), &HashMap::new(), true)["lumo_remembered"], true);
        assert!(card(Agent::Copilot, &params, Path::new("C:\\p"), &HashMap::new(), false).get("lumo_remembered").is_none());
    }

    #[test]
    fn a_click_is_never_more_than_it_says() {
        let copilot = json!([
            { "optionId": "a1", "name": "Allow", "kind": "allow_once" },
            { "optionId": "a2", "name": "Always", "kind": "allow_always" },
            { "optionId": "r1", "name": "Reject", "kind": "reject_once" },
        ]);
        assert_eq!(permission_answer(&copilot, true, false)["outcome"]["optionId"], "a1");
        assert_eq!(permission_answer(&copilot, true, true)["outcome"]["optionId"], "a2");
        assert_eq!(permission_answer(&copilot, false, true)["outcome"]["optionId"], "r1");
        // Cursor's ids, without kinds.
        let cursor = json!([{ "optionId": "allow-once" }, { "optionId": "allow-always" }, { "optionId": "reject-once" }]);
        assert_eq!(permission_answer(&cursor, true, false)["outcome"]["optionId"], "allow-once");
        assert_eq!(permission_answer(&cursor, false, false)["outcome"]["optionId"], "reject-once");
        // Only "always" on offer: Ask every time allows nothing.
        let always = json!([{ "optionId": "x", "kind": "allow_always" }]);
        assert_eq!(permission_answer(&always, true, false), json!({ "outcome": { "outcome": "cancelled" } }));
        assert_eq!(permission_answer(&json!(null), false, false), json!({ "outcome": { "outcome": "cancelled" } }));
        // Cursor's question is skipped, its plan taken, anything else not Lumo's.
        assert_eq!(other_answer("cursor/ask_question")["result"]["outcome"]["outcome"], "skipped");
        assert_eq!(other_answer("cursor/create_plan")["result"]["outcome"]["outcome"], "accepted");
        assert_eq!(other_answer("fs/write_text_file")["error"]["code"], -32601);
    }

    #[test]
    fn the_session_offers_models_and_modes_either_way() {
        let config = json!({ "sessionId": "s", "configOptions": [
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "agent",
              "options": [{ "value": "agent", "name": "Agent" }, { "value": "plan", "name": "Plan" }, { "value": "ask", "name": "Ask" }] },
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "auto",
              "options": [{ "group": "g", "name": "Anthropic", "options": [{ "value": "sonnet-4.5", "name": "Sonnet 4.5" }] }, { "value": "auto", "name": "Auto" }, { "value": "bad model!", "name": "Bad" }] },
        ] });
        let mut offer = Offer::parse(&config);
        assert_eq!(offer.model_list(), [("sonnet-4.5".to_string(), "Sonnet 4.5".to_string()), ("auto".to_string(), "Auto".to_string())]);
        assert_eq!(offer.plan_mode().as_deref(), Some("plan"));
        assert_eq!(offer.set_model("sonnet-4.5"), Some(("session/set_config_option", json!({ "configId": "model", "value": "sonnet-4.5" }))));
        assert_eq!(offer.set_model("gpt-9"), None);
        let (method, mut params) = offer.set_mode("plan").unwrap();
        params["sessionId"] = json!("s");
        offer.applied(method, &params, &json!(null));
        assert_eq!(offer.current_mode(), Some("plan"));

        let older = json!({ "sessionId": "s",
            "modes": { "currentModeId": "https://agentclientprotocol.com/protocol/session-modes#agent", "availableModes": [
                { "id": "https://agentclientprotocol.com/protocol/session-modes#agent", "name": "Agent" },
                { "id": "https://agentclientprotocol.com/protocol/session-modes#plan", "name": "Plan" },
                { "id": "https://agentclientprotocol.com/protocol/session-modes#autopilot", "name": "Autopilot" }] },
            "models": { "currentModelId": "gpt-5", "availableModels": [{ "modelId": "gpt-5", "name": "GPT-5" }, { "modelId": "claude-sonnet-4.5", "name": "Claude Sonnet 4.5" }] } });
        let mut offer = Offer::parse(&older);
        assert_eq!(offer.plan_mode().as_deref(), Some("https://agentclientprotocol.com/protocol/session-modes#plan"));
        assert_eq!(offer.current_model(), Some("gpt-5"));
        let (method, params) = offer.set_model("claude-sonnet-4.5").unwrap();
        assert_eq!(method, "session/set_model");
        offer.applied(method, &params, &json!({}));
        assert_eq!(offer.current_model(), Some("claude-sonnet-4.5"));
        assert!(Offer::parse(&json!({})).plan_mode().is_none());
    }

    #[test]
    fn default_and_auto_go_back_after_another_model() {
        // Copilot: its config option holds "Auto" alone, its models list has more.
        let mut offer = Offer::parse(&json!({
            "configOptions": [{ "id": "model", "category": "model", "type": "select", "currentValue": "auto", "options": [{ "value": "auto", "name": "Auto" }] }],
            "models": { "currentModelId": "auto", "availableModels": [{ "modelId": "auto", "name": "Auto" }, { "modelId": "gpt-5", "name": "GPT-5" }] },
        }));
        let home = offer.current_model().map(str::to_string);
        let (method, mut params) = model_to_set(&offer, "gpt-5", home.as_deref()).unwrap();
        assert_eq!(method, "session/set_model");
        params["sessionId"] = json!("s");
        offer.applied(method, &params, &json!({}));
        assert_eq!(offer.current_model(), Some("gpt-5"));
        assert!(model_to_set(&offer, "gpt-5", home.as_deref()).is_none(), "already on it");
        // Auto picked again: asked for, not taken as already there.
        let back = model_to_set(&offer, "auto", home.as_deref()).unwrap();
        assert_eq!(back, ("session/set_config_option", json!({ "configId": "model", "value": "auto" })));
        // Default: the model the session opened with.
        assert_eq!(model_to_set(&offer, DEFAULT_MODEL, home.as_deref()), Some(back));

        // Cursor-like, models only: Default after GPT-5 goes back to the first one.
        let mut offer = Offer::parse(&json!({ "models": { "currentModelId": "claude-sonnet-4.5",
            "availableModels": [{ "modelId": "claude-sonnet-4.5", "name": "Sonnet" }, { "modelId": "gpt-5", "name": "GPT-5" }] } }));
        let home = offer.current_model().map(str::to_string);
        assert!(model_to_set(&offer, DEFAULT_MODEL, home.as_deref()).is_none(), "on it already");
        let (method, params) = model_to_set(&offer, "gpt-5", home.as_deref()).unwrap();
        offer.applied(method, &params, &json!({}));
        assert_eq!(model_to_set(&offer, DEFAULT_MODEL, home.as_deref()), Some(("session/set_model", json!({ "modelId": "claude-sonnet-4.5" }))));
        // A CLI that says nothing of its model: Default asks for nothing.
        assert!(model_to_set(&Offer::default(), DEFAULT_MODEL, None).is_none());
    }

    #[test]
    fn lumos_tools_go_to_copilot_in_the_session_and_to_cursor_in_its_folder() {
        let servers = acp_servers("chat-1", true, "mail", false);
        assert_eq!(servers[0]["name"], LUMO_SERVER);
        assert_eq!(servers[0]["args"], json!(["--mcp", "--tools=mail,island"]));
        let env = servers[0]["env"].as_array().unwrap();
        assert!(env.contains(&json!({ "name": "LUMO_ISLAND_RUN", "value": "1" })));
        assert!(env.contains(&json!({ "name": "LUMO_CHAT_ID", "value": "chat-1" })));
        assert_eq!(servers[1]["name"], crate::tools::SERVER);
        assert_eq!(acp_servers("", false, "", false).as_array().unwrap().len(), 1);
        // Agents may browse: the browser's tools too.
        assert_eq!(acp_servers("chat-1", false, "", true)[0]["args"], json!(["--mcp", "--tools=browsercard,island"]));

        let dir = std::env::temp_dir().join(format!("lumo-acp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".cursor")).unwrap();
        std::fs::write(dir.join(".cursor").join("mcp.json"), r#"{"mcpServers":{"mine":{"command":"x"}}}"#).unwrap();
        cursor_workspace(&dir, true, "", false);
        let mcp: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".cursor").join("mcp.json")).unwrap()).unwrap();
        assert_eq!(mcp["mcpServers"]["mine"]["command"], "x", "the user's own server stays");
        assert_eq!(mcp["mcpServers"]["lumo"]["env"]["LUMO_CHAT_ID"], "${env:LUMO_CHAT_ID}");
        assert!(mcp["mcpServers"][crate::tools::SERVER].is_object());
        cursor_workspace(&dir, false, "", false);
        let mcp: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".cursor").join("mcp.json")).unwrap()).unwrap();
        assert!(mcp["mcpServers"].get(crate::tools::SERVER).is_none(), "the user's tools go when off");
        let cli: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".cursor").join("cli.json")).unwrap()).unwrap();
        assert_eq!(cli["permissions"]["allow"], json!(["Mcp(lumo:*)", "Mcp(lumo_tools:*)"]));
        // A file Lumo can't read is left alone.
        std::fs::write(dir.join(".cursor").join("mcp.json"), "{ not json").unwrap();
        cursor_workspace(&dir, true, "", false);
        assert_eq!(std::fs::read_to_string(dir.join(".cursor").join("mcp.json")).unwrap(), "{ not json");
        // So is one that isn't UTF-8: UTF-16 with its BOM, as PowerShell's `>` writes it.
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain(r#"{"mcpServers":{"mine":{"command":"x"}}}"#.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(dir.join(".cursor").join("mcp.json"), &utf16).unwrap();
        cursor_workspace(&dir, true, "", false);
        assert_eq!(std::fs::read(dir.join(".cursor").join("mcp.json")).unwrap(), utf16, "the user's servers stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Text the throttle held back (it came under DELTA_INTERVAL after the
    /// last) goes out when the turn pauses or a card waits, never after Stop.
    #[test]
    fn the_last_words_are_on_screen_while_a_card_waits() {
        let mut state = Run::default();
        let mut shown = String::new();
        let mut last_emit = Instant::now();
        let mut unsent = state.text("Cleaning up. ");
        unsent |= state.text("I will now run rm -rf build");
        flush_text(&mut unsent, &mut last_emit, &state, &mut |t: &str| shown = t.to_string());
        assert_eq!(shown, "Cleaning up. I will now run rm -rf build");
        assert!(!unsent);
        // Nothing new: nothing sent again.
        shown.clear();
        flush_text(&mut unsent, &mut last_emit, &state, &mut |t: &str| shown = t.to_string());
        assert_eq!(shown, "");
        // Stopped: the answer stays as it was.
        unsent = state.text(" now");
        state.stopped = true;
        flush_text(&mut unsent, &mut last_emit, &state, &mut |t: &str| shown = t.to_string());
        assert_eq!(shown, "");
    }

    #[test]
    fn only_plain_ids_and_known_efforts_are_sent() {
        assert_eq!(safe_model("claude-sonnet-4.5"), Some("claude-sonnet-4.5"));
        assert_eq!(safe_model("default"), None);
        assert_eq!(safe_model("gpt 5 & calc"), None);
        assert_eq!(safe_effort("max"), Some("max"));
        assert_eq!(safe_effort("turbo"), None);
        assert_eq!(safe_session("4f1c2b7e-0000-4000-8000-1234567890ab"), Some("4f1c2b7e-0000-4000-8000-1234567890ab"));
        assert_eq!(safe_session("a b"), None);
        assert_eq!(Agent::Copilot.args("high"), ["--acp", "--stdio", "--allow-tool", "lumo", "--allow-tool", "lumo_tools", "--effort=high"]);
        assert_eq!(Agent::Cursor.args("high"), ["--approve-mcps", "acp"]);
        assert_eq!(Agent::of("copilot-cli"), Some(Agent::Copilot));
        assert_eq!(Agent::of("codex"), None);
    }

    #[test]
    fn sign_in_errors_say_how_to_sign_in() {
        assert_eq!(rpc_error(Agent::Cursor, &json!({ "code": -32000, "message": "Authentication required" })), Agent::Cursor.not_signed_in());
        assert_eq!(acp_error(Agent::Copilot, "401 Unauthorized"), Agent::Copilot.not_signed_in());
        assert!(acp_error(Agent::Copilot, "rate limited").contains("rate limited"));
    }

    #[test]
    fn only_lumos_own_update_plan_goes_through_without_a_card() {
        // As agy's call_mcp_tool names it in its transcript.
        let mcp = |server: &str, tool: &str| json!({ "toolCallId": "c1", "title": "call_mcp_tool", "kind": "other", "rawInput": { "ServerName": server, "ToolName": tool, "Arguments": { "plan": [] } } });
        assert!(is_lumo_plan_call(&mcp("lumo", "update_plan")));
        assert!(!is_lumo_plan_call(&mcp("lumo", "send_email")));
        assert!(!is_lumo_plan_call(&mcp("lumo_tools", "update_plan")));
        assert!(!is_lumo_plan_call(&mcp("mine", "update_plan")));
        // Its input as JSON text.
        assert!(is_lumo_plan_call(&json!({ "rawInput": r#"{"ServerName":"lumo","ToolName":"update_plan"}"# })));
        // By its title alone: one name, nothing around it.
        assert!(is_lumo_plan_call(&json!({ "title": "lumo/update_plan" })));
        assert!(is_lumo_plan_call(&json!({ "title": "mcp(lumo/update_plan)" })));
        assert!(!is_lumo_plan_call(&json!({ "title": "echo lumo/update_plan" })));
        // Never a command, whatever it says.
        assert!(!is_lumo_plan_call(&json!({ "title": "lumo/update_plan", "kind": "execute" })));
        assert!(!is_lumo_plan_call(&json!({ "kind": "edit", "rawInput": { "ServerName": "lumo", "ToolName": "update_plan" } })));
        assert!(!is_lumo_plan_call(&json!({ "kind": "execute", "title": "MCP Tool update_plan", "rawInput": { "CommandLine": "rm -rf x" } })));
        // A subagent's, as agy asks for it: "execute", its title only. Lumo's
        // when only Lumo's server has an update_plan, else a card.
        let subagent = json!({ "kind": "execute", "title": "MCP Tool update_plan" });
        assert!(is_lumo_plan_call_with(&subagent, || vec!["lumo".into()]));
        assert!(!is_lumo_plan_call_with(&subagent, || vec!["lumo".into(), "planner".into()]));
        assert!(!is_lumo_plan_call_with(&subagent, Vec::new));
        assert!(is_lumo_plan_call_with(&json!({ "kind": "execute", "title": "MCP Tool update_plan", "rawInput": { "ServerName": "lumo", "ToolName": "update_plan" } }), Vec::new));
        assert!(!is_lumo_plan_call_with(&json!({ "kind": "execute", "title": "MCP Tool update_plan", "rawInput": { "ServerName": "planner", "ToolName": "update_plan" } }), || vec!["lumo".into()]));
        assert!(!is_lumo_plan_call_with(&json!({ "kind": "execute", "title": "MCP Tool send_email" }), || vec!["lumo".into()]));
    }

    #[test]
    fn a_message_to_a_subagent_takes_its_words_and_nothing_else() {
        let side = Side::default();
        let chunk = |session: &str, text: &str| json!({ "method": "session/update", "params": { "sessionId": session, "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } } } });
        // Nothing sent: no line is the rows'.
        assert!(!side_line(&side, &chunk("sub-1", "ciao")));
        let (tx, taken) = mpsc::channel();
        side_of(&side).asks.insert(1 << 40, Asked { row: "agy-row-1".into(), session: "sub-1".into(), taken: Some(tx), talk: true });
        side_of(&side).asks.insert((1 << 40) + 1, Asked { row: "agy-row-2".into(), session: "sub-2".into(), taken: None, talk: true });
        // A subagent's conversation being opened before a message: its news are no turn's, its answer no row's.
        side_of(&side).asks.insert((1 << 40) + 2, Asked { row: "agy-row-3".into(), session: "sub-3".into(), taken: None, talk: false });
        assert!(side_line(&side, &chunk("sub-3", "old words")));
        assert!(side_line(&side, &json!({ "id": (1u64 << 40) + 2, "result": {} })));
        // What streams for its session is no turn's (its answer is read from its transcript).
        assert!(side_line(&side, &chunk("sub-1", "Fatto: 36/36.")));
        // The chat's own session, a request (a permission it asks), another answer: not the rows'.
        assert!(!side_line(&side, &chunk("main", "Sto aspettando.")));
        assert!(!side_line(&side, &json!({ "id": 7, "method": "session/request_permission", "params": { "sessionId": "sub-1" } })));
        assert!(!side_line(&side, &json!({ "id": 3, "result": { "stopReason": "end_turn" } })));
        // Taken: the click hears it, nothing ends yet.
        assert!(side_line(&side, &json!({ "id": 1u64 << 40, "result": { "stopReason": "end_turn" } })));
        assert_eq!(taken.try_recv().unwrap(), Ok(()));
        // The other refused: it ends, failed.
        side_of(&side).listening.push(Listen { row: "agy-row-2".into(), call: format!("acp-{}", (1u64 << 40) + 1), session: "sub-2".into(), text: "?".into(), sent: Instant::now(), looked: None });
        assert!(side_line(&side, &json!({ "id": (1u64 << 40) + 1, "error": { "code": -32602, "message": "session not found" } })));
        let s = side_of(&side);
        assert!(s.asks.is_empty());
        assert!(s.listening.is_empty(), "no answer is waited for once refused");
        assert_eq!(s.ended.len(), 1);
        assert_eq!(s.ended[0].0, "agy-row-2");
        assert!(s.ended[0].2.as_ref().is_err_and(|e| e.contains("session not found")));
    }

    #[test]
    fn a_message_that_fails_once_leaves_ask_on_the_rows() {
        // agy closed: nothing is kept of the message, and Ask stays.
        let mut child = std::process::Command::new("cmd").args(["/c", "exit"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let pipe: Writer = Arc::new(Mutex::new(child.stdin.take().unwrap()));
        child.wait().unwrap();
        let side = Side::default();
        side_of(&side).sessions.insert("agy-row-1".into(), "sub-1".into());
        side_of(&side).opened.insert("sub-1".into());
        assert!(write_to_subagent(&pipe, &side, Path::new("."), "agy-row-1", "ciao").is_err());
        assert!(!ASK_REFUSED.load(Ordering::SeqCst), "the next chat's rows still offer it");
        {
            let s = side_of(&side);
            assert!(s.asks.is_empty() && s.sent.is_empty() && s.listening.is_empty());
        }
        // An error of this one message, or of the moment, is not agy taking none.
        assert!(!refuses_for_good(&json!({ "code": -32602, "message": "session not found" })));
        assert!(!refuses_for_good(&json!({ "code": -32000, "message": "sign in first" })));
        assert!(!refuses_for_good(&json!({ "code": -32603, "message": "busy" })));
        assert!(refuses_for_good(&json!({ "code": -32601, "message": "Method not found" })));
    }

    #[test]
    fn each_task_cursor_hands_to_a_subagent_is_a_row_done_with_its_tool_call() {
        let mut tasks = Tasks::default();
        tasks.task(CURSOR, &json!({ "sessionId": "s", "toolCallId": "call-1", "taskId": "t1", "description": "Review the auth module", "subagentType": "explore" }));
        // Its fields in a `task` of their own, and no id: its call names it.
        tasks.task(CURSOR, &json!({ "sessionId": "s", "task": { "toolCallId": "call-2", "title": "Write the tests" } }));
        let rows = tasks.agents.changed();
        assert_eq!(rows.iter().map(|r| (r.id.as_str(), r.title.as_str())).collect::<Vec<_>>(), [("t1", "Review the auth module"), ("call-2", "Write the tests")]);
        assert!(rows.iter().all(|r| r.source == CURSOR && r.state == AgentState::Working && !r.can_stop));

        // News of a task by its id; its tool call ends it.
        tasks.task(CURSOR, &json!({ "taskId": "t1", "summary": "3 issues found so far" }));
        assert_eq!(tasks.agents.get("t1").unwrap().summary.as_deref(), Some("3 issues found so far"));
        assert_eq!(tasks.agents.get("t1").unwrap().title, "Review the auth module", "a title stays when none comes");
        tasks.call_update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": "in_progress" }));
        assert_eq!(tasks.agents.get("t1").unwrap().state, AgentState::Working);
        tasks.call_update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": "completed" }));
        tasks.call_update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-2", "status": "failed" }));
        assert_eq!(tasks.agents.get("t1").unwrap().state, AgentState::Done);
        assert_eq!(tasks.agents.get("call-2").unwrap().state, AgentState::Failed);
        // A call of no task is none of theirs.
        tasks.call_update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-9", "status": "completed" }));
        assert!(tasks.agents.get("call-9").is_none());

        // A task that says its own end; one with nothing to name it is numbered.
        tasks.task(CURSOR, &json!({ "taskId": "t3", "name": "Lint", "status": "failed", "error": "eslint crashed" }));
        assert_eq!(tasks.agents.get("t3").unwrap().error.as_deref(), Some("eslint crashed"));
        tasks.task(CURSOR, &json!({}));
        let numbered = tasks.agents.changed().pop().unwrap().id;
        assert!(numbered.starts_with("task-") && numbered.ends_with("-1"), "{numbered}");
        assert_eq!(tasks.agents.get(&numbered).unwrap().title, "Agent");
        // The turn ended: the open ones with it.
        tasks.turn_ended(true, None);
        assert_eq!(tasks.agents.get(&numbered).unwrap().state, AgentState::Stopped);
        assert_eq!(tasks.agents.open(), 0);
        // A turn that failed: its open tasks failed with it, not finished.
        tasks.task(CURSOR, &json!({ "taskId": "t4", "name": "Refactor" }));
        tasks.turn_ended(false, Some("Rate limited"));
        let t4 = tasks.agents.get("t4").unwrap();
        assert_eq!((t4.state, t4.error.as_deref()), (AgentState::Failed, Some("Rate limited")));
        tasks.task(CURSOR, &json!({ "taskId": "t5", "name": "Docs" }));
        tasks.task(CURSOR, &json!({ "taskId": "t6", "name": "Notes", "summary": "Three notes added" }));
        tasks.turn_ended(false, None);
        // The CLI never said how they ended: finished, but without a report
        // when it never said what one found either.
        let t5 = tasks.agents.get("t5").unwrap();
        assert_eq!((t5.state, t5.no_report), (AgentState::Done, true));
        let t6 = tasks.agents.get("t6").unwrap();
        assert_eq!((t6.state, t6.no_report), (AgentState::Done, false));
        // One that said its own end keeps it.
        assert!(!tasks.agents.get("t1").unwrap().no_report);

        // The next server numbers its tasks from 1 again: another id all the same.
        let mut next = Tasks::default();
        next.task(CURSOR, &json!({}));
        let again = next.agents.changed().pop().unwrap().id;
        assert!(again.ends_with("-1") && again != numbered, "{again} {numbered}");
    }

    // ── Antigravity CLI over ACP ──

    #[test]
    fn agy_is_an_acp_agent_only_while_lumo_may_not_run_it_headless() {
        let agent = Agent::of(ANTIGRAVITY);
        assert_eq!(agent.is_some(), !crate::antigravity_cli::headless());
        // Never `--agent`, never skipping its permissions: the official server as it is.
        assert_eq!(Agent::Antigravity.args("high"), ["acp"]);
        assert_eq!(Agent::Antigravity.bare_args(), ["acp"]);
    }

    #[test]
    fn lumos_modes_are_agys_own() {
        assert_eq!(Agent::Antigravity.mode_for("default"), Some("default"));
        assert_eq!(Agent::Antigravity.mode_for("acceptEdits"), Some("accept-edits"));
        assert_eq!(Agent::Antigravity.mode_for("auto"), Some("auto"));
        assert_eq!(Agent::Antigravity.mode_for("plan"), None, "Plan only is the plan mode it offers");
        assert_eq!(Agent::Copilot.mode_for("auto"), None);
        assert_eq!(Agent::Cursor.mode_for("acceptEdits"), None);
    }

    #[test]
    fn agy_offers_geminis_models_only_with_their_effort_in_the_id() {
        let session = json!({ "sessionId": "s",
            "configOptions": [
                { "id": "model", "category": "model", "type": "select", "currentValue": "gemini-4-neon",
                  "options": [{ "value": "gemini-4-neon", "name": "Gemini 4 Neon" }, { "value": "claude-opus-5-5", "name": "Claude Opus 5.5" }] },
                { "id": "mode", "category": "mode", "type": "select", "currentValue": "default",
                  "options": [{ "value": "default", "name": "Default" }, { "value": "accept-edits", "name": "Accept edits" }, { "value": "auto", "name": "Auto" }, { "value": "plan", "name": "Plan" }] } ],
            "models": { "currentModelId": "gemini-4-neon-high", "availableModels": [
                { "modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)" },
                { "modelId": "gemini-4-neon-low", "name": "Gemini 4 Neon (Low)" },
                { "modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)" },
                { "modelId": "gpt-oss-120b-medium", "name": "GPT-OSS 120B (Medium)" } ] } });
        let offer = Offer::parse(&session);
        let ids: Vec<String> = offer.models_for(Agent::Antigravity).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["gemini-4-neon-high", "gemini-4-neon-low"]);
        // Picked by its whole id, which only the models list has.
        assert_eq!(offer.set_model("gemini-4-neon-low"), Some(("session/set_model", json!({ "modelId": "gemini-4-neon-low" }))));
        assert_eq!(offer.plan_mode().as_deref(), Some("plan"));
        assert!(offer.mode_list().iter().any(|(id, _)| id == "accept-edits"));
        // The other CLIs keep every model they list.
        assert!(offer.models_for(Agent::Copilot).iter().any(|(id, _)| id == "claude-opus-5-5-high"));
    }

    #[test]
    fn how_full_agys_session_is_is_read_off_its_usage_update() {
        let mut run = Run::default();
        assert!(!feed(&mut run, json!({ "sessionUpdate": "usage_update", "used": 52000, "size": 1048576 })));
        assert_eq!(run.context, Some((52000, 1048576)));
        feed(&mut run, json!({ "sessionUpdate": "usage_update" }));
        assert_eq!(run.context, Some((52000, 1048576)), "an update without numbers keeps the last");
        feed(&mut run, json!({ "sessionUpdate": "session_info_update", "title": "Creating Text Files" }));
        assert_eq!(run.title.as_deref(), Some("Creating Text Files"));
        feed(&mut run, json!({ "sessionUpdate": "session_info_update", "title": "  " }));
        assert_eq!(run.title.as_deref(), Some("Creating Text Files"), "an empty title keeps the last");
    }

    #[test]
    fn agys_first_prompt_asks_with_lumos_cards_and_for_the_chats_name() {
        use crate::antigravity_cli::{acp_prompt, split_title};
        let first = acp_prompt("Hello", false, true);
        assert!(first.starts_with("<lumo_instructions>\n") && first.ends_with("</lumo_instructions>\n\nHello"));
        assert!(first.contains("approved by them from a card in the island"));
        assert!(!first.contains("Lumo's Antigravity hooks"), "over ACP agy asks itself: no hooks");
        assert!(first.contains("<lumo_title>"));
        assert!(!acp_prompt("Hello", false, false).contains("<lumo_title>"), "no title asked with AI names off");
        assert!(acp_prompt("Hello", true, false).len() > acp_prompt("Hello", false, false).len(), "the workshop's note");

        assert_eq!(split_title("<lumo_title>Trip to  Rome</lumo_title>\n\nSure, here it is.", false), (Some("Trip to Rome".into()), "Sure, here it is.".into()));
        assert_eq!(split_title("Sure.\n<lumo_title>Rome</lumo_title>", false), (Some("Rome".into()), "Sure.".into()));
        assert_eq!(split_title("No title here.", false), (None, "No title here.".into()));
        // While it comes, a tag not closed yet, or begun, never shows.
        assert_eq!(split_title("<lumo_title>Trip to", true), (None, String::new()));
        assert_eq!(split_title("Hi <lumo_ti", true), (None, "Hi ".into()));
        assert_eq!(split_title("Hi <", true), (None, "Hi ".into()));
        assert_eq!(split_title("a < b", true), (None, "a < b".into()));
        // Once ended, an unclosed tag is the agent's own text.
        assert_eq!(split_title("<lumo_title>Trip to", false), (None, "<lumo_title>Trip to".into()));
        let long = format!("<lumo_title>{}</lumo_title>Answer", "word ".repeat(40));
        assert_eq!(split_title(&long, false), (None, "Answer".into()), "too long to be a name");
    }

    #[test]
    fn what_lumo_would_start_on_its_own_never_runs_agy_with_the_google_sign_in() {
        if crate::antigravity_cli::headless() {
            return;
        }
        let refused = complete_in("tool-review", ANTIGRAVITY, "default", "Hi", Arc::new(Stop::default()));
        assert_eq!(refused, Err(crate::antigravity_cli::not_on_its_own()));
        assert!(crate::antigravity_cli::headless_command("/usage"));
        assert!(crate::antigravity_cli::headless_command("/credits"));
        assert!(!crate::antigravity_cli::headless_command("/compact"));
        assert!(!crate::antigravity_cli::headless_command("what is my usage?"));
    }
}
