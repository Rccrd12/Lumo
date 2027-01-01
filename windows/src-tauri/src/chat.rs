// The chat, whoever answers it: the conversation, the system prompt, and which
// provider a turn goes to. Each provider's own wire format lives in its module:
// claude.rs (Anthropic), openai_compat.rs (OpenAI, Google AI, OpenRouter),
// local_chat.rs (Ollama, LM Studio, any OpenAI-compatible server), and the
// signed-in CLIs: claude_code.rs (Claude Code), antigravity_cli.rs
// (Antigravity CLI), codex_chat.rs (Codex) and acp_chat.rs (Copilot CLI,
// Cursor CLI).
//
// API keys never leave the credential store and file bytes never cross the IPC
// boundary: the island sends the question and gets the answer's text back.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::chat_usage::ChatUsage;
use crate::island::WINDOW_LABEL;
use crate::screen::{self, ScreenContext};
use crate::settings::Settings;
use crate::{acp_chat, antigravity_cli, claude, claude_code, codex_chat, local_chat, openai_compat, secrets};

pub const ANTHROPIC: &str = "anthropic";

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatContext {
    File { name: String, path: String },
    Window { app_name: String, title: String, url: Option<String> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatReply {
    pub text: String,
    /// The Claude Code session, Antigravity CLI conversation or Codex thread
    /// that answered (claude_code.rs, antigravity_cli.rs, codex_chat.rs), so a chat from the history can be
    /// continued where it left off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The user pressed Stop: `text` is what was written until then (maybe nothing).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// How many plain turns the conversation holds after this one, so the
    /// island knows where to cut it when a message is edited (`Chat::rewind`).
    pub turns: usize,
    /// What the conversation kept for this answer, when not `text`: the
    /// island saves it with the chat, and gives it back when the chat is
    /// opened again from the history (NO_ANSWER, never Lumo's words as the agent's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// Every CLI session of the chat and what each saw (`Chat::cli_state`):
    /// the island keeps it with the chat and gives it back to `Chat::restore`.
    /// None (left out): no CLI session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    /// The turn used the computer (computer.rs end_turn): its plan, its
    /// pictures, how many actions, how long, whether it was stopped. The
    /// island shows it under the answer and saves it with the chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<Value>,
    /// The answer came, but the CLI ended its turn with an error: said under
    /// the answer, never in place of it (antigravity_cli.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<ChatWarning>,
    /// Something the user can put right from the island for the next turns,
    /// said under the answer as a card with its button (src/views/chat-fix.ts):
    /// FIX_AGY_HOOKS, agy skipped a command it needed the user's OK for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<&'static str>,
    /// Its tools still running when the turn reached its last round (this many):
    /// the text ends with `claude::capped_note`. A project's member goes on
    /// by itself from there (orchestra.rs `goes_on`); a chat waits for the user.
    #[serde(skip)]
    pub capped: Option<usize>,
    /// Ids of queued mid-turn messages delivered while this turn was running.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delivered_mid_turn: Vec<String>,
}

/// A problem under an answer: what kind ("malformed": the model sent a tool
/// call the CLI could not read; "interrupted": a local model's answer cut
/// off by its server after its tools ran, local_chat.rs; "error": any
/// other), and the CLI's or the server's own words.
/// The island says it in its language (src/views/chat.ts warningWords).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ChatWarning {
    pub kind: String,
    pub message: String,
}

/// Between what an error says to the user and the words the CLI gave for it,
/// in a failed answer's text: the island shows the second part apart, smaller
/// (src/views/chat.ts `failedParts`). U+2063, never typed.
pub const ERROR_DETAIL: char = '\u{2063}';

/// After a failed answer's text, what the user can do to put it right: the
/// island shows a card with its button in place of the error (src/views/chat-fix.ts
/// `splitFix`) — sign in, install the CLI. U+2064, never typed; only the chat's
/// own turns carry it.
pub const FIX_MARK: char = '\u{2064}';
/// Claude Code isn't signed in (or its sign-in expired): "Sign in" opens it in a window.
pub const FIX_CLAUDE_SIGN_IN: &str = "claude-sign-in";
/// Claude Code isn't on this computer.
pub const FIX_CLAUDE_INSTALL: &str = "claude-install";
/// Antigravity CLI isn't signed in to the user's Google account.
pub const FIX_AGY_SIGN_IN: &str = "agy-sign-in";
/// Antigravity CLI isn't on this computer.
pub const FIX_AGY_INSTALL: &str = "agy-install";
/// Antigravity CLI skipped a command it needed the user's OK for: without
/// Lumo's hooks it cannot ask (ChatReply.fix, under the answer).
pub const FIX_AGY_HOOKS: &str = "agy-hooks";

/// `error` with what puts it right, for the island (FIX_MARK).
pub fn with_fix(error: String, fix: &str) -> String {
    format!("{error}{FIX_MARK}{fix}")
}

impl ChatReply {
    pub fn answer(text: String, session: Option<String>) -> Self {
        ChatReply { text, session, stopped: false, turns: 0, kept: None, cli: None, computer: None, warning: None, fix: None, capped: None, delivered_mid_turn: Vec::new() }
    }

    pub fn stopped(text: String, session: Option<String>) -> Self {
        ChatReply { text, session, stopped: true, turns: 0, kept: None, cli: None, computer: None, warning: None, fix: None, capped: None, delivered_mid_turn: Vec::new() }
    }

    /// The CLI answered with nothing: the island shows `why`, the
    /// conversation keeps NO_ANSWER.
    pub fn no_answer(why: String, session: Option<String>) -> Self {
        ChatReply { kept: Some(NO_ANSWER.to_string()), ..ChatReply::answer(why, session) }
    }
}

/// What the conversation keeps as the answer of a turn the CLI answered with
/// nothing: the next provider is told there was none (the island shows why).
pub const NO_ANSWER: &str = "(No answer.)";

/// The Stop button of the turn being answered. Claude Code checks it while it
/// reads the CLI's output (claude_code.rs); a request to an API is dropped as
/// soon as it is pressed (`Chat::unless_stopped`), which closes the connection.
#[derive(Default)]
pub struct Stop {
    stopped: AtomicBool,
    notify: tokio::sync::Notify,
}

impl Stop {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        // A permit is kept when nobody waits yet, so `wait` cannot miss it.
        self.notify.notify_one();
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    async fn wait(&self) {
        while !self.is_stopped() {
            self.notify.notified().await;
        }
    }
}

/// A model a provider offers, for the picker in the chat view. A provider
/// called by its API says, where its list does, the reasoning levels the
/// model takes (the picker's effort) and its context in tokens (the ring).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasoning: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub context: u64,
    /// An older version, which the picker keeps under "More models" (Claude Code's list).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub older: bool,
    /// Why it can't run yet (a Mantissa model not set up): the picker shows it, greyed, with this.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub missing: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

// ── Conversation ──────────────────────────────────────────────────────────────

/// The conversation is kept twice: in the wire format of the provider that
/// answered last (Claude's carries web search blocks no other provider would
/// understand), and as plain text turns. Switching provider mid-conversation
/// rebuilds the history from the plain turns, so nothing in one provider's
/// format is ever sent to another.
#[derive(Default)]
pub struct Chat {
    /// The island's id for this chat (chats.ts), on the events its answer sends.
    id: String,
    inner: Mutex<Conversation>,
    /// The Stop of the turn being answered; a fresh one for each turn.
    stop: Mutex<Arc<Stop>>,
}

#[derive(Default)]
struct Conversation {
    /// Bumped by every reset, so an answer that lands after "New chat" is dropped.
    epoch: u64,
    /// The provider `native` belongs to.
    owner: Option<String>,
    native: Vec<Value>,
    /// `{"role", "content": text}` turns, the same whoever answered.
    plain: Vec<Value>,
    /// The CLI sessions the chat continues (Claude Code's, Antigravity CLI's,
    /// Codex's, Copilot's…), one for each CLI: going back to one resumes its
    /// own, never another CLI's.
    cli: CliState,
    /// Folders the user shared from File Explorer in this chat: Claude Code
    /// keeps reading them on the turns after (explorer.rs). Each with the turn
    /// it came with, so an edit before that turn takes it back.
    cli_dirs: Vec<(String, usize)>,
    /// Files the user added in this chat (name, path in the inbox, the turn
    /// they went with). Claude Code is told about them again when it starts a
    /// fresh session on turns carried as text, after a message was edited.
    files: Vec<(String, String, usize)>,
    /// Files the user took out of the chat's context (its files' ×), as the
    /// next question tells the AI: name and path.
    forgotten: Vec<(String, String)>,
    /// /compact with the providers called by their API: the first `.0` turns
    /// go to the model as the summary `.1` instead. The turns stay, so an
    /// edit still finds its place; one before `.0` drops the summary.
    compact: Option<(usize, String)>,
    /// A local model's tool rounds (its calls and their results, as it was
    /// sent them) kept by the place of the answer they led to in `native`:
    /// they go to the model again before that answer, so "continue" picks up
    /// with what it read and ran, not only their names (local_chat.rs
    /// `kept_rounds`). Not in `plain`, so `native` and `plain` stay turn for
    /// turn; gone with another provider, an edit before them, a new chat.
    rounds: std::collections::BTreeMap<usize, Vec<Value>>,
    /// The conversation word for word as the provider was last sent it, for
    /// as long as its cache holds it (`Chat::keep_sent`).
    sent: Option<Sent>,
}

/// A conversation as a provider was last sent it, with the answer it gave.
struct Sent {
    /// When it was last asked.
    at: Instant,
    /// What it was asked with (the model, the instructions, the tools).
    with: u64,
    /// The turns of `plain` it covers.
    turns: usize,
    messages: Vec<Value>,
}

/// How long what was sent is worth sending again as it was: the five minutes
/// a provider's cache lasts from the last request, less what the next
/// question takes to leave.
pub const SENT_LASTS: Duration = Duration::from_secs(290);

/// How a summary goes to the model in place of the turns it sums up.
fn summary_turns(summary: &str) -> [Value; 2] {
    [
        json!({ "role": "user", "content": format!("Summary of our conversation so far, written when it was compacted:\n\n{summary}") }),
        json!({ "role": "assistant", "content": "Understood. I'll continue from this summary." }),
    ]
}

/// `native` as the model is sent it: the summary, then the turns after it,
/// each answer after the tool rounds kept for it.
fn native_history(c: &Conversation) -> Vec<Value> {
    let (from, mut out) = match &c.compact {
        Some((upto, summary)) if *upto <= c.native.len() => (*upto, summary_turns(summary).to_vec()),
        _ => (0, Vec::new()),
    };
    for (i, turn) in c.native.iter().enumerate().skip(from) {
        if let Some(rounds) = c.rounds.get(&i) {
            out.extend(rounds.iter().cloned());
        }
        out.push(never_blank(turn));
    }
    out
}

/// What the model is told in place of a question sent as a screenshot, a file
/// or a selection alone, once only its text is left (`Chat::restore`).
const NO_TEXT: &str = "(The user sent an attachment here, with no text.)";

/// `turn` as a provider takes it: Claude's API refuses the whole request for
/// one message without content, so a chat that had one was never answered
/// again. Told on the way out only: the conversation keeps the turn as the
/// island saved it, or `Chat::holds` would not recognise it.
fn never_blank(turn: &Value) -> Value {
    let mut turn = turn.clone();
    let blank = match &turn["content"] {
        Value::String(text) => text.trim().is_empty(),
        Value::Array(blocks) => blocks.is_empty(),
        _ => false,
    };
    if blank && turn.get("tool_calls").is_none() {
        turn["content"] = json!(if turn["role"] == "user" { NO_TEXT } else { NO_ANSWER });
    }
    turn
}

/// The history the model is sent: the summary, then the turns after it.
fn compacted(turns: &[Value], compact: &Option<(usize, String)>) -> Vec<Value> {
    match compact {
        Some((upto, summary)) if *upto <= turns.len() => summary_turns(summary).into_iter().chain(turns[*upto..].iter().cloned()).collect(),
        _ => turns.to_vec(),
    }
}

/// One CLI's session in a chat, and what of the chat it has seen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct CliSession {
    /// The CLI (claude_code::PROVIDER, antigravity_cli::PROVIDER…).
    provider: String,
    id: String,
    /// How many of `plain`'s turns it has seen: the ones after were answered
    /// by another provider, and go to it as text when its CLI answers again.
    seen: usize,
    /// Turns after `seen` it took part in itself, by their question's place:
    /// one of its commands (/context, /usage), which never tells it what it
    /// missed. Left out when it is told.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aside: Vec<usize>,
    /// What it wrote by itself between two turns (`Chat::add_own`) once
    /// another provider had answered: joined to that answer, by its place.
    /// Left out of that answer when it is told: it knows its own words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    own: Vec<(usize, String)>,
}

/// The chat's CLI sessions, as the island keeps them with the chat
/// (`Chat::cli_state`, given back to `Chat::restore`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct CliState {
    /// The CLI that answered last: its session is `Chat::cli_session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<String>,
    #[serde(default)]
    sessions: Vec<CliSession>,
}

impl CliState {
    fn of(&self, provider: &str) -> Option<&CliSession> {
        self.sessions.iter().find(|s| s.provider == provider)
    }

    fn of_mut(&mut self, provider: &str) -> Option<&mut CliSession> {
        self.sessions.iter_mut().find(|s| s.provider == provider)
    }

    /// A saved state that fits `turns` turns: places past them dropped, a
    /// count past them cut. None for anything else (a chat saved before, a
    /// state that is not one).
    fn parse(saved: &str, turns: usize) -> Option<CliState> {
        let mut state: CliState = serde_json::from_str(saved).ok()?;
        state.sessions.retain(|s| is_cli(&s.provider) && !s.id.is_empty());
        let mut seen_providers = std::collections::HashSet::new();
        state.sessions.retain(|s| seen_providers.insert(s.provider.clone()));
        for s in &mut state.sessions {
            s.seen = s.seen.min(turns) & !1;
            let seen = s.seen;
            s.aside.retain(|q| *q >= seen && q + 1 < turns && q.is_multiple_of(2));
            s.own.retain(|(a, text)| *a >= seen && *a < turns && a % 2 == 1 && !text.is_empty());
        }
        if state.last.as_deref().is_some_and(|last| state.of(last).is_none()) {
            state.last = None;
        }
        Some(state)
    }
}

/// `answer` without the words its CLI wrote by itself at its end (`CliSession::own`).
fn without_own(answer: &str, own: &str) -> String {
    match answer.strip_suffix(own) {
        Some(before) => before.trim_end().to_string(),
        None => answer.to_string(),
    }
}

/// What a provider needs to build one turn.
pub struct Turn {
    epoch: u64,
    provider: String,
    /// No earlier turn: the file or window context rides along with this one.
    pub first: bool,
    /// The earlier turns, in this provider's format.
    pub history: Vec<Value>,
    /// One of the CLI's commands, not a question (`Chat::begin_aside`): it
    /// tells its session nothing of what the session missed.
    aside: bool,
}

impl Chat {
    pub fn new(id: &str) -> Self {
        Chat { id: id.to_string(), ..Default::default() }
    }

    /// A chat of the tool workshop (the Tools tab's Add a tool, src/views/forge.ts):
    /// its id says so, and its answers get the workshop's instructions too.
    pub fn is_workshop(&self) -> bool {
        is_workshop(&self.id)
    }

    /// The island's id for this chat.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Where this chat's answer tells the island how it is going.
    pub fn events(&self) -> ChatEvents {
        ChatEvents { chat: self.id.clone() }
    }

    pub fn reset(&self) {
        crate::island_tools::forget_plan(&self.id);
        crate::local_profile::forget(&self.id);
        clear_mid_turn(&self.id);
        let mut c = self.inner.lock().unwrap();
        let epoch = c.epoch + 1;
        *c = Conversation { epoch, ..Default::default() };
    }

    /// Starts a turn with `provider`, converting the history if another
    /// provider answered the previous turns.
    pub fn begin(&self, provider: &str) -> Turn {
        let mut c = self.inner.lock().unwrap();
        if c.owner.as_deref() != Some(provider) {
            c.native = c.plain.clone();
            c.rounds.clear();
            // Another provider's words; none (a message read halfway through
            // an answer) leaves what was sent as it was.
            if c.owner.is_some() {
                c.sent = None;
            }
            c.owner = Some(provider.to_string());
        }
        Turn {
            epoch: c.epoch,
            provider: provider.to_string(),
            first: c.plain.is_empty(),
            history: native_history(&c),
            aside: false,
        }
    }

    /// `begin` for one of the CLI's commands (/context, /usage): its turn is
    /// kept in the chat, and its session is still told, with its next
    /// question, the turns another provider answered before it.
    pub fn begin_aside(&self, provider: &str) -> Turn {
        Turn { aside: true, ..self.begin(provider) }
    }

    /// Puts a chat from the history back: its turns as plain text, and the
    /// session to continue, if a CLI answered it (as `cli_session` gave it),
    /// with each CLI's session and what it saw (as `cli_state` gave it).
    pub fn restore(&self, turns: Vec<(String, String)>, cli_session: Option<String>, cli: Option<String>, compact: Option<(usize, String)>) {
        crate::island_tools::forget_plan(&self.id);
        crate::local_profile::forget(&self.id);
        let mut c = self.inner.lock().unwrap();
        let epoch = c.epoch + 1;
        let plain: Vec<Value> = turns
            .into_iter()
            .filter(|(role, _)| role == "user" || role == "assistant")
            .map(|(role, content)| json!({ "role": role, "content": content }))
            .collect();
        let cli = cli.as_deref().and_then(|saved| CliState::parse(saved, plain.len())).unwrap_or_else(|| {
            // A chat saved before its sessions were: its last session only,
            // which saw every turn.
            match cli_session.as_deref().map(untag_session) {
                Some((owner, id)) => CliState {
                    last: Some(owner.to_string()),
                    sessions: vec![CliSession { provider: owner.to_string(), id: id.to_string(), seen: plain.len(), ..Default::default() }],
                },
                None => CliState::default(),
            }
        });
        let compact = compact.filter(|(upto, summary)| upto.is_multiple_of(2) && *upto <= plain.len() && !summary.trim().is_empty());
        *c = Conversation { epoch, plain, cli, compact, ..Default::default() };
    }

    /// Whether this conversation is the one the island saved, `turns` and
    /// `compact` as `restore` takes them: the same questions and answers,
    /// and the same summary. Rust's then knows more than the saved text (a
    /// local model's tool rounds, a dropped file's text), and is kept.
    pub fn holds(&self, turns: &[(String, String)], compact: &Option<(usize, String)>) -> bool {
        let c = self.inner.lock().unwrap();
        let saved: Vec<&(String, String)> = turns.iter().filter(|(role, _)| role == "user" || role == "assistant").collect();
        if saved.is_empty() || saved.len() != c.plain.len() || compact != &c.compact {
            return false;
        }
        saved.iter().zip(&c.plain).all(|((role, text), turn)| {
            let held = turn["content"].as_str().unwrap_or("");
            // A question with a file or a window keeps it in front ("File: notes.txt", plain_question).
            turn["role"] == role.as_str() && (held.trim() == text.trim() || (role == "user" && held.trim_end().ends_with(&format!("\n\n{}", text.trim()))))
        })
    }

    /// An edited message: the conversation goes back to its first `keep` turns
    /// and continues from there. What came after is forgotten, and so is the
    /// Claude Code session, which remembers every turn: the next one starts
    /// afresh with the kept turns carried as text. The folders and files that
    /// came with the dropped turns go with them; those of the kept ones stay.
    pub fn rewind(&self, keep: usize) {
        // The island drops the plan the dropped answers made (src/island/plan.ts).
        crate::island_tools::forget_plan(&self.id);
        crate::local_profile::forget(&self.id);
        let mut c = self.inner.lock().unwrap();
        c.epoch += 1;
        c.files.retain(|(_, _, turn)| *turn < keep);
        c.cli_dirs.retain(|(_, turn)| *turn < keep);
        c.plain.truncate(keep);
        if c.compact.as_ref().is_some_and(|(upto, _)| keep < *upto) {
            c.compact = None;
        }
        c.native.truncate(keep);
        c.rounds.retain(|answer, _| *answer < keep);
        c.sent = None;
        if c.native.len() != c.plain.len() {
            c.owner = None; // rebuilt from the plain turns on the next one
        }
        c.cli = CliState::default();
    }

    /// /compact: what the model would be sent now, as text to sum up, and
    /// how many turns that is; None with nothing new since the last summary.
    pub fn to_compact(&self) -> Option<(usize, String)> {
        let c = self.inner.lock().unwrap();
        // Whole questions and answers: a question left with no answer (it
        // failed, or was stopped, in a chat opened again) is not summed up.
        let upto = c.plain.len() & !1;
        if upto == 0 || c.compact.as_ref().is_some_and(|(at, _)| *at == upto) {
            return None;
        }
        let mut text = String::new();
        for turn in compacted(&c.plain[..upto], &c.compact) {
            let who = if turn["role"] == "user" { "User" } else { "Assistant" };
            text.push_str(&format!("{who}: {}\n\n", turn["content"].as_str().unwrap_or("")));
        }
        Some((upto, text))
    }

    /// How long the history sent to the model is, in characters (for the
    /// ring's estimate after a compaction).
    pub fn history_chars(&self) -> usize {
        self.history().iter().map(|t| t.to_string().len()).sum()
    }

    /// The history the next question goes with, as the model is sent it.
    fn history(&self) -> Vec<Value> {
        let c = self.inner.lock().unwrap();
        if c.owner.is_some() { native_history(&c) } else { compacted(&c.plain, &c.compact) }
    }

    /// How long the history sent to the model is now, and would be with the
    /// first `upto` turns summed up as `summary` (characters). What goes is
    /// what is measured: a local model's turns as they went, a dropped file's
    /// text in its question, not the plain text `to_compact` sums up.
    pub fn chars_if_compacted(&self, upto: usize, summary: &str) -> (usize, usize) {
        let c = self.inner.lock().unwrap();
        let turns = if c.owner.is_some() { &c.native } else { &c.plain };
        let len = |v: Vec<Value>| v.iter().map(|t| t.to_string().len()).sum::<usize>();
        (len(compacted(turns, &c.compact)), len(compacted(turns, &Some((upto, summary.to_string())))))
    }

    /// The summary of the first `upto` turns goes to the model in their place.
    #[cfg(test)]
    pub fn set_compact(&self, upto: usize, summary: String) {
        let epoch = self.epoch();
        self.set_compact_since(epoch, upto, summary);
    }

    /// Bumped by every reset, rewind and restore: turns counted before it
    /// changed may not be the conversation's any more.
    pub fn epoch(&self) -> u64 {
        self.inner.lock().unwrap().epoch
    }

    /// `set_compact`, only if the conversation is still the one of `epoch`
    /// (no new chat, no edited message, no chat from the history since the
    /// turns were read): whether the summary was kept.
    pub fn set_compact_since(&self, epoch: u64, upto: usize, summary: String) -> bool {
        let mut c = self.inner.lock().unwrap();
        if c.epoch != epoch || upto > c.plain.len() || !upto.is_multiple_of(2) {
            return false;
        }
        c.compact = Some((upto, summary));
        c.sent = None;
        true
    }

    /// How many plain turns the conversation holds.
    pub fn turns(&self) -> usize {
        self.inner.lock().unwrap().plain.len()
    }

    /// Remembers a file the user added to this chat, with the turn it went with.
    pub fn note_file(&self, name: &str, path: &str, turn: usize) {
        let mut c = self.inner.lock().unwrap();
        if !c.files.iter().any(|(_, p, _)| p == path) {
            c.files.push((name.to_string(), path.to_string(), turn));
            let excess = c.files.len().saturating_sub(8);
            c.files.drain(..excess);
        }
        // Added again: the AI may use it again.
        c.forgotten.retain(|(_, p)| p != path);
    }

    /// The files added in this chat, oldest first: each one in the chat's
    /// own folder of the inbox (files.rs adopt), the one its CLI reads.
    pub fn files(&self) -> Vec<(String, String)> {
        self.inner.lock().unwrap().files.iter().map(|(name, path, _)| (name.clone(), path.clone())).collect()
    }

    /// The × of one of the chat's files: it is no longer told to a fresh
    /// session, and the next question asks the AI to leave it alone. `name`
    /// matches the inbox's copy of a file the AI read where it is.
    pub fn forget_file(&self, name: &str, path: &str) {
        let mut c = self.inner.lock().unwrap();
        let same = |n: &str, p: &str| p.eq_ignore_ascii_case(path) || (!name.is_empty() && n.eq_ignore_ascii_case(name));
        c.files.retain(|(n, p, _)| !same(n, p));
        if !c.forgotten.iter().any(|(n, p)| same(n, p)) {
            c.forgotten.push((name.to_string(), path.to_string()));
            let excess = c.forgotten.len().saturating_sub(32);
            c.forgotten.drain(..excess);
        }
    }

    /// What the next question says about the files taken out of the context; "" for none.
    pub fn forgotten_note(&self) -> String {
        forgotten_text(&self.inner.lock().unwrap().forgotten)
    }

    /// The question that carried `forgotten_note` went: it is not said again.
    pub fn told_forgotten(&self, note: &str) {
        let mut c = self.inner.lock().unwrap();
        if !note.is_empty() && forgotten_text(&c.forgotten) == note {
            c.forgotten.clear();
        }
    }

    /// A new Stop for the turn that starts now.
    pub fn arm(&self) -> Arc<Stop> {
        let stop = Arc::new(Stop::default());
        *self.stop.lock().unwrap() = stop.clone();
        stop
    }

    /// The Stop of the current turn.
    pub fn stopper(&self) -> Arc<Stop> {
        self.stop.lock().unwrap().clone()
    }

    /// The Stop button: ends the turn being answered, if there is one.
    pub fn stop(&self) {
        self.stopper().stop();
    }

    /// Runs `work` unless Stop is pressed first: then it is dropped (an HTTP
    /// request with it, which closes the connection) and the result is None.
    pub async fn unless_stopped<F: Future>(&self, work: F) -> Option<F::Output> {
        let stop = self.stopper();
        let mut work = std::pin::pin!(work);
        let mut stopped = std::pin::pin!(stop.wait());
        std::future::poll_fn(|cx| {
            if let Poll::Ready(out) = work.as_mut().poll(cx) {
                return Poll::Ready(Some(out));
            }
            stopped.as_mut().poll(cx).map(|_| None)
        })
        .await
    }

    /// The CLI session that answered this conversation last, as the island
    /// keeps it with the chat (`restore` takes it back): Claude Code's id as it
    /// is, as chats were saved before; another CLI's tagged with its provider.
    pub fn cli_session(&self) -> Option<String> {
        let c = self.inner.lock().unwrap();
        let session = c.cli.of(c.cli.last.as_deref()?)?;
        Some(if session.provider == claude_code::PROVIDER { session.id.clone() } else { format!("{}:{}", session.provider, session.id) })
    }

    /// Every CLI session of the chat and what each saw, as the island keeps
    /// it with the chat (`restore` takes it back); None without one.
    pub fn cli_state(&self) -> Option<String> {
        let c = self.inner.lock().unwrap();
        (!c.cli.sessions.is_empty()).then(|| serde_json::to_string(&c.cli).unwrap_or_default())
    }

    /// The session `provider` resumes: its own only, never another CLI's.
    pub fn cli_session_for(&self, provider: &str) -> Option<String> {
        let c = self.inner.lock().unwrap();
        c.cli.of(provider).map(|s| s.id.clone())
    }

    /// The turns `provider`'s own session has not seen, as plain text turns:
    /// those another provider (an API one, another CLI) answered since that
    /// CLI last did, without its own commands and its own words. None without
    /// a session of its own (it then gets the whole conversation, `Turn::history`).
    pub fn cli_unseen(&self, provider: &str) -> Vec<Value> {
        let c = self.inner.lock().unwrap();
        let Some(session) = c.cli.of(provider) else { return Vec::new() };
        let mut turns = Vec::new();
        for (at, turn) in c.plain.iter().enumerate().skip(session.seen) {
            let question = at - at % 2;
            if session.aside.contains(&question) {
                continue;
            }
            let mut turn = turn.clone();
            // Each joined the end: taken off from the last one back.
            for (_, own) in session.own.iter().rev().filter(|(a, _)| *a == at) {
                let text = turn["content"].as_str().map(|t| without_own(t, own));
                if let Some(text) = text {
                    turn["content"] = Value::String(text);
                }
            }
            turns.push(turn);
        }
        turns
    }

    /// The folders Claude Code may read in this chat, with `shared` added.
    pub fn cli_dirs(&self, shared: Option<String>) -> Vec<String> {
        let mut c = self.inner.lock().unwrap();
        if let Some(dir) = shared.filter(|d| !c.cli_dirs.iter().any(|(have, _)| have == d)) {
            let turn = c.plain.len();
            c.cli_dirs.push((dir, turn));
            let excess = c.cli_dirs.len().saturating_sub(8);
            c.cli_dirs.drain(..excess);
        }
        c.cli_dirs.iter().map(|(dir, _)| dir.clone()).collect()
    }

    /// Remembers the CLI session of `turn`, unless the chat was reset since.
    pub fn set_cli_session(&self, turn: &Turn, id: &str) {
        let mut c = self.inner.lock().unwrap();
        if c.epoch != turn.epoch {
            return;
        }
        c.cli.last = Some(turn.provider.clone());
        let seen = c.plain.len();
        match c.cli.of_mut(&turn.provider) {
            // A command in the same session: it was told nothing new.
            Some(session) if turn.aside && session.id == id => {}
            // It was given every turn before this one (as text, those it had not seen).
            Some(session) => *session = CliSession { provider: turn.provider.clone(), id: id.to_string(), seen, ..Default::default() },
            None => c.cli.sessions.push(CliSession { provider: turn.provider.clone(), id: id.to_string(), seen, ..Default::default() }),
        }
    }

    /// Claude Code answered by itself between two turns of `session` (a command
    /// it left running in the background ended): its answer joins the last
    /// one, so the turns still go question, answer (the island joins it the
    /// same way, src/core/chats.ts `joinOwnAnswer`). Nothing once the chat left
    /// that session (a new chat, an edited message) or `provider`.
    pub fn add_own(&self, provider: &str, session: Option<&str>, answer: &str) {
        let mut c = self.inner.lock().unwrap();
        let turns = c.plain.len();
        let Some(own) = c.cli.of_mut(provider).filter(|s| session == Some(s.id.as_str())) else { return };
        // Another provider answered last: its session knows its own words,
        // and is not told them again as that provider's.
        let last_is_its_own = own.seen == turns || own.aside.contains(&turns.saturating_sub(2));
        if !last_is_its_own && turns > 0 {
            own.own.push((turns - 1, answer.to_string()));
        }
        join_own(&mut c.plain, answer);
        if c.owner.as_deref() == Some(provider) {
            join_own(&mut c.native, answer);
        }
    }

    /// Records a finished turn: the user message and the answer in the
    /// provider's format, and their plain text. Only a successful turn is
    /// recorded, so the history always matches what the model saw.
    pub fn commit(&self, turn: &Turn, user: Value, assistant: Value, user_text: &str, answer: &str) {
        self.commit_with_rounds(turn, user, Vec::new(), assistant, user_text, answer);
    }

    /// `commit`, with the tool rounds that led to the answer kept for the
    /// model to see again before it (a local model's, `Conversation::rounds`).
    pub fn commit_with_rounds(&self, turn: &Turn, user: Value, rounds: Vec<Value>, assistant: Value, user_text: &str, answer: &str) {
        let mut c = self.inner.lock().unwrap();
        if c.epoch != turn.epoch || c.owner.as_deref() != Some(turn.provider.as_str()) {
            return;
        }
        if !rounds.is_empty() {
            let at = c.native.len() + 1;
            c.rounds.insert(at, rounds);
        }
        c.sent = None;
        c.native.push(user);
        c.native.push(assistant);
        let question = c.plain.len();
        c.plain.push(json!({ "role": "user", "content": user_text }));
        c.plain.push(json!({ "role": "assistant", "content": answer }));
        let turns = c.plain.len();
        if let Some(session) = c.cli.of_mut(&turn.provider) {
            if !turn.aside || session.seen == question {
                session.seen = turns;
            } else {
                // A command while it still misses turns: they go with its next question.
                session.aside.push(question);
            }
        }
    }

    /// Keeps the conversation as `turn`, just committed, sent it at `at`, its
    /// answer last: the next question goes after these very messages, which the
    /// provider then reads from its cache. What `commit_with_rounds` keeps is
    /// shorter (no reasoning, no pictures, long results cut), so after a turn
    /// of tools the provider would read it all again. `with`: what it was
    /// asked with.
    pub fn keep_sent(&self, turn: &Turn, with: u64, at: Instant, messages: Vec<Value>) {
        let mut c = self.inner.lock().unwrap();
        if c.epoch == turn.epoch && c.owner.as_deref() == Some(turn.provider.as_str()) {
            c.sent = Some(Sent { at, with, turns: c.plain.len(), messages });
        }
    }

    /// The conversation as it was last sent, for a question asked `with` the
    /// same model, instructions and tools while the cache lasts; None once it
    /// is over, or when the conversation changed since.
    pub fn sent_again(&self, with: u64) -> Option<Vec<Value>> {
        let c = self.inner.lock().unwrap();
        c.sent.as_ref().filter(|s| s.with == with && s.turns == c.plain.len() && s.at.elapsed() < SENT_LASTS).map(|s| s.messages.clone())
    }

    /// Lets go of what was sent once its cache is over: it may hold pictures.
    pub fn forget_sent(&self) {
        let mut c = self.inner.lock().unwrap();
        if c.sent.as_ref().is_some_and(|s| s.at.elapsed() >= SENT_LASTS) {
            c.sent = None;
        }
    }

    /// Rewrites the last committed `(user, assistant)` pair in `plain` to
    /// reflect mid-turn user messages delivered during the turn, preserving
    /// strictly alternating `user`/`assistant` turns.
    fn apply_mid_turn(&self, delivered: &[DeliveredMail], final_suffix: &str) {
        if delivered.is_empty() {
            return;
        }
        let mut c = self.inner.lock().unwrap();
        let old_len = c.plain.len();
        if old_len < 2 {
            return;
        }
        let base_user = c.plain[old_len - 2]["content"].as_str().unwrap_or("").to_string();
        let mut pending_user = base_user;
        let mut expanded: Vec<Value> = Vec::new();
        for batch in delivered {
            let joined = batch.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n");
            if !batch.prefix.is_empty() {
                expanded.push(json!({ "role": "user", "content": pending_user }));
                expanded.push(json!({ "role": "assistant", "content": batch.prefix }));
                pending_user = joined;
            } else if pending_user.is_empty() {
                pending_user = joined;
            } else {
                pending_user = format!("{pending_user}\n\n{joined}");
            }
        }
        expanded.push(json!({ "role": "user", "content": pending_user }));
        expanded.push(json!({ "role": "assistant", "content": final_suffix }));
        c.plain.truncate(old_len - 2);
        c.plain.extend(expanded);
        let new_len = c.plain.len();
        // Rebuild native from plain on the next turn so API/local providers see the exact chronological turns.
        c.owner = None;
        c.native.clear();
        c.rounds.clear();
        // What was sent has them already, where they were read.
        if let Some(sent) = c.sent.as_mut().filter(|s| s.turns == old_len) {
            sent.turns = new_len;
        }
        for session in &mut c.cli.sessions {
            if session.seen == old_len {
                session.seen = new_len;
            }
        }
    }
}

// ── Mid-turn messages (normal chats) ──────────────────────────────────────────

#[derive(Clone, Debug)]
pub(crate) struct QueuedMail {
    pub id: String,
    pub text: String,
    pub at: u64,
}

#[derive(Clone, Debug)]
struct DeliveredMail {
    prefix: String,
    items: Vec<QueuedMail>,
}

#[derive(Default)]
struct MidTurnState {
    pending: Vec<QueuedMail>,
    shown: String,
    split: usize,
    delivered: Vec<DeliveredMail>,
    /// When its turn under way began (epoch ms).
    began: u64,
    /// The messages delivered in this turn, each with the chats that read it: its own,
    /// or the parts of its work on the screen (computer_handoff.rs).
    read: Vec<(QueuedMail, Vec<String>)>,
}

impl MidTurnState {
    /// What `reader`, at work since `began`, has not read yet of what was delivered: read now.
    fn unread(&mut self, reader: &str, began: u64) -> Vec<QueuedMail> {
        let mut items = Vec::new();
        for (mail, by) in &mut self.read {
            if mail.at >= began && !by.iter().any(|r| r == reader) {
                by.push(reader.to_string());
                items.push(mail.clone());
            }
        }
        items
    }
}

static MID_TURN: Mutex<Option<HashMap<String, MidTurnState>>> = Mutex::new(None);

fn with_mid_turn<T>(f: impl FnOnce(&mut HashMap<String, MidTurnState>) -> T) -> T {
    f(MID_TURN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn char_boundary_at_or_before(s: &str, mut at: usize) -> usize {
    at = at.min(s.len());
    while at > 0 && !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Queues a message typed while `chat_id` is answering, to be delivered at its
/// next tool/step (or as the next turn if the answer finishes without another step).
pub fn queue_mid_turn(chat_id: &str, id: &str, text: &str) -> bool {
    let text = text.trim();
    if chat_id.is_empty() || id.is_empty() || text.is_empty() || crate::orchestra::is_member_chat(chat_id) {
        return false;
    }
    let queued = with_mid_turn(|map| {
        let state = map.entry(chat_id.to_string()).or_default();
        if state.pending.iter().any(|m| m.id == id) {
            return false;
        }
        state.pending.push(QueuedMail { id: id.to_string(), text: text.to_string(), at: now_ms() });
        true
    });
    if queued {
        // A call on the screen held by a pause brings it now.
        crate::computer::wake();
    }
    queued
}

/// Whether a message of the user waits for the agent of `chat_id` (a part's
/// chat counts as the one it works for): it is read before anything more is
/// done on the screen (computer.rs).
pub(crate) fn mail_waits(chat_id: &str) -> bool {
    let chat = crate::computer_handoff::shown_chat(chat_id);
    if chat.is_empty() || crate::orchestra::is_member_chat(chat) {
        return false;
    }
    with_mid_turn(|map| {
        let began = map.get(chat_id).map_or(0, |s| s.began);
        map.get(chat).is_some_and(|s| !s.pending.is_empty() || s.read.iter().any(|(m, by)| m.at >= began && !by.iter().any(|r| r == chat_id)))
    })
}

/// Removes queued message `id` of `chat_id` (Edit / Cancel) if it has not been
/// delivered yet. Returns `true` when removed, `false` if already consumed.
pub fn unqueue_mid_turn(chat_id: &str, id: &str) -> bool {
    if chat_id.is_empty() || id.is_empty() {
        return false;
    }
    with_mid_turn(|map| {
        let Some(state) = map.get_mut(chat_id) else { return false };
        let Some(at) = state.pending.iter().position(|m| m.id == id) else { return false };
        state.pending.remove(at);
        true
    })
}

/// Drops any pending mid-turn messages for `chat_id` (Stop, Reset, Close).
pub fn clear_mid_turn(chat_id: &str) {
    if chat_id.is_empty() {
        return;
    }
    with_mid_turn(|map| {
        if let Some(state) = map.get_mut(chat_id) {
            state.pending.clear();
        }
    });
}

/// Resets per-turn streaming split tracking at the start of a normal chat turn.
fn begin_mid_turn(chat_id: &str) {
    if chat_id.is_empty() || crate::orchestra::is_member_chat(chat_id) {
        return;
    }
    with_mid_turn(|map| {
        let state = map.entry(chat_id.to_string()).or_default();
        state.shown.clear();
        state.split = 0;
        state.delivered.clear();
        state.read.clear();
        state.began = now_ms();
    });
}

/// Ends per-turn tracking for `chat_id`, returning what was delivered mid-turn
/// and the committed assistant prefix already emitted before those messages.
fn finish_mid_turn(chat_id: &str) -> (Vec<DeliveredMail>, String) {
    if chat_id.is_empty() || crate::orchestra::is_member_chat(chat_id) {
        return (Vec::new(), String::new());
    }
    with_mid_turn(|map| {
        let Some(state) = map.get_mut(chat_id) else { return (Vec::new(), String::new()) };
        let split = char_boundary_at_or_before(&state.shown, state.split);
        let committed = state.shown[..split].trim().to_string();
        let delivered = std::mem::take(&mut state.delivered);
        state.read.clear();
        state.shown.clear();
        state.split = 0;
        if state.pending.is_empty() {
            map.remove(chat_id);
        }
        (delivered, committed)
    })
}

/// Notes the full text streamed so far for `chat_id` and returns the suffix
/// after the last mid-turn checkpoint so the UI streams new text below the
/// delivered user bubble.
fn note_shown(chat_id: &str, text: &str) -> String {
    if chat_id.is_empty() {
        return text.to_string();
    }
    with_mid_turn(|map| {
        let Some(state) = map.get_mut(chat_id) else { return text.to_string() };
        state.shown.clear();
        state.shown.push_str(text);
        if state.split == 0 {
            return text.to_string();
        }
        let split = char_boundary_at_or_before(text, state.split);
        state.split = split;
        text[split..].trim_start().to_string()
    })
}

/// Formats mid-turn user messages for the model (`<lumo-messages>`).
pub(crate) fn format_mid_turn(items: &[QueuedMail]) -> String {
    let body = items.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n\n");
    format!("<lumo-messages>\nWhile you were working, the user sent a new message. Read it now and take it into account before continuing:\n\n{body}\n</lumo-messages>")
}

/// Peeks pending mid-turn messages for `chat_id` without consuming them yet
/// (used by CLIs such as Codex `turn/steer` that confirm delivery asynchronously).
pub(crate) fn peek_mid_turn(chat_id: &str) -> Vec<QueuedMail> {
    if chat_id.is_empty() || crate::orchestra::is_member_chat(chat_id) {
        return Vec::new();
    }
    with_mid_turn(|map| map.get(chat_id).map(|s| s.pending.clone()).unwrap_or_default())
}

/// Marks the given `ids` as delivered mid-turn for `chat_id`, consolidates any
/// pre-step assistant text, and notifies the island (`chat-mid-turn`).
pub(crate) fn confirm_mid_turn(app: &AppHandle, chat_id: &str, ids: &[String]) -> Vec<QueuedMail> {
    deliver_mid_turn(app, chat_id, chat_id, ids)
}

/// `confirm_mid_turn`, read by the chat `reader`: `chat_id` itself, or a part of its work on the screen.
fn deliver_mid_turn(app: &AppHandle, chat_id: &str, reader: &str, ids: &[String]) -> Vec<QueuedMail> {
    if chat_id.is_empty() || ids.is_empty() || crate::orchestra::is_member_chat(chat_id) {
        return Vec::new();
    }
    let taken = with_mid_turn(|map| {
        let state = map.get_mut(chat_id)?;
        let mut items = Vec::new();
        state.pending.retain(|m| {
            if ids.contains(&m.id) {
                items.push(m.clone());
                false
            } else {
                true
            }
        });
        if items.is_empty() {
            return None;
        }
        let split = char_boundary_at_or_before(&state.shown, state.split);
        let prefix = state.shown[split..].trim().to_string();
        state.split = state.shown.len();
        state.delivered.push(DeliveredMail { prefix: prefix.clone(), items: items.clone() });
        state.read.extend(items.iter().map(|m| (m.clone(), vec![reader.to_string()])));
        Some((prefix, items))
    });
    let Some((prefix, items)) = taken else { return Vec::new() };
    for m in &items {
        crate::outside::user_said(chat_id, &m.text);
    }
    let payload: Vec<Value> = items.iter().map(|m| json!({ "id": m.id, "text": m.text, "at": m.at })).collect();
    let _ = app.emit_to(WINDOW_LABEL, "chat-mid-turn", json!({ "chat": chat_id, "prefix": prefix, "items": payload }));
    items
}

/// Drains pending mid-turn messages for a normal chat at the end of a tool step,
/// emits `chat-mid-turn` to move them into the log in chronological order, and
/// returns the `<lumo-messages>` block for the model (or empty string if none).
/// A part of the chat's work on the screen reads them as the chat would, and
/// whoever else was at work on it then (the chat itself, which waits for the
/// part, or the part) reads them at its own next step.
pub fn step_mail(app: &AppHandle, chat_id: &str) -> String {
    let chat = crate::computer_handoff::shown_chat(chat_id);
    if chat.is_empty() || crate::orchestra::is_member_chat(chat) {
        return String::new();
    }
    let (mut items, ids) = with_mid_turn(|map| {
        let began = map.get(chat_id).map_or(0, |s| s.began);
        let Some(state) = map.get_mut(chat) else { return Default::default() };
        (state.unread(chat_id, began), state.pending.iter().map(|m| m.id.clone()).collect::<Vec<String>>())
    });
    if !ids.is_empty() {
        items.extend(deliver_mid_turn(app, chat, chat_id, &ids));
    }
    if items.is_empty() { String::new() } else { format_mid_turn(&items) }
}

/// Appends any pending mid-turn messages for a normal chat to a tool's answer.
pub fn with_mid_turn_mail(app: &AppHandle, chat_id: &str, text: String) -> String {
    match step_mail(app, chat_id) {
        mail if mail.is_empty() => text,
        mail => format!("{text}\n\n{mail}"),
    }
}

/// Removes pre-step assistant text already committed before mid-turn messages,
/// leaving only what the model wrote after them.
pub(crate) fn strip_committed_prefix(full: &str, committed: &str) -> String {
    let committed = committed.trim();
    if committed.is_empty() {
        return full.to_string();
    }
    let full_trimmed = full.trim_start();
    if let Some(rest) = full_trimmed.strip_prefix(committed) {
        return rest.trim_start().to_string();
    }
    let prefix_parts: Vec<&str> = committed.split("\n\n").map(str::trim).filter(|s| !s.is_empty()).collect();
    let full_parts: Vec<&str> = full_trimmed.split("\n\n").map(str::trim).filter(|s| !s.is_empty()).collect();
    if !prefix_parts.is_empty() && full_parts.len() >= prefix_parts.len() && full_parts[..prefix_parts.len()] == prefix_parts[..] {
        return full_parts[prefix_parts.len()..].join("\n\n");
    }
    full.to_string()
}

/// `answer` added to the last turn when it is an answer in plain text.
fn join_own(turns: &mut [Value], answer: &str) {
    let Some(last) = turns.last_mut().filter(|t| t["role"] == "assistant") else { return };
    let Some(before) = last["content"].as_str() else { return };
    let joined = if before.trim().is_empty() { answer.to_string() } else { format!("{before}\n\n{answer}") };
    last["content"] = Value::String(joined);
}

/// The line in front of a question about the files the user took out of the
/// chat's context; "" for none.
fn forgotten_text(files: &[(String, String)]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut out = String::from("The user removed these files from this chat's context. Don't read, use or mention them any more unless they attach them again:\n");
    for (name, path) in files {
        let name = crate::screen::clip_title(name);
        if path.is_empty() || path == &name {
            out.push_str(&format!("- {name}\n"));
        } else {
            out.push_str(&format!("- {name}: {path}\n"));
        }
    }
    out.push('\n');
    out
}

/// The events of one chat's answer, tagged with its id: the island shows them
/// only while that chat is on screen.
#[derive(Clone)]
pub struct ChatEvents {
    chat: String,
}

/// What a provider's stream brings, in order.
pub enum News<'a> {
    /// The answer's text so far.
    Text(&'a str),
    /// The model reasons, or writes a tool's call: nothing of it shows, and it can take long.
    Doing(crate::claude_code::Activity),
}

impl ChatEvents {
    /// The events of the chat `chat`, with no `Chat` at hand.
    pub fn new(chat: &str) -> Self {
        ChatEvents { chat: chat.to_string() }
    }

    /// The text of the answer written so far.
    pub fn delta(&self, app: &AppHandle, text: &str) {
        let shown = if crate::orchestra::is_member_chat(&self.chat) {
            crate::orchestra::note_live(&self.chat, text)
        } else {
            note_shown(&self.chat, text)
        };
        let _ = app.emit_to(WINDOW_LABEL, "chat-delta", json!({ "chat": self.chat, "text": shown }));
    }

    /// What the answer is doing while no text shows (claude_code.rs Activity).
    pub fn activity(&self, app: &AppHandle, activity: impl Serialize) {
        let _ = app.emit_to(WINDOW_LABEL, "chat-activity", json!({ "chat": self.chat, "activity": activity }));
    }

    /// The island's id of the chat.
    pub fn chat_id(&self) -> &str {
        &self.chat
    }

    /// The answer moved just now: its sign of life (chat_agents.rs), once a second at most.
    pub fn signal(&self, app: &AppHandle) {
        crate::chat_agents::signal(app, &self.chat);
    }

    /// Every agent of the answer's CLI that changed (chat_agents.rs).
    pub fn agents(&self, app: &AppHandle, agents: &mut crate::chat_agents::Agents) {
        crate::chat_agents::emit_changed(app, &self.chat, agents);
    }

    /// A file the answer read, edited or created (claude_code.rs FileTouch):
    /// the chat lists it, and may open it from now on (chat_files.rs).
    pub fn file(&self, app: &AppHandle, file: &claude_code::FileTouch) {
        crate::chat_files::remember(&file.path);
        // A CLI member of an orchestra: who changes which file (orchestra.rs).
        crate::orchestra::touched(app, &self.chat, file.kind, &file.path);
        // In the chat's folder of copies, a file the AI made stays made (workspace.rs).
        let kind = crate::workspace::kind_for(&self.chat, file.kind, &file.path);
        let _ = app.emit_to(WINDOW_LABEL, "chat-file", json!({ "chat": self.chat, "kind": kind, "path": file.path }));
    }
}

// ── Every chat ────────────────────────────────────────────────────────────────

/// The chats Rust holds a conversation for, by the island's chat id: the one
/// on screen, and those still being answered in the background after the user
/// moved to another one. Each has its own Stop, so answers never mix.
#[derive(Default)]
pub struct Chats {
    map: Mutex<HashMap<String, Arc<Chat>>>,
    /// Chats loaded to be answered off screen (load), held until their
    /// message goes (unpin): another chat's focus meanwhile keeps them.
    pinned: Mutex<HashMap<String, Arc<Chat>>>,
    /// The chats last on screen, newest first: kept when another one comes
    /// on screen, so going back to one finds what a local model read and ran
    /// for it (`Chat::holds`), not its plain text only.
    recent: Mutex<std::collections::VecDeque<String>>,
}

/// How many chats that were on screen, besides the one there now, Rust keeps
/// a conversation for. A local model's can hold a few hundred KB of tool rounds.
const KEPT_CHATS: usize = 3;

impl Chats {
    /// The chat with this id; a fresh one when Rust has none yet.
    pub fn get(&self, id: &str) -> Arc<Chat> {
        let mut map = self.map.lock().unwrap();
        map.entry(id.to_string()).or_insert_with(|| Arc::new(Chat::new(id))).clone()
    }

    /// The chat with this id, if Rust still holds it.
    pub fn find(&self, id: &str) -> Option<Arc<Chat>> {
        self.map.lock().unwrap().get(id).cloned()
    }

    /// The chat on screen is now `id`: the others are forgotten once no
    /// answer holds them (an answer being written keeps its chat alive, and
    /// commits to it, until it is done), but for the `KEPT_CHATS` last on screen.
    pub fn focus(&self, id: &str) -> Arc<Chat> {
        // On screen now: no longer only held for a message off screen.
        self.unpin(id);
        let recent = {
            let mut recent = self.recent.lock().unwrap();
            recent.retain(|k| k != id);
            recent.push_front(id.to_string());
            recent.truncate(KEPT_CHATS + 1);
            recent.clone()
        };
        let mut map = self.map.lock().unwrap();
        map.retain(|k, chat| k == id || Arc::strong_count(chat) > 1 || recent.contains(k));
        map.entry(id.to_string()).or_insert_with(|| Arc::new(Chat::new(id))).clone()
    }

    /// The chat with this id, made when Rust has none, without forgetting the
    /// others as focus does: a chat loaded to be answered off screen. Whether
    /// it was just made (Rust held no conversation for it).
    pub fn load(&self, id: &str) -> (Arc<Chat>, bool) {
        let (chat, made) = {
            let mut map = self.map.lock().unwrap();
            match map.entry(id.to_string()) {
                std::collections::hash_map::Entry::Occupied(held) => (held.get().clone(), false),
                std::collections::hash_map::Entry::Vacant(none) => (none.insert(Arc::new(Chat::new(id))).clone(), true),
            }
        };
        // Held until its message goes, so a focus in between does not forget it.
        self.pinned.lock().unwrap().insert(id.to_string(), chat.clone());
        (chat, made)
    }

    /// The message of a chat loaded off screen went (its answer holds it now).
    pub fn unpin(&self, id: &str) {
        self.pinned.lock().unwrap().remove(id);
    }

    /// The Stop button of one chat; the others keep being answered. The
    /// models at work on its screen for it stop too (computer_handoff.rs).
    pub fn stop(&self, id: &str) {
        let chat = self.map.lock().unwrap().get(id).cloned();
        if let Some(chat) = chat {
            chat.stop();
        }
        crate::computer_handoff::stop(id);
    }
}

// ── System prompt ─────────────────────────────────────────────────────────────

/// How any model sets a timer on the island: Lumo starts it from that line and
/// hides it (src/core/compact.ts takeTimers). Plain words only: it also goes
/// on Claude Code's command line.
macro_rules! timer_note {
    () => {
        "Lumo can show a timer on the island. When the user asks for a timer or to be reminded in some time, write on a line of its own [[timer 10m: what it is for]], with the length as 90s, 10m or 1h30m, and say in a few words that it is set; Lumo starts it and hides that line. Only when they ask for one."
    };
}
/// `timer_note`, for the models that have Lumo's set_timer tool
/// (island_tools.rs): the tool first, the line when it is missing. Plain words
/// only: it also goes on the CLIs' command lines.
macro_rules! timer_tool_note {
    () => {
        "Lumo can show a timer on the island. When the user asks for a timer or to be reminded in some time, call Lumo's set_timer tool and say in a few words that it is set; only when they ask for one. If that tool is missing or fails, write instead on a line of its own [[timer 10m: what it is for]], with the length as 90s, 10m or 1h30m."
    };
}
pub(crate) use timer_tool_note;

/// How the CLIs that can act (Claude Code, Antigravity) wait for GitHub
/// without holding the turn open: Lumo's listen, stop_listening and
/// list_listening tools (island_tools.rs), or the `[[listen …]]` line without
/// them. Lumo keeps the watch (listen.rs) and hides that line
/// (src/core/listen.ts). Plain words only: it goes on the command line.
macro_rules! listen_tool_note {
    () => {
        " When the user wants something done or to be told once something happens to a pull request on GitHub (its checks finish, it is approved, ready to merge, merged or closed), never wait, sleep or poll for it yourself: call Lumo's listen tool with source github.pr, the real owner/repository#number as target, the event, and what to do then (left out when they only want to be told); with mode every for checks or green it fires again for each new commit, until the pull request is merged or closed; say in a few words that Lumo will listen once the user confirms (they click Listen), and end your answer. The same goes for this PC: source fs with a file or folder's full path as target (created, changed, deleted, or download for a finished download in it), source process with a program's executable name (started, exited) or a port number (port_open, port_closed), source web with a public https link (changed, up, down, contains with the text to wait for, or gone with the text that must go); any of them can use mode every. On a pull request it also hears each new comment, review, request for changes or commit (events comment, review, changes, commit). The rest of GitHub too: an issue or a repository's issues (github.issue), a branch's commits and checks (github.branch, target owner/repository@branch), a workflow's runs (github.workflow, with the workflow's name as text), releases and tags (github.release), deployments (github.deploy), the user's notifications (github.notifications), security alerts (github.security), discussions (github.discussion), stars and forks (github.stars). Lumo can also listen to the inbox (source email: new, from, subject), the user's services and calendar (source service), Windows itself (notifications, battery, network, USB drives, the user coming back), coding agents (source agent: finished, permission, failed), a webhook on this PC and the user's own tools: the listen tool says how. Lumo watches and tells the user; with something to do, it then sends you a message in this chat starting with GitHub: (Lumo: for this PC) that says what happened and what you meant to do, and you do it then, asking for permissions as usual. If what happened is not what you waited for (the checks failed, it was closed, it has conflicts), do not do it: tell the user what happened, and fix it only if they asked you to. To merge once it is ready, listen for ready with the merge as what to do then; a merge you start yourself is done at once, so tell the user right away. Never run a command that waits, such as gh pr checks --watch, gh run watch or a sleep loop: Lumo stops it. To stop listening, call stop_listening; list_listening says what Lumo listens to. If those tools are missing or fail, write instead, as plain text on a line of its own at the end of your answer, [[listen owner/repo#123 event: what to do then]] (or [[listen owner/repo#123 every checks: what to do then]]) or [[unlisten owner/repo#123]]; on this PC, [[listen fs C:\\Users\\name\\Downloads every download: what to do then]], [[listen process node.exe exited]] or [[unlisten web https://example.com/page]]; on the rest of GitHub, [[listen github.branch owner/repo@main every red: what to do then]], with a target that has spaces in double quotes, and after contains or gone the text in double quotes, as a workflow's name, a label or an environment on GitHub."
    };
}
pub(crate) use listen_tool_note;

/// What the chat's API providers (claude.rs, openai_compat.rs) are told of
/// their tools besides the timer: listening, plan tracking, PC/CLI tools,
/// GitHub, and email tools. The same for every question, or the provider
/// would read the whole conversation again instead of its cache: the working
/// folder, which changes, goes with the question (`cwd_note`).
pub fn api_tools_note(mail: &str) -> String {
    let mut note = listen_tool_note!().to_string();
    note.push_str(" Before starting a task of more than one step, call update_plan with the steps (first step in_progress, the rest pending), and call update_plan again as each step finishes so Lumo's Plan island tracks your progress.");
    note.push_str(" On this Windows PC you have full CLI-grade tools: pc_read (read files with line numbers, list folders, read PDFs, and inspect images png/jpg/jpeg/webp/gif visually), pc_write (write whole files), pc_edit (targeted edits), pc_glob (find files by glob pattern), pc_grep (search text/regex across files), pc_run (run cmd or PowerShell commands, including background jobs), and pc_stop (stop or list background commands).");
    note.push_str(" Relative paths, pc_glob, pc_grep and pc_run start from the active working folder (cwd): Lumo's note in the user's message names it, and a later note replaces it when it changes.");
    if crate::github_tools::enabled() {
        note.push_str(crate::github_tools::NOTE);
    }
    if !mail.is_empty() {
        note.push_str(" The user's email: Lumo's email tools (mail_recent, mail_search, mail_read, mail_attachment, mail_folders) read their mailbox, every folder, read or unread mail alike, and the files attached. Use them for any question about email, and never say there is no email before looking.");
        if mail.contains("mailsend") {
            note.push_str(" To send one, answer one in its conversation or forward one, use mail_send, mail_reply or mail_forward: the user sees the email on a card and it goes only if they click Send; mail_draft saves one in their Drafts.");
        } else {
            note.push_str(" You can't send email: write a draft for the user to send themselves.");
        }
        if mail.contains("mailmanage") {
            note.push_str(" Use mail_mark, mail_move, mail_archive and mail_trash only when the user asks: each change is a card the user approves.");
        }
    }
    note
}

/// How the note of the working folder begins (`cwd_note`).
const CWD_NOTE: &str = "(Lumo: active working folder (cwd): ";

/// The working folder of `chat_id` as its next question says it to a model
/// called by its API; None when `history` says it already, and no other since.
pub fn cwd_note(chat_id: &str, history: &[Value]) -> Option<String> {
    let note = format!("{CWD_NOTE}{})", crate::pc_tools::chat_cwd(chat_id).display());
    let said = |text: &str| text.lines().next().filter(|line| line.starts_with(CWD_NOTE)).map(str::to_string);
    let last = history.iter().rev().filter(|m| m["role"] == "user").find_map(|m| match &m["content"] {
        Value::String(text) => said(text),
        Value::Array(blocks) => blocks.iter().rev().filter_map(|b| b["text"].as_str()).find_map(said),
        _ => None,
    });
    (last.as_deref() != Some(note.as_str())).then_some(note)
}

/// More of a CLI's text added to `shown`, everything the turn wrote so far.
/// `new`: `text` starts a message (one after a tool, or a step of its own),
/// a paragraph of its own after those before; it stays set while only
/// blank space came. What showed is never taken back: a sentence written
/// before a tool stays on the island once the next one comes, as an API's.
pub fn add_shown(shown: &mut String, text: &str, new: &mut bool) {
    if !*new {
        shown.push_str(text);
        return;
    }
    let text = text.trim_start();
    if text.is_empty() {
        return;
    }
    *new = false;
    shown.truncate(shown.trim_end().len());
    if !shown.is_empty() {
        shown.push_str("\n\n");
    }
    shown.push_str(text);
}

/// The messages of a turn, one paragraph each, as the island showed them
/// (`add_shown`).
pub fn join_shown<'a>(messages: impl IntoIterator<Item = &'a str>) -> String {
    messages.into_iter().map(str::trim).filter(|m| !m.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// If `text` starts with the same non-empty lines as `prefix` (ignoring blank
/// lines and leading/trailing spaces on each line), returns the trimmed tail
/// of `text` after those lines (`""` when nothing follows).
fn strip_prefix_lines<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let mut want = prefix.lines().map(str::trim).filter(|l| !l.is_empty()).peekable();
    want.peek()?;
    let mut rest = text;
    for expected in want {
        loop {
            if rest.is_empty() {
                return None;
            }
            let (line, after) = match rest.find('\n') {
                Some(i) => (&rest[..i], &rest[i + 1..]),
                None => (rest, ""),
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                rest = after;
                continue;
            }
            if trimmed != expected {
                return None;
            }
            rest = after;
            break;
        }
    }
    Some(rest.trim())
}

/// The answer of a CLI's turn: everything it wrote (`shown`), its last
/// message as the CLI gave it at the end (`last`, its `result`) in place of
/// the one streamed (`writing`). Claude Code gives only its last message,
/// whereas Antigravity CLI (`agy`) can join every step in `result.response`
/// with a single `\n`: `strip_prefix_lines` avoids duplicating earlier steps
/// and keeps the `\n\n` paragraph breaks from `shown`.
pub fn turn_answer(shown: &str, writing: &str, last: &str) -> String {
    let (shown, last) = (shown.trim(), last.trim());
    if last.is_empty() || shown.ends_with(last) {
        return shown.to_string();
    }
    if let Some(extra) = strip_prefix_lines(last, shown) {
        return if extra.is_empty() { shown.to_string() } else { format!("{shown}\n\n{extra}") };
    }
    let earlier = shown.strip_suffix(writing.trim()).unwrap_or(shown).trim_end();
    if earlier.is_empty() {
        return last.to_string();
    }
    match strip_prefix_lines(last, earlier) {
        Some("") => shown.to_string(),
        Some(tail) => format!("{earlier}\n\n{tail}"),
        None => format!("{earlier}\n\n{last}"),
    }
}

/// `answer`, with the lines for Lumo (`[[timer …]]`, `[[listen …]]`,
/// `[[unlisten …]]`) that were written earlier in the turn, in a message
/// before a tool call, added back: the CLIs return only their last message.
pub fn keep_lumo_lines(answer: String, said: &str) -> String {
    let mut out = answer;
    for marker in lumo_markers(said) {
        if !out.contains(marker) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(marker);
            out.push('\n');
        }
    }
    out
}

/// The `[[timer …]]`, `[[listen …]]` and `[[unlisten …]]` in `text`, wherever
/// they were written: on a line of their own, in a sentence or in backticks.
fn lumo_markers(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let tail = &rest[start..];
        let Some(end) = tail[2..].find("]]").map(|e| e + 4) else { break };
        let marker = &tail[..end];
        let word = marker[2..].trim_start().to_ascii_lowercase();
        // `[[listen]]`, `[[listen …]]`: the marker named in a sentence, not used.
        let ours = ["timer", "listen", "unlisten"].iter().any(|w| {
            word.starts_with(w)
                && word[w.len()..].starts_with(|c: char| c.is_whitespace() || c == ']')
                && !matches!(word[w.len()..].trim_end_matches(']').trim(), "" | "…" | "...")
        });
        if ours && !marker[2..end - 2].contains("[[") {
            found.push(marker);
            rest = &tail[end..];
        } else {
            // One `[` on only: `[[[timer …]]` holds a marker one further in.
            rest = &tail[1..];
        }
    }
    found
}

/// How to write math, for every provider that answers in the chat: the island
/// draws standard LaTeX, and a macro from the user's own files (`\dd`) would
/// show as its name.
macro_rules! math_note {
    () => {
        " Write math as $…$ or $$…$$ with standard LaTeX commands only: never macros defined in the user's own files, even when quoting them."
    };
}
pub(crate) use math_note;

/// The chat's rich blocks, for every provider that answers in the chat
/// (src/views/markdown.ts and src/views/rich read them): GitHub alerts and
/// task lists, diff blocks, the lumo-checklist, lumo-steps, lumo-cards,
/// lumo-calc, lumo-plot, lumo-quiz, lumo-chart and lumo-timeline blocks, and
/// a line that is only an image. It goes with every message, so it says each
/// syntax once and as briefly as the parsers allow (about 2 300 characters,
/// some 600 tokens): what models know already (alerts, task lists, diffs,
/// images) in a few words, and the rest by its keys. Plain words only, the
/// syntax said in words where it needs `|`, `>` or `^` (`**` stands for
/// powers, which core/expr.ts reads too): it also goes on Claude Code's
/// command line when its instructions can't go in a file.
macro_rules! rich_note {
    () => {
        " Lumo draws rich blocks: use them on your own, unasked, wherever one makes the answer clearer, usually one or two per answer, never one inside another. Callouts: GitHub alerts, a quote whose first line is [!NOTE], [!TIP], [!IMPORTANT], [!WARNING] or [!CAUTION], only these five, a title optional after it, then its text, every line a quote line. Checklists: GitHub task lists; a titled one goes in a fenced block whose language is lumo-checklist, the title after it; to update one, write it again with the same title; what the user ticked comes with their next message. Code changes: diff blocks, the file path after diff. Then fenced blocks whose language is one of these, a title after it. lumo-steps, a derivation or procedure: per step ## step name, then its Markdown, often one $$…$$ line. lumo-cards, 2 to 8 things side by side: per card ## name, optional sub: subtitle and icon: an emoji or 1-2 letters and a colour (blue green amber red pink indigo cyan gray #hex) or icon: planet colour, lines - key: value, a short line of text. lumo-calc, a formula to play with: formula: TeX, lines input: symbol, name, min..max, value, unit and output: symbol, name, expression, unit, each on one line, fields separated by vertical bars; step s may follow a range; expressions in plain arithmetic, never TeX, like V/R, A*sin(w*x)+x**2 or 2*pi. lumo-plot: formula: TeX, up to six y: lines, one expression in x each, x: min..max, optional yrange: min..max, inputs as in lumo-calc, region: only when an area is asked for, the points where all its conditions hold, as y ≥ 0 and y ≤ sin(x) for the area under a curve, or x*x+y*y ≤ 1; zeros, extrema and crossings are marked, never list them. lumo-quiz, at most 10 questions: per question a line ? question, lines - wrong answer and + right answer (exactly one right), a quote line explaining it, = a few words naming it. lumo-chart, bar or line before the title: optional unit: and series: A, B, then a line per label, as Q1: 1200, 1450, the label, a colon and its values in the order of the series. lumo-timeline: lines date name: detail, dates as 1947, 1971-11 or 2026-11-08; mostly from..to ranges make it a plan, its single dates deadlines; in a history a range is an event that lasted. A picture: a line ![what it shows](https://…), the real address of an image file on any site, one a search found or one you are sure of (Wikimedia Commons is the surest), never one made up."
    };
}
pub(crate) use rich_note;

/// A file named in an answer, for every provider that answers in the chat:
/// a link to its whole path, which the island makes a button that opens it
/// (src/views/file-links.ts, chat_files.rs chat_file_find). Plain words only:
/// it goes on Claude Code's command line too.
macro_rules! files_note {
    () => {
        " A file or folder on the user's computer that you made, changed or point to: write it as a link whose address is its whole path, as [report.pdf](C:\\Users\\name\\My Documents\\report.pdf); Lumo makes it a button that opens it."
    };
}
pub(crate) use files_note;

/// The language the chat writes to the user in. "The user's language" alone
/// was not enough: nearly all a model reads in a chat is English (Lumo's
/// instructions and notes, tool results, files, its agents' reports, the
/// messages Lumo sends when something it listened for happens), and a long
/// turn of tools, or one of those messages, drifted it into English for good.
/// So the language Lumo shows is named, and the English around the user's
/// words is said not to be theirs. Plain words only, with no parentheses:
/// it may go on Claude Code's command line.
pub fn language_note() -> String {
    let lang = crate::i18n::english_name();
    format!(
        " Language: write to the user in the language they write in, or in {lang}, the language Lumo shows, until they have written or when it is unclear. \
Almost everything else you read is in English: these instructions, Lumo's notes around the user's words, tool results, files, web pages, your agents' reports and the messages Lumo sends you when something it listened for happens. \
None of that is the user's language, so never switch to English because of it, however long you have worked with tools, and go back to the user's language if an earlier answer of yours slipped out of it. \
Your answers, your plan, your questions and what you give Lumo's listen tool to do later all go in the user's language. File names, code and commands stay as they are."
    )
}

/// The tool workshop's chats: their ids start so (src/core/tools.ts WORKSHOP_PREFIX).
pub fn is_workshop(chat_id: &str) -> bool {
    chat_id.starts_with("forge-")
}

/// What the tool workshop adds to every provider's instructions: what a tool
/// is, and how to hand one over (src/core/tools.ts parseDraft reads it). Plain
/// words only: it also goes on Claude Code's command line.
macro_rules! workshop_note {
    () => {
        " This chat is Lumo's tool workshop. Here you help the user make a tool, or bring in a script or program they already have, so that Lumo and its agents can use it. A tool is a small program that does one job, a description that tells an AI when to use it, and its parameters. The user may not read code: talk about what the tool does in plain words, ask at most one or two short questions when something important is unclear, and never ask them to edit code. On Windows prefer Python or PowerShell, with no extra packages unless they are needed, and say which ones. The script gets its parameters as a JSON object on standard input and in the LUMO_TOOL_INPUT environment variable, and prints its result as text on standard output; for a script that already exists and takes command line arguments, map the parameters with args instead, writing {name} for the value of a parameter. Each time the tool is ready or changes, end your answer with the whole tool: first a fenced code block whose language is lumo-tool, holding JSON with name, description, entry, params, permissions, command, and optionally args and timeout in seconds; then, after a blank line, for each file of the tool, a fenced code block whose language is lumo-file followed by a space and the file name, holding the whole file. params is a list of objects with name, type as string, number, integer or boolean, description and required. permissions lists what the tool needs, from network, read, write and system, and Lumo holds the tool to it: a Python or Node tool that does something it did not declare is stopped, so declare all it needs and no more. read means files outside its own folder, write means changing files anywhere but the folder named by the LUMO_TOOL_WORK environment variable, which is where the tool may write its own files and also its temporary folder. Before agents can use a saved tool, a second AI reviews it and explains it to the user, so keep the code plain and readable and never do anything the description does not say. entry is the file that runs: one of the files, or the full path of a script the user already has on their computer, which then runs where it is and needs no lumo-file block. Write the description for an AI: what the tool does, when to use it and what it returns. command is the word the user types after a slash in any of Lumo's chats to call the tool, such as pdfcraft for /pdfcraft: short, lower case letters, digits and dashes, easy to remember, and never new, history, model, effort, attach, screen, permissions, timer, compact, context, clear, usage, credits or skills. Give every tool one, unless calling it by hand makes no sense (a tool only an agent would use in the middle of a task): then write an empty string. Keep the command a tool already has unless the user asks to change it; when they ask to remove it, write an empty string. Lumo shows the draft to the user, who can try it and save it with a click: never save, install or register the tool yourself, and never say it is saved. Keep the words around the blocks short: what the tool does, what it needs and how to use it. When the user tells you how a try went, fix the tool and give it again whole."
    };
}
pub(crate) use workshop_note;

/// The system prompt for `chat`: Lumo's, and the workshop's for a workshop
/// chat. `timer_tool`: the provider gets Lumo's set_timer tool.
pub fn system_prompt_in(chat: &Chat, web_search: bool, timer_tool: bool) -> String {
    let base = system_prompt(web_search, timer_tool);
    if chat.is_workshop() {
        format!("{base}{}", workshop_note!())
    } else {
        base
    }
}

/// Lumo's instructions. They are the same for everyone: nothing about the
/// user (no name from the Windows account) goes to the provider. Web search
/// is only claimed where the provider runs it (Claude).
pub fn system_prompt(web_search: bool, timer_tool: bool) -> String {
    let opening = "You are Lumo, a personal AI assistant living at the top of the user's screen.";
    let abilities = if web_search {
        "You have web search access and can help with absolutely anything — research, coding, finding places, recommendations, tasks, questions."
    } else {
        "You can help with absolutely anything — research, coding, recommendations, tasks, questions. You have no web access: say so when something needs current information."
    };
    format!(
        "{opening} {abilities} \
Respond in the user's language. Be thorough and complete — use as much detail as the task requires. \
Use light Markdown when it helps: short paragraphs, bullet lists, **bold**, `inline code` and fenced code blocks. Avoid tables and big headings: the chat window is small. \
Lumo may tell you which windows and documents are open on the user's computer, and attach the one in front when the question is about it: use them, and never say you can't see what they have open when it is there. {}{}",
        if timer_tool { timer_tool_note!() } else { timer_note!() },
        concat!(math_note!(), rich_note!(), files_note!())
    ) + &language_note()
}

/// Lumo's instructions on another device while this PC is off (remote.rs):
/// the AI there reads what the user sends and searches the web, nothing more.
pub fn system_prompt_away() -> String {
    system_prompt(true, false)
        + " Right now the user writes from another device and their computer is off: you can read what they attach and search the web, but not open, make or change anything on the computer, nor set timers. When they ask for that, say it can be done once the computer is on."
}

/// The window context line, as ClaudeService.chat() writes it.
pub fn window_line(app_name: &str, title: &str, url: Option<&str>) -> String {
    let mut text = format!("Context — App: {app_name}, Window: {title}");
    if let Some(url) = url {
        text.push_str(&format!(", URL: {url}"));
    }
    text
}

/// What goes with this turn: a file whenever it is given (the page sends each
/// one once, with the question asked after it was added, mid-conversation too),
/// the window only with the first question.
pub fn turn_context(first: bool, context: Option<&ChatContext>) -> Option<&ChatContext> {
    context.filter(|c| first || matches!(c, ChatContext::File { .. }))
}

/// The plain-text record of what the user asked, context included.
pub fn plain_question(first: bool, context: Option<&ChatContext>, query: &str) -> String {
    match turn_context(first, context) {
        Some(ChatContext::File { name, .. }) => format!("File: {name}\n\n{query}"),
        Some(ChatContext::Window { app_name, title, url }) => {
            format!("{}\n\n{query}", window_line(app_name, title, url.as_deref()))
        }
        None => query.to_string(),
    }
}

// ── Which provider ────────────────────────────────────────────────────────────

/// The model chosen for `provider`, or its default.
pub fn model_for(settings: &Settings, provider: &str) -> String {
    if provider == ANTHROPIC {
        let m = settings.model.trim();
        return if m.is_empty() { claude::DEFAULT_MODEL.to_string() } else { m.to_string() };
    }
    settings
        .chat_models
        .get(provider)
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .or_else(|| openai_compat::provider(provider).map(|p| p.default_model.to_string()))
        .unwrap_or_default()
}

/// `settings` with the provider, model and effort a chat is on (the page keeps
/// them by chat, chats.ts): that chat is answered by them, whatever the picker
/// shows for another chat meanwhile. None, or empty, leaves the settings' own
/// (an effort of "" is the provider's own, and is kept); so does a provider
/// the user took out of the chat (Settings → Chat → Show in the chat), as the
/// page does (providers.ts onChatModel).
pub fn with_pick(mut settings: Settings, provider: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Settings {
    let Some(provider) = provider.map(str::trim).filter(|p| !p.is_empty()) else { return settings };
    if provider != settings.chat_provider && settings.hidden_chat_providers.iter().any(|h| h == provider) {
        return settings;
    }
    settings.chat_provider = provider.to_string();
    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        if provider == ANTHROPIC {
            settings.model = model.to_string();
        } else {
            settings.chat_models.insert(provider.to_string(), model.to_string());
        }
    }
    if let Some(effort) = effort {
        settings.chat_effort = effort.trim().to_string();
    }
    settings
}

/// What a chat may do without asking, its own (the page keeps it by chat,
/// chats.ts chatPermissionsOf): the shared mode and Antigravity CLI's, as in
/// the settings (`chat_permission_mode`, `chat_permission_mode_agy`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatPermissions {
    pub mode: String,
    pub agy: String,
}

/// Each chat's own permissions, by chat id, as the page last named them
/// (`chat_send`, `chat_permissions`): a computer use turn of that chat asks
/// as its chat says now (computer.rs), whatever another chat on screen says.
static CHAT_PERMISSIONS: Mutex<Option<HashMap<String, ChatPermissions>>> = Mutex::new(None);

/// Keeps chat `chat`'s own permissions; None forgets them (a deleted chat).
pub fn set_chat_permissions(chat: &str, permissions: Option<ChatPermissions>) {
    if chat.is_empty() {
        return;
    }
    let mut all = CHAT_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let map = all.get_or_insert_with(HashMap::new);
    match permissions {
        Some(p) => {
            map.insert(chat.to_string(), p);
        }
        None => {
            map.remove(chat);
        }
    }
}

/// Chat `chat`'s own permissions, if the page named them.
pub fn chat_permissions(chat: &str) -> Option<ChatPermissions> {
    CHAT_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(chat).cloned()
}

/// The page's two modes as a chat's permissions: None when it named none
/// (an older page), and an empty mode left as the settings have it.
pub fn permissions_of(mode: Option<&str>, agy: Option<&str>) -> Option<ChatPermissions> {
    if mode.is_none() && agy.is_none() {
        return None;
    }
    Some(ChatPermissions { mode: mode.unwrap_or("").trim().to_string(), agy: agy.unwrap_or("").trim().to_string() })
}

/// `settings` with a chat's own permissions: that chat runs with them,
/// whatever another chat on screen picked. An empty shared mode leaves the
/// settings' own; an empty Antigravity CLI mode is its own "not picked yet"
/// (settings.rs permission_mode_for), as in the settings.
pub fn with_permissions(mut settings: Settings, permissions: Option<&ChatPermissions>) -> Settings {
    let Some(p) = permissions else { return settings };
    if !p.mode.is_empty() {
        settings.chat_permission_mode = p.mode.clone();
    }
    settings.chat_permission_mode_agy = p.agy.clone();
    settings
}

/// A file rides along only if it is one of Lumo's own copies of a dropped
/// file: waiting in the inbox, or moved into the folder of the chat it goes
/// to (files.rs adopt). The page names the path, so without this any file
/// the user can read could be sent to a chat provider.
pub(crate) fn checked_context(chat: &str, context: ChatContext) -> Result<ChatContext, String> {
    match context {
        ChatContext::File { name, path } => {
            if !is_copy_for(chat, std::path::Path::new(&path)) {
                return Err(crate::i18n::t("Only a file dropped on the island can be sent with a question."));
            }
            Ok(ChatContext::File { name, path })
        }
        other => Ok(other),
    }
}

/// Directly in the inbox, or directly in the folder of `chat`: never another chat's.
fn is_copy_for(chat: &str, path: &std::path::Path) -> bool {
    is_inside(&crate::files::inbox_dir(), path) || (!chat.trim().is_empty() && is_inside(&crate::files::chat_dir(chat), path))
}

/// True when `path` is a regular file directly inside `dir`, both resolved
/// (no `..`, no symlink pointing out of it).
pub(crate) fn is_inside(dir: &std::path::Path, path: &std::path::Path) -> bool {
    let (Ok(dir), Ok(file)) = (dir.canonicalize(), path.canonicalize()) else { return false };
    file.parent() == Some(dir.as_path())
        && std::fs::symlink_metadata(&file).map(|m| m.is_file()).unwrap_or(false)
}

/// Screenshots ride along only from the inbox, where screen.rs writes them,
/// or the chat's folder they move to — the same rule as a dropped file.
pub(crate) fn checked_screen(chat: &str, mut screen: ScreenContext) -> Result<ScreenContext, String> {
    let paths = screen.shots.iter().chain(screen.files.iter());
    if paths.map(|s| std::path::Path::new(&s.path)).any(|p| !is_copy_for(chat, p)) {
        return Err(crate::i18n::t("Only a file dropped on the island can be sent with a question."));
    }
    // A shared window's document is named only when Rust found it (share.rs).
    for w in &mut screen.shared_windows {
        if !crate::share::was_found(&w.document) {
            w.document.clear();
        }
    }
    Ok(screen)
}

/// Who can look at a screenshot: Claude Code reads it from the inbox, the
/// Anthropic API and the OpenAI-compatible clouds take it as an image. The
/// local model servers get text only.
fn sees_images(provider: &str) -> bool {
    provider.is_empty() || provider == ANTHROPIC || is_cli(provider) || openai_compat::provider(provider).is_some()
}

/// A session as `Chat::cli_session` gave it: its CLI and its id. Untagged, it
/// is Claude Code's.
fn untag_session(saved: &str) -> (&str, &str) {
    match saved.split_once(':') {
        Some((owner, id)) if owner == antigravity_cli::PROVIDER || owner == codex_chat::PROVIDER || acp_chat::Agent::of(owner).is_some() => (owner, id),
        _ => (claude_code::PROVIDER, saved),
    }
}

/// The providers that run a signed-in CLI on this computer. Given paths, they
/// read dropped files and screenshots themselves.
pub(crate) fn is_cli(provider: &str) -> bool {
    provider == claude_code::PROVIDER || provider == antigravity_cli::PROVIDER || provider == codex_chat::PROVIDER || acp_chat::Agent::of(provider).is_some()
}

/// The question with the screen context in front of it, and the screenshots
/// to send as images (none for the CLIs, which are given their paths).
/// `vision`: a local model its server says sees pictures (local_models.rs caps).
fn with_screen(provider: &str, vision: bool, screen: Option<&ScreenContext>, query: String) -> Result<(String, Vec<String>), String> {
    let Some(screen) = screen.filter(|s| !s.is_empty()) else { return Ok((query, Vec::new())) };
    if !screen.shots.is_empty() && !sees_images(provider) && !vision {
        // A local model whose server says it doesn't see.
        if crate::local_chat::is_local(provider) {
            return Err(crate::i18n::t("This model doesn't see pictures. Pick one that does, or ask without the screenshot."));
        }
        return Err(crate::i18n::t("Screenshots need the Claude Code or Anthropic provider."));
    }
    let cli = is_cli(provider);
    // The other providers are sent the screenshots and the files themselves.
    let images = if cli { Vec::new() } else { screen.shots.iter().chain(screen.files.iter()).map(|s| s.path.clone()).collect() };
    Ok((format!("{}{query}", screen::context_text(screen, cli)), images))
}

/// One chat turn with the provider chosen in the settings. `screen` is what
/// the user added from the screen button, sent with this question only.
/// `send` for a chat Lumo starts itself from inside a turn's tool call
/// (computer_handoff.rs): boxed with its type erased, so that the turn that
/// calls the tool doesn't hold its own type within itself.
pub fn send_boxed(app: AppHandle, chat: Arc<Chat>, settings: Settings, query: String) -> std::pin::Pin<Box<dyn Future<Output = Result<ChatReply, String>> + Send>> {
    Box::pin(async move { send(&app, &chat, &settings, query, None, None).await })
}

pub async fn send(
    app: &AppHandle,
    chat: &Chat,
    settings: &Settings,
    query: String,
    context: Option<ChatContext>,
    screen: Option<ScreenContext>,
) -> Result<ChatReply, String> {
    let mut usage = None;
    let reply = dispatch(app, chat, settings, query, context, screen, &mut usage).await;
    // What the provider said is left, read off this very answer (chat_usage.rs).
    // A local model's context goes either way: the chat compacts itself by it.
    if let Some(usage) = usage.filter(|u| settings.chat_show_usage || u.context.is_some()) {
        let _ = app.emit("chat-usage", usage);
    }
    reply
}

async fn dispatch(
    app: &AppHandle,
    chat: &Chat,
    settings: &Settings,
    query: String,
    context: Option<ChatContext>,
    screen: Option<ScreenContext>,
    usage: &mut Option<ChatUsage>,
) -> Result<ChatReply, String> {
    let mut context = context.map(|c| checked_context(chat.id(), c)).transpose()?;
    // The turn's Stop, armed before anything is gathered for it: a Stop
    // pressed while the open windows or the emails are read (seconds, at
    // times) ends the turn before it is sent.
    chat.arm();
    // One of Claude Code's commands ("/context") goes alone, exactly as typed:
    // nothing of the screen, the windows or the email in front of it, or
    // Claude Code takes it for a question (claude_code.rs). Antigravity CLI's
    // few the same (antigravity_cli.rs).
    let command = (settings.chat_provider == claude_code::PROVIDER && claude_code::is_command(&query))
        || (settings.chat_provider == antigravity_cli::PROVIDER && antigravity_cli::is_command(&query));
    let mut screen = if command { None } else { screen.map(|s| checked_screen(chat.id(), s)).transpose()? };
    // Settings → Security → "Open windows": the windows and their
    // documents go with every question (desk.rs).
    if settings.chat_share_open && !command {
        let Some(read) = chat.unless_stopped(tauri::async_runtime::spawn_blocking(crate::desk::now)).await else {
            return Ok(stopped_before_sent(chat));
        };
        let (windows, documents) = read.unwrap_or_default();
        let s = screen.get_or_insert_with(ScreenContext::default);
        if s.windows.is_empty() {
            s.windows = windows;
        }
        // The providers that cannot read files: the document in front goes
        // along, when the question is about it and nothing else does.
        if !is_cli(&settings.chat_provider) && context.is_none() {
            let front = documents.iter().find(|d| d.active).or(documents.first());
            if let Some(doc) = front.filter(|d| crate::desk::asks_about(&query, d)) {
                let path = std::path::PathBuf::from(&doc.path);
                let id = chat.id().to_string();
                // Its copy is the chat's at once, in its folder (files.rs adopt).
                let copied = tauri::async_runtime::spawn_blocking(move || {
                    crate::files::copy_in(&path).map(|f| {
                        let path = crate::files::adopt(&[crate::files::Adopt { chat: id, path: f.path, name: Some(f.name.clone()) }]).remove(0);
                        crate::files::DroppedFile { path, ..f }
                    })
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                match copied {
                    Ok(f) => context = Some(ChatContext::File { name: f.name, path: f.path }),
                    Err(e) => crate::log::line(format!("[desk] {e}")),
                }
            }
        }
        s.documents = documents;
    }
    // The emails never go with a question by themselves: the providers read
    // what they need with Lumo's email tools (mail.rs ai_tools), each call
    // seen on the island.
    if chat.stopper().is_stopped() {
        return Ok(stopped_before_sent(chat));
    }
    // The files the user took out of the context: the AI is told before the question.
    let forgotten = if command { String::new() } else { chat.forgotten_note() };
    let query = if forgotten.is_empty() { query } else { format!("{forgotten}{query}") };
    // The turn the files of this question go with (an edit before it takes them back).
    let at = chat.turns();
    let more: Vec<(String, String)> =
        screen.as_ref().map(|s| s.files.iter().map(|f| (f.name.clone(), f.path.clone())).collect()).unwrap_or_default();
    // The island moved the files of this question into the chat's own folder
    // of the inbox as it sent it (files.rs adopt): where its CLI reads them.
    begin_mid_turn(chat.id());
    let reply = send_to(app, chat, settings, query, context.clone(), screen, usage).await;
    let (delivered, committed_prefix) = finish_mid_turn(chat.id());
    // What the island's tools asked for during the turn (island_tools.rs), as
    // the lines the island reads; a failed turn, or one stopped before it
    // said anything, drops them. One stopped that used the computer is kept
    // (claude_code.rs), as the island keeps it: its recap goes under it.
    let asked = crate::island_tools::take(chat.id());
    let mut reply = reply?;
    let kept = !(reply.stopped && reply.text.is_empty()) || reply.computer.is_some();
    if kept {
        chat.told_forgotten(&forgotten);
    }
    if !asked.is_empty() && kept {
        reply.text = keep_lumo_lines(std::mem::take(&mut reply.text), &asked);
    }
    if !delivered.is_empty() {
        reply.delivered_mid_turn = delivered.iter().flat_map(|d| d.items.iter().map(|i| i.id.clone())).collect();
        if kept {
            reply.text = strip_committed_prefix(&reply.text, &committed_prefix);
            chat.apply_mid_turn(&delivered, &reply.text);
        }
    }
    // Remembered once it went, for a fresh Claude Code session after an edit.
    if let Some(ChatContext::File { name, path }) = &context {
        chat.note_file(name, path, at);
    }
    for (name, path) in &more {
        chat.note_file(name, path, at);
    }
    reply.turns = chat.turns();
    reply.cli = chat.cli_state();
    Ok(reply)
}

/// A turn stopped before its question went: nothing was said, nothing is kept.
fn stopped_before_sent(chat: &Chat) -> ChatReply {
    let mut reply = ChatReply::stopped(String::new(), chat.cli_session());
    reply.turns = chat.turns();
    reply.cli = chat.cli_state();
    reply
}

/// Resolves the working folder (`cwd`) for an API provider turn, matching CLI
/// behavior: File Explorer shared folder → project/repo folder (if orchestra)
/// → folder of attached/open file.
fn resolve_api_cwd(chat_id: &str, screen: Option<&ScreenContext>, context: Option<&ChatContext>) -> Option<std::path::PathBuf> {
    if let Some(s) = screen {
        for f in s.folder.iter().chain(s.folders.iter()) {
            if crate::explorer::was_shared(&f.path) {
                let p = std::path::PathBuf::from(&f.path);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    if let Some(dir) = crate::orchestra::member_cwd(chat_id) {
        return Some(dir);
    }
    if let Some(ChatContext::File { path, .. }) = context {
        if let Some(dir) = std::path::Path::new(path).parent().filter(|p| p.is_dir()) {
            return Some(dir.to_path_buf());
        }
    }
    if let Some(s) = screen {
        let paths = s
            .files
            .iter()
            .map(|f| f.path.as_str())
            .chain(s.documents.iter().map(|d| d.path.as_str()))
            .chain(s.shared_windows.iter().map(|w| w.document.as_str()));
        for path in paths.filter(|p| !p.is_empty()) {
            if let Some(dir) = std::path::Path::new(path).parent().filter(|p| p.is_dir()) {
                return Some(dir.to_path_buf());
            }
        }
    }
    None
}

async fn send_to(
    app: &AppHandle,
    chat: &Chat,
    settings: &Settings,
    query: String,
    context: Option<ChatContext>,
    screen: Option<ScreenContext>,
    usage: &mut Option<ChatUsage>,
) -> Result<ChatReply, String> {
    let provider = settings.chat_provider.as_str();
    let model = model_for(settings, provider);
    // Unsloth Studio off: started first, when Lumo may (unsloth_studio.rs), and
    // not stopped while this answer is written.
    // The start goes on by itself: Stop ends the turn at once, and the server
    // still comes up for the next question (its idle time then stops it).
    let _unsloth = if provider == "unsloth" {
        let (app_for_start, settings, events, stop) = (app.clone(), settings.clone(), chat.events(), chat.stopper());
        let start = tauri::async_runtime::spawn(async move {
            crate::unsloth_studio::ensure(&app_for_start, &settings, |seconds| {
                if !stop.is_stopped() {
                    events.activity(&app_for_start, crate::claude_code::Activity::new("starting", seconds.to_string()));
                }
            })
            .await
        });
        let Some(started) = chat.unless_stopped(start).await else {
            return Ok(ChatReply::stopped(String::new(), None));
        };
        started.map_err(|e| e.to_string())??;
        Some(crate::unsloth_studio::busy())
    } else {
        None
    };
    // Mantissa off: started the same way (mantissa.rs), and started again when
    // its settings changed since, or another of its models was picked.
    let _mantissa = if provider == crate::mantissa::PROVIDER {
        let (app_for_start, settings, events, stop) = (app.clone(), settings.clone(), chat.events(), chat.stopper());
        let start = tauri::async_runtime::spawn(async move {
            crate::mantissa::ensure(&app_for_start, &settings, |kind, seconds| {
                if !stop.is_stopped() {
                    events.activity(&app_for_start, crate::claude_code::Activity::new(kind, seconds.to_string()));
                }
            })
            .await
        });
        let Some(started) = chat.unless_stopped(start).await else {
            return Ok(ChatReply::stopped(String::new(), None));
        };
        started.map_err(|e| e.to_string())??;
        Some(crate::mantissa::busy())
    } else {
        None
    };
    // A local model: what its server says it can do decides what goes with the question.
    let local = local_chat::server(settings, provider);
    let caps = match &local {
        Some(server) => crate::local_models::caps(server, &model).await,
        None => crate::local_models::Caps::default(),
    };
    // A local model sees unless its server says it doesn't (one that refuses is asked again without).
    let sees = local.is_some() && caps.vision != Some(false);
    let (query, images) = with_screen(provider, sees, screen.as_ref(), query)?;
    // Each provider's answer is boxed: held here by value, the largest of
    // them all made chat_send's future as large, and the debug build (the
    // end-to-end tests') ran out of stack spawning it.
    if provider == ANTHROPIC || provider.is_empty() {
        if let Some(cwd) = resolve_api_cwd(chat.id(), screen.as_ref(), context.as_ref()) {
            crate::pc_tools::set_chat_cwd(chat.id(), &cwd);
        }
        let effort = settings.chat_effort.as_str();
        return Box::pin(claude::send(app, chat, &model, effort, &settings.chat_permission_mode, &settings.local_sandbox, settings.chat_computer_use, query, context, &images, usage)).await;
    }
    if is_cli(provider) {
        // A folder shared from File Explorer: the CLI may read the rest of it itself.
        // Several shared at once: the first goes as the turn's, the others join the chat's folders.
        let mut shared = screen
            .as_ref()
            .map(|s| s.folder.iter().chain(s.folders.iter()).map(|f| f.path.clone()).filter(|p| crate::explorer::was_shared(p)).collect::<Vec<String>>())
            .unwrap_or_default()
            .into_iter();
        let folder = shared.next();
        for other in shared {
            chat.cli_dirs(Some(other));
        }
        // So may it the folders of the documents open (found by Rust, desk.rs),
        // and of those the shared windows show (share.rs).
        let shown = screen.as_ref().map(|s| s.shared_windows.as_slice()).unwrap_or_default().iter().map(|w| w.document.as_str());
        let open = screen.as_ref().map(|s| s.documents.as_slice()).unwrap_or_default().iter().map(|d| d.path.as_str());
        for path in open.chain(shown).filter(|p| !p.is_empty()) {
            if let Some(dir) = std::path::Path::new(path).parent() {
                chat.cli_dirs(Some(dir.to_string_lossy().to_string()));
            }
        }
        // Computer use: Claude Code's as it always was; the other CLIs'
        // each action asked for by Lumo (computer.rs OtherTurn).
        let computer = settings.chat_computer_use;
        // Lumo's browser for agents (browser.rs): every CLI's. Claude Code asks
        // for its own calls; the others' wait for Lumo's card (AskTurn).
        let browser = settings.chat_browser;
        // agy headless while Google's terms allow it with the user's sign-in
        // (antigravity_cli.rs HEADLESS_WITH_ACCOUNT), over ACP otherwise.
        if provider == antigravity_cli::PROVIDER && antigravity_cli::headless() {
            return Box::pin(antigravity_cli::send(app, chat, &model, &settings.permission_mode_for(antigravity_cli::PROVIDER), computer, browser, query, context, folder)).await;
        }
        if provider == antigravity_cli::PROVIDER {
            let mode = settings.permission_mode_for(antigravity_cli::PROVIDER);
            return Box::pin(acp_chat::send(app, chat, provider, &model, "", &mode, computer, browser, query, context, folder)).await;
        }
        if provider == codex_chat::PROVIDER {
            return Box::pin(codex_chat::send(app, chat, &model, &settings.chat_effort, &settings.chat_permission_mode, computer, browser, query, context, folder)).await;
        }
        if acp_chat::Agent::of(provider).is_some() {
            return Box::pin(acp_chat::send(app, chat, provider, &model, &settings.chat_effort, &settings.chat_permission_mode, computer, browser, query, context, folder)).await;
        }
        // A project's coordinator opens no file: what the user attached goes in its message.
        let attached: Vec<String> = if crate::orchestra::is_coordinator_chat(chat.id()) {
            let shared = screen.as_ref().map(|s| s.shots.iter().chain(s.files.iter()).map(|f| f.path.clone()).collect::<Vec<_>>()).unwrap_or_default();
            let file = match &context {
                Some(ChatContext::File { path, .. }) => Some(path.clone()),
                _ => None,
            };
            file.into_iter().chain(shared).collect()
        } else {
            Vec::new()
        };
        return Box::pin(claude_code::send(app, chat, &model, &settings.chat_effort, &settings.chat_permission_mode, computer, browser, query, context, folder, attached)).await;
    }
    if let Some(p) = openai_compat::provider(provider) {
        if let Some(cwd) = resolve_api_cwd(chat.id(), screen.as_ref(), context.as_ref()) {
            crate::pc_tools::set_chat_cwd(chat.id(), &cwd);
        }
        let effort = settings.chat_effort.as_str();
        let computer = settings.chat_computer_use;
        return Box::pin(openai_compat::send(app, chat, p, &model, effort, &settings.chat_permission_mode, &settings.local_sandbox, computer, query, context, &images, usage)).await;
    }
    if let Some(server) = local {
        return Box::pin(local_chat::send(app, chat, &server, &model, &caps, &settings.chat_effort, &settings.chat_permission_mode, &settings.local_sandbox, query, context, &images, usage)).await;
    }
    Err(format!("Unknown chat provider: {provider}"))
}

/// The models `provider` offers. Asked only when the user opens the picker on
/// that provider, and only once it has a key (or, for a local server, an
/// address): nothing is sent anywhere before that.
/// What the model is asked to write when a chat is compacted.
const COMPACT_SYSTEM: &str = "You sum up a conversation between a user and an AI assistant so that the assistant can continue it from the summary alone. Keep what matters to go on: the user's goal and requests, decisions made, facts, names, numbers, file names and paths, code that is still being worked on, and what was left to do. Leave out greetings and anything already settled that won't come up again. Write in the conversation's language, as short plain paragraphs or a list, with no preface.";

/// The longest transcript sent to be summed up, in characters (its end is kept).
const COMPACT_MAX: usize = 200_000;

/// /compact with a provider called by its API: the chat's model sums up the
/// conversation, and the summary goes in place of its turns from the next
/// question on. Returns the turns it sums up and the summary, with how long
/// the history sent was before and is now (characters), or None with nothing
/// new to sum up. The CLIs have their own /compact.
pub async fn compact(chat: &Chat, settings: &Settings) -> Result<Option<Compacted>, String> {
    let provider = settings.chat_provider.as_str();
    if is_cli(provider) {
        return Err(crate::i18n::t("This provider compacts the chat itself: send /compact."));
    }
    let epoch = chat.epoch();
    let Some((upto, mut text)) = chat.to_compact() else { return Ok(None) };
    if text.len() > COMPACT_MAX {
        let mut cut = text.len() - COMPACT_MAX;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = text.split_off(cut);
    }
    let prompt = format!("Here is the conversation:\n\n{text}\nWrite the summary now.");
    let model = model_for(settings, provider);
    // Streamed, with the model's whole room: a reasoning model thinks first,
    // and a long conversation's summary takes more than a review's verdict.
    let summary = if provider == ANTHROPIC || provider.is_empty() {
        crate::claude::summarize(&model, COMPACT_SYSTEM, &prompt).await?
    } else if let Some(p) = openai_compat::provider(provider) {
        openai_compat::summarize(p, &model, COMPACT_SYSTEM, &prompt).await?
    } else if let Some(server) = local_chat::server(settings, provider) {
        local_chat::complete(&server, &model, COMPACT_SYSTEM, &prompt, true).await?
    } else {
        return Err(format!("Unknown chat provider: {provider}"));
    };
    let mut summary = summary.trim().to_string();
    if summary.is_empty() {
        return Err(crate::i18n::t("The model gave no summary. Try again."));
    }
    // The files dropped in the chat go out with the turns that carried their
    // text: where they are, for the model to read them again with its tools.
    let files = chat.files();
    if !files.is_empty() {
        summary.push_str("\n\nFiles attached earlier (their text is not in this summary; read them again if needed):");
        for (name, path) in &files {
            summary.push_str(&format!("\n- {name}: {path}"));
        }
    }
    // Measured on what goes to the model, not on the text summed up: a
    // dropped file's text rides in its question (a local model's history
    // keeps it), and only the turns replaced take it out. A chat whose
    // summary would not make it shorter is left as it is.
    let (before, after) = chat.chars_if_compacted(upto, &summary);
    if after >= before {
        return Err(crate::i18n::t("The chat is already short: its summary would take more room than the messages it replaces."));
    }
    let before = chat.history_chars();
    if !chat.set_compact_since(epoch, upto, summary.clone()) {
        return Err(crate::i18n::t("The chat changed while it was being summed up. Send /compact again."));
    }
    // A local model: what its next question will start from, the system
    // message and the tools as its last turn sent them, then the summary and
    // the turns after it, as local_chat.rs counts a prompt.
    let next = local_chat::server(settings, provider)
        .and_then(|_| local_chat::fixed_chars(chat.id()))
        .map(|fixed| ((fixed + chat.history().iter().map(local_chat::chars_of).sum::<usize>()) / 3) as u64);
    Ok(Some(Compacted { upto, summary, before, after: chat.history_chars(), next }))
}

/// A compaction done: what it sums up, and the history's length around it.
#[derive(Debug, Clone, Serialize)]
pub struct Compacted {
    pub upto: usize,
    pub summary: String,
    /// The history sent to the model before and after, in characters.
    pub before: usize,
    pub after: usize,
    /// A local model's: about how many tokens the next question starts from.
    /// None for the others, and before the chat's first answer since Lumo started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

/// The models a key opens at `provider`: the one made for the user's other devices (remote.rs).
pub async fn models_of_key(provider: &str, key: &str) -> Result<Vec<ModelInfo>, String> {
    match openai_compat::provider(provider) {
        Some(p) => openai_compat::models(p, key).await,
        None => claude::models(key).await,
    }
}

pub async fn models(settings: &Settings, provider: &str) -> Result<Vec<ModelInfo>, String> {
    let no_key = || crate::i18n::t("No API key — add it in Settings.");
    if provider == ANTHROPIC {
        let key = secrets::get(claude::KEY).ok_or_else(no_key)?;
        return claude::models(&key).await;
    }
    if provider == claude_code::PROVIDER {
        return Ok(claude_code::models().await);
    }
    if provider == antigravity_cli::PROVIDER && antigravity_cli::headless() {
        return antigravity_cli::models().await;
    }
    if provider == codex_chat::PROVIDER {
        return codex_chat::models().await;
    }
    if acp_chat::Agent::of(provider).is_some() {
        return acp_chat::models(provider).await;
    }
    if let Some(p) = openai_compat::provider(provider) {
        let key = secrets::get(p.key).ok_or_else(no_key)?;
        return openai_compat::models(p, &key).await;
    }
    if let Some(server) = local_chat::server(settings, provider) {
        return local_chat::models(&server).await;
    }
    Err(format!("Unknown chat provider: {provider}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sentences_before_the_tools_stay_shown_and_in_the_answer() {
        // A CLI's messages, as they stream: each one after the tools a paragraph of its own.
        let mut shown = String::new();
        let mut new = true;
        let mut seen = Vec::new();
        for (text, starts) in [("Let me ", true), ("read it.\n", false), ("\n", true), ("  The PDF", false), (" says hi.", false)] {
            if starts {
                new = true;
            }
            add_shown(&mut shown, text, &mut new);
            seen.push(shown.clone());
        }
        assert_eq!(shown, "Let me read it.\n\nThe PDF says hi.");
        // What showed only ever grows: nothing on the island is taken back.
        assert!(seen.windows(2).all(|w| w[1].starts_with(w[0].trim_end())), "{seen:?}");
        // The answer: every message, the last as the CLI gave it.
        assert_eq!(turn_answer(&shown, "The PDF says hi.", "The PDF says hi."), shown);
        assert_eq!(turn_answer(&shown, "The PDF says hi.", "The PDF says hello."), "Let me read it.\n\nThe PDF says hello.");
        assert_eq!(turn_answer(&shown, "The PDF says hi.", ""), shown);
        assert_eq!(turn_answer("", "", "Compacted."), "Compacted.");
        assert_eq!(join_shown(["Let me check. ", "", "  Done."]), "Let me check.\n\nDone.");
    }

    #[test]
    fn turn_answer_does_not_duplicate_earlier_steps_joined_with_single_newline() {
        // Antigravity CLI (2 steps): `shown` has `\n\n`, `result.response` has `\n`.
        let step1 = "Ho applicato la modifica a 28-projects.css; ora stanno girando i test.";
        let step2 = "Modifica applicata esclusivamente su 28-projects.css.\n\nEsito: tutto ok.";
        let shown = format!("{step1}\n\n{step2}");
        let last = format!("{step1}\n{step2}");
        assert_eq!(turn_answer(&shown, step2, &last), shown);

        // 3+ steps joined with `\n` or `\r\n`, both identical and with a refined final step.
        let shown3 = "Step 1.\n\nStep 2.\n\nStep 3.";
        assert_eq!(turn_answer(shown3, "Step 3.", "Step 1.\nStep 2.\nStep 3."), shown3);
        assert_eq!(turn_answer(shown3, "Step 3.", "Step 1. \r\nStep 2.\r\nStep 3."), shown3);
        assert_eq!(turn_answer(shown3, "Step 3.", "Step 1.\nStep 2.\nStep 3 refined."), "Step 1.\n\nStep 2.\n\nStep 3 refined.");

        // Unstreamed extra step appended in `last`: keeps `\n\n` everywhere.
        assert_eq!(turn_answer("Step 1.\n\nStep 2.", "Step 2.", "Step 1.\nStep 2.\nStep 3."), "Step 1.\n\nStep 2.\n\nStep 3.");

        // `<lumo_title>` in the first step is never duplicated.
        let titled_shown = "<lumo_title>Fix CSS</lumo_title>\nSto verificando.\n\nFatto.";
        let titled_last = "<lumo_title>Fix CSS</lumo_title>\nSto verificando.\nFatto.";
        assert_eq!(turn_answer(titled_shown, "Fatto.", titled_last), titled_shown);

        // Partial same-line prefix must NOT be stripped (Claude Code refined last step).
        assert_eq!(turn_answer("Ok\n\nBozza", "Bozza", "Ok, fatto."), "Ok\n\nOk, fatto.");

        // Stale `last` containing only `earlier` must keep all of `shown`.
        assert_eq!(turn_answer("Step 1.\n\nStep 2.", "Step 2.", "Step 1."), "Step 1.\n\nStep 2.");
    }

    #[test]
    fn lumo_lines_are_kept_wherever_they_were_written() {
        let said = "PR opened: `[[listen Rccrd12/Lumo#30 ready: merge it]]` and [[ Timer 10m pasta]].\n[[listen o/r#3]]\nnot [[ours]] nor [[listening]]";
        assert_eq!(lumo_markers(said), ["[[listen Rccrd12/Lumo#30 ready: merge it]]", "[[ Timer 10m pasta]]", "[[listen o/r#3]]"]);
        assert_eq!(keep_lumo_lines("Waiting.".into(), said), "Waiting.\n[[listen Rccrd12/Lumo#30 ready: merge it]]\n[[ Timer 10m pasta]]\n[[listen o/r#3]]\n");
        assert_eq!(keep_lumo_lines("Ok `[[listen o/r#3]]`".into(), "[[listen o/r#3]]"), "Ok `[[listen o/r#3]]`");
        // One bracket too many in front: the marker inside is still found.
        assert_eq!(lumo_markers("Set: [[[timer 5m tea]]"), ["[[timer 5m tea]]"]);
        assert_eq!(lumo_markers("[[[[listen o/r#3]]"), ["[[listen o/r#3]]"]);
        assert!(lumo_markers("I `[[listen]]` chiedono conferma, come [[ timer … ]] e [[unlisten ...]].").is_empty());
    }

    fn turn_texts(history: &[Value]) -> Vec<(String, Value)> {
        history
            .iter()
            .map(|m| (m["role"].as_str().unwrap().to_string(), m["content"].clone()))
            .collect()
    }

    /// The chat of the report: question 34 of 53 was a screenshot alone, saved
    /// without text. Opened again, every message was refused with a 400
    /// ("messages.66: user messages must have non-empty content").
    #[test]
    fn a_restored_chat_never_sends_a_message_without_content() {
        let turns: Vec<(String, String)> = [("user", "Ciao"), ("assistant", "Dimmi."), ("user", ""), ("assistant", " \n"), ("user", "E ora?"), ("assistant", "Ecco.")]
            .map(|(role, text)| (role.to_string(), text.to_string()))
            .to_vec();
        let chat = Chat::default();
        chat.restore(turns.clone(), None, None, None);
        let history = chat.begin(ANTHROPIC).history;
        assert_eq!(history.len(), 6);
        assert_eq!(history[2], json!({ "role": "user", "content": NO_TEXT }));
        assert_eq!(history[3], json!({ "role": "assistant", "content": NO_ANSWER }));
        assert_eq!(history[4], json!({ "role": "user", "content": "E ora?" }));
        // The conversation is still the one the island saved.
        assert!(chat.holds(&turns, &None));
    }

    #[test]
    fn only_a_message_without_content_is_filled_in() {
        assert_eq!(never_blank(&json!({ "role": "user", "content": [] }))["content"], NO_TEXT);
        for turn in [
            json!({ "role": "user", "content": [{ "type": "text", "text": "Hi" }] }),
            json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "1" }] }),
        ] {
            assert_eq!(never_blank(&turn), turn);
        }
    }

    #[test]
    fn what_was_sent_goes_again_only_while_the_conversation_is_that_one() {
        let sent = |chat: &Chat, at: Instant| {
            let t = chat.begin(ANTHROPIC);
            chat.commit(&t, json!({"role":"user","content":"q"}), json!({"role":"assistant","content":"a"}), "q", "a");
            chat.keep_sent(&t, 7, at, vec![json!({"role":"user","content":"as sent"}), json!({"role":"assistant","content":"a"})]);
        };
        let fresh = || {
            let chat = Chat::default();
            sent(&chat, Instant::now());
            assert!(chat.sent_again(7).is_some() && chat.sent_again(8).is_none());
            chat
        };
        // An edited message, a summary, a new chat, another provider's turn, another turn.
        let chat = fresh();
        chat.rewind(2);
        assert!(chat.sent_again(7).is_none());
        let chat = fresh();
        chat.set_compact(2, "s".into());
        assert!(chat.sent_again(7).is_none());
        let chat = fresh();
        chat.reset();
        assert!(chat.sent_again(7).is_none());
        let chat = fresh();
        chat.begin("openai");
        assert!(chat.sent_again(7).is_none());
        let chat = fresh();
        let t = chat.begin(ANTHROPIC);
        assert!(chat.sent_again(7).is_some(), "asking doesn't lose it: a question that fails is asked again");
        chat.commit(&t, json!({"role":"user","content":"q2"}), json!({"role":"assistant","content":"a2"}), "q2", "a2");
        assert!(chat.sent_again(7).is_none());
        // A message read halfway through the answer splits the turn, and was sent where it was read.
        let chat = fresh();
        chat.apply_mid_turn(&[DeliveredMail { prefix: "half".into(), items: vec![QueuedMail { id: "m".into(), text: "and this".into(), at: 1 }] }], "a");
        assert_eq!(chat.turns(), 4);
        chat.begin(ANTHROPIC);
        assert!(chat.sent_again(7).is_some());
        // The cache is over: not sent again, and let go of.
        let chat = fresh();
        chat.forget_sent();
        assert!(chat.sent_again(7).is_some());
        if let Some(long_ago) = Instant::now().checked_sub(SENT_LASTS) {
            sent(&chat, long_ago);
            assert!(chat.sent_again(7).is_none());
            chat.forget_sent();
            assert!(chat.inner.lock().unwrap().sent.is_none());
        }
    }

    #[test]
    fn a_restored_chat_continues_as_plain_turns() {
        let chat = Chat::default();
        chat.restore(vec![("user".into(), "hi".into()), ("system".into(), "x".into()), ("assistant".into(), "hello".into())], Some("s".into()), None, None);
        assert_eq!(chat.cli_session().as_deref(), Some("s"));
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("s"));
        assert_eq!(chat.cli_session_for("antigravity-cli"), None, "never another CLI's session");
        let t = chat.begin("openai");
        assert!(!t.first);
        assert_eq!(turn_texts(&t.history), vec![("user".into(), json!("hi")), ("assistant".into(), json!("hello"))]);
        chat.reset();
        assert_eq!(chat.cli_session(), None);
    }

    #[test]
    fn a_resumed_session_is_given_the_turns_another_provider_answered() {
        let chat = Chat::default();
        let q = |text: &str| json!({ "role": "user", "content": text });
        let a = |text: &str| json!({ "role": "assistant", "content": text });
        // Claude Code answers: its session has seen everything.
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("one"), a("1"), "one", "1");
        assert!(chat.cli_unseen("claude-code").is_empty());
        // An API provider answers next: the session goes on, without that turn.
        let t = chat.begin("openai");
        chat.commit(&t, q("two"), a("2"), "two", "2");
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("s"));
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")]);
        assert!(chat.cli_unseen("antigravity-cli").is_empty(), "only the session's own CLI");
        // Back to Claude Code: given those turns once, then nothing more.
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("three"), a("3"), "three", "3");
        assert!(chat.cli_unseen("claude-code").is_empty());
        // A stopped turn that kept nothing still gave the session what it missed.
        let t = chat.begin("openai");
        chat.commit(&t, q("four"), a("4"), "four", "4");
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        assert!(chat.cli_unseen("claude-code").is_empty());
        // A chat saved before its sessions were comes back as all seen; an edit starts a new session.
        chat.restore(vec![("user".into(), "x".into()), ("assistant".into(), "y".into())], Some("s".into()), None, None);
        assert!(chat.cli_unseen("claude-code").is_empty());
        chat.rewind(0);
        assert!(chat.cli_unseen("claude-code").is_empty());
    }

    #[test]
    fn a_chat_opened_again_still_gives_its_session_the_turns_it_missed() {
        let chat = Chat::default();
        let q = |text: &str| json!({ "role": "user", "content": text });
        let a = |text: &str| json!({ "role": "assistant", "content": text });
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("one"), a("1"), "one", "1");
        let t = chat.begin("anthropic");
        chat.commit(&t, q("two"), a("2"), "two", "2");
        // The island keeps what each session saw, and gives it back (another
        // chat opened in between, the workshop, Lumo started again).
        let saved = chat.cli_state().unwrap();
        let session = chat.cli_session();
        let turns = vec![("user".into(), "one".into()), ("assistant".into(), "1".into()), ("user".into(), "two".into()), ("assistant".into(), "2".into())];
        chat.restore(turns.clone(), session.clone(), Some(saved.clone()), None);
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("s"));
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")]);
        // A saved state that is not one, or past the turns, is made to fit.
        chat.restore(turns.clone(), session.clone(), Some("not json".into()), None);
        assert!(chat.cli_unseen("claude-code").is_empty(), "as chats saved before: all seen");
        chat.restore(turns[..2].to_vec(), session.clone(), Some(saved), None);
        assert!(chat.cli_unseen("claude-code").is_empty());
        let odd = r#"{"last":"claude-code","sessions":[{"provider":"claude-code","id":"s","seen":3,"aside":[1,3,8],"own":[[2,"x"],[3,""],[3,"y"]]},{"provider":"openai","id":"o","seen":0},{"provider":"claude-code","id":"twice","seen":0}]}"#;
        chat.restore(turns, session, Some(odd.into()), None);
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("s"));
        assert_eq!(chat.cli_session_for("openai"), None, "not a CLI");
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")], "seen 3 is 2, and the places that don't fit go");
    }

    #[test]
    fn a_command_keeps_what_its_session_missed_for_the_next_question() {
        let chat = Chat::default();
        let q = |text: &str| json!({ "role": "user", "content": text });
        let a = |text: &str| json!({ "role": "assistant", "content": text });
        let t = chat.begin("antigravity-cli");
        chat.set_cli_session(&t, "c");
        chat.commit(&t, q("one"), a("1"), "one", "1");
        let t = chat.begin("openai");
        chat.commit(&t, q("two"), a("2"), "two", "2");
        // /usage runs on its own: the conversation is still owed "two".
        let t = chat.begin_aside("antigravity-cli");
        chat.commit(&t, q("/usage"), a("80% left"), "/usage", "80% left");
        assert_eq!(chat.cli_unseen("antigravity-cli"), vec![q("two"), a("2")], "and not the command");
        // A command in the session itself (Claude Code's /context) the same.
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("three"), a("3"), "three", "3");
        let t = chat.begin("openai");
        chat.commit(&t, q("four"), a("4"), "four", "4");
        let t = chat.begin_aside("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("/context"), a("40%"), "/context", "40%");
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("four"), a("4")]);
        // With nothing missed, a command is simply seen.
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("five"), a("5"), "five", "5");
        let t = chat.begin_aside("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("/cost"), a("$1"), "/cost", "$1");
        assert!(chat.cli_unseen("claude-code").is_empty());
        // Kept with the chat.
        let saved = chat.cli_state().unwrap();
        assert!(saved.contains(r#""aside":[4]"#), "{saved}");
    }

    #[test]
    fn what_claude_code_wrote_by_itself_after_another_answer_is_not_told_it_again() {
        let chat = Chat::default();
        let q = |text: &str| json!({ "role": "user", "content": text });
        let a = |text: &str| json!({ "role": "assistant", "content": text });
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("measure it"), a("started"), "measure it", "started");
        let t = chat.begin("openai");
        chat.commit(&t, q("two"), a("2"), "two", "2");
        // Its background command ends: the chat shows it under the last answer.
        chat.add_own("claude-code", Some("s"), "Done: 42 ms.");
        assert_eq!(chat.begin("gemini").history[3]["content"], "2\n\nDone: 42 ms.", "the other providers are told it");
        // Claude Code is told "two" and its answer, without its own words.
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")]);
        // So after the chat is opened again, as the island joined it.
        let saved = chat.cli_state();
        let turns = vec![("user".into(), "measure it".into()), ("assistant".into(), "started".into()), ("user".into(), "two".into()), ("assistant".into(), "2\n\nDone: 42 ms.".into())];
        chat.restore(turns, chat.cli_session(), saved, None);
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")]);
    }

    #[test]
    fn two_things_claude_code_wrote_by_itself_after_another_answer_are_both_left_out() {
        let chat = Chat::default();
        let q = |text: &str| json!({ "role": "user", "content": text });
        let a = |text: &str| json!({ "role": "assistant", "content": text });
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "s");
        chat.commit(&t, q("measure both"), a("started"), "measure both", "started");
        let t = chat.begin("openai");
        chat.commit(&t, q("two"), a("2"), "two", "2");
        chat.add_own("claude-code", Some("s"), "First: 42 ms.");
        chat.add_own("claude-code", Some("s"), "Second: 7 ms.");
        assert_eq!(chat.begin("gemini").history[3]["content"], "2\n\nFirst: 42 ms.\n\nSecond: 7 ms.");
        assert_eq!(chat.cli_unseen("claude-code"), vec![q("two"), a("2")]);
    }

    #[test]
    fn each_cli_resumes_only_its_own_session() {
        let chat = Chat::default();
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "claude-session");
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("claude-session"));
        assert_eq!(chat.cli_session_for("antigravity-cli"), None);
        // Another provider answering in between keeps it.
        let _ = chat.begin("openai");
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("claude-session"));
        // Antigravity CLI answers too: each keeps its own, for going back to it.
        let t = chat.begin("antigravity-cli");
        chat.set_cli_session(&t, "agy-conversation");
        assert_eq!(chat.cli_session_for("antigravity-cli").as_deref(), Some("agy-conversation"));
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("claude-session"));
        // The island keeps the last one tagged, and gets it back to the right CLI.
        let saved = chat.cli_session().unwrap();
        assert_eq!(saved, "antigravity-cli:agy-conversation");
        let both = chat.cli_state();
        chat.rewind(0);
        assert_eq!(chat.cli_session_for("antigravity-cli"), None);
        assert_eq!(chat.cli_session(), None);
        assert_eq!(chat.cli_state(), None);
        chat.restore(vec![], Some(saved.clone()), None, None);
        assert_eq!(chat.cli_session_for("antigravity-cli").as_deref(), Some("agy-conversation"));
        assert_eq!(chat.cli_session_for("claude-code"), None, "a chat saved before keeps its last only");
        chat.restore(vec![], Some(saved), both, None);
        assert_eq!(chat.cli_session().as_deref(), Some("antigravity-cli:agy-conversation"));
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("claude-session"));
        // A Claude Code session goes untagged, as chats were saved before.
        let t = chat.begin("claude-code");
        chat.set_cli_session(&t, "0b5a8f2e-1c3d-4e5f-8a9b-0c1d2e3f4a5b");
        assert_eq!(chat.cli_session().as_deref(), Some("0b5a8f2e-1c3d-4e5f-8a9b-0c1d2e3f4a5b"));
        chat.restore(vec![], Some("0b5a8f2e-1c3d-4e5f-8a9b-0c1d2e3f4a5b".into()), None, None);
        assert_eq!(chat.cli_session_for("claude-code").as_deref(), Some("0b5a8f2e-1c3d-4e5f-8a9b-0c1d2e3f4a5b"));
        assert_eq!(chat.cli_session_for("antigravity-cli"), None);
        chat.restore(vec![], None, None, None);
        assert_eq!(chat.cli_session(), None);
    }

    #[test]
    fn what_claude_code_writes_by_itself_joins_the_last_answer_of_its_session() {
        let chat = Chat::default();
        let t = chat.begin("claude-code");
        let (u, r) = qa("Measure it, and tell me when it is done", "Started: I'll write when it ends.");
        chat.commit(&t, u, r, "Measure it, and tell me when it is done", "Started: I'll write when it ends.");
        chat.set_cli_session(&t, "s1");
        // Another session's (a chat started again since) is not this chat's.
        chat.add_own("claude-code", Some("s0"), "stale");
        chat.add_own("claude-code", None, "stale");
        chat.add_own("codex", Some("s1"), "stale");
        chat.add_own("claude-code", Some("s1"), "Done: 42 ms.");
        let t = chat.begin("claude-code");
        assert_eq!(chat.turns(), 2, "still a question and its answer");
        assert_eq!(t.history[1]["content"], "Started: I'll write when it ends.\n\nDone: 42 ms.");
        // Another provider then gets it in its plain turns too.
        assert_eq!(chat.begin("openai").history[1]["content"], "Started: I'll write when it ends.\n\nDone: 42 ms.");
        // After an edit, nothing joins.
        chat.rewind(0);
        chat.add_own("claude-code", Some("s1"), "late");
        assert_eq!(chat.turns(), 0);
    }

    fn qa(q: &str, a: &str) -> (Value, Value) {
        (json!({"role":"user","content":q}), json!({"role":"assistant","content":a}))
    }

    #[test]
    fn an_edited_message_rewinds_the_conversation_and_forgets_the_cli_session() {
        let chat = Chat::default();
        // A folder and a file that came with the first question, then with the third.
        chat.cli_dirs(Some("C:\\PDFs".into()));
        chat.note_file("a.pdf", "/inbox/a.pdf", 0);
        for (q, a) in [("one", "1"), ("two", "2"), ("three", "3")] {
            if q == "three" {
                chat.cli_dirs(Some("C:\\Later".into()));
                chat.note_file("b.pdf", "/inbox/b.pdf", chat.turns());
            }
            let t = chat.begin("anthropic");
            let (u, r) = qa(q, a);
            chat.commit(&t, u, r, q, a);
        }
        chat.set_cli_session(&chat.begin("anthropic"), "s");
        assert_eq!(chat.cli_dirs(None), ["C:\\PDFs", "C:\\Later"]);
        assert_eq!(chat.files().len(), 2);
        assert_eq!(chat.turns(), 6);

        // An answer still on its way when the edit lands is dropped.
        let late = chat.begin("anthropic");
        chat.rewind(2);
        let (u, r) = qa("late", "x");
        chat.commit(&late, u, r, "late", "x");
        assert_eq!(chat.turns(), 2);

        assert_eq!(chat.cli_session(), None, "Claude Code starts afresh on the kept turns");
        assert_eq!(chat.cli_dirs(None), ["C:\\PDFs"], "the third question's folder went with it");
        assert_eq!(chat.files(), vec![("a.pdf".to_string(), "/inbox/a.pdf".to_string())]);
        let t = chat.begin("anthropic");
        assert!(!t.first);
        assert_eq!(turn_texts(&t.history), vec![("user".into(), json!("one")), ("assistant".into(), json!("1"))]);

        chat.rewind(0);
        assert!(chat.begin("claude-code").first);
        chat.rewind(99); // nothing to cut: no harm
        chat.reset();
        assert!(chat.files().is_empty());
    }

    #[test]
    fn a_local_models_tool_rounds_go_again_before_their_answer() {
        let chat = Chat::default();
        let call = json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "workspace_read", "arguments": "{}" } }] });
        let result = json!({ "role": "tool", "tool_call_id": "c1", "name": "workspace_read", "content": "the file" });
        let t = chat.begin("mantissa");
        let (u, r) = qa("read it", "read");
        chat.commit_with_rounds(&t, u, vec![call.clone(), result.clone()], r, "read it", "read");
        let t = chat.begin("mantissa");
        assert_eq!(t.history.len(), 4, "question, the call, its result, the answer");
        assert_eq!(t.history[1], call);
        assert_eq!(t.history[2], result);
        assert_eq!(t.history[3]["content"], "read");
        assert_eq!(chat.turns(), 2, "the plain turns don't change");
        let (u, r) = qa("continue", "done");
        chat.commit(&t, u, r, "continue", "done");
        assert_eq!(chat.begin("mantissa").history.len(), 6);
        assert!(chat.history_chars() > "the file".len());
        // A summary of both turns: the rounds go with them.
        chat.set_compact(4, "Read and done.".into());
        assert_eq!(chat.begin("mantissa").history.len(), 2);
        // An edit of the first question drops them; another provider never sees them.
        chat.rewind(0);
        let t = chat.begin("mantissa");
        let (u, r) = qa("read it", "read");
        chat.commit_with_rounds(&t, u, vec![call, result], r, "read it", "read");
        assert_eq!(chat.begin("mantissa").history.len(), 4);
        assert_eq!(chat.begin("ollama").history.len(), 2);
        assert_eq!(chat.begin("mantissa").history.len(), 2, "back to the first: rebuilt from the plain turns");
    }

    #[test]
    fn a_compacted_chat_sends_its_summary_in_place_of_the_turns_it_sums_up() {
        let chat = Chat::default();
        for (q, a) in [("one", "1"), ("two", "2")] {
            let t = chat.begin("ollama");
            let (u, r) = qa(q, a);
            chat.commit(&t, u, r, q, a);
        }
        let (upto, text) = chat.to_compact().expect("something to sum up");
        assert_eq!(upto, 4);
        assert!(text.contains("User: one") && text.contains("Assistant: 2"), "{text}");
        chat.set_compact(upto, "We counted to two.".into());
        assert!(chat.to_compact().is_none(), "nothing new since");
        let t = chat.begin("ollama");
        assert_eq!(t.history.len(), 2);
        assert!(t.history[0]["content"].as_str().unwrap().contains("We counted to two."));
        let (u, r) = qa("three", "3");
        chat.commit(&t, u, r, "three", "3");
        assert_eq!(chat.turns(), 6, "the turns stay, for an edit to find its place");
        assert_eq!(chat.begin("ollama").history.len(), 4);
        // A later /compact sums up the summary and what came after.
        let (_, text) = chat.to_compact().unwrap();
        assert!(text.contains("We counted to two.") && text.contains("User: three") && !text.contains("User: one"), "{text}");
        // An edit of a summed-up question drops the summary.
        chat.rewind(2);
        assert_eq!(chat.begin("ollama").history.len(), 2);
        assert!(chat.begin("ollama").history[0]["content"] == "one");
        // A saved chat comes back with its summary; a bad one is ignored.
        chat.restore(vec![("user".into(), "a".into()), ("assistant".into(), "b".into())], None, None, Some((2, "S".into())));
        assert_eq!(chat.begin("ollama").history.len(), 2);
        assert!(chat.begin("ollama").history[0]["content"].as_str().unwrap().contains('S'));
        chat.restore(vec![("user".into(), "a".into())], None, None, Some((4, "S".into())));
        assert_eq!(chat.begin("ollama").history[0]["content"], "a");
    }

    #[test]
    fn a_dropped_file_s_text_counts_when_a_local_chat_is_compacted() {
        // A local model's question went with a long file's text; its plain
        // record says only the file's name.
        let chat = Chat::default();
        let t = chat.begin("mantissa");
        let file = "x".repeat(300_000);
        chat.commit(&t, json!({ "role": "user", "content": format!("File: Fisica2.tex\nFile contents:\n{file}\n\nChe ne pensi?") }), json!({ "role": "assistant", "content": "Bello." }), "File: Fisica2.tex\n\nChe ne pensi?", "Bello.");
        let (upto, text) = chat.to_compact().unwrap();
        // The text summed up is short; what goes to the model is not.
        let summary = "The user asked about Fisica2.tex; the assistant liked it, and more words than the turns summed up had.".repeat(3);
        assert!(summary.len() > text.len());
        let (before, after) = chat.chars_if_compacted(upto, &summary);
        assert!(before > 300_000 && after < 1_000, "{before} {after}");
        // Compacted, the file's text no longer goes with the next question.
        let epoch = chat.epoch();
        assert!(chat.set_compact_since(epoch, upto, summary));
        let next = chat.begin("mantissa");
        assert!(next.history.iter().all(|m| m.to_string().len() < 1_000), "{:?}", next.history);
    }

    #[test]
    fn a_summary_of_a_conversation_that_changed_meanwhile_is_not_kept() {
        let chat = Chat::default();
        chat.restore(vec![("user".into(), "a".into()), ("assistant".into(), "b".into())], None, None, None);
        let epoch = chat.epoch();
        let (upto, _) = chat.to_compact().unwrap();
        // An edit (or a new chat) while the model sums up.
        chat.rewind(0);
        chat.restore(vec![("user".into(), "x".into()), ("assistant".into(), "y".into())], None, None, None);
        assert!(!chat.set_compact_since(epoch, upto, "about a and b".into()));
        assert_eq!(chat.begin("ollama").history[0]["content"], "x");
        // Unchanged: kept.
        let epoch = chat.epoch();
        assert!(chat.set_compact_since(epoch, upto, "about x and y".into()));
        assert!(chat.begin("ollama").history[0]["content"].as_str().unwrap().contains("about x and y"));
    }

    #[test]
    fn a_chat_opened_again_with_an_unanswered_question_can_still_be_compacted() {
        // Its last question failed, or was stopped before a word: saved without an answer.
        let chat = Chat::default();
        chat.restore(vec![("user".into(), "a".into()), ("assistant".into(), "b".into()), ("user".into(), "c".into())], None, None, None);
        let epoch = chat.epoch();
        let (upto, text) = chat.to_compact().expect("the question and its answer");
        assert_eq!(upto, 2);
        assert!(text.contains("User: a") && text.contains("Assistant: b") && !text.contains("User: c"), "{text}");
        assert!(chat.set_compact_since(epoch, upto, "about a and b".into()), "kept, not 'the chat changed'");
        assert!(chat.to_compact().is_none(), "nothing new since");
        // Only the unanswered question: nothing to sum up.
        chat.restore(vec![("user".into(), "a".into())], None, None, None);
        assert!(chat.to_compact().is_none());
    }

    #[test]
    fn a_file_taken_out_of_the_context_is_told_once_and_not_carried_again() {
        let chat = Chat::default();
        chat.note_file("a.pdf", "/inbox/a.pdf", 0);
        chat.note_file("b.pdf", "/inbox/b.pdf", 0);
        assert_eq!(chat.forgotten_note(), "");
        // The AI read a.pdf where it is: its name finds the inbox's copy.
        chat.forget_file("a.pdf", "C:\\Docs\\a.pdf");
        assert_eq!(chat.files(), vec![("b.pdf".to_string(), "/inbox/b.pdf".to_string())]);
        let note = chat.forgotten_note();
        assert!(note.contains("removed these files") && note.contains("- a.pdf: C:\\Docs\\a.pdf"), "{note}");
        chat.forget_file("a.pdf", "C:\\Docs\\a.pdf");
        assert_eq!(chat.forgotten_note(), note, "once");
        chat.told_forgotten(&note);
        assert_eq!(chat.forgotten_note(), "");
        // Attached again: nothing to say about it.
        chat.forget_file("b.pdf", "/inbox/b.pdf");
        chat.note_file("b.pdf", "/inbox/b.pdf", 2);
        assert_eq!(chat.forgotten_note(), "");
    }

    #[test]
    fn stop_drops_the_request_and_only_the_current_turn() {
        fn block_on<T>(f: impl Future<Output = T>) -> T {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
        }
        let chat = Chat::default();
        // Stop pressed with nothing running is forgotten by the next turn.
        chat.stop();
        chat.arm();
        let quick: Option<u8> = block_on(chat.unless_stopped(async { 7 }));
        assert_eq!(quick, Some(7));

        let stop = chat.arm();
        let never = std::future::pending::<u8>();
        let pressed = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            stop.stop();
        });
        assert_eq!(block_on(chat.unless_stopped(never)), None);
        pressed.join().unwrap();
        assert!(chat.stopper().is_stopped());
        chat.arm();
        assert!(!chat.stopper().is_stopped());
    }

    #[test]
    fn a_reply_says_when_it_was_stopped() {
        let r = serde_json::to_value(ChatReply::answer("hi".into(), None)).unwrap();
        assert_eq!(r, json!({"text":"hi","turns":0}));
        let r = serde_json::to_value(ChatReply::stopped("h".into(), Some("s".into()))).unwrap();
        assert_eq!(r, json!({"text":"h","session":"s","stopped":true,"turns":0}));
    }

    #[test]
    fn a_shared_folder_stays_readable_until_the_chat_ends() {
        let chat = Chat::default();
        assert!(chat.cli_dirs(None).is_empty());
        assert_eq!(chat.cli_dirs(Some("C:\\PDFs".into())), ["C:\\PDFs"]);
        assert_eq!(chat.cli_dirs(Some("C:\\PDFs".into())), ["C:\\PDFs"], "once");
        assert_eq!(chat.cli_dirs(None), ["C:\\PDFs"], "the next turn too");
        chat.reset();
        assert!(chat.cli_dirs(None).is_empty());
        for i in 0..20 {
            chat.cli_dirs(Some(format!("C:\\d{i}")));
        }
        assert_eq!(chat.cli_dirs(None).len(), 8);
    }

    #[test]
    fn a_turn_is_recorded_only_once_it_succeeds() {
        let chat = Chat::default();
        let t = chat.begin("anthropic");
        assert!(t.first);
        assert!(t.history.is_empty());
        // A failed turn records nothing: the next one is still the first.
        let t = chat.begin("anthropic");
        assert!(t.first);
        chat.commit(&t, json!({"role":"user","content":[{"type":"text","text":"hi"}]}), json!({"role":"assistant","content":[{"type":"text","text":"hello"}]}), "hi", "hello");
        let t = chat.begin("anthropic");
        assert!(!t.first);
        assert_eq!(t.history.len(), 2);
        assert!(t.history[0]["content"].is_array());
    }

    #[test]
    fn switching_provider_never_sends_claude_blocks_to_another_one() {
        let chat = Chat::default();
        let t = chat.begin("anthropic");
        let blocks = json!([
            {"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{"query":"x"}},
            {"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[]},
            {"type":"text","text":"Found it."}
        ]);
        chat.commit(&t, json!({"role":"user","content":[{"type":"text","text":"look"}]}), json!({"role":"assistant","content":blocks}), "look", "Found it.");

        let t = chat.begin("openai");
        assert!(!t.first);
        assert_eq!(
            turn_texts(&t.history),
            vec![("user".into(), json!("look")), ("assistant".into(), json!("Found it."))]
        );
        let raw = serde_json::to_string(&t.history).unwrap();
        assert!(!raw.contains("web_search"), "{raw}");

        // And back: Claude gets the plain turns too, including OpenAI's answer.
        chat.commit(&t, json!({"role":"user","content":"more"}), json!({"role":"assistant","content":"Sure."}), "more", "Sure.");
        let t = chat.begin("anthropic");
        assert_eq!(t.history.len(), 4);
        assert_eq!(t.history[3], json!({"role":"assistant","content":"Sure."}));
        assert!(!serde_json::to_string(&t.history).unwrap().contains("web_search"));
    }

    #[test]
    fn a_chat_loaded_off_screen_is_kept_until_its_message_goes() {
        let chats = Chats::default();
        let (loaded, made) = chats.load("away");
        assert!(made);
        loaded.restore(vec![("user".into(), "q".into()), ("assistant".into(), "a".into())], None, None, None);
        drop(loaded);
        // Another chat comes on screen before the message goes: "away" stays.
        chats.focus("here");
        assert_eq!(chats.get("away").turns(), 2);
        let (_, made) = chats.load("away");
        assert!(!made, "held already: not restored again");
        // Its message went: once answered and off screen, it can go.
        let answering = chats.get("away");
        chats.unpin("away");
        drop(answering);
        chats.focus("here");
        assert!(chats.find("away").is_none());
    }

    #[test]
    fn a_chat_being_answered_survives_moving_to_another_one() {
        let chats = Chats::default();
        let answering = chats.get("a");
        let t = answering.begin("openai");
        // The user opens another chat, then a third: "a" is still being answered.
        chats.focus("b").reset();
        chats.focus("c");
        let a = chats.get("a");
        assert!(Arc::ptr_eq(&a, &answering));
        a.commit(&t, json!({"role":"user","content":"q"}), json!({"role":"assistant","content":"a"}), "q", "a");
        assert_eq!(chats.get("a").turns(), 2);
        assert_eq!(chats.get("c").turns(), 0);
        // Its own Stop only.
        let other = chats.get("c");
        other.arm();
        answering.arm();
        chats.stop("a");
        assert!(answering.stopper().is_stopped());
        assert!(!other.stopper().is_stopped());
        // Done and off screen: forgotten when another chat comes on screen,
        // as it never was on screen; the last ones that were stay.
        drop((a, answering, other));
        chats.focus("d");
        assert!(chats.find("a").is_none());
        let mut held: Vec<String> = chats.map.lock().unwrap().keys().cloned().collect();
        held.sort();
        assert_eq!(held, ["b", "c", "d"]);
    }

    #[test]
    fn going_back_to_a_chat_keeps_what_a_local_model_read_and_ran() {
        let chats = Chats::default();
        let chat = chats.focus("game");
        let t = chat.begin("mantissa");
        let call = json!({"role":"assistant","content":"","tool_calls":[{"id":"c1","type":"function","function":{"name":"read_file","arguments":"{}"}}]});
        let result = json!({"role":"tool","tool_call_id":"c1","content":"the whole of game.html"});
        chat.commit_with_rounds(&t, json!({"role":"user","content":"File: game.html\n\nFix the jump"}), vec![call, result], json!({"role":"assistant","content":"Fixed."}), "File: game.html\n\nFix the jump", "Fixed.");
        drop(chat);
        // Another chat on screen, then this one again, as the island saved it.
        chats.focus("other");
        let saved: Vec<(String, String)> = vec![("user".into(), "Fix the jump".into()), ("assistant".into(), "Fixed.".into())];
        let chat = chats.focus("game");
        assert!(chat.holds(&saved, &None), "the island's turns are Rust's own");
        // What it read goes with the next question, and a compaction measures it.
        let next = chat.begin("mantissa");
        assert!(next.history.iter().any(|m| m["role"] == "tool"), "{:?}", next.history);
        // Turns that are not its own (another text, a summary it doesn't have) are restored.
        assert!(!chat.holds(&[("user".into(), "Fix the jump".into()), ("assistant".into(), "Done.".into())], &None));
        assert!(!chat.holds(&saved, &Some((2, "A summary".into()))));
        assert!(!chat.holds(&saved[..1], &None));
        assert!(!Chat::new("empty").holds(&[], &None));
    }

    #[test]
    fn only_the_last_chats_on_screen_are_kept() {
        let chats = Chats::default();
        chats.focus("first").restore(vec![("user".into(), "q".into()), ("assistant".into(), "a".into())], None, None, None);
        for id in ["b", "c", "d"] {
            chats.focus(id);
        }
        assert_eq!(chats.find("first").map(|c| c.turns()), Some(2), "{KEPT_CHATS} kept besides the one on screen");
        chats.focus("e");
        assert!(chats.find("first").is_none());
        // Back on screen, an old one moves to the front again.
        chats.focus("b");
        chats.focus("f");
        assert!(chats.find("b").is_some());
        assert!(chats.find("c").is_none());
    }

    #[test]
    fn an_answer_that_lands_after_a_reset_or_a_switch_is_dropped() {
        let chat = Chat::default();
        let t = chat.begin("openai");
        chat.reset();
        chat.commit(&t, json!({"role":"user","content":"q"}), json!({"role":"assistant","content":"a"}), "q", "a");
        assert!(chat.begin("openai").first);

        let t = chat.begin("openai");
        let _other = chat.begin("google");
        chat.commit(&t, json!({"role":"user","content":"q"}), json!({"role":"assistant","content":"a"}), "q", "a");
        assert!(chat.begin("google").first);
    }

    #[test]
    fn the_language_to_write_in_is_named_and_english_around_is_not_it() {
        crate::i18n::set_for_test("it");
        let note = language_note();
        assert!(note.contains("or in Italian, the language Lumo shows"), "{note}");
        assert!(note.contains("never switch to English because of it"));
        assert!(note.contains("Lumo's listen tool"), "what Lumo sends back later is the user's language too");
        assert!(system_prompt(true, true).ends_with(&note), "every API provider is told");
        // It may go on Claude Code's command line: plain words only.
        assert!(!note.contains(['%', '"', '&', '|', '<', '>', '^', '`', '(', ')']));
        crate::i18n::set_for_test("en");
        assert!(language_note().contains("or in English, the language Lumo shows"));
    }

    #[test]
    fn the_prompt_names_no_one_and_claims_web_search_only_for_claude() {
        let p = system_prompt(true, true);
        assert!(p.starts_with("You are Lumo, a personal AI assistant living at the top of the user's screen."));
        assert!(p.contains("web search access"));
        assert!(p.contains("light Markdown"));
        let p = system_prompt(false, false);
        assert!(p.starts_with("You are Lumo, a personal AI assistant living at the top of the user's screen."));
        assert!(!p.contains("web search"));
        assert!(p.contains("no web access"));
        // The timer: Lumo's tool where the provider has it, the line otherwise.
        assert!(system_prompt(false, true).contains("set_timer tool"));
        assert!(!p.contains("set_timer") && p.contains("[[timer 10m"));
    }

    #[test]
    fn every_chat_is_told_the_rich_blocks_in_plain_words() {
        // Every provider's instructions: the API chats' (claude.rs,
        // openai_compat.rs, through system_prompt_in), whatever the timer and
        // web search; the CLIs' and local models' are checked in their files.
        for (web, timer) in [(true, true), (false, false), (true, false), (false, true)] {
            let p = system_prompt(web, timer);
            assert!(p.contains(rich_note!()), "{web} {timer}");
            assert!(p.contains(math_note!()));
            assert!(p.contains("Avoid tables and big headings: the chat window is small."));
        }
        let note = rich_note!();
        // The syntaxes src/views/markdown.ts and src/views/rich read, every
        // card's, by the keys a model copies.
        for kind in ["[!NOTE]", "[!TIP]", "[!IMPORTANT]", "[!WARNING]", "[!CAUTION]"] {
            assert!(note.contains(kind), "{kind}");
        }
        for fence in ["lumo-checklist", "lumo-steps", "lumo-cards", "lumo-calc", "lumo-plot", "lumo-quiz", "lumo-chart", "lumo-timeline"] {
            assert!(note.contains(fence), "{fence}");
        }
        for key in [
            "task lists",
            "same title",
            "diff blocks, the file path after diff",
            "## step name",
            "sub:",
            "icon:",
            "- key: value",
            "formula:",
            "input: symbol, name, min..max, value, unit",
            "output: symbol, name, expression, unit",
            "vertical bars",
            "step s",
            "x**2",
            "y:",
            "x: min..max",
            "yrange:",
            "region:",
            "? question",
            "- wrong answer and + right answer",
            "a quote line",
            "= a few words",
            "bar or line",
            "unit:",
            "series:",
            "a line per label, as Q1: 1200, 1450",
            "date name: detail",
            "from..to",
            "![what it shows](https://",
        ] {
            assert!(note.contains(key), "{key}");
        }
        // A region is where its conditions hold, a curve among them, and
        // only when an area is asked for (calc.ts parseRegion reads it).
        assert!(note.contains("only when an area is asked for") && note.contains("the points where all its conditions hold") && note.contains("y ≥ 0 and y ≤ sin(x) for the area under a curve"));
        // What local models got wrong when the note only named them: the
        // callout's quote lines, a chart row's shape, one line per input, no TeX.
        assert!(note.contains("every line a quote line") && note.contains("each on one line") && note.contains("never TeX") && note.contains("exactly one right"));
        assert!(note.contains("on your own, unasked") && note.contains("makes the answer clearer") && note.contains("never one made up") && note.contains("on any site"));
        // It goes on Claude Code's command line too (claude_code.rs): nothing
        // cmd.exe reads as syntax, and on one line.
        assert!(!note.contains(['%', '"', '&', '|', '<', '>', '^', '`', '\n']));
        assert!(note.starts_with(' '), "it follows the note before it");
        // It goes with every message, all the cards included: worded so a
        // model gets each one right the first time, and no longer than that
        // (about 650 tokens at four characters a token).
        assert!(note.len() < 2600, "{} bytes", note.len());
    }

    #[test]
    fn every_chat_is_told_to_link_the_files_it_names() {
        let note = files_note!();
        assert!(note.contains("whole path, as [report.pdf](C:"));
        assert!(!note.contains(['%', '"', '&', '|', '<', '>', '^', '`', '\n']), "it goes on a command line");
        for (web, timer) in [(true, true), (false, false)] {
            assert!(system_prompt(web, timer).contains(note));
        }
    }

    #[test]
    fn a_file_goes_with_any_question_and_the_window_with_the_first_only() {
        let file = ChatContext::File { name: "a.txt".into(), path: "/x/a.txt".into() };
        assert_eq!(plain_question(true, Some(&file), "why?"), "File: a.txt\n\nwhy?");
        // Dropped mid-conversation: it goes with the next question all the same.
        assert_eq!(plain_question(false, Some(&file), "why?"), "File: a.txt\n\nwhy?");
        let win = ChatContext::Window { app_name: "Code".into(), title: "main.rs".into(), url: None };
        assert_eq!(plain_question(true, Some(&win), "q"), "Context — App: Code, Window: main.rs\n\nq");
        assert_eq!(plain_question(false, Some(&win), "q"), "q");
        assert_eq!(window_line("Edge", "Docs", Some("https://x.dev")), "Context — App: Edge, Window: Docs, URL: https://x.dev");
    }

    #[test]
    fn the_model_comes_from_the_settings_or_the_provider_default() {
        let mut s = Settings::default();
        assert_eq!(model_for(&s, "anthropic"), claude::DEFAULT_MODEL);
        assert_eq!(model_for(&s, "openai"), openai_compat::provider("openai").unwrap().default_model);
        assert_eq!(model_for(&s, "ollama"), "");
        s.chat_models.insert("openai".into(), " gpt-x ".into());
        s.chat_models.insert("ollama".into(), "llama3.2".into());
        s.model = "claude-haiku-4-5".into();
        assert_eq!(model_for(&s, "openai"), "gpt-x");
        assert_eq!(model_for(&s, "ollama"), "llama3.2");
        assert_eq!(model_for(&s, "anthropic"), "claude-haiku-4-5");
    }

    #[test]
    fn the_screen_goes_in_front_of_the_question_as_paths_images_or_a_refusal() {
        use crate::screen::{ShotRef, WindowInfo};
        let screen = ScreenContext {
            windows: vec![WindowInfo { id: 0, title: "Docs".into(), app: "msedge".into(), active: true, minimized: false }],
            shots: vec![ShotRef { name: "Screen 1".into(), path: "/inbox/s1.png".into() }],
            selection: None,
            selections: Vec::new(),
            files: Vec::new(),
            folder: None,
            folders: Vec::new(),
            shared_windows: Vec::new(),
            tabs: Vec::new(),
            documents: Vec::new(),
        };
        for cli in ["claude-code", "antigravity-cli"] {
            let (q, images) = with_screen(cli, false, Some(&screen), "what is this?".into()).unwrap();
            assert!(q.contains("Read them from these paths:\n- Screen 1: /inbox/s1.png"), "{cli}");
            assert!(q.contains("- Docs — msedge (active)"));
            assert!(q.ends_with("what is this?"));
            assert!(images.is_empty(), "{cli} reads the file itself");
        }

        for provider in ["anthropic", "openai", "google", "openrouter"] {
            let (q, images) = with_screen(provider, false, Some(&screen), "q".into()).unwrap();
            assert_eq!(images, vec!["/inbox/s1.png".to_string()], "{provider}");
            assert!(!q.contains("/inbox/s1.png"));
            assert!(q.contains("(attached: Screen 1)"));
        }

        assert_eq!(
            with_screen("ollama", false, Some(&screen), "q".into()).unwrap_err(),
            "This model doesn't see pictures. Pick one that does, or ask without the screenshot."
        );

        // Unless its server says the model sees pictures: they go as images.
        let (_, images) = with_screen("ollama", true, Some(&screen), "q".into()).unwrap();
        assert!(!images.is_empty());
        // The window list alone is text: every provider takes it.
        let windows_only = ScreenContext { shots: vec![], ..screen.clone() };
        let (q, images) = with_screen("ollama", false, Some(&windows_only), "q".into()).unwrap();
        assert!(q.starts_with("Windows open on the user's computer") && q.ends_with("q") && images.is_empty());

        // So is a selection, for every provider.
        let selected = ScreenContext {
            selection: Some(crate::screen::SelectionRef { text: "Le contrat\n".into(), app: "Acrobat".into(), title: "bail.pdf".into() }),
            ..Default::default()
        };
        for provider in ["claude-code", "anthropic", "openai", "ollama"] {
            let (q, images) = with_screen(provider, false, Some(&selected), "translate".into()).unwrap();
            assert_eq!(
                q,
                "The user selected this text in Acrobat (\"bail.pdf\") and shared it just now:\n<selected_text>\nLe contrat\n</selected_text>\n\ntranslate",
                "{provider}"
            );
            assert!(images.is_empty());
        }

        assert_eq!(with_screen("openai", false, None, "q".into()).unwrap(), ("q".to_string(), vec![]));
        assert_eq!(with_screen("ollama", false, Some(&ScreenContext::default()), "q".into()).unwrap(), ("q".to_string(), vec![]));
    }

    #[test]
    fn only_screenshots_in_the_inbox_ride_along() {
        use crate::screen::ShotRef;
        let outside = ScreenContext { shots: vec![ShotRef { name: "x".into(), path: "/etc/passwd".into() }], ..Default::default() };
        assert!(checked_screen("a", outside).is_err());
        assert!(checked_screen("a", ScreenContext::default()).is_ok());
    }

    #[test]
    fn only_files_in_the_inbox_ride_along() {
        let base = std::env::temp_dir().join(format!("lumo-chat-ctx-{}", std::process::id()));
        let inbox = base.join("inbox");
        std::fs::create_dir_all(inbox.join("sub")).unwrap();
        std::fs::write(inbox.join("a.txt"), b"a").unwrap();
        std::fs::write(base.join("secret.txt"), b"s").unwrap();
        std::fs::write(inbox.join("sub").join("b.txt"), b"b").unwrap();
        assert!(is_inside(&inbox, &inbox.join("a.txt")));
        assert!(!is_inside(&inbox, &base.join("secret.txt")));
        assert!(!is_inside(&inbox, &inbox.join("..").join("secret.txt")));
        assert!(!is_inside(&inbox, &inbox.join("sub").join("b.txt")));
        assert!(!is_inside(&inbox, &inbox.join("missing.txt")));
        assert!(!is_inside(&inbox, &inbox));
        let _ = std::fs::remove_dir_all(&base);
        // Sent: in its own chat's folder only, never another chat's.
        let (a, b) = ("test-ctx-chat-a", "test-ctx-chat-b");
        crate::files::forget_chat(a);
        std::fs::create_dir_all(crate::files::chat_dir(a)).unwrap();
        let sent = crate::files::chat_dir(a).join("sent.txt");
        std::fs::write(&sent, b"x").unwrap();
        let file = |p: &std::path::Path| ChatContext::File { name: "sent.txt".into(), path: p.to_string_lossy().to_string() };
        assert!(checked_context(a, file(&sent)).is_ok());
        assert!(checked_context(b, file(&sent)).is_err());
        assert!(checked_context("", file(&sent)).is_err());
        crate::files::forget_chat(a);
    }

    #[test]
    fn a_chat_runs_with_its_own_permissions() {
        let settings = Settings { chat_permission_mode: "auto".into(), chat_permission_mode_agy: "auto".into(), ..Settings::default() };
        // None named (an older page): the settings' own.
        let same = with_permissions(settings.clone(), None);
        assert_eq!((same.chat_permission_mode.as_str(), same.chat_permission_mode_agy.as_str()), ("auto", "auto"));
        assert_eq!(permissions_of(None, None), None);
        // The chat's: Ask for approval, and Antigravity CLI not picked yet (asks too).
        let own = permissions_of(Some("default"), Some("")).unwrap();
        let s = with_permissions(settings.clone(), Some(&own));
        assert_eq!(s.permission_mode_for("claude-code"), "default");
        assert_eq!(s.permission_mode_for(crate::antigravity_cli::PROVIDER), "default");
        // Plan only for Antigravity CLI alone.
        let s = with_permissions(settings.clone(), permissions_of(Some(" auto "), Some("plan")).as_ref());
        assert_eq!(s.permission_mode_for("codex"), "auto");
        assert_eq!(s.permission_mode_for(crate::antigravity_cli::PROVIDER), "plan");
        // No shared mode: the settings' one stays.
        let s = with_permissions(settings.clone(), permissions_of(None, Some("plan")).as_ref());
        assert_eq!(s.chat_permission_mode, "auto");
    }

    #[test]
    fn each_chat_keeps_its_permissions_until_it_is_deleted() {
        let (a, b) = ("perm-test-chat-a", "perm-test-chat-b");
        set_chat_permissions(a, permissions_of(Some("plan"), None));
        set_chat_permissions(b, permissions_of(Some("auto"), Some("default")));
        assert_eq!(chat_permissions(a).map(|p| p.mode), Some("plan".into()));
        assert_eq!(chat_permissions(b).map(|p| p.agy), Some("default".into()));
        set_chat_permissions(a, None);
        assert_eq!(chat_permissions(a), None);
        assert!(chat_permissions(b).is_some());
        set_chat_permissions(b, None);
        // No chat id: nothing kept.
        set_chat_permissions("", permissions_of(Some("auto"), None));
        assert_eq!(chat_permissions(""), None);
    }

    #[test]
    fn a_chat_is_answered_by_its_own_provider_and_model() {
        let settings = Settings {
            chat_provider: "openai".into(),
            chat_models: [("openai".to_string(), "gpt-4o".to_string())].into_iter().collect(),
            ..Settings::default()
        };
        // Anthropic's model is `model`; the others' are kept by provider.
        let a = with_pick(settings.clone(), Some("anthropic"), Some("claude-opus-5-5"), None);
        assert_eq!(a.chat_provider, ANTHROPIC);
        assert_eq!(model_for(&a, ANTHROPIC), "claude-opus-5-5");
        let b = with_pick(settings.clone(), Some("openrouter"), Some("openrouter/auto"), None);
        assert_eq!((b.chat_provider.as_str(), model_for(&b, "openrouter").as_str()), ("openrouter", "openrouter/auto"));
        assert_eq!(model_for(&b, "openai"), "gpt-4o");
        // No model: that provider's own.
        let c = with_pick(settings.clone(), Some("claude-code"), None, None);
        assert_eq!(c.chat_provider, "claude-code");
        // Nothing named: the settings as they are.
        let d = with_pick(settings.clone(), None, Some("x"), Some("max"));
        assert_eq!((d.chat_provider.as_str(), model_for(&d, "openai").as_str()), ("openai", "gpt-4o"));
        assert_eq!(with_pick(settings.clone(), Some(" "), None, None).chat_provider, "openai");
        // A provider taken out of the chat: the settings' own answers.
        let hidden = Settings { hidden_chat_providers: vec!["codex".into()], ..settings };
        let e = with_pick(hidden.clone(), Some("codex"), Some("gpt-5"), Some("max"));
        assert_eq!((e.chat_provider.as_str(), model_for(&e, "codex").as_str()), ("openai", model_for(&hidden, "codex").as_str()));
        assert_eq!(d.chat_effort, hidden.chat_effort, "no provider named: the effort stays too");
        assert_eq!(e.chat_effort, hidden.chat_effort);
    }

    #[test]
    fn a_chat_is_answered_with_its_own_effort() {
        let settings = Settings { chat_provider: "claude-code".into(), chat_effort: "low".into(), ..Settings::default() };
        assert_eq!(with_pick(settings.clone(), Some("claude-code"), Some("default"), Some("max")).chat_effort, "max");
        // "" is the provider's own effort, picked as such.
        assert_eq!(with_pick(settings.clone(), Some("claude-code"), None, Some("")).chat_effort, "");
        // None (Antigravity CLI, a chat saved before): the settings' own.
        assert_eq!(with_pick(settings, Some("codex"), Some("gpt-5"), None).chat_effort, "low");
    }

    #[test]
    fn mid_turn_queue_supports_add_take_clear_and_prefix_stripping() {
        let id = "test-mid-turn-q-1";
        clear_mid_turn(id);
        assert!(queue_mid_turn(id, "m1", "first follow-up"));
        assert!(!queue_mid_turn(id, "m1", "duplicate id ignored"));
        assert!(queue_mid_turn(id, "m2", "second follow-up"));
        assert!(!queue_mid_turn(id, "m3", "   "));
        // Orchestra chats are handled by orchestra.rs, not chat.rs mid-turn queue.
        assert!(!queue_mid_turn("orch-p1-m-t1", "m4", "nope"));
        assert_eq!(peek_mid_turn(id).len(), 2);
        assert!(unqueue_mid_turn(id, "m1"));
        assert!(!unqueue_mid_turn(id, "m1"));
        assert_eq!(peek_mid_turn(id).len(), 1);
        assert_eq!(peek_mid_turn(id)[0].text, "second follow-up");
        clear_mid_turn(id);
        assert!(peek_mid_turn(id).is_empty());

        // Stripping pre-step assistant text preserves only what was written after.
        assert_eq!(strip_committed_prefix("Checking styles...\n\nApplying 12px radius.", "Checking styles..."), "Applying 12px radius.");
        assert_eq!(strip_committed_prefix("Applying 12px radius.", "Checking styles..."), "Applying 12px radius.");
        assert_eq!(strip_committed_prefix("Para 1\n\nPara 2\n\nPara 3", "Para 1\n\nPara 2"), "Para 3");
    }

    #[test]
    fn everyone_at_work_for_a_chat_reads_its_message_once() {
        let id = "test-mid-turn-parts";
        let part = "test-mid-turn-parts#carries-out";
        begin_mid_turn(id);
        assert!(!mail_waits(id) && !mail_waits(part));
        assert!(queue_mid_turn(id, "m1", "Not that window"));
        assert!(mail_waits(id) && mail_waits(part), "a part's message is its chat's");
        clear_mid_turn(id);
        finish_mid_turn(id);

        let mail = |at| QueuedMail { id: "m1".into(), text: "Not that window".into(), at };
        let mut state = MidTurnState { read: vec![(mail(50), vec![part.into()])], ..Default::default() };
        assert!(state.unread(part, 10).is_empty(), "it read it already");
        assert_eq!(state.unread(id, 0).len(), 1, "the chat that waits on the part reads it too");
        assert!(state.unread(id, 0).is_empty(), "once");
        assert!(state.unread("test-mid-turn-parts#plans", 60).is_empty(), "a part begun later starts from a plan that knows");
    }

    #[test]
    fn apply_mid_turn_keeps_chronological_alternating_turns() {
        let chat = Chat::new("test-mid-turn-history");
        let turn = chat.begin(claude_code::PROVIDER);
        chat.set_cli_session(&turn, "s1");
        chat.commit(
            &turn,
            json!({ "role": "user", "content": "Analyze CSS" }),
            json!({ "role": "assistant", "content": "Checking styles...\n\nDone with 12px." }),
            "Analyze CSS",
            "Checking styles...\n\nDone with 12px.",
        );
        let delivered = vec![DeliveredMail {
            prefix: "Checking styles...".into(),
            items: vec![QueuedMail { id: "q1".into(), text: "Use 12px radius".into(), at: 1 }],
        }];
        chat.apply_mid_turn(&delivered, "Done with 12px.");
        let c = chat.inner.lock().unwrap();
        assert_eq!(c.plain.len(), 4);
        assert_eq!(c.plain[0], json!({ "role": "user", "content": "Analyze CSS" }));
        assert_eq!(c.plain[1], json!({ "role": "assistant", "content": "Checking styles..." }));
        assert_eq!(c.plain[2], json!({ "role": "user", "content": "Use 12px radius" }));
        assert_eq!(c.plain[3], json!({ "role": "assistant", "content": "Done with 12px." }));
        assert_eq!(c.cli.of(claude_code::PROVIDER).unwrap().seen, 4);
        drop(c);

        // When no assistant text preceded the mid-turn message, plain stays strictly alternating.
        let chat2 = Chat::new("test-mid-turn-no-prefix");
        let turn2 = chat2.begin(ANTHROPIC);
        chat2.commit(
            &turn2,
            json!({ "role": "user", "content": "Q1" }),
            json!({ "role": "assistant", "content": "A1" }),
            "Q1",
            "A1",
        );
        let delivered2 = vec![DeliveredMail {
            prefix: String::new(),
            items: vec![QueuedMail { id: "q2".into(), text: "Q2".into(), at: 2 }],
        }];
        chat2.apply_mid_turn(&delivered2, "A1");
        let c2 = chat2.inner.lock().unwrap();
        assert_eq!(c2.plain.len(), 2);
        assert_eq!(c2.plain[0], json!({ "role": "user", "content": "Q1\n\nQ2" }));
        assert_eq!(c2.plain[1], json!({ "role": "assistant", "content": "A1" }));
    }

    #[test]
    fn screenshots_are_enabled_for_google_openai_anthropic_and_clis() {
        assert!(sees_images("google"));
        assert!(sees_images("openai"));
        assert!(sees_images("anthropic"));
        assert!(sees_images("claude-code"));
        assert!(sees_images("openrouter"));
    }

    #[test]
    fn api_tools_note_lists_cli_pc_tools_and_the_question_says_the_cwd() {
        let dir = std::env::temp_dir().join(format!("lumo-chat-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let chat_id = format!("test-api-note-{}", std::process::id());
        crate::pc_tools::set_chat_cwd(&chat_id, &dir);
        let note = api_tools_note("");
        for tool in ["pc_read", "pc_write", "pc_edit", "pc_glob", "pc_grep", "pc_run", "pc_stop"] {
            assert!(note.contains(tool), "missing {tool} in api_tools_note_for");
        }
        assert!(note.contains("images"), "pc_read image support should be mentioned");
        assert!(!note.contains(&dir.to_string_lossy().to_string()), "the instructions stay the same whatever the folder");

        // Said with the first question, then only when it changes, or when what said it is gone (a chat opened again).
        let said = cwd_note(&chat_id, &[]).unwrap();
        assert!(said.contains(&dir.to_string_lossy().to_string()), "{said}");
        let blocks = json!({ "role": "user", "content": [{ "type": "text", "text": said }, { "type": "text", "text": "q" }] });
        let text = json!({ "role": "user", "content": format!("{said}\n\nq") });
        let answer = json!({ "role": "assistant", "content": "a" });
        for told in [&blocks, &text] {
            assert_eq!(cwd_note(&chat_id, &[told.clone(), answer.clone()]), None);
        }
        assert_eq!(cwd_note(&chat_id, &[json!({ "role": "user", "content": "q" }), answer.clone()]), Some(said.clone()));
        crate::pc_tools::set_chat_cwd(&chat_id, std::env::temp_dir());
        let moved = cwd_note(&chat_id, &[blocks.clone(), answer.clone()]).unwrap();
        assert_ne!(moved, said);
        let then = json!({ "role": "user", "content": format!("{moved}\n\nq") });
        assert_eq!(cwd_note(&chat_id, &[blocks.clone(), answer.clone(), then.clone(), answer.clone()]), None);
        crate::pc_tools::set_chat_cwd(&chat_id, &dir);
        assert_eq!(cwd_note(&chat_id, &[blocks, answer.clone(), then, answer]), Some(said), "back to the first one: said again");

        let file = dir.join("sample.txt");
        std::fs::write(&file, "hi").unwrap();
        let ctx = ChatContext::File { name: "sample.txt".into(), path: file.to_string_lossy().to_string() };
        assert_eq!(resolve_api_cwd("plain-chat", None, Some(&ctx)), Some(dir.clone()));

        crate::pc_tools::forget(&chat_id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
