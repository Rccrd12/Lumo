// Projects (the island calls them so; the code, orchestras): a coordinator
// that plans and hands the work out, and threads that do it. A project has a
// name, an icon, what the user wants to work on (its goal, which every member
// is told), a folder of the user's where the threads work, and the model and
// effort of each role. Each member is a chat of its own (chat.rs), answered by
// the model picked for its role: the coordinator never changes or runs a file,
// it has only the tools below to start threads, write to them, read them and
// ask the user, and to read the project's files for a quick look
// (orchestra_reads.rs); each thread has the chat's tools, minus agents of its own, plus a
// folder of copies (workspace.rs) shared by every thread of the orchestra.
//
// The user writes to the coordinator or to any thread. Members write to each
// other with their tools. A message to a member that is answering is given to
// it at its next step, after the tool it is running (`with_mail`, read by
// tools.rs call_for_chat); one to a member that is not starts a turn for it.
//
// Lumo knows which thread is changing which file of the shared folder
// (`claim`): another thread that tries to change it is told who has it, and
// the coordinator is told too. A thread lets its files go when its turn ends.
//
// Members are answered by the chat's API providers and local models only
// (claude.rs, openai_compat.rs, local_chat.rs): each adds this module's
// tools and words for a member's chat (`shape_tools`, `note`).
//
// %LOCALAPPDATA%\com.rccrd12.lumo\orchestra\<id>.json keeps each orchestra:
// its members, what they said, and their conversations as plain turns.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::chat::{self, Chat, ChatContext};
use crate::screen::{ScreenContext, ShotRef};
use crate::island::WINDOW_LABEL;

pub use crate::orchestra_tool_defs::{
    parse_chat, ASK_USER, COORDINATOR, LIST_THREADS, MAX_WAKE_SECONDS, MESSAGE_COORDINATOR, MESSAGE_THREAD, NAMES, READ_MESSAGES, READ_THREAD, REMEMBER,
    REOPEN_THREAD, RESOLVE_THREAD, SHARE_FILE, START_THREAD, STOP_THREAD, WAKE_ME,
};
use crate::orchestra_tool_defs::{MEMBER, PREFIX};

/// The most threads an orchestra holds.
const MAX_THREADS: usize = 8;
/// The most characters of a message a member reads of another's in `read_thread`.
const READ_CLIP: usize = 4_000;
/// The most characters of a project's goal ("What do you want to work on?").
pub const GOAL_MAX: usize = 8_000;
/// The most characters of a project's name.
const TITLE_MAX: usize = 60;
/// A usage limit that says no time: tried again after this long (seconds).
const LIMIT_RETRY: u64 = 15 * 60;
/// What the coordinator answers when a thread's answer needs nothing from it:
/// kept in its conversation, never shown.
pub const QUIET: &str = "[quiet]";
/// What a member stopped by a usage limit is told when they reset.
const RESUMED: &str = "The usage limits have reset: go on with your task from where you stopped.";
/// How many times in a row a member goes on by itself (`goes_on`) before it
/// waits for someone to write to it: a message from the user, the
/// coordinator or a thread counts again from 0.
const GO_ON_MAX: u8 = 8;
/// What a member whose turn reached its last round of tools is told.
const GO_ON_ROUNDS: &str = "(Lumo: your last answer reached the limit of tool rounds of one turn, so its last tool calls did not run. Go on with your task from where you stopped.)";

// ── What is kept ──────────────────────────────────────────────────────────────

/// A role's provider, model and effort ("" each: the chat's own).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Pick {
    pub provider: String,
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Step {
    pub step: String,
    pub status: String,
    /// Claude Code's task id (TaskCreate's), for its TaskUpdate.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Opt {
    pub label: String,
    pub consequence: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Card {
    pub question: String,
    pub options: Vec<Opt>,
    pub recommended: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chose: Option<usize>,
    /// The user wrote to the member instead of choosing: the card is closed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub words: bool,
}

impl Card {
    /// Still waiting for the user: no option chosen, nothing written instead.
    pub fn open(&self) -> bool {
        self.chose.is_none() && !self.words
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FileRef {
    pub path: String,
    pub name: String,
    pub markdown: bool,
}

/// One line of a member's chat as the island shows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Message {
    pub id: String,
    pub at: u64,
    /// "user", "assistant", "relay", "card", "file" or "note".
    pub kind: String,
    /// "user", "coordinator", a thread's id, or "lumo".
    pub from: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileRef>,
    /// A note's kind: "lock", "started", "stopped", "error".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A message to this member: "queued" until it reads it, then "mid-turn"
    /// (read at a step of its answer) or "woke" (it started a turn).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered: Option<String>,
    /// A message this member sent: to whom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// A "lock" note: the member changing the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    /// A "limit" note: when the member goes on (ms since the epoch); none when it waits for the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// The user's message: what went with it (core/sent.ts SentItem), shown on its bubble as in a chat.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<Value>,
    /// An answer: what its turn did besides its words, drawn under it as a
    /// chat's (`computer`, `warning`, `fix` from its reply; `files`, `commands`,
    /// `speed` from the turn's events, kept by the island: orchestra_keep_answer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Activity {
    pub kind: String,
    pub detail: String,
}

/// What the user attached to a message (its line's id, a file, what was
/// shared from the screen), waiting for the turn that reads it.
pub type Attached = (String, Option<ChatContext>, Option<ScreenContext>);

/// A message waiting for its member to read it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Mail {
    pub from: String,
    pub text: String,
    /// The id of its line in the member's chat, marked when it is read.
    pub line: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub id: String,
    pub chat: String,
    pub title: String,
    pub task: String,
    pub pick: Pick,
    /// "idle", "working", "waiting", "paused" (a usage limit), "done", "failed" or "stopped".
    pub state: String,
    pub activity: Option<Activity>,
    pub plan: Vec<Step>,
    pub messages: Vec<Message>,
    /// Its conversation as (message, answer) pairs, to give it back after Lumo restarts.
    pub history: Vec<(String, String)>,
    /// Its CLI's sessions and what each saw (`Chat::cli_state`): after a
    /// restart the CLI resumes its own session, not a fresh one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    /// The message of the turn running: Lumo closing in the middle (an
    /// update) gives it back to the member with its next message.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub turn: String,
    /// What the user attached to the messages waiting (a file, screenshots, a
    /// selection…), in their chat's folder, by the id of the message's line:
    /// it goes with the turn that reads them.
    #[serde(skip)]
    pub attached: Vec<Attached>,
    /// Where its conversation was compacted and its summary (`Chat::restore`), as a chat keeps it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact: Option<(usize, String)>,
    /// Asked to be compacted while a turn of its ran: before its next one.
    #[serde(skip)]
    pub compact_due: bool,
    /// What its last turn's messages brought, to go again with Retry or Edit.
    #[serde(skip)]
    pub last_attached: Vec<Attached>,
    pub mail: Vec<Mail>,
    /// It said its task is done (message_coordinator with done).
    pub done: bool,
    /// How many times in a row it went on by itself (`goes_on`), since someone last wrote to it.
    #[serde(skip)]
    pub went_on: u8,
    /// Stopped by a usage limit: when it goes on by itself (ms since the epoch).
    pub resume_at: Option<u64>,
    /// Consecutive blind retries when a provider reports a limit without a reset time.
    #[serde(skip)]
    pub limit_retries: u8,
    /// When Lumo wakes it (ms since the epoch) and what for, as it asked (wake_me_later).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<(u64, String)>,
    /// How full its context was at its last answer (tokens used, its window),
    /// for the usage menu after Lumo starts again, before its next answer says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<(u64, u64)>,
    /// Resolved (a thread only): put away by the user or the coordinator,
    /// nothing left to do; reopened by either, or by a message to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<Resolved>,
    /// A turn of its is running.
    #[serde(skip)]
    pub running: bool,
    /// It wrote to the coordinator during this turn: its answer is not sent on too.
    #[serde(skip)]
    pub wrote_coordinator: bool,
    /// A local model's tokens in the turn running and how fast (local_chat.rs
    /// `made`): kept with its answer, as a chat's, whatever the island shows meanwhile.
    #[serde(skip)]
    pub speed: Option<Value>,
    /// Messages had come for it that it had not read yet when Lumo closed:
    /// it reads them once Lumo has started again (`go_on`).
    #[serde(skip)]
    pub unread: bool,
    /// Full text streamed so far in the running turn (`note_live`), and the
    /// byte offset already committed before a mid-turn user message.
    #[serde(skip)]
    pub live_shown: String,
    #[serde(skip)]
    pub live_split: usize,
}

/// When a thread was resolved (ms since the epoch), and by whom: "user" or "coordinator".
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Resolved {
    pub at: u64,
    pub by: String,
}

/// A file of the shared folder a thread is changing.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Lock {
    pub path: String,
    pub member: String,
    #[serde(skip)]
    key: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Orchestra {
    pub id: String,
    pub title: String,
    /// Its icon (one of the island's, core/project-icons.ts) and its colour ("#rrggbb"; "" for none).
    pub icon: String,
    pub color: String,
    /// What the user wants to work on: every member is told it.
    pub goal: String,
    /// The user's folder the threads work in ("": the project's own shared folder only).
    pub folder: String,
    /// Its environment: the user's GitHub repositories ("owner/name") Lumo
    /// clones for it (`ensure_repos`), in its folder or its own.
    pub repos: Vec<String>,
    /// A member stopped by a usage limit goes on by itself once they reset.
    pub resume: bool,
    pub created: u64,
    pub updated: u64,
    pub coordinator: Member,
    pub threads: Vec<Member>,
    /// The coordinator's plan.
    pub plan: Vec<Step>,
    /// The pick a new thread starts with.
    pub thread_pick: Pick,
    /// The files members handed over (share_file): the reader may open them.
    pub shared: Vec<String>,
    /// The project's memory (save_memory): what every member, now and later,
    /// reads at the start of its turns. One note per subject.
    pub memory: Vec<MemoryNote>,
    /// The last id given to a line.
    pub next: u64,
    /// The highest thread number given (t1, t2…): a thread deleted never gives its id to a new one.
    pub last_thread: u32,
    #[serde(skip)]
    pub locks: Vec<Lock>,
}

/// A note of a project's memory: its subject, its text, who wrote it last and when.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MemoryNote {
    pub subject: String,
    pub text: String,
    pub by: String,
    pub at: u64,
}

/// The most notes a project's memory keeps, and the most characters of each.
const MAX_NOTES: usize = 30;
const MAX_NOTE: usize = 2_000;

/// What New project and a project's settings set.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Project {
    pub title: String,
    pub icon: String,
    pub color: String,
    pub goal: String,
    pub folder: String,
    pub repos: Vec<String>,
    pub coordinator: Pick,
    pub thread: Pick,
    pub resume: bool,
}

/// A project as the list of projects shows it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub color: String,
    pub goal: String,
    pub updated: u64,
    /// "waiting" (a member asks the user), "working", "paused" (a usage limit), "done", "stopped" or "idle".
    pub state: String,
    /// How many of its members are at work.
    pub working: usize,
    /// The member that asks the user, when one does.
    pub asking: String,
    pub plan_done: usize,
    pub plan_total: usize,
    pub coordinator: Pick,
    pub thread: Pick,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// The chat id of member `member` of orchestra `id`.
pub fn member_chat(id: &str, member: &str) -> String {
    format!("{PREFIX}{id}{MEMBER}{member}")
}

/// The chat whose folder of copies a chat works in (workspace.rs dir): the
/// orchestra's one for every member, else its own.
pub fn shared_folder(chat: &str) -> String {
    match parse_chat(chat) {
        Some((id, _)) => format!("{PREFIX}{id}"),
        None => chat.to_string(),
    }
}

impl Member {
    fn new(id: &str, orchestra: &str, title: &str, task: &str, pick: Pick) -> Self {
        Member {
            id: id.to_string(),
            chat: member_chat(orchestra, id),
            title: title.to_string(),
            task: task.to_string(),
            pick,
            state: "idle".into(),
            ..Default::default()
        }
    }

    fn waits_for_user(&self) -> bool {
        self.messages.iter().any(|m| m.kind == "card" && m.card.as_ref().is_some_and(Card::open))
    }

    /// The steps of its plan done, and how many there are.
    fn plan_done(&self) -> (usize, usize) {
        (self.plan.iter().filter(|s| s.status == "completed").count(), self.plan.len())
    }

    /// Its plan has steps it has not done, and it did not say its task is done.
    fn plan_left(&self) -> bool {
        let (done, total) = self.plan_done();
        !self.done && done < total
    }

    /// Its state once no turn runs.
    fn settled(&self) -> &'static str {
        if self.waits_for_user() {
            "waiting"
        } else if self.done {
            "done"
        } else {
            "idle"
        }
    }
}

impl Orchestra {
    pub fn new(id: &str, coordinator: Pick, thread: Pick) -> Self {
        let at = now();
        Orchestra {
            id: id.to_string(),
            created: at,
            updated: at,
            coordinator: Member::new(COORDINATOR, id, "Coordinator", "", coordinator),
            thread_pick: thread,
            ..Default::default()
        }
    }

    /// What the user set for the project (New project, its settings): the
    /// coordinator's pick, and the threads' for the threads to come and for
    /// those started with it (one the user gave a model of its own keeps it).
    pub fn apply(&mut self, p: Project) -> Result<(), String> {
        let title = clip(p.title.trim(), TITLE_MAX);
        if title.is_empty() {
            return Err(crate::i18n::t("A project needs a name."));
        }
        let folder = p.folder.trim().trim_matches('"').to_string();
        if !folder.is_empty() && !Path::new(&folder).is_absolute() {
            return Err(crate::i18n::t("The project's folder must be a full path."));
        }
        let color = p.color.trim();
        let hex = color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit());
        self.title = title;
        self.icon = p.icon.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(32).collect();
        self.color = if hex { color.to_lowercase() } else { String::new() };
        self.goal = p.goal.trim().chars().take(GOAL_MAX).collect();
        self.folder = folder;
        self.repos = repos_of(&p.repos);
        self.resume = p.resume;
        self.coordinator.pick = p.coordinator;
        for m in self.threads.iter_mut().filter(|m| m.pick == self.thread_pick) {
            m.pick = p.thread.clone();
        }
        self.thread_pick = p.thread;
        self.updated = now();
        Ok(())
    }

    /// The model and effort of one member, from the model button of its chat:
    /// the coordinator's is the project's own; a thread's is that thread's
    /// only, the others and those to come keep the project's.
    pub fn set_pick(&mut self, member: &str, pick: Pick) -> Result<(), String> {
        self.member_mut(member).ok_or_else(|| format!("There is no member {member}."))?.pick = pick;
        self.updated = now();
        Ok(())
    }

    /// How the list of projects shows it.
    pub fn summary(&self) -> Summary {
        let members: Vec<&Member> = std::iter::once(&self.coordinator).chain(self.threads.iter()).collect();
        let working = members.iter().filter(|m| m.state == "working").count();
        let asking = members.iter().find(|m| m.state == "waiting" || m.waits_for_user()).map(|m| m.id.clone()).unwrap_or_default();
        let state = if !asking.is_empty() {
            "waiting"
        } else if working > 0 {
            "working"
        } else if members.iter().any(|m| m.state == "paused") {
            "paused"
        } else if !self.threads.is_empty() && self.threads.iter().all(|t| t.state == "done" || t.resolved.is_some()) {
            "done"
        } else if members.iter().any(|m| m.resolved.is_none() && (m.state == "stopped" || m.state == "failed")) {
            "stopped"
        } else {
            "idle"
        };
        Summary {
            id: self.id.clone(),
            title: self.title.clone(),
            icon: self.icon.clone(),
            color: self.color.clone(),
            goal: self.goal.clone(),
            updated: self.updated,
            state: state.into(),
            working,
            asking,
            plan_done: self.plan.iter().filter(|s| s.status == "completed").count(),
            plan_total: self.plan.len(),
            coordinator: self.coordinator.pick.clone(),
            thread: self.thread_pick.clone(),
        }
    }

    fn line_id(&mut self) -> String {
        self.next += 1;
        format!("m{}", self.next)
    }

    pub fn member(&self, id: &str) -> Option<&Member> {
        if id == COORDINATOR {
            Some(&self.coordinator)
        } else {
            self.threads.iter().find(|t| t.id == id)
        }
    }

    pub fn member_mut(&mut self, id: &str) -> Option<&mut Member> {
        if id == COORDINATOR {
            Some(&mut self.coordinator)
        } else {
            self.threads.iter_mut().find(|t| t.id == id)
        }
    }

    /// A thread named by the model: its id ("t2"), or its title.
    fn find_thread(&self, name: &str) -> Option<String> {
        let name = name.trim();
        let lower = name.to_lowercase();
        self.threads
            .iter()
            .find(|t| t.id == name)
            .or_else(|| self.threads.iter().find(|t| t.title.to_lowercase() == lower))
            .map(|t| t.id.clone())
    }

    fn title_of(&self, member: &str) -> String {
        match member {
            "user" => "the user".into(),
            "lumo" => "Lumo".into(),
            COORDINATOR => "the coordinator".into(),
            id => self.member(id).map(|m| format!("thread \"{}\" ({id})", m.title)).unwrap_or_else(|| id.to_string()),
        }
    }

    fn push(&mut self, member: &str, mut line: Message) -> Option<String> {
        let id = self.line_id();
        line.id = id.clone();
        line.at = now();
        self.updated = line.at;
        self.member_mut(member)?.messages.push(line);
        Some(id)
    }

    /// Records a usage-limit pause on `member`: updates the trailing "limit"
    /// note in-place when a retry hits the limit again, instead of stacking
    /// duplicate blocks in the chat.
    fn record_limit(&mut self, member: &str, text: String, until: Option<u64>) {
        let now_ms = now();
        if let Some(last) = self.member_mut(member).and_then(|m| m.messages.last_mut()).filter(|l| l.kind == "note" && l.note.as_deref() == Some("limit")) {
            last.at = now_ms;
            last.text = text;
            last.until = until;
            self.updated = now_ms;
            return;
        }
        self.push(member, Message { kind: "note".into(), from: "lumo".into(), note: Some("limit".into()), text, until, ..Default::default() });
    }

    /// Queues Lumo's internal resume prompt for `member` once its usage limit
    /// resets, without adding an untranslated English relay line to the chat or
    /// duplicating `RESUMED` in `mail`. Returns whether `member` should be woken.
    fn queue_resumed(&mut self, member: &str, until: u64) -> Option<bool> {
        let m = self.member_mut(member)?;
        if m.state != "paused" || m.resume_at != Some(until) {
            return None;
        }
        m.resume_at = None;
        m.state = "idle".into();
        if !m.mail.iter().any(is_resumed) {
            m.mail.push(Mail { from: "lumo".into(), text: RESUMED.into(), line: String::new() });
        }
        let wakes = !m.running;
        self.updated = now();
        Some(wakes)
    }

    /// A message from `from` (the user, a member, Lumo) to `to`: a line of
    /// `to`'s chat, waiting for it to read it. Whether `to` must be woken
    /// (no turn of its runs).
    pub fn deliver(&mut self, from: &str, to: &str, text: &str) -> Result<bool, String> {
        self.deliver_with(from, to, text, Vec::new(), None)
    }

    /// `deliver`, with what went with it shown on its bubble: then it may be
    /// only that, nothing written, as a chat's question may.
    /// `asked`: what the member reads when it is not what the chat shows (a
    /// "/tool" command, asked of the member in words, as a chat's is).
    pub fn deliver_with(&mut self, from: &str, to: &str, text: &str, sent: Vec<Value>, asked: Option<&str>) -> Result<bool, String> {
        let text = text.trim();
        if text.is_empty() && sent.is_empty() {
            return Err("The message is empty.".into());
        }
        let running = self.member(to).ok_or_else(|| format!("There is no member {to}."))?.running;
        // The user wrote instead of choosing: the member's open cards close, as
        // a card answered in words does, and it is told so with the message.
        let mut closed = Vec::new();
        if from == "user" {
            let m = self.member_mut(to).expect("checked above");
            for card in m.messages.iter_mut().filter_map(|l| l.card.as_mut()).filter(|c| c.open()) {
                card.words = true;
                closed.push(card.question.clone());
            }
        }
        let kind = if from == "user" { "user" } else { "relay" };
        let line = Message { kind: kind.into(), from: from.into(), text: text.into(), delivered: Some("queued".into()), sent, ..Default::default() };
        let line = self.push(to, line).unwrap_or_default();
        // What the sender wrote shows in its own chat too, as sent.
        if from != "user" && from != "lumo" && from != to {
            self.push(from, Message { kind: "relay".into(), from: from.into(), to: Some(to.into()), text: text.into(), ..Default::default() });
        }
        let member = self.member_mut(to).expect("checked above");
        let mut read = asked.filter(|a| !a.trim().is_empty()).unwrap_or(text).to_string();
        for question in closed {
            read.push_str(&format!(
                "\n\n(Your card \"{}\" is closed: the user wrote this instead of choosing. If it does not answer it, ask again.)",
                clip(&question, 200)
            ));
        }
        member.mail.push(Mail { from: from.into(), text: read, line });
        // A new message: a thread that was done or stopped is not any more, and one resolved is open again.
        member.done = false;
        if from == "user" {
            member.limit_retries = 0;
        }
        if member.state == "stopped" || member.state == "done" || member.state == "failed" {
            member.state = "idle".into();
        }
        let reopened = member.resolved.take().is_some();
        if reopened {
            self.note_resolved(to, "reopened", from);
        }
        Ok(!running)
    }

    /// The coordinator's log says thread `thread` was resolved or reopened (`note`) by `by`.
    fn note_resolved(&mut self, thread: &str, note: &str, by: &str) {
        let title = self.member(thread).map(|m| m.title.clone()).unwrap_or_default();
        self.push(COORDINATOR, Message { kind: "note".into(), from: thread.into(), note: Some(note.into()), text: title, holder: Some(by.into()), ..Default::default() });
    }

    /// Thread `thread` resolved (`on`) or reopened by `by` ("user" or "coordinator"): a resolved
    /// thread is put away, stopped if it was working, its open cards closed. Only a thread. The
    /// coordinator reads it in the list of threads it is given at each turn (`note_for`).
    pub fn resolve(&mut self, thread: &str, on: bool, by: &str) -> Result<(), String> {
        if thread == COORDINATOR {
            return Err("Only a thread can be resolved.".into());
        }
        let m = self.member(thread).ok_or_else(|| format!("There is no thread {thread}."))?;
        if m.resolved.is_some() == on {
            return Err(format!("{thread} is already {}.", if on { "resolved" } else { "open" }));
        }
        if on {
            stop_member(self, thread);
            let m = self.member_mut(thread).expect("checked above");
            for card in m.messages.iter_mut().filter_map(|l| l.card.as_mut()).filter(|c| c.open()) {
                card.words = true;
            }
            if m.state == "waiting" {
                m.state = m.settled().into();
            }
            m.resolved = Some(Resolved { at: now(), by: by.into() });
        } else {
            self.member_mut(thread).expect("checked above").resolved = None;
        }
        self.note_resolved(thread, if on { "resolved" } else { "reopened" }, by);
        self.updated = now();
        Ok(())
    }

    /// The user deletes thread `thread` for good: its chat, its messages, its place. Only the
    /// user can (the coordinator has no tool for it). Nothing shows in the coordinator's log: the
    /// thread is gone from the list of threads it is given at each turn (`note_for`), and a
    /// message to it is answered with the threads there are.
    pub fn delete_thread(&mut self, thread: &str) -> Result<String, String> {
        if thread == COORDINATOR {
            return Err("The coordinator can't be deleted.".into());
        }
        let at = self.threads.iter().position(|t| t.id == thread).ok_or_else(|| format!("There is no thread {thread}."))?;
        stop_member(self, thread);
        let gone = self.threads.remove(at);
        self.updated = now();
        Ok(gone.chat)
    }

    /// A thread whose turn ended with nothing in its chat, having written to
    /// the coordinator instead (message_coordinator): what it wrote last,
    /// since `since` (ms), is its answer there, shown as a turn's answer is
    /// rather than folded. Its words, or None.
    pub fn answer_from_report(&mut self, member: &str, since: u64) -> Option<String> {
        if member == COORDINATOR {
            return None;
        }
        let m = self.member_mut(member)?;
        let at = m.messages.iter().rposition(|x| x.kind == "relay" && x.from == member && x.to.as_deref() == Some(COORDINATOR) && x.at >= since)?;
        let speed = m.speed.take();
        let line = &mut m.messages[at];
        line.kind = "assistant".into();
        line.to = None;
        // The turn's tokens and how fast go under it, as under an answer in its chat.
        if let Some(s) = speed {
            let mut kept = match line.answer.take() {
                Some(Value::Object(k)) => k,
                _ => serde_json::Map::new(),
            };
            kept.insert("speed".into(), s);
            line.answer = Some(Value::Object(kept));
        }
        Some(line.text.clone())
    }

    /// `member`'s CLI answered by itself between two of its turns (`own_answer`):
    /// shown as its answer, kept with its last one, and sent on to the
    /// coordinator as a thread's answer is. Whether the coordinator must be woken.
    pub fn own_answer(&mut self, member: &str, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() || (member == COORDINATOR && text.starts_with(QUIET)) {
            return false;
        }
        let Some(m) = self.member_mut(member) else { return false };
        if let Some((_, answer)) = m.history.last_mut() {
            answer.push_str("\n\n");
            answer.push_str(text);
        }
        self.push(member, Message { kind: "assistant".into(), from: member.into(), text: text.into(), ..Default::default() });
        member != COORDINATOR && self.forward_reply(member, text, None)
    }

    /// A thread's answer in its own chat, sent on to the coordinator as this
    /// project's threads report: the user sees it in the thread, the
    /// coordinator reads it (with what the user had written, when the user
    /// asked) and sums it up or says nothing. Whether the coordinator must be
    /// woken: not while it answers, nor stopped by the user or a usage limit.
    pub fn forward_reply(&mut self, thread: &str, text: &str, user: Option<&str>) -> bool {
        let text = text.trim();
        if text.is_empty() || thread == COORDINATOR || self.member(thread).is_none() {
            return false;
        }
        let line = Message { kind: "relay".into(), from: thread.into(), text: text.into(), note: Some("reply".into()), delivered: Some("queued".into()), ..Default::default() };
        let line = self.push(COORDINATOR, line).unwrap_or_default();
        let mut mail = String::from("(Its answer in its own chat: the user sees it there.)\n");
        if let Some(asked) = user.map(str::trim).filter(|u| !u.is_empty()) {
            mail.push_str(&format!("The user had written to it:\n{}\n\nIt answered:\n", clip(asked, READ_CLIP)));
        }
        mail.push_str(&clip(text, READ_CLIP * 2));
        // Its turn is over with its plan unfinished: it does nothing more by
        // itself, so the coordinator knows to write to it if it should go on.
        if let Some(m) = self.member(thread).filter(|m| m.plan_left() && !m.waits_for_user()) {
            let (done, total) = m.plan_done();
            mail.push_str(&format!(
                "\n\n(Its turn is over with its plan at {done} of {total} steps, and it does nothing more until it is written to: if it should go on, tell it with message_thread.)"
            ));
        }
        let c = &mut self.coordinator;
        c.mail.push(Mail { from: thread.into(), text: mail, line });
        !c.running && c.state != "stopped" && c.state != "paused"
    }

    /// The messages `member` has not read, as one text, each marked read as `how`.
    pub fn take_mail(&mut self, member: &str, how: &str) -> Option<String> {
        // What the user attached goes with the turn that reads it: such
        // messages wait for the member's next turn (`take_mail_attached`
        // gives them with it, to a member that reads files by their path).
        if how == "mid-turn" && !self.member(member)?.attached.is_empty() {
            return None;
        }
        self.read_mail(member, how)
    }

    /// `take_mail` at a step of the member's turn, with what the messages
    /// brought: for Claude Code, which reads the files where they are.
    pub fn take_mail_attached(&mut self, member: &str) -> Option<(String, Vec<Attached>)> {
        let attached = std::mem::take(&mut self.member_mut(member)?.attached);
        match self.read_mail(member, "mid-turn") {
            Some(text) => Some((text, attached)),
            None => {
                self.member_mut(member)?.attached = attached;
                None
            }
        }
    }

    fn read_mail(&mut self, member: &str, how: &str) -> Option<String> {
        let mail = std::mem::take(&mut self.member_mut(member)?.mail);
        if mail.is_empty() {
            return None;
        }
        let lines: Vec<String> = mail.iter().map(|m| m.line.clone()).collect();
        // Mid-turn delivery while the member already streamed some text: commit
        // that pre-step text above the user bubble so chronological order holds.
        if how == "mid-turn" {
            let pre = self.member_mut(member).and_then(|m| {
                let mut split = m.live_split.min(m.live_shown.len());
                while split > 0 && !m.live_shown.is_char_boundary(split) {
                    split -= 1;
                }
                let text = m.live_shown[split..].trim().to_string();
                m.live_split = m.live_shown.len();
                let quiet = member == COORDINATOR && text.starts_with(QUIET);
                (!text.is_empty() && !quiet).then_some(text)
            });
            if let Some(text) = pre {
                self.push(member, Message { kind: "assistant".into(), from: member.into(), text, ..Default::default() });
            }
        }
        if let Some(m) = self.member_mut(member) {
            let mut moved_user: Vec<Message> = Vec::new();
            let mut kept: Vec<Message> = Vec::with_capacity(m.messages.len());
            for mut line in std::mem::take(&mut m.messages) {
                if lines.contains(&line.id) {
                    let was_queued_user = line.kind == "user" && line.delivered.as_deref() == Some("queued");
                    line.delivered = Some(how.into());
                    if was_queued_user {
                        moved_user.push(line);
                        continue;
                    }
                }
                kept.push(line);
            }
            kept.extend(moved_user);
            m.messages = kept;
        }
        self.updated = now();
        if mail.len() == 1 && mail[0].from == "user" {
            return Some(mail[0].text.clone());
        }
        Some(mail.iter().map(|m| format!("[From {}]\n{}", self.title_of(&m.from), m.text)).collect::<Vec<_>>().join("\n\n"))
    }

    /// Cancel or Edit of the user's message `message` to `member` while it
    /// waits to be read, as a chat's queued question: it goes from its chat,
    /// with what it brought. Its text and what went with it, or None once read.
    pub fn unqueue(&mut self, member: &str, message: &str) -> Option<(String, Vec<Value>)> {
        let m = self.member_mut(member)?;
        let at = m.mail.iter().position(|x| x.line == message && x.from == "user")?;
        m.mail.remove(at);
        m.attached.retain(|(line, _, _)| line != message);
        let line = m.messages.iter().position(|x| x.id == message).map(|i| m.messages.remove(i));
        self.updated = now();
        line.map(|l| (l.text, l.sent))
    }

    /// Retry or Edit: `member`'s last message from the user, `message`, and
    /// what came after it in its chat go, as a chat's question and its answer
    /// do; the message goes again (`text`, edited, or as it was). Only while
    /// nothing else came of its answer: no thread started, no message sent,
    /// no card, and the coordinator not yet reading what it answered.
    /// Returns the text and what went with it, and how many of its turns stay.
    pub fn rewind(&mut self, member: &str, message: &str, text: Option<&str>) -> Result<(String, Vec<Value>, usize), String> {
        let not_now = || crate::i18n::t("This message can't be sent again: what came of its answer has gone on.");
        let m = self.member(member).ok_or_else(|| format!("There is no member {member}."))?;
        if m.running {
            return Err(not_now());
        }
        let at = m.messages.iter().rposition(|x| x.kind == "user" && x.note.as_deref() != Some("answer")).ok_or_else(not_now)?;
        if m.messages[at].id != message {
            return Err(not_now());
        }
        let after = &m.messages[at + 1..];
        // Only its answers and Lumo's lines about them: anything else went on to others.
        if !after.iter().all(|x| x.kind == "assistant" || (x.kind == "note" && x.from == "lumo")) {
            return Err(not_now());
        }
        let answers = after.iter().filter(|x| x.kind == "assistant").count();
        // Its answer sent on to the coordinator: taken back while still unread, otherwise too late.
        let forwarded: Vec<String> = if member == COORDINATOR {
            Vec::new()
        } else {
            self.coordinator.messages.iter().filter(|x| x.kind == "relay" && x.from == member && x.note.as_deref() == Some("reply") && x.at >= m.messages[at].at).map(|x| x.id.clone()).collect()
        };
        if forwarded.iter().any(|id| self.coordinator.messages.iter().any(|x| &x.id == id && x.delivered.as_deref() != Some("queued"))) {
            return Err(not_now());
        }
        self.coordinator.messages.retain(|x| !forwarded.contains(&x.id));
        self.coordinator.mail.retain(|x| !forwarded.contains(&x.line));
        let m = self.member_mut(member).expect("checked above");
        let line = m.messages[at].clone();
        m.messages.truncate(at);
        let keep = m.history.len().saturating_sub(answers);
        m.history.truncate(keep);
        if m.compact.as_ref().is_some_and(|(upto, _)| keep * 2 < *upto) {
            m.compact = None;
        }
        m.cli = None;
        m.done = false;
        if m.state != "waiting" {
            m.state = m.settled().into();
        }
        self.updated = now();
        let said = text.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or(line.text);
        Ok((said, line.sent, keep))
    }

    /// A new thread, its task as its first message from the coordinator.
    pub fn start_thread(&mut self, title: &str, task: &str) -> Result<String, String> {
        let (title, task) = (title.trim(), task.trim());
        if title.is_empty() || task.is_empty() {
            return Err("A thread needs a title and a task.".into());
        }
        // Resolved threads don't count: they are put away.
        if self.threads.iter().filter(|t| t.resolved.is_none()).count() >= MAX_THREADS {
            return Err(format!(
                "An orchestra has at most {MAX_THREADS} open threads: give the work to one that is done, with message_thread, or resolve one that has nothing left to do (resolve_thread)."
            ));
        }
        let n = self.threads.iter().filter_map(|t| t.id.strip_prefix('t')?.parse::<u32>().ok()).max().unwrap_or(0).max(self.last_thread) + 1;
        self.last_thread = n;
        let id = format!("t{n}");
        let thread = Member::new(&id, &self.id.clone(), &clip(title, 60), task, self.thread_pick.clone());
        self.threads.push(thread);
        let started = Message { kind: "note".into(), from: id.clone(), note: Some("started".into()), text: clip(title, 60), ..Default::default() };
        self.push(COORDINATOR, started);
        self.deliver(COORDINATOR, &id, task)?;
        // The task shows once in the coordinator's chat: as the thread it started.
        if let Some(c) = self.member_mut(COORDINATOR) {
            if c.messages.last().is_some_and(|m| m.kind == "relay" && m.to.as_deref() == Some(id.as_str())) {
                c.messages.pop();
            }
        }
        Ok(id)
    }

    /// The decision card `line` of `member` answered with option `choice`:
    /// the answer goes to the member as a message from the user.
    pub fn answer(&mut self, member: &str, line: &str, choice: usize) -> Result<bool, String> {
        let m = self.member_mut(member).ok_or("No such member.")?;
        let card = m.messages.iter_mut().find(|l| l.id == line).and_then(|l| l.card.as_mut()).ok_or("No such card.")?;
        if !card.open() {
            return Err("Already answered.".into());
        }
        let opt = card.options.get(choice).cloned().ok_or("No such option.")?;
        card.chose = Some(choice);
        let question = card.question.clone();
        let text = format!("My answer to \"{question}\": {}", opt.label);
        let wake = self.deliver("user", member, &text)?;
        // The card shows the choice: no second line for it.
        if let Some(m) = self.member_mut(member) {
            if let Some(last) = m.messages.last_mut() {
                last.kind = "user".into();
                last.note = Some("answer".into());
            }
        }
        Ok(wake)
    }

    /// `member` may change `path` of the shared folder: no other member
    /// whose turn is running is changing it. Taken for `member` until its turn ends.
    pub fn claim(&mut self, member: &str, path: &str) -> Result<(), String> {
        self.claim_as(member, path, false)
    }

    /// `claim`, for a change already made (a CLI's, seen after it wrote,
    /// `touched`): the member is told by a message, as it can't be stopped.
    pub fn claim_as(&mut self, member: &str, path: &str, made: bool) -> Result<(), String> {
        let key = lock_key(path);
        if key.is_empty() {
            return Ok(());
        }
        let held = self.locks.iter().find(|l| l.key == key && l.member != member).cloned();
        if let Some(held) = held {
            let holder_runs = self.member(&held.member).is_some_and(|m| m.running);
            if holder_runs {
                let who = self.member(&held.member).map(|m| m.title.clone()).unwrap_or_default();
                let mine = self.member(member).map(|m| m.title.clone()).unwrap_or_default();
                // The note, in the chat of who tried and in the coordinator's:
                // who tried (`from`), the file (`text`), who has it (`holder`).
                let note = Message { kind: "note".into(), from: member.into(), note: Some("lock".into()), text: path.trim().into(), holder: Some(held.member.clone()), ..Default::default() };
                self.push(member, note.clone());
                // The coordinator is told: it may share the work out again.
                if member != COORDINATOR {
                    let line = self.push(COORDINATOR, Message { delivered: Some("queued".into()), ..note }).unwrap_or_default();
                    let text = format!(
                        "Thread \"{mine}\" ({member}) tried to change {path}, which thread \"{who}\" ({}) is changing right now. Lumo stopped it and told it to wait or to write to {}. Coordinate them if needed.",
                        held.member, held.member
                    );
                    self.coordinator.mail.push(Mail { from: "lumo".into(), text, line });
                }
                if made {
                    let text = format!(
                        "You changed {path}, which thread \"{who}\" ({}) is changing right now. Don't change it again: write to {} with message_thread to agree on it, and check that neither change undid the other.",
                        held.member, held.member
                    );
                    if let Some(m) = self.member_mut(member) {
                        let line = m.messages.last().map(|l| l.id.clone()).unwrap_or_default();
                        m.mail.push(Mail { from: "lumo".into(), text: text.clone(), line });
                    }
                    return Err(text);
                }
                return Err(format!(
                    "{path} is being changed right now by thread \"{who}\" ({}): nothing was written. Don't change it: write to {} with message_thread to agree on it, or work on something else and try again later.",
                    held.member, held.member
                ));
            }
            self.locks.retain(|l| l.key != key);
        }
        if !self.locks.iter().any(|l| l.key == key) {
            self.locks.push(Lock { path: path.trim().to_string(), member: member.to_string(), key });
        }
        Ok(())
    }

    fn release(&mut self, member: &str) {
        self.locks.retain(|l| l.member != member);
    }

    /// What the island is sent: everything but the conversations and the mail itself.
    pub fn snapshot(&self) -> Value {
        let member = |m: &Member| {
            json!({
                "id": m.id, "chat": m.chat, "title": m.title, "task": m.task, "pick": m.pick,
                "state": m.state, "activity": m.activity, "plan": m.plan, "queued": m.mail.len(),
                "messages": m.messages, "resumeAt": m.resume_at, "wakeAt": m.wake_at.as_ref().map(|w| w.0),
                "context": m.context.map(|(used, total)| json!({ "used": used, "total": total })),
                "resolved": m.resolved,
            })
        };
        json!({
            "id": self.id, "title": self.title, "created": self.created, "updated": self.updated,
            "icon": self.icon, "color": self.color, "goal": self.goal, "folder": self.folder, "repos": self.repos, "resume": self.resume,
            "threadPick": self.thread_pick,
            "coordinator": member(&self.coordinator),
            "threads": self.threads.iter().map(member).collect::<Vec<_>>(),
            "plan": self.plan,
            "locks": self.locks,
            "memory": self.memory,
            "led": if self.agy_led() { crate::antigravity_cli::PROVIDER } else { "" },
        })
    }

    /// Led by Antigravity CLI (agy_project.rs): its coordinator is an agy
    /// session that answers only the user, and its threads are the plans agy
    /// hands to its own executor, followed in its transcript, never written to.
    /// Over ACP only: headless, agy coordinates as Claude Code does, its
    /// Orchestrator as any other of its models.
    pub fn agy_led(&self) -> bool {
        self.coordinator.pick.provider == crate::antigravity_cli::PROVIDER && !crate::antigravity_cli::headless()
    }

    /// A led project's threads as agy's transcript says (`agy_project::plans`):
    /// one per plan, its steps, what it did and said. `over`: the
    /// coordinator's turn ended, and with it whatever plan was still running.
    /// Whether anything changed.
    pub fn follow_plans(&mut self, plans: &[crate::agy_project::Plan], over: bool) -> bool {
        use crate::agy_project::End;
        let mut changed = false;
        let at = now();
        for (i, p) in plans.iter().enumerate() {
            let tid = format!("plan{}", i + 1);
            if self.member(&tid).is_none() {
                let title = crate::i18n::tf("Plan {n}", &[("n", &(i + 1).to_string())]);
                let pick = Pick { provider: crate::antigravity_cli::PROVIDER.into(), model: String::new(), effort: String::new() };
                let mut m = Member::new(&tid, &self.id, &title, &p.plan, pick);
                m.state = "working".into();
                self.threads.push(m);
                // The coordinator's chat: the plan it made, and the thread that carries it out.
                if !p.plan.is_empty() {
                    self.coordinator.messages.push(Message { id: format!("{tid}-made"), at, kind: "assistant".into(), from: COORDINATOR.into(), text: p.plan.clone(), ..Default::default() });
                }
                self.coordinator.messages.push(Message { id: format!("{tid}-started"), at, kind: "note".into(), from: tid.clone(), text: title, note: Some("started".into()), ..Default::default() });
                changed = true;
            }
            let running = p.end == End::Running && !over;
            let state = if running { "working" } else { "done" };
            let plan: Vec<Step> = p.steps.iter().map(|(step, status)| Step { step: step.clone(), status: status.clone(), id: String::new() }).collect();
            let activity = if running { p.activity.as_ref().map(|(kind, detail)| Activity { kind: kind.clone(), detail: detail.clone() }) } else { None };
            // Its chat: the plan it was given, what it said, the files it wrote before its last words.
            let mut lines = vec![Message { id: format!("{tid}-plan"), kind: "relay".into(), from: COORDINATOR.into(), text: p.plan.clone(), ..Default::default() }];
            let said = |j: usize, text: &String| Message { id: format!("{tid}-said{j}"), kind: "assistant".into(), from: tid.clone(), text: text.clone(), ..Default::default() };
            let last = p.said.len().saturating_sub(1);
            lines.extend(p.said.iter().enumerate().take(last).map(|(j, t)| said(j, t)));
            for (k, (_, path)) in p.files.iter().filter(|(kind, _)| kind == "edit").enumerate() {
                let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_string();
                let markdown = name.to_lowercase().ends_with(".md");
                lines.push(Message { id: format!("{tid}-file{k}"), kind: "file".into(), from: tid.clone(), file: Some(FileRef { path: path.clone(), name, markdown }), ..Default::default() });
            }
            if let Some(t) = p.said.last() {
                lines.push(said(last, t));
            }
            let m = self.member_mut(&tid).expect("pushed above");
            for line in lines.iter_mut() {
                line.at = m.messages.iter().find(|x| x.id == line.id).map(|x| x.at).unwrap_or(at);
            }
            let model = if p.model.is_empty() { m.pick.model.clone() } else { p.model.clone() };
            if m.messages != lines || m.plan != plan || m.activity != activity || m.state != state || m.pick.model != model || m.task != p.plan {
                m.messages = lines;
                m.plan = plan;
                m.activity = activity;
                m.state = state.into();
                m.pick.model = model;
                m.task = p.plan.clone();
                m.done = !running;
                changed = true;
            }
            // Handed back: the coordinator's chat says so, with why.
            let back = format!("{tid}-back");
            if p.end == End::HandedBack && !self.coordinator.messages.iter().any(|x| x.id == back) {
                let why = p.said.last().cloned().unwrap_or_default();
                self.coordinator.messages.push(Message { id: back, at, kind: "relay".into(), from: tid.clone(), text: why, ..Default::default() });
                changed = true;
            }
        }
        if changed {
            self.updated = at;
        }
        changed
    }

    /// What a led project's agy session is told with its first message: the
    /// project, as the user set it. It has no tools of Lumo's projects: it
    /// plans and carries out with its own.
    fn led_note(&self) -> String {
        format!("You are working with the user on a project in Lumo; they write to you directly.{}", project_words(self, "agy", true))
    }

    /// `save_memory`: the note of `subject` (its words compared without case)
    /// is `text` now, written by `by`; an empty text forgets it.
    pub fn remember(&mut self, by: &str, subject: &str, text: &str) -> Result<String, String> {
        let subject = clip(subject.trim(), 80);
        if subject.is_empty() {
            return Err("A note needs a subject.".into());
        }
        let text = text.trim();
        let at = self.memory.iter().position(|n| n.subject.to_lowercase() == subject.to_lowercase());
        if text.is_empty() {
            return Ok(match at {
                Some(i) => {
                    self.memory.remove(i);
                    format!("Forgot \"{subject}\".")
                }
                None => format!("There was no note \"{subject}\"."),
            });
        }
        if at.is_none() && self.memory.len() >= MAX_NOTES {
            return Err(format!("The memory holds {MAX_NOTES} notes: put this one in a note that is there, or forget one first."));
        }
        // The same subject keeps the words it was first kept with.
        let subject = at.map(|i| self.memory[i].subject.clone()).unwrap_or(subject);
        let note = MemoryNote { subject: subject.clone(), text: clip(text, MAX_NOTE), by: by.into(), at: now() };
        match at {
            Some(i) => self.memory[i] = note,
            None => self.memory.push(note),
        }
        Ok(format!("Kept \"{subject}\" in the project's memory."))
    }

    /// The project's memory, as members read it.
    fn memory_words(&self) -> String {
        if self.memory.is_empty() {
            return String::new();
        }
        let notes = self.memory.iter().map(|n| format!("## {}\n{}", n.subject, n.text)).collect::<Vec<_>>().join("\n\n");
        format!(
            "\n\nThe project's memory, kept by its members and the user for later (save_memory keeps a note, one per subject):\n<project-memory>\n{notes}\n</project-memory>"
        )
    }
}

/// A path of the shared folder as locks compare it: Windows' case, either slash.
fn lock_key(path: &str) -> String {
    let p = path.trim().replace('\\', "/").to_lowercase();
    let p = p.trim_start_matches("./").trim_matches('/');
    p.split('/').filter(|s| !s.is_empty() && *s != ".").collect::<Vec<_>>().join("/")
}

// ── Every orchestra ───────────────────────────────────────────────────────────

static ALL: Mutex<Option<HashMap<String, Orchestra>>> = Mutex::new(None);
/// Each member's conversation, by its chat id.
static CHATS: Mutex<Option<HashMap<String, Arc<Chat>>>> = Mutex::new(None);

fn all() -> MutexGuard<'static, Option<HashMap<String, Orchestra>>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

fn dir() -> PathBuf {
    crate::platform::local_dir().join("orchestra")
}

fn file_of(id: &str) -> PathBuf {
    dir().join(format!("{}.json", crate::workspace::safe_id(id)))
}

fn load(id: &str) -> Option<Orchestra> {
    let text = std::fs::read_to_string(file_of(id)).ok()?;
    let mut o: Orchestra = serde_json::from_str(&text).ok()?;
    for m in std::iter::once(&mut o.coordinator).chain(o.threads.iter_mut()) {
        interrupted(m);
    }
    Some(o)
}

/// A turn that was running when Lumo closed is over; the message it was
/// answering waits again, in front of the next one, said to be half done.
fn interrupted(m: &mut Member) {
    // Someone wrote to it and it had not read it yet: it goes on, as it would
    // have had Lumo stayed open (not when a usage limit or an error holds it).
    m.unread = !m.mail.is_empty() && m.state != "paused" && m.state != "failed";
    if m.state == "working" {
        m.state = "stopped".into();
    }
    m.activity = None;
    let turn = std::mem::take(&mut m.turn);
    if !turn.trim().is_empty() {
        let text = format!("Lumo closed (an update or a restart) while you were answering this message. Look at what you had already done before going on:\n\n{turn}");
        m.mail.insert(0, Mail { from: "lumo".into(), text, line: String::new() });
    }
}

/// A member's conversation compacted (chat.rs compact): from now on its model
/// starts from the summary, kept with the member for when Lumo restarts. Said
/// in its chat, as a chat says it.
async fn compact_member(app: &AppHandle, id: &str, member: &str, chat: &Chat, settings: &crate::settings::Settings) {
    let done = chat::compact(chat, settings).await;
    with(Some(app), id, |o| {
        let note = match done {
            // The line where it was compacted, its summary under it on a click.
            Ok(Some(c)) => {
                if let Some(m) = o.member_mut(member) {
                    m.compact = Some((c.upto, c.summary.clone()));
                }
                Message { kind: "note".into(), from: "lumo".into(), note: Some("compacted".into()), text: c.summary, ..Default::default() }
            }
            Ok(None) => Message { kind: "note".into(), from: "lumo".into(), note: Some("compact-nothing".into()), ..Default::default() },
            Err(e) => Message { kind: "note".into(), from: "lumo".into(), note: Some("compact-failed".into()), text: e, ..Default::default() },
        };
        o.push(member, note);
    });
}

/// What several messages brought, as one turn takes it: the first file as the
/// chat's file, the others with the rest of what was shared.
fn merge_attached(list: Vec<Attached>) -> (Option<ChatContext>, Option<ScreenContext>) {
    let mut context: Option<ChatContext> = None;
    let mut all: Option<ScreenContext> = None;
    for (_, file, shared) in list {
        let mut shared = shared;
        match file {
            Some(ChatContext::File { name, path }) if context.is_some() => shared.get_or_insert_with(ScreenContext::default).files.insert(0, ShotRef { name, path }),
            Some(c) if context.is_none() => context = Some(c),
            _ => {}
        }
        let Some(s) = shared else { continue };
        match all.as_mut() {
            None => all = Some(s),
            Some(a) => {
                a.windows.extend(s.windows);
                a.shots.extend(s.shots);
                a.files.extend(s.files);
                match (&a.selection, s.selection) {
                    (None, sel) => a.selection = sel,
                    (Some(_), Some(sel)) => a.selections.push(sel),
                    _ => {}
                }
                a.selections.extend(s.selections);
                match (&a.folder, s.folder) {
                    (None, f) => a.folder = f,
                    (Some(_), Some(f)) => a.folders.push(f),
                    _ => {}
                }
                a.folders.extend(s.folders);
                a.shared_windows.extend(s.shared_windows);
                a.tabs.extend(s.tabs);
            }
        }
    }
    (context, all.filter(|s| !s.is_empty()))
}

/// A member's (message, answer) pairs as the turns of its chat.
fn turns_of(history: &[(String, String)]) -> Vec<(String, String)> {
    history.iter().flat_map(|(q, a)| [("user".to_string(), q.clone()), ("assistant".to_string(), a.clone())]).collect()
}

fn save(o: &Orchestra) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(text) = serde_json::to_string(o) {
        let path = file_of(&o.id);
        let temp = path.with_extension("json.tmp");
        if std::fs::write(&temp, text).is_ok() {
            let _ = std::fs::rename(&temp, &path);
        }
    }
}

/// `f` on orchestra `id` (read from its file the first time); with `app`,
/// the island is then sent it and it is saved. None: there is no such orchestra.
fn with<T>(app: Option<&AppHandle>, id: &str, f: impl FnOnce(&mut Orchestra) -> T) -> Option<T> {
    let mut guard = all();
    let map = guard.get_or_insert_with(HashMap::new);
    if !map.contains_key(id) {
        let o = load(id)?;
        map.insert(id.to_string(), o);
    }
    let o = map.get_mut(id)?;
    let out = f(o);
    // Only what changes what the island shows is kept: the rest (a turn
    // starting, the words for a member) changes nothing on disk.
    if let Some(app) = app {
        let _ = app.emit_to(WINDOW_LABEL, "orchestra-update", o.snapshot());
        save(o);
    }
    Some(out)
}

fn conversation_id(id: &str, member: &str) -> String {
    member_chat(id, member)
}

fn chat_of(member: &Member) -> Arc<Chat> {
    let mut guard = CHATS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    map.entry(member.chat.clone())
        .or_insert_with(|| {
            let chat = Chat::new(&member.chat);
            if !member.history.is_empty() {
                chat.restore(turns_of(&member.history), None, member.cli.clone(), member.compact.clone());
            }
            Arc::new(chat)
        })
        .clone()
}

pub(crate) fn held_chat(chat: &str) -> Option<Arc<Chat>> {
    CHATS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(chat).cloned()
}

/// The settings a member's turn goes by: the user's, with its role's pick.
fn settings_for(app: &AppHandle, pick: &Pick) -> crate::settings::Settings {
    let base = app.state::<crate::Shared>().settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    chat::with_pick(base, Some(&pick.provider), Some(&pick.model), Some(&pick.effort))
}

// ── Its environment: the user's GitHub repositories ───────────────────────────

/// The most repositories a project's environment holds.
const MAX_REPOS: usize = 8;

/// The repositories the user picked, as "owner/name", once each.
/// An option's label without the letter or number the model put in front of it ("D: kernel più veloce",
/// "2) Fermiamoci", "(B) Sì"): the card shows its own A, B, C, D, and two letters that differ confuse.
fn bare_label(label: &str) -> &str {
    let t = label.trim();
    let inner = t.strip_prefix('(').unwrap_or(t);
    let mark = inner.chars().take_while(|c| c.is_ascii_alphanumeric()).count();
    let mark_ok = match &inner[..mark] {
        m if m.len() == 1 && m.chars().all(|c| c.is_ascii_alphabetic()) => true,
        m => (1..=2).contains(&m.len()) && m.chars().all(|c| c.is_ascii_digit()),
    };
    if !mark_ok {
        return t;
    }
    let after = &inner[mark..];
    let rest = [":", ")", ".", " -", " –", " —"].iter().find_map(|p| after.strip_prefix(p));
    match rest {
        Some(r) if r.starts_with(char::is_whitespace) && !r.trim().is_empty() => r.trim(),
        _ => t,
    }
}

fn repos_of(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        let Some((owner, name)) = crate::github_tools::parse_repo(r) else { continue };
        let full = format!("{owner}/{name}");
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&full)) && out.len() < MAX_REPOS {
            out.push(full);
        }
    }
    out
}

/// Where the repositories of a project are cloned: its folder, or its own in
/// Lumo's data when it has none.
fn repos_base(o: &Orchestra) -> PathBuf {
    if o.folder.is_empty() {
        dir().join(crate::workspace::safe_id(&o.id)).join("repos")
    } else {
        PathBuf::from(&o.folder)
    }
}

/// Each repository of the project and its folder: its name, or
/// "owner-name" when two share a name.
fn repo_dirs(o: &Orchestra) -> Vec<(String, PathBuf)> {
    let base = repos_base(o);
    o.repos
        .iter()
        .map(|full| {
            let (owner, name) = full.split_once('/').unwrap_or(("", full));
            let shared = o.repos.iter().filter(|r| r.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(name))).count() > 1;
            let folder = if shared { format!("{owner}-{name}") } else { name.to_string() };
            (full.clone(), base.join(folder))
        })
        .collect()
}

/// Where the coordinator of orchestra `id` may read itself (orchestra_reads.rs):
/// the threads' shared folder, the project's folder, its repositories, the
/// files the user attached in its chat, and the files the threads shared.
pub(crate) fn readable(id: &str) -> Option<crate::orchestra_reads::Places> {
    with(None, id, |o| {
        let mut places = vec![("The threads' shared folder".to_string(), crate::workspace::dir(&format!("{PREFIX}{}", o.id)))];
        if !o.folder.is_empty() {
            places.push(("The project's folder".into(), PathBuf::from(&o.folder)));
        }
        for (full, folder) in repo_dirs(o) {
            places.push((format!("The repository {full}"), folder));
        }
        places.push(("The files the user attached in your chat".into(), crate::files::chat_dir(&member_chat(&o.id, COORDINATOR))));
        crate::orchestra_reads::Places { places, files: o.shared.iter().map(PathBuf::from).collect() }
    })
}

/// Default working folder for an API provider answering in a project thread:
/// the project's folder, or its first cloned repository folder, or the threads' shared folder.
pub(crate) fn member_cwd(chat: &str) -> Option<PathBuf> {
    let (id, _) = parse_chat(chat)?;
    with(None, id, |o| {
        if !o.folder.is_empty() {
            let p = PathBuf::from(&o.folder);
            if p.is_dir() {
                return Some(p);
            }
        }
        for (_, repo) in repo_dirs(o) {
            if repo.is_dir() {
                return Some(repo);
            }
        }
        let shared = crate::workspace::dir(&format!("{PREFIX}{}", o.id));
        let _ = std::fs::create_dir_all(&shared);
        Some(shared)
    })
    .flatten()
}

/// One clone at a time, so two members starting together never clone the same repository twice.
static CLONING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The project's repositories not cloned yet are cloned (`git clone`, with
/// the user's own git; the GitHub token saved in Lumo, when there is one,
/// goes to git in its environment only, never on its command line or on
/// disk), and the coordinator's chat says so. A folder already there is
/// left as it is. Before every turn: nothing to do once they are there.
async fn ensure_repos(app: &AppHandle, id: &str) {
    let missing: Vec<(String, PathBuf)> = with(None, id, |o| repo_dirs(o)).unwrap_or_default().into_iter().filter(|(_, d)| !d.exists()).collect();
    if missing.is_empty() {
        return;
    }
    let _one = CLONING.lock().await;
    for (full, folder) in missing {
        if folder.exists() {
            continue;
        }
        let token = crate::secrets::get("github-token");
        let (url, target) = (format!("https://github.com/{full}.git"), folder.clone());
        let done = tauri::async_runtime::spawn_blocking(move || clone_repo(&url, &target, token.as_deref())).await.unwrap_or_else(|e| Err(e.to_string()));
        let line = match done {
            Ok(()) => Message { kind: "note".into(), from: "lumo".into(), note: Some("cloned".into()), text: full.clone(), holder: Some(folder.to_string_lossy().to_string()), ..Default::default() },
            Err(e) => Message { kind: "note".into(), from: "lumo".into(), note: Some("clone-failed".into()), text: format!("{full}: {e}"), ..Default::default() },
        };
        with(Some(app), id, |o| o.push(COORDINATOR, line));
    }
}

fn clone_repo(url: &str, folder: &Path, token: Option<&str>) -> Result<(), String> {
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut cmd = std::process::Command::new("git");
    cmd.arg("clone").arg("--quiet").arg(url).arg(folder);
    // Never a prompt for a password: git fails at once instead.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        let basic = crate::claude::base64_for(format!("x-access-token:{token}").as_bytes());
        cmd.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraheader")
            .env("GIT_CONFIG_VALUE_0", format!("AUTHORIZATION: basic {basic}"));
    }
    crate::platform::no_console(&mut cmd);
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            crate::i18n::t("Git is not installed on this PC.")
        } else {
            e.to_string()
        }
    })?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("git clone failed").to_string())
}

/// Starts a turn for `member` of `id` when none runs and it has messages to read.
fn wake(app: &AppHandle, id: &str, member: &str) {
    let start = with(None, id, |o| match o.member_mut(member) {
        Some(m) if !m.running && !m.mail.is_empty() => {
            m.running = true;
            true
        }
        _ => false,
    });
    if start == Some(true) {
        tauri::async_runtime::spawn(run(app.clone(), id.to_string(), member.to_string()));
    }
}

/// A member's turns, one after the other while messages come for it. Boxed:
/// a turn calls tools that wake members, which spawn this.
fn run(app: AppHandle, id: String, member: String) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        loop {
            let next = with(Some(&app), &id, |o| {
                // Only the user's words woke it: the coordinator reads them with its answer.
                let asked_by_user = o.member(&member).is_some_and(|m| !m.mail.is_empty() && m.mail.iter().all(|x| x.from == "user"));
                // Woken by Lumo after a usage limit reset: shown as a localized note once the turn succeeds.
                let from_limit = o.member(&member).is_some_and(|m| m.mail.iter().any(is_resumed));
                // Someone wrote to it (not only Lumo telling it to go on): it may go on by itself as many times again.
                if let Some(m) = o.member_mut(&member).filter(|m| m.mail.iter().any(|x| !is_go_on(x) && !is_resumed(x))) {
                    m.went_on = 0;
                }
                let query = o.take_mail(&member, "woke");
                let m = o.member_mut(&member)?;
                m.wrote_coordinator = false;
                // The tokens counted and streamed text are this turn's from now on.
                m.speed = None;
                m.live_shown.clear();
                m.live_split = 0;
                // What the messages it reads now brought with them goes with this turn.
                let taken = std::mem::take(&mut m.attached);
                m.last_attached = taken.clone();
                let attached = merge_attached(taken);
                let Some(query) = query else {
                    m.running = false;
                    m.activity = None;
                    if m.state == "working" {
                        m.state = m.settled().into();
                    }
                    o.release(&member);
                    return None;
                };
                m.state = "working".into();
                m.resume_at = None;
                m.turn = query.clone();
                m.activity = Some(Activity { kind: "thinking".into(), detail: String::new() });
                let m = o.member(&member)?.clone();
                // A CLI is told its role with its first message: Lumo can't add to its instructions.
                let role = if !m.history.is_empty() {
                    String::new()
                } else if o.agy_led() {
                    o.led_note()
                } else {
                    note_for(o, &member, true)
                };
                Some((query, role, m.pick.clone(), chat_of(&m), o.folder.clone(), asked_by_user, from_limit, attached))
            })
            .flatten();
            let Some((query, role, pick, conversation, project_folder, asked_by_user, from_limit, (context, screen))) = next else { return };
            // What it writes during this turn is from now on.
            let started = now();
            // Its environment's repositories, cloned before the first turn that needs them.
            ensure_repos(&app, &id).await;
            let repo_folders: Vec<PathBuf> = with(None, &id, |o| repo_dirs(o).into_iter().map(|(_, d)| d).collect()).unwrap_or_default();
            let settings = settings_for(&app, &pick);
            let cli = is_cli(&settings.chat_provider);
            // Asked to be compacted while it worked: now, before this turn, as a chat is before its question.
            let due = with(None, &id, |o| o.member_mut(&member).map(|m| std::mem::take(&mut m.compact_due))).flatten().unwrap_or(false);
            if due && !cli {
                compact_member(&app, &id, &member, &conversation, &settings).await;
            }
            // What the member is sent, its role first for a CLI's first message: kept as it is, so
            // the conversation given back after a restart has it too.
            // One of Claude Code's commands ("/context"), the user's alone: it goes as typed, its role
            // with the next message, and its answer stays in the member's chat (not sent on to the coordinator).
            let command = settings.chat_provider == crate::claude_code::PROVIDER && asked_by_user && crate::claude_code::command_of(&query).is_some();
            let sent = if cli && !role.is_empty() && !command { format!("{}\n\n---\n\n{query}", role.trim()) } else { query.clone() };
            let led = with(None, &id, |o| o.agy_led()).unwrap_or(false);
            let reply = if led {
                if member == COORDINATOR && asked_by_user {
                    // The user's own message to their agy session, as in the chat; its plans followed meanwhile.
                    let folder = crate::workspace::dir(&shared_folder(&conversation_id(&id, &member)));
                    let _ = std::fs::create_dir_all(&folder);
                    conversation.cli_dirs(Some(folder.to_string_lossy().to_string()));
                    if !project_folder.is_empty() {
                        conversation.cli_dirs(Some(project_folder.clone()));
                    }
                    for folder in repo_folders.iter().filter(|d| project_folder.is_empty() || !d.starts_with(&project_folder)) {
                        conversation.cli_dirs(Some(folder.to_string_lossy().to_string()));
                    }
                    let follow = Follow::start(&app, &id, conversation.id());
                    let reply = Box::pin(chat::send(&app, &conversation, &settings, sent.clone(), context, screen)).await;
                    follow.finish().await;
                    reply
                } else {
                    // Never a message of Lumo's or of another member: Google's terms (antigravity_cli.rs).
                    Err(crate::i18n::t("Antigravity CLI answers only your messages: write to the coordinator."))
                }
            } else if cli && member == COORDINATOR && settings.chat_provider != crate::claude_code::PROVIDER && settings.chat_provider != crate::antigravity_cli::PROVIDER {
                // Only Claude Code's and agy's own tools can be taken away (agy's by a hook of the
                // coordinator's folder, antigravity_cli.rs `coordinator_gate`): another CLI would do the work itself.
                Err(crate::i18n::t("The coordinator can be an API model, a local model or Claude Code: pick one of them for it."))
            } else if settings.chat_provider == crate::antigravity_cli::PROVIDER && !crate::antigravity_cli::headless() {
                // The coordinator writes to the threads, not the user: Google's terms don't let
                // Lumo send agy messages with the user's Google sign-in (antigravity_cli.rs).
                Err(crate::i18n::t("Antigravity CLI can't be a project's thread: Google's terms don't let Lumo send it messages on its own. Pick another model for this thread, or make it the coordinator."))
            } else {
                let query = sent.clone();
                if cli {
                    // The orchestra's shared folder: the CLI may read and write it.
                    let folder = crate::workspace::dir(&shared_folder(&conversation_id(&id, &member)));
                    let _ = std::fs::create_dir_all(&folder);
                    conversation.cli_dirs(Some(folder.to_string_lossy().to_string()));
                    // The project's own folder of the user's: where it works.
                    if !project_folder.is_empty() {
                        conversation.cli_dirs(Some(project_folder.clone()));
                    }
                    // Its repositories, when they are not in it.
                    for folder in repo_folders.iter().filter(|d| project_folder.is_empty() || !d.starts_with(&project_folder)) {
                        conversation.cli_dirs(Some(folder.to_string_lossy().to_string()));
                    }
                }
                Box::pin(chat::send(&app, &conversation, &settings, query, context, screen)).await
            };
            let mut tell_coordinator = false;
            let resume = with(Some(&app), &id, |o| {
                let mut resume = None;
                match reply {
                    Ok(r) => {
                        if let Some(m) = o.member_mut(&member) {
                            m.limit_retries = 0;
                        }
                        if from_limit {
                            o.push(&member, Message { kind: "note".into(), from: "lumo".into(), note: Some("resumed".into()), ..Default::default() });
                        }
                        let go = !r.stopped && !command && o.member(&member).is_some_and(|m| goes_on(m, &r));
                        // Going on by itself: the line that asks the user to say continue is not shown.
                        let full_text = match r.capped.filter(|_| go) {
                            Some(rounds) => without_capped_note(&r.text, rounds),
                            None => r.text.trim().to_string(),
                        };
                        // Any text already committed above a mid-turn user message stays there;
                        // only what the member wrote after it goes under the user bubble.
                        let committed = o.member_mut(&member).map(|m| {
                            let mut split = m.live_split.min(m.live_shown.len());
                            while split > 0 && !m.live_shown.is_char_boundary(split) {
                                split -= 1;
                            }
                            let pre = m.live_shown[..split].trim().to_string();
                            m.live_shown.clear();
                            m.live_split = 0;
                            pre
                        }).unwrap_or_default();
                        let text = crate::chat::strip_committed_prefix(&full_text, &committed);
                        // The coordinator with nothing to say: kept in its conversation, not shown.
                        let quiet = member == COORDINATOR && full_text.starts_with(QUIET);
                        if !text.is_empty() && !quiet {
                            // What the reply says besides its words, as a chat's answer keeps it.
                            let mut extra = serde_json::Map::new();
                            if let Some(c) = r.computer.clone() {
                                extra.insert("computer".into(), c);
                            }
                            if let Some(w) = r.warning.as_ref().and_then(|w| serde_json::to_value(w).ok()) {
                                extra.insert("warning".into(), w);
                            }
                            if let Some(f) = r.fix {
                                extra.insert("fix".into(), json!(f));
                            }
                            // A local model's tokens and how fast, under it as under a chat's answer.
                            if let Some(s) = o.member_mut(&member).and_then(|m| m.speed.take()) {
                                extra.insert("speed".into(), s);
                            }
                            let answer = (!extra.is_empty()).then_some(Value::Object(extra));
                            o.push(&member, Message { kind: "assistant".into(), from: member.clone(), text: text.clone(), answer, ..Default::default() });
                        }
                        // Nothing in its chat, having written to the coordinator instead: that is its answer there.
                        let text = if full_text.is_empty() && !r.stopped { o.answer_from_report(&member, started).unwrap_or(full_text) } else { full_text };
                        // A thread's answer reaches the coordinator by itself, unless it wrote to it meanwhile.
                        let wrote = o.member(&member).is_some_and(|m| m.wrote_coordinator);
                        // Going on by itself, it says what came of it once it stops.
                        if member != COORDINATOR && !r.stopped && !wrote && !command && !go {
                            tell_coordinator = o.forward_reply(&member, &text, asked_by_user.then_some(query.as_str()));
                        }
                        if let Some(m) = o.member_mut(&member) {
                            if !command {
                                m.history.push((sent, r.kept.filter(|k| !k.trim().is_empty()).unwrap_or(text)));
                            }
                            m.cli = conversation.cli_state();
                            m.state = if r.stopped { "stopped".into() } else { "working".into() };
                        }
                        if r.stopped {
                            o.push(&member, Message { kind: "note".into(), from: "lumo".into(), note: Some("stopped".into()), ..Default::default() });
                        }
                        // Lumo stopped its turn at the last round of tools: it tells it to go on, and its next turn reads that.
                        if go {
                            if let Some(m) = o.member_mut(&member) {
                                m.went_on += 1;
                                m.mail.push(Mail { from: "lumo".into(), text: GO_ON_ROUNDS.into(), line: String::new() });
                            }
                            let shown = r.capped.unwrap_or_default().to_string();
                            o.push(&member, Message { kind: "note".into(), from: "lumo".into(), note: Some("went-on".into()), text: shown, ..Default::default() });
                        }
                    }
                    Err(e) => match limit_wait_detail(&e, now() / 1000, local_minute()) {
                        // A usage limit: the member waits for it to reset, and goes on then when the project says so.
                        Some((wait, explicit)) => {
                            let wait = if explicit {
                                if let Some(m) = o.member_mut(&member) {
                                    m.limit_retries = 0;
                                }
                                wait
                            } else {
                                let retries = o
                                    .member_mut(&member)
                                    .map(|m| {
                                        let r = m.limit_retries;
                                        m.limit_retries = r.saturating_add(1);
                                        r
                                    })
                                    .unwrap_or(0);
                                blind_limit_wait(retries)
                            };
                            // A led project goes on only with the user's next message.
                            let until = (o.resume && !o.agy_led()).then(|| now() + wait * 1000);
                            o.record_limit(&member, e, until);
                            if let Some(m) = o.member_mut(&member) {
                                m.state = if until.is_some() { "paused".into() } else { "failed".into() };
                                m.resume_at = until;
                            }
                            resume = until;
                        }
                        None => {
                            o.push(&member, Message { kind: "note".into(), from: "lumo".into(), note: Some("error".into()), text: e, ..Default::default() });
                            if let Some(m) = o.member_mut(&member) {
                                m.state = "failed".into();
                            }
                        }
                    },
                }
                o.release(&member);
                if let Some(m) = o.member_mut(&member) {
                    m.turn.clear();
                    // Stopped or failed: what came meanwhile waits for the next message.
                    if m.state != "working" {
                        m.running = false;
                        m.activity = None;
                    }
                }
                resume
            })
            .flatten();
            if let Some(until) = resume {
                resume_later(&app, &id, &member, until);
            }
            if tell_coordinator {
                wake(&app, &id, COORDINATOR);
            }
            let goes_on = with(None, &id, |o| o.member(&member).is_some_and(|m| m.running)).unwrap_or(false);
            if !goes_on {
                return;
            }
        }
    })
}

/// Whether `m`, whose turn just answered `r`, goes on by itself: only when
/// Lumo cut its turn at the last round of tools (its last calls never ran),
/// not when it said its task is done, asks the user with a card, or went on
/// GO_ON_MAX times in a row already. A turn the model ended itself, even
/// with its plan unfinished, is its own choice: the coordinator is told
/// (`forward_reply`) and decides.
fn goes_on(m: &Member, r: &chat::ChatReply) -> bool {
    r.capped.is_some() && !m.done && !m.waits_for_user() && m.went_on < GO_ON_MAX
}

/// Lumo's own message telling a member to go on.
fn is_go_on(mail: &Mail) -> bool {
    mail.from == "lumo" && mail.text == GO_ON_ROUNDS
}

/// Lumo's own internal message telling a member its usage limits have reset.
fn is_resumed(mail: &Mail) -> bool {
    mail.from == "lumo" && mail.text == RESUMED
}

/// A capped answer (`claude::capped_answer`) without its last line, which asks the user to say continue.
fn without_capped_note(text: &str, rounds: usize) -> String {
    let text = text.trim();
    text.strip_suffix(crate::claude::capped_note(rounds).as_str()).unwrap_or(text).trim_end().to_string()
}

/// The member's turns go on at `until` (ms), when it is still waiting for the
/// usage limits then (no message woke it meanwhile, it was not stopped).
fn resume_later(app: &AppHandle, id: &str, member: &str, until: u64) {
    let key = format!("{id}/{member}/{until}");
    {
        let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
        if armed.contains(&key) {
            return;
        }
        armed.push(key.clone());
    }
    let (app, id, member) = (app.clone(), id.to_string(), member.to_string());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(until.saturating_sub(now()))).await;
        ARMED.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| k != &key);
        let wakes = with(Some(&app), &id, |o| o.queue_resumed(&member, until)).flatten();
        if wakes == Some(true) {
            wake(&app, &id, &member);
        }
    });
}

/// The member wakes at `at` (ms), as it asked (wake_me_later): Lumo's message
/// with what it wrote for then, unless it was stopped or asked again since.
fn wake_later(app: &AppHandle, id: &str, member: &str, at: u64) {
    let key = format!("wake/{id}/{member}/{at}");
    {
        let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
        if armed.contains(&key) {
            return;
        }
        armed.push(key.clone());
    }
    let (app, id, member) = (app.clone(), id.to_string(), member.to_string());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(at.saturating_sub(now()))).await;
        ARMED.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| k != &key);
        let wakes = with(Some(&app), &id, |o| {
            let m = o.member_mut(&member)?;
            if m.wake_at.as_ref().map(|w| w.0) != Some(at) {
                return None;
            }
            let (_, why) = m.wake_at.take()?;
            o.deliver("lumo", &member, &format!("It is time: you asked Lumo to wake you now. Your note for now: {why}")).ok()
        })
        .flatten();
        if wakes == Some(true) {
            wake(&app, &id, &member);
        }
    });
}

/// The wake-ups of `o`'s members, set again (Lumo was closed since they were asked).
fn arm_wakes(app: &AppHandle, o: &Orchestra) {
    for m in std::iter::once(&o.coordinator).chain(o.threads.iter()) {
        if let Some((at, _)) = &m.wake_at {
            wake_later(app, &o.id, &m.id, *at);
        }
    }
}

/// The members of `o` that Lumo closed on before they read what came for
/// them: they are woken now, once (`Member::unread`).
fn unread_members(o: &mut Orchestra) -> Vec<String> {
    std::iter::once(&mut o.coordinator).chain(o.threads.iter_mut()).filter_map(|m| std::mem::take(&mut m.unread).then(|| m.id.clone())).collect()
}

/// The waits already set (orchestra/member/until), so one is never set twice.
static ARMED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The local time's minute of the day, for a limit that resets at "3pm".
fn local_minute() -> u32 {
    let t = crate::platform::local_time();
    t.hour * 60 + t.minute
}

/// How long (seconds) a member stopped by `error` waits before it goes on,
/// when `error` is a usage limit; None for any other error. The time it says
/// ("|1764280800", RFC 3339, "resets 3pm", "Resets in 1h58m35s", "try again in
/// 2 hours"), else `LIMIT_RETRY`; a minute more, as a limit resets on the
/// minute. `now` in seconds, `minute` the local minute of the day.
#[cfg(test)]
fn limit_wait(error: &str, now: u64, minute: u32) -> Option<u64> {
    limit_wait_detail(error, now, minute).map(|(secs, _)| secs)
}

/// Like `limit_wait`, also returning whether the provider stated an explicit
/// reset time (`true`) or we fell back to `LIMIT_RETRY` (`false`).
fn limit_wait_detail(error: &str, now: u64, minute: u32) -> Option<(u64, bool)> {
    let lower = error.to_lowercase();
    const SAID: [&str; 14] = [
        "usage limit", "limit reached", "hit your limit", "rate limit", "rate_limit", "too many requests", "quota", " 429", "(429", "limit resets", "resets at",
        "resets in", "resource_exhausted", "resource exhausted",
    ];
    if !SAID.iter().any(|s| lower.contains(s)) && !lower.starts_with("429") {
        return None;
    }
    let parsed = at_epoch(&lower, now).or_else(|| at_rfc3339(error, now)).or_else(|| at_clock(&lower, minute)).or_else(|| after_while(&lower));
    let explicit = parsed.is_some();
    let wait = parsed.unwrap_or(LIMIT_RETRY);
    Some((wait.clamp(60, 24 * 3600) + 60, explicit))
}

/// Progressive backoff (seconds) when a provider gives no reset time: 15m → 30m → 60m (+1m margin).
fn blind_limit_wait(retries: u8) -> u64 {
    let mult = match retries {
        0 => 1,
        1 => 2,
        _ => 4,
    };
    LIMIT_RETRY * mult + 60
}

/// "…|1764280800" (Claude Code's limit): seconds (or ms) since the epoch.
fn at_epoch(text: &str, now: u64) -> Option<u64> {
    let digits: String = text.split('|').nth(1)?.chars().take_while(char::is_ascii_digit).collect();
    let n: u64 = digits.parse().ok()?;
    let secs = if digits.len() >= 13 { n / 1000 } else { n };
    (digits.len() >= 10 && secs > now).then(|| secs - now)
}

/// An RFC 3339 timestamp in the error ("resets at 2026-12-02T20:28:00Z"), reusing `chat_usage::rfc3339_ms`.
fn at_rfc3339(text: &str, now: u64) -> Option<u64> {
    text.split_whitespace().find_map(|tok| {
        let clean = tok.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | '(' | '[' | ']' | '"' | '\''));
        let secs = u64::try_from(crate::chat_usage::rfc3339_ms(clean)? / 1000).ok()?;
        (secs > now).then(|| secs - now)
    })
}

/// "resets 3pm", "resets at 15:00", "resets 3:30 pm (Europe/Rome)": the next time the clock says it.
fn at_clock(text: &str, minute: u32) -> Option<u64> {
    let rest = text.split("resets").nth(1)?.trim_start();
    let rest = rest.strip_prefix("at").unwrap_or(rest).trim_start();
    let hour: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let mut h: u32 = hour.parse().ok()?;
    let mut tail = &rest[hour.len()..];
    let mut m = 0;
    let mut clock = false;
    if let Some(after) = tail.strip_prefix(':') {
        let mins: String = after.chars().take_while(char::is_ascii_digit).collect();
        m = mins.parse().ok()?;
        tail = &after[mins.len()..];
        clock = true;
    }
    let tail = tail.trim_start();
    if tail.starts_with("pm") || tail.starts_with("p.m") {
        h = h % 12 + 12;
        clock = true;
    } else if tail.starts_with("am") || tail.starts_with("a.m") {
        h %= 12;
        clock = true;
    }
    if !clock || h > 23 || m > 59 {
        return None;
    }
    let target = h * 60 + m;
    Some(u64::from((target + 1440 - minute % 1440) % 1440) * 60)
}

/// "Resets in 1h58m35s.", "try again in 1h 58m 35s", "try again in 2 hours 30 minutes",
/// "retry after 30 seconds", "in 5 minutes", "in 1d2h".
fn after_while(text: &str) -> Option<u64> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty())
        .collect();
    for i in 0..words.len() {
        if words[i] != "in" && words[i] != "after" {
            continue;
        }
        let mut j = i + 1;
        let mut total: u64 = 0;
        let mut matched = false;
        while j < words.len() {
            if matched && words[j] == "and" {
                j += 1;
                continue;
            }
            if let Some(ms) = crate::chat_usage::duration_ms(words[j]).filter(|&ms| ms > 0) {
                total = total.saturating_add((ms as u64).div_ceil(1000));
                matched = true;
                j += 1;
                continue;
            }
            if j + 1 < words.len() {
                if let (Ok(n), Some(scale)) = (words[j].parse::<u64>(), unit_secs(words[j + 1])) {
                    total = total.saturating_add(n.saturating_mul(scale));
                    matched = true;
                    j += 2;
                    continue;
                }
            }
            break;
        }
        if matched && total > 0 {
            return Some(total);
        }
    }
    None
}

fn unit_secs(unit: &str) -> Option<u64> {
    if unit.starts_with("sec") || unit == "s" {
        Some(1)
    } else if unit.starts_with("min") || unit == "m" {
        Some(60)
    } else if unit.starts_with("hour") || unit.starts_with("hr") || unit == "h" {
        Some(3600)
    } else if unit.starts_with("day") || unit == "d" {
        Some(86_400)
    } else {
        None
    }
}

fn is_cli(provider: &str) -> bool {
    provider == crate::claude_code::PROVIDER
        || provider == crate::antigravity_cli::PROVIDER
        || provider == crate::codex_chat::PROVIDER
        || crate::acp_chat::Agent::of(provider).is_some()
}

// ── What the providers ask of it ──────────────────────────────────────────────

/// The orchestra's tools (hook/src/orchestra_tools.rs) as the chat's providers take them.
fn as_api(tools: Vec<Value>) -> Vec<(String, String, Value)> {
    tools
        .into_iter()
        .map(|v| (v["name"].as_str().unwrap_or("").to_string(), v["description"].as_str().unwrap_or("").to_string(), v["inputSchema"].clone()))
        .collect()
}

pub fn coordinator_tools() -> Vec<(String, String, Value)> {
    let mut tools = as_api(crate::orchestra_tool_defs::coordinator_tools());
    tools.extend(as_api(crate::orchestra_tool_defs::read_tools()));
    tools.push(crate::island_tools::plan_tool());
    tools
}

fn thread_tools() -> Vec<(String, String, Value)> {
    as_api(crate::orchestra_tool_defs::thread_tools())
}

/// The tools of a member's chat: the coordinator's own only; a thread's the
/// chat's, without agents of its own, with the shared folder's and its own.
pub fn shape_tools(chat_id: &str, tools: &mut Vec<(String, String, Value)>) {
    let Some((_, member)) = parse_chat(chat_id) else { return };
    if member == COORDINATOR {
        *tools = coordinator_tools();
        return;
    }
    tools.retain(|(id, _, _)| id != crate::api_agents::RUN);
    if !tools.iter().any(|(id, _, _)| id == crate::workspace::COPY) {
        tools.extend(crate::workspace::api_tools());
    }
    if !tools.iter().any(|(id, _, _)| id == crate::island_tools::UPDATE_PLAN) {
        tools.push(crate::island_tools::plan_tool());
    }
    tools.extend(thread_tools());
}

/// What a member is told besides Lumo's instructions: its role, the others,
/// and how messages come. `on_pc`: its model works on the user's files and
/// runs commands on this PC itself (an API provider's, pc_tools.rs), as a CLI does.
pub fn note(chat_id: &str, on_pc: bool) -> String {
    let Some((id, member)) = parse_chat(chat_id) else { return String::new() };
    let (id, member) = (id.to_string(), member.to_string());
    let Some(text) = with(None, &id, |o| note_for(o, &member, on_pc)) else { return String::new() };
    text
}

/// `cli`: the member works with its own tools on the user's files (a CLI,
/// or an API model with this PC's tools); else on copies in the shared folder.
fn note_for(o: &Orchestra, member: &str, cli: bool) -> String {
    let threads = if o.threads.is_empty() {
        "There are no threads yet.".to_string()
    } else {
        o.threads.iter().map(|t| format!("- {} \"{}\": {} ({}{})", t.id, t.title, clip(&t.task, 160), t.state, resolved_words(t))).collect::<Vec<_>>().join("\n")
    };
    let project = project_words(o, member, cli);
    let language = language_words(member);
    if member == COORDINATOR {
        return format!(
            "\n\nYou are the coordinator of a project in Lumo. You never do the work yourself: you can't change, write or run anything, and you have no terminal or browser, only your own tools. \
You understand what the user wants, make a plan (update_plan), split the work into threads (start_thread), each with a clear, self-contained task, and follow them: \
you can write to them (message_thread), read them (read_thread, list_threads) and stop them (stop_thread). \
When a thread has nothing left to do, resolve it (resolve_thread): the user finds it under Resolved, and you can reopen it (reopen_thread). You can never delete a thread: only the user can. \
Threads share one folder for what they make (the CLIs and the API models also work on the user's files and run commands on this PC directly; local models work on copies), and hand finished files over with share_file. \
Two threads never change the same file at once: Lumo tells you when one tries. \
Messages from threads, from Lumo and the user's answers to your cards come to you as new messages that start with [From …]. While you are working they may also come inside a tool's result, between <lumo-messages> tags: read them and change your plan if needed. \
Every answer a thread writes in its own chat comes to you by itself, marked \"Its answer in its own chat\": the user sees it there, and talks to each thread directly. Most of them need nothing from you (progress, or the user and the thread talking): then answer only {QUIET}, which the user never sees. Write to the user only when a thread finished its task (one or two sentences on what came of it, never its text again), needs the user, or failed; when several threads work together, wait for them and write one summary. \
A message a thread sends you itself (message_coordinator) is a request: do what it needs (start a thread, pass something on to another, unblock it). \
Keep your answers to the user short: what is going on, what you decided, what you need. Use ask_user for a decision that changes the user's goal. \
{language} \
Don't start threads for a simple question you can answer yourself, and don't start the same work twice: check list_threads first. \
{READS_WORDS}{project}\n\nThe threads:\n{threads}"
        );
    }
    let me = o.member(member);
    let title = me.map(|m| m.title.as_str()).unwrap_or(member);
    let task = me.map(|m| m.task.as_str()).unwrap_or("");
    let work = if cli {
        let folder = crate::workspace::dir(&format!("{PREFIX}{}", o.id));
        format!(
            "Do your task with your own tools. Put what you make for the others in the orchestra's shared folder, {}, and hand a finished file to the user with share_file (a full path works too). Call read_messages between the steps of a long task.",
            folder.display()
        )
    } else {
        "Do your task with your tools. The files you work on are copies in a folder shared by every thread: copy files in with workspace_copy, change them there, and hand a finished file to the user with share_file.".to_string()
    };
    format!(
        "\n\nYou are thread {member} \"{title}\" of a project in Lumo: a coordinator plans the job and gives each thread a part of it. Your task, from the coordinator:\n{task}\n\n\
{work} \
What you answer in your chat reaches the coordinator by itself, and the user sees it: you don't need to write to the coordinator to report. Write to it with message_coordinator only when you need something from it (another thread, a decision about your task, help when you are blocked), and with done true when your task is finished, saying what you did and where the results are. You may write to another thread with message_thread. \
The user can write to you directly: do what they ask, and tell the coordinator when it changes your task. Use ask_user only for a decision the user must make. \
Messages from the coordinator, other threads, Lumo and the user come as new messages that start with [From …]. While you are working they may also come inside a tool's result, between <lumo-messages> tags: read them at once and change what you do if needed. \
Lumo stops you from changing a file another thread is changing right now, and says who: then don't change it, write to that thread or work on something else. \
{language}{project}\n\nThe threads:\n{threads}"
    )
}

/// When the coordinator reads a file itself (orchestra_reads.rs), and when a thread does.
const READS_WORDS: &str = "You can read the project's files yourself, read-only: list_files, read_file and search_files reach the threads' shared folder, \
the folder and repositories of the project when it has them, the files the threads shared and the files the user attached in your chat (pictures too). \
Read yourself for a quick look or a quick answer: what a thread made or wrote, whether a result is there, what a file or a picture says, to give a thread the right files. \
Never say you can't see a file of the project: look. \
A thread does the rest: reviewing or testing something, running or changing anything, work across many files, or reading that would fill your conversation; \
then tell the thread which files to look at instead of copying them into its task. If a picture can't be shown to you, say so and don't guess what it shows.";

/// The language a member writes to the user in: the user's own, whatever the
/// language of its task or of the messages from the others (a thread's first
/// message is the coordinator's, which a model takes for the user's language).
/// Until the user has written, the one Lumo shows.
fn language_words(member: &str) -> String {
    let lang = crate::i18n::english_name();
    let known = format!("the language they write in (their messages and the project's goal show it; {lang}, the language Lumo shows, until they have written)");
    if member == COORDINATOR {
        format!(
            "Write in the user's language, {known}: your answers, your plan and your cards, and also each thread's task and your messages to the threads, which the user reads in the threads' chats and which set the language a thread answers in. File names, code and commands stay as they are."
        )
    } else {
        format!(
            "Talk to the user in their language, {known}, even when your task, the coordinator or another thread is written in another one: your answers, your plan, your cards and your messages to the coordinator and the threads. File names, code and commands stay as they are."
        )
    }
}

/// The project a member works for: its name, what the user wants (its goal), and its folder.
fn project_words(o: &Orchestra, member: &str, cli: bool) -> String {
    let mut out = String::new();
    if !o.title.is_empty() {
        out.push_str(&format!("\n\nThe project is \"{}\".", o.title));
    }
    if !o.goal.is_empty() {
        out.push_str(&format!(" What the user wants to work on in it, in their words:\n<project-goal>\n{}\n</project-goal>\nKeep to it in everything you do.", o.goal));
    }
    if !o.folder.is_empty() {
        let how = if member == COORDINATOR {
            "the threads work on the files there: tell them which files their task is about (you can read them, read_file)"
        } else if cli {
            "work on the files there"
        } else {
            "copy the files you need from it with workspace_copy, giving their full paths"
        };
        out.push_str(&format!("\nThe project's folder is {}: {how}.", o.folder));
    }
    let repos = repo_dirs(o);
    if !repos.is_empty() {
        let list = repos.iter().map(|(full, d)| format!("{full} (cloned at {})", d.display())).collect::<Vec<_>>().join(", ");
        let how = if member == COORDINATOR {
            "the threads work in them: tell each which repository its task is about (you can read them, read_file)"
        } else if cli {
            "work in them with your own tools and your own git: make a branch of your own for your changes, commit them there, and push or open a pull request only when the task or the user asks; never push to the default branch or force-push unless the user says so"
        } else {
            "copy the files you need from them with workspace_copy, giving their full paths"
        };
        out.push_str(&format!("\nThe project's GitHub repositories, its environment: {list}: {how}."));
    }
    out.push_str(&o.memory_words());
    out
}

/// A call to one of this module's tools, or a member's plan: what goes back to
/// the model. None: not a call for this module (the chat's own tools run it).
pub fn call(app: &AppHandle, chat_id: &str, name: &str, input: &Value) -> Option<(String, bool)> {
    let (id, member) = parse_chat(chat_id)?;
    if !NAMES.contains(&name) && name != crate::island_tools::UPDATE_PLAN {
        return None;
    }
    let (id, member) = (id.to_string(), member.to_string());
    let s = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let coordinator = member == COORDINATOR;
    // A CLI member works on the user's files itself: it may hand over one of them by its full path.
    let cli = with(None, &id, |o| o.member(&member).map(|m| m.pick.clone())).flatten().is_some_and(|pick| is_cli(&settings_for(app, &pick).chat_provider));
    let mut woken: Vec<String> = Vec::new();
    let mut wake_at: Option<u64> = None;
    let answer = with(Some(app), &id, |o| -> Result<String, String> {
        match name {
            WAKE_ME => {
                let seconds = input.get("seconds").and_then(Value::as_u64).unwrap_or(0);
                if !(60..=MAX_WAKE_SECONDS).contains(&seconds) {
                    return Err(format!("seconds: from 60 to {MAX_WAKE_SECONDS}."));
                }
                let why = clip(s("why").trim(), 300);
                let at = now() + seconds * 1000;
                o.member_mut(&member).ok_or("No such member.")?.wake_at = Some((at, why));
                wake_at = Some(at);
                Ok(format!(
                    "Lumo wakes you in {} minutes with your note. End your turn now unless other work does not depend on it.",
                    seconds.div_ceil(60)
                ))
            }
            REMEMBER => o.remember(&member, &s("subject"), &s("text")),
            n if n == crate::island_tools::UPDATE_PLAN => {
                let (text, failed) = crate::island_tools::plan_answer(input);
                if failed {
                    return Err(text);
                }
                let steps: Vec<Step> = serde_json::from_value(input.get("plan").cloned().unwrap_or_default()).unwrap_or_default();
                if coordinator {
                    o.plan = steps;
                } else if let Some(m) = o.member_mut(&member) {
                    m.plan = steps;
                }
                Ok(text)
            }
            START_THREAD if coordinator => {
                let thread = o.start_thread(&s("title"), &s("task"))?;
                woken.push(thread.clone());
                Ok(format!("Thread {thread} started. It works on its own and writes to you when it is done or needs you."))
            }
            MESSAGE_THREAD => {
                let to = o.find_thread(&s("thread")).ok_or_else(|| format!("There is no thread {}. The threads: {}.", s("thread"), o.threads.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ")))?;
                if to == member {
                    return Err("That is you.".into());
                }
                let wakes = o.deliver(&member, &to, &s("message"))?;
                if wakes {
                    woken.push(to.clone());
                    Ok(format!("Sent: {to} starts working on it."))
                } else {
                    Ok(format!("Sent: {to} is working and reads it at its next step."))
                }
            }
            MESSAGE_COORDINATOR if !coordinator => {
                let wakes = o.deliver(&member, COORDINATOR, &s("message"))?;
                if let Some(m) = o.member_mut(&member) {
                    m.wrote_coordinator = true;
                    if input.get("done").and_then(Value::as_bool) == Some(true) {
                        m.done = true;
                    }
                }
                if wakes {
                    woken.push(COORDINATOR.to_string());
                }
                Ok("Sent to the coordinator.".into())
            }
            READ_THREAD if coordinator => {
                let t = o.find_thread(&s("thread")).ok_or_else(|| format!("There is no thread {}.", s("thread")))?;
                let last = input.get("last").and_then(Value::as_u64).unwrap_or(6).clamp(1, 30) as usize;
                let t = o.member(&t).ok_or("No such thread.")?;
                let mut out = format!("{} \"{}\": {}{}{}\nTask: {}\n", t.id, t.title, t.state, resolved_words(t), activity_words(t), t.task);
                for m in t.messages.iter().rev().take(last).collect::<Vec<_>>().into_iter().rev() {
                    let who = if m.kind == "assistant" { "it said".to_string() } else if let Some(to) = &m.to { format!("it wrote to {to}") } else { format!("from {}", m.from) };
                    out.push_str(&format!("\n[{} — {who}]\n{}\n", m.kind, clip(&m.text, READ_CLIP)));
                }
                Ok(out)
            }
            LIST_THREADS if coordinator => {
                if o.threads.is_empty() {
                    return Ok("No threads yet.".into());
                }
                Ok(o.threads
                    .iter()
                    .map(|t| {
                        let files: Vec<&str> = o.locks.iter().filter(|l| l.member == t.id).map(|l| l.path.as_str()).collect();
                        let files = if files.is_empty() { String::new() } else { format!("; changing {}", files.join(", ")) };
                        format!("- {} \"{}\": {}{}{}{files}\n  Task: {}", t.id, t.title, t.state, resolved_words(t), activity_words(t), clip(&t.task, 300))
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            RESOLVE_THREAD | REOPEN_THREAD if coordinator => {
                let t = o.find_thread(&s("thread")).ok_or_else(|| format!("There is no thread {}.", s("thread")))?;
                let on = name == RESOLVE_THREAD;
                o.resolve(&t, on, COORDINATOR)?;
                Ok(if on { format!("{t} resolved: put away under Resolved, its chat kept.") } else { format!("{t} reopened.") })
            }
            STOP_THREAD if coordinator => {
                let t = o.find_thread(&s("thread")).ok_or_else(|| format!("There is no thread {}.", s("thread")))?;
                stop_member(o, &t);
                Ok(format!("{t} stopped."))
            }
            ASK_USER => {
                let mut options: Vec<Opt> = serde_json::from_value(input.get("options").cloned().unwrap_or_default()).unwrap_or_default();
                // The card letters its options A, B, C… itself: a letter of the model's own would say another one.
                for o in &mut options {
                    o.label = bare_label(&o.label).to_string();
                }
                let question = s("question");
                if question.trim().is_empty() || !(2..=4).contains(&options.len()) {
                    return Err("A card needs a question and 2 to 4 options.".into());
                }
                let recommended = input.get("recommended").and_then(Value::as_u64).unwrap_or(0) as usize;
                let card = Card { question, recommended: recommended.min(options.len() - 1), options, chose: None, words: false };
                o.push(&member, Message { kind: "card".into(), from: member.clone(), card: Some(card), ..Default::default() });
                Ok("The card is in front of the user. Their choice comes as a new message: end your turn now unless other work does not depend on it.".into())
            }
            SHARE_FILE if !coordinator => {
                let folder = crate::workspace::dir(&shared_folder(chat_id));
                let path = inside(&folder, &s("path"))
                    .or_else(|| cli.then(|| handed_file(&s("path"), &o.folder)).flatten())
                    .ok_or_else(|| format!("{} is not a file of the shared folder.", s("path")))?;
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let markdown = matches!(path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(), Some("md" | "markdown"));
                let file = FileRef { path: path.to_string_lossy().to_string(), name, markdown };
                // The island may open it and show it in its folder (chat_files.rs).
                crate::chat_files::remember(&file.path);
                if !o.shared.contains(&file.path) {
                    o.shared.push(file.path.clone());
                }
                let note = s("note");
                o.push(&member, Message { kind: "file".into(), from: member.clone(), text: note.clone(), file: Some(file.clone()), ..Default::default() });
                o.push(COORDINATOR, Message { kind: "file".into(), from: member.clone(), text: note, file: Some(file.clone()), ..Default::default() });
                Ok(format!("Shared {} with the user and the coordinator.", file.name))
            }
            READ_MESSAGES => Ok(o.take_mail(&member, "mid-turn").map(|m| format!("New messages:\n\n{m}")).unwrap_or_else(|| "No new messages.".into())),
            _ => Err(crate::tools::not_offered(name)),
        }
    })?;
    for m in woken {
        wake(app, &id, &m);
    }
    if let Some(at) = wake_at {
        wake_later(app, &id, &member, at);
    }
    Some(match answer {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    })
}

/// Claude Code answered by itself in a member's chat between two of its turns
/// (a command it left running in the background ended, an agent it started
/// reported; claude_code.rs `own_answer`): the answer shows in the member's
/// chat and reaches the coordinator as a turn's answer does. False for any
/// other chat, whose own answer is the chat's.
pub fn own_answer(app: &AppHandle, chat_id: &str, text: &str) -> bool {
    let Some((id, member)) = parse_chat(chat_id) else { return false };
    let (id, member) = (id.to_string(), member.to_string());
    let wakes = with(Some(app), &id, |o| o.own_answer(&member, text)).unwrap_or(false);
    if wakes {
        wake(app, &id, COORDINATOR);
    }
    true
}

/// A member's plan written with its CLI's own tools (Claude Code's TodoWrite,
/// TaskCreate and TaskUpdate; the update_plan of Codex, Gemini CLI, agy), as
/// the chat sends it to the Plan island (`chat-plan`): the project's plan
/// (the coordinator's) or the thread's. Any other chat's: nothing.
pub fn cli_plan(app: &AppHandle, chat_id: &str, tool: &str, input: &Value) {
    let Some((id, member)) = parse_chat(chat_id) else { return };
    let (id, member) = (id.to_string(), member.to_string());
    with(Some(app), &id, |o| {
        let coordinator = member == COORDINATOR;
        let Some(plan) = (if coordinator { Some(&mut o.plan) } else { o.member_mut(&member).map(|m| &mut m.plan) }) else { return };
        apply_plan_call(plan, tool, input);
    });
}

/// `plan` after a plan tool's call: a whole plan replaces it, a task created
/// joins it, a task updated moves on (or goes, deleted).
fn apply_plan_call(plan: &mut Vec<Step>, tool: &str, input: &Value) {
    let status = |s: &str| match crate::chat_agents::step_status(s) {
        "done" | "skipped" => "completed",
        "active" => "in_progress",
        _ => "pending",
    };
    let task_id = |v: &Value| match &v["taskId"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let text = |v: &Value, keys: &[&str]| keys.iter().filter_map(|k| v[*k].as_str()).find_map(crate::chat_agents::step_text);
    match tool {
        "TaskCreate" => {
            let Some(step) = text(input, &["subject", "content", "description", "title"]) else { return };
            let id = task_id(input);
            if plan.len() >= 40 || (!id.is_empty() && plan.iter().any(|s| s.id == id)) {
                return;
            }
            plan.push(Step { step, status: "pending".into(), id });
        }
        "TaskUpdate" => {
            let id = task_id(input);
            let Some(pos) = plan.iter().position(|s| !id.is_empty() && s.id == id) else { return };
            match input["status"].as_str() {
                Some("deleted") => {
                    plan.remove(pos);
                    return;
                }
                Some(s) => plan[pos].status = status(s).into(),
                None => {}
            }
            if let Some(t) = text(input, &["subject"]) {
                plan[pos].step = t;
            }
        }
        _ => {
            let Some(steps) = crate::chat_agents::plan_of(input) else { return };
            *plan = steps.into_iter().map(|s| Step { step: s.text, status: status(s.status).into(), id: String::new() }).collect();
        }
    }
}

/// Claude Code's own tools, which a coordinator on Claude Code goes without:
/// it plans and hands the work out, never does it.
const CLAUDE_CODE_OWN: &str = "Bash Edit Write MultiEdit NotebookEdit Read Glob Grep LS WebFetch WebSearch Task Agent KillShell BashOutput";

/// Claude Code's command line for a member's turn: the orchestra's tools
/// (lumo-hook's, `mcp__lumo__…`) allowed without asking, and for the
/// coordinator none of Claude Code's own. Any other chat's, as it is.
pub fn claude_code_args(chat_id: &str, mut args: Vec<String>) -> Vec<String> {
    let Some((_, member)) = parse_chat(chat_id) else { return args };
    let mine: Vec<String> = crate::orchestra_tool_defs::tools_for(chat_id)
        .iter()
        .filter_map(|t| t["name"].as_str().map(|n| format!("mcp__lumo__{n}")))
        .chain(std::iter::once("mcp__lumo__update_plan".to_string()))
        .collect();
    // `--allowedTools` takes all that follows it: the list goes on its own one, last.
    match args.iter().position(|a| a == "--allowedTools") {
        Some(i) if i + 1 < args.len() => args[i + 1] = format!("{} {}", args[i + 1], mine.join(" ")),
        _ => {
            args.push("--allowedTools".into());
            args.push(mine.join(" "));
        }
    }
    if member == COORDINATOR {
        let at = args.iter().position(|a| a == "--allowedTools").unwrap_or(args.len());
        args.insert(at, CLAUDE_CODE_OWN.into());
        args.insert(at, "--disallowedTools".into());
    }
    args
}

/// A call from a CLI member, through lumo-hook's MCP server
/// (`{"lumo_orchestra": {"tool": …, "input": …, "chat": …}}`, pipe.rs): the
/// answer, with the messages that came for it meanwhile.
pub fn serve(app: &AppHandle, request: &Value) -> Value {
    let chat = request["chat"].as_str().unwrap_or("");
    let tool = request["tool"].as_str().unwrap_or("");
    // The coordinator's reading: a picture goes back as one (lumo-hook's mcp.rs `answer`).
    if let Some(read) = crate::orchestra_reads::call(chat, tool, &request["input"]) {
        let text = with_mail(app, chat, read.text);
        return match (read.failed, read.picture) {
            (true, _) => json!({ "error": text }),
            (false, Some((image, mime))) => json!({ "text": text, "image": image, "mime": mime }),
            (false, None) => json!({ "text": text }),
        };
    }
    match call(app, chat, tool, &request["input"]) {
        Some((text, false)) => json!({ "text": with_mail(app, chat, text) }),
        Some((error, true)) => json!({ "error": with_mail(app, chat, error) }),
        None => json!({ "error": "This chat is not a member of an orchestra." }),
    }
}

fn activity_words(m: &Member) -> String {
    match &m.activity {
        Some(a) if !a.detail.is_empty() => format!(", {} {}", a.kind, a.detail),
        _ => String::new(),
    }
}

/// `path`, when it is the full path of a file a thread may hand over: one of
/// this computer, or of the project's `folder`, which may be on a network drive.
fn handed_file(path: &str, folder: &str) -> Option<PathBuf> {
    let on_this_pc = crate::live::on_this_pc(path);
    let of_the_project = !folder.is_empty() && Path::new(path.trim()).starts_with(folder);
    full_file(on_this_pc.or(of_the_project.then_some(path))?)
}

/// `path`, when it is the full path of a file.
fn full_file(path: &str) -> Option<PathBuf> {
    let given = Path::new(path.trim());
    let full = std::fs::canonicalize(given).ok()?;
    (given.is_absolute() && full.is_file()).then_some(full)
}

/// `path` of `folder`, when it is a file inside it.
fn inside(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = crate::live::on_this_pc(path)?;
    if path.is_empty() {
        return None;
    }
    let given = Path::new(path);
    let full = if given.is_absolute() { given.to_path_buf() } else { folder.join(given) };
    let full = std::fs::canonicalize(full).ok()?;
    let folder = std::fs::canonicalize(folder).ok()?;
    (full.starts_with(&folder) && full.is_file()).then_some(full)
}

/// Before a tool of a member's chat runs: what it is doing shows on its row,
/// and a change to a file of the shared folder another thread is changing is
/// refused (the answer for the model).
pub fn before(app: &AppHandle, chat_id: &str, name: &str, input: &Value) -> Result<(), String> {
    let Some((id, member)) = parse_chat(chat_id) else { return Ok(()) };
    let (id, member) = (id.to_string(), member.to_string());
    let changes = [crate::workspace::WRITE, crate::workspace::EDIT, crate::workspace::DELETE].contains(&name) || crate::pc_tools::CHANGES.contains(&name);
    let path = input.get("path").and_then(Value::as_str).unwrap_or("").to_string();
    let activity = if crate::workspace::NAMES.contains(&name) {
        let a = crate::workspace::activity(name, input);
        Activity { kind: a.kind.into(), detail: a.detail }
    } else if crate::pc_tools::NAMES.contains(&name) {
        let a = crate::pc_tools::activity(name, input);
        Activity { kind: a.kind.into(), detail: a.detail }
    } else if crate::orchestra_reads::NAMES.contains(&name) {
        let a = crate::orchestra_reads::activity(name, input);
        Activity { kind: a.kind.into(), detail: a.detail }
    } else {
        Activity { kind: "tool".into(), detail: crate::claude_code::pretty_tool(name) }
    };
    let result = with(Some(app), &id, |o| {
        if let Some(m) = o.member_mut(&member) {
            m.activity = Some(activity);
        }
        if changes {
            o.claim(&member, &path)
        } else {
            Ok(())
        }
    });
    // The coordinator heard of a clash: it reads it now, or at its next step.
    if matches!(result, Some(Err(_))) {
        wake(app, &id, COORDINATOR);
    }
    result.unwrap_or(Ok(()))
}

/// A file a CLI member read, changed or made (claude_code.rs FileTouch,
/// chat.rs ChatEvents::file): a change is the member's until its turn ends,
/// and one to a file another thread is changing is said to both and to the
/// coordinator (the CLI changed it already: it can't be refused).
pub fn touched(app: &AppHandle, chat_id: &str, kind: &str, path: &str) {
    let Some((id, member)) = parse_chat(chat_id) else { return };
    let (id, member) = (id.to_string(), member.to_string());
    let changed = kind != "read";
    let detail = path.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(path).to_string();
    let clash = with(Some(app), &id, |o| {
        if let Some(m) = o.member_mut(&member) {
            m.activity = Some(Activity { kind: if changed { "edit".into() } else { "read".into() }, detail });
        }
        changed && o.claim_as(&member, path, true).is_err()
    });
    if clash == Some(true) {
        wake(app, &id, COORDINATOR);
    }
}

/// A card of a member's turn (a permission, tools.rs or a CLI's) came up or
/// went (chat_agents.rs signal_waiting): it waits for the user meanwhile.
pub fn waiting(app: &AppHandle, chat_id: &str, waits: bool) {
    let Some((id, member)) = parse_chat(chat_id) else { return };
    let (id, member) = (id.to_string(), member.to_string());
    with(Some(app), &id, |o| {
        if let Some(m) = o.member_mut(&member).filter(|m| m.running) {
            m.state = if waits { "waiting".into() } else { "working".into() };
        }
    });
}

/// A local model member's tokens so far in its turn and how fast (the
/// `chat-tokens` event local_chat.rs sends): kept in memory until its answer,
/// which keeps them, so they go under it even when its project is not on
/// screen. Nothing is sent to the island nor written here: a few times a second.
pub fn made(chat_id: &str, speed: &Value) {
    let Some((id, member)) = parse_chat(chat_id) else { return };
    let (id, member) = (id.to_string(), member.to_string());
    with(None, &id, |o| {
        if let Some(m) = o.member_mut(&member).filter(|m| m.running) {
            m.speed = Some(speed.clone());
        }
    });
}

/// Tracks a member's streamed text during its turn (`ChatEvents::delta`) and
/// returns only what came after the last mid-turn split so the UI streams new
/// words under the mid-turn user bubble.
pub fn note_live(chat_id: &str, text: &str) -> String {
    let Some((id, member)) = parse_chat(chat_id) else { return text.to_string() };
    let (id, member) = (id.to_string(), member.to_string());
    with(None, &id, |o| {
        let Some(m) = o.member_mut(&member).filter(|m| m.running) else { return text.to_string() };
        m.live_shown.clear();
        m.live_shown.push_str(text);
        if m.live_split == 0 {
            return text.to_string();
        }
        let mut split = m.live_split.min(text.len());
        while split > 0 && !text.is_char_boundary(split) {
            split -= 1;
        }
        m.live_split = split;
        text[split..].trim_start().to_string()
    })
    .unwrap_or_else(|| text.to_string())
}

/// Whether `chat_id` is the chat of a project's member.
pub fn is_member_chat(chat_id: &str) -> bool {
    parse_chat(chat_id).is_some()
}

/// Whether `chat_id` is a project's coordinator's chat: as Claude Code, it
/// has none of its own file tools, so what the user attaches goes in its
/// message itself (claude_code.rs `attached_blocks`), never as a path to read.
pub fn is_coordinator_chat(chat_id: &str) -> bool {
    parse_chat(chat_id).is_some_and(|(_, member)| member == COORDINATOR)
}

/// The messages that came for a member's chat while it worked, as it reads
/// them after a tool, or nothing. With `attached` (Claude Code, which reads
/// files by their path), what they brought goes too, as `attached` says it;
/// otherwise such messages wait for the next turn, which carries it.
pub fn step_mail(app: &AppHandle, chat_id: &str, attached: Option<&dyn Fn(Option<ChatContext>, Option<ScreenContext>) -> String>) -> String {
    let Some((id, member)) = parse_chat(chat_id) else { return String::new() };
    let (id, member) = (id.to_string(), member.to_string());
    // The coordinator can't open a path: what came with a message waits for its next turn, in it.
    let attached = if member == COORDINATOR { None } else { attached };
    let mail = with(Some(app), &id, |o| {
        let mail = match attached {
            Some(say) => o.take_mail_attached(&member).map(|(text, with)| {
                let (context, screen) = merge_attached(with);
                let said = if context.is_some() || screen.is_some() { say(context, screen) } else { String::new() };
                if said.trim().is_empty() { text } else { format!("{}\n\n{text}", said.trim_end()) }
            }),
            None => o.take_mail(&member, "mid-turn"),
        };
        if let Some(m) = o.member_mut(&member) {
            m.activity = Some(Activity { kind: "thinking".into(), detail: String::new() });
        }
        mail
    })
    .flatten();
    mail.map(|mail| {
        format!("<lumo-messages>\nWhile you were working, new messages came for you. Read them now: they may change what you do next.\n\n{mail}\n</lumo-messages>")
    })
    .unwrap_or_default()
}

/// After a tool of a member's chat ran: the messages that came for it
/// meanwhile go with the tool's answer, so it reads them at this step.
/// Claude Code's own tools get them from its PostToolUse hook (`step_mail`).
pub fn with_mail(app: &AppHandle, chat_id: &str, text: String) -> String {
    match step_mail(app, chat_id, None) {
        mail if mail.is_empty() => text,
        mail => format!("{text}\n\n{mail}"),
    }
}

/// ", resolved by the user" for a resolved thread, in what the coordinator reads; "" otherwise.
fn resolved_words(t: &Member) -> String {
    match &t.resolved {
        Some(r) if r.by == "user" => ", resolved by the user".into(),
        Some(_) => ", resolved".into(),
        None => String::new(),
    }
}

fn stop_member(o: &mut Orchestra, member: &str) {
    let Some(m) = o.member_mut(member) else { return };
    m.mail.clear();
    m.attached.clear();
    m.wake_at = None;
    if m.state == "paused" {
        m.state = "stopped".into();
        m.resume_at = None;
    }
    let chat = m.chat.clone();
    if m.running {
        if let Some(chat) = held_chat(&chat) {
            chat.stop();
        }
    }
    o.release(member);
}

/// While a led project's coordinator answers: agy's transcript read again
/// when it changes, its plans shown as threads (`Orchestra::follow_plans`).
/// Only during a turn the user started, so nothing runs while none does.
struct Follow {
    over: Arc<std::sync::atomic::AtomicBool>,
    task: tauri::async_runtime::JoinHandle<()>,
    app: AppHandle,
    id: String,
    chat: String,
}

impl Follow {
    const EVERY: std::time::Duration = std::time::Duration::from_millis(1500);

    fn start(app: &AppHandle, id: &str, chat: &str) -> Self {
        let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (app2, id2, chat2, over2) = (app.clone(), id.to_string(), chat.to_string(), over.clone());
        let task = tauri::async_runtime::spawn(async move {
            let mut seen = None;
            while !over2.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::time::sleep(Self::EVERY).await;
                if over2.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                Self::look(&app2, &id2, &chat2, &mut seen, false).await;
            }
        });
        Follow { over, task, app: app.clone(), id: id.to_string(), chat: chat.to_string() }
    }

    /// The turn ended: one last look, every plan settled.
    async fn finish(self) {
        self.over.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.task.await;
        Self::look(&self.app, &self.id, &self.chat, &mut None, true).await;
    }

    async fn look(app: &AppHandle, id: &str, chat: &str, seen: &mut Option<(u64, std::time::SystemTime)>, over: bool) {
        let Some(session) = crate::acp_chat::turn_session(chat) else { return };
        let session2 = session.clone();
        let stamp = tauri::async_runtime::spawn_blocking(move || crate::agy_project::stamp(&session2)).await.ok().flatten();
        if stamp.is_none() || (!over && stamp == *seen) {
            return;
        }
        *seen = stamp;
        let steps = tauri::async_runtime::spawn_blocking(move || crate::agy_project::read(&session)).await.unwrap_or_default();
        let plans = crate::agy_project::plans(&steps);
        if plans.is_empty() {
            return;
        }
        let changed = with(None, id, |o| o.follow_plans(&plans, over)).unwrap_or(false);
        if changed {
            with(Some(app), id, |_| ());
        }
    }
}

// ── Commands ──────────────────────────────────────────────────────────────────

fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(now());
    format!("{:x}{:04x}", now(), h.finish() & 0xffff)
}

fn not_found() -> String {
    crate::i18n::t("This project no longer exists.")
}

#[tauri::command]
pub fn orchestra_list(app: AppHandle) -> Vec<Summary> {
    let mut out: Vec<Summary> = Vec::new();
    let held: HashMap<String, Summary> = all().as_ref().map(|m| m.values().map(|o| (o.id.clone(), o.summary())).collect()).unwrap_or_default();
    let mut held = held;
    if let Ok(entries) = std::fs::read_dir(dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let id = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if let Some(summary) = held.remove(&id) {
                out.push(summary);
                continue;
            }
            if let Some(mut o) = load(&id) {
                // The wake-ups its members asked for before Lumo closed.
                arm_wakes(&app, &o);
                out.push(o.summary());
                // What was written to them before Lumo closed: they read it now.
                let unread = unread_members(&mut o);
                if !unread.is_empty() {
                    all().get_or_insert_with(HashMap::new).entry(id.clone()).or_insert(o);
                    for member in unread {
                        wake(&app, &id, &member);
                    }
                }
            }
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.updated));
    out
}

/// A new project, as New project set it; empty until the user's first message.
#[tauri::command]
pub fn orchestra_create(project: Project) -> Result<Value, String> {
    let mut o = Orchestra::new(&new_id(), Pick::default(), Pick::default());
    o.apply(project)?;
    let snapshot = o.snapshot();
    save(&o);
    all().get_or_insert_with(HashMap::new).insert(o.id.clone(), o);
    Ok(snapshot)
}

/// A project's settings saved: its name, icon, goal, folder, models, resume.
#[tauri::command]
pub fn orchestra_update(app: AppHandle, id: String, project: Project) -> Result<Value, String> {
    with(Some(&app), &id, |o| o.apply(project).map(|_| o.snapshot())).ok_or_else(not_found)?
}

/// A project renamed from the list's menu: its name only, when it last
/// changed left as it was (the list says when it last worked).
#[tauri::command]
pub fn orchestra_rename(app: AppHandle, id: String, title: String) -> Result<(), String> {
    let title = clip(title.trim(), TITLE_MAX);
    if title.is_empty() {
        return Err(crate::i18n::t("A project needs a name."));
    }
    with(Some(&app), &id, |o| o.title = title).ok_or_else(not_found)
}

/// One member's model and effort, picked in its chat.
#[tauri::command]
pub fn orchestra_set_pick(app: AppHandle, id: String, member: String, pick: Pick) -> Result<Value, String> {
    with(Some(&app), &id, |o| o.set_pick(&member, pick).map(|_| o.snapshot())).ok_or_else(not_found)?
}

/// Who has the project at work from now on: whoever is at this PC, or one of
/// the user's other devices (remote.rs keeps its members off the computer then).
fn asked_from(id: &str, device: Option<bool>) {
    crate::remote::note_question(&format!("{PREFIX}{id}"), device == Some(true));
}

#[tauri::command]
pub fn orchestra_open(app: AppHandle, id: String) -> Result<Value, String> {
    let (snapshot, paused, unread) = with(None, &id, |o| {
        let paused: Vec<(String, u64)> = std::iter::once(&o.coordinator)
            .chain(o.threads.iter())
            .filter(|m| m.state == "paused")
            .filter_map(|m| Some((m.id.clone(), m.resume_at?)))
            .collect();
        // The wake-ups its members asked for before Lumo closed.
        arm_wakes(&app, o);
        (o.snapshot(), paused, unread_members(o))
    })
    .ok_or_else(not_found)?;
    // Waiting for the usage limits when Lumo closed: they go on as planned.
    for (member, until) in paused {
        resume_later(&app, &id, &member, until);
    }
    // What was written to them before Lumo closed: they read it now.
    for member in unread {
        wake(&app, &id, &member);
    }
    Ok(snapshot)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn orchestra_send(
    app: AppHandle,
    id: String,
    to: String,
    text: String,
    context: Option<ChatContext>,
    screen: Option<ScreenContext>,
    sent: Option<Vec<Value>>,
    asked: Option<String>,
    from_device: Option<bool>,
) -> Result<(), String> {
    asked_from(&id, from_device);
    let wakes = with(Some(&app), &id, |o| {
        if o.agy_led() && to != COORDINATOR {
            return Err(crate::i18n::t("It carries out its plan: to change it, write to the coordinator."));
        }
        if o.title.is_empty() && to == COORDINATOR {
            o.title = clip(text.trim().lines().next().unwrap_or(""), 60);
        }
        let wakes = o.deliver_with("user", &to, &text, sent.unwrap_or_default(), asked.as_deref())?;
        // What went with it waits with it, for the turn that reads it (in the member's chat's folder: chat.rs checks).
        if context.is_some() || screen.as_ref().is_some_and(|s| !s.is_empty()) {
            if let Some(m) = o.member_mut(&to) {
                let line = m.mail.last().map(|x| x.line.clone()).unwrap_or_default();
                m.attached.push((line, context, screen));
            }
        }
        Ok::<bool, String>(wakes)
    })
    .ok_or_else(not_found)??;
    if wakes {
        wake(&app, &id, &to);
    }
    Ok(())
}

/// The user forgets a note of the project's memory (its settings).
#[tauri::command]
pub fn orchestra_forget(app: AppHandle, id: String, subject: String) -> Result<Value, String> {
    with(Some(&app), &id, |o| o.remember("user", &subject, "").map(|_| o.snapshot())).ok_or_else(not_found)?
}

/// What Lumo heard for a member's chat (a watch it asked for, listen.rs, with
/// what to do then): a message from Lumo to that member, which wakes it, as a
/// chat is sent the message. False: not a member's chat, or its project is gone.
#[tauri::command]
pub fn orchestra_heard(app: AppHandle, chat: String, text: String) -> bool {
    let Some((id, member)) = parse_chat(&chat) else { return false };
    let (id, member) = (id.to_string(), member.to_string());
    let Some(wakes) = with(Some(&app), &id, |o| o.deliver("lumo", &member, &text).ok()).flatten() else { return false };
    if wakes {
        wake(&app, &id, &member);
    }
    true
}

/// Cancel or Edit of the user's message waiting for its member
/// (Orchestra::unqueue): its text and what went with it, null once read.
#[tauri::command]
pub fn orchestra_unqueue(app: AppHandle, id: String, member: String, message: String) -> Result<Value, String> {
    let taken = with(Some(&app), &id, |o| o.unqueue(&member, &message)).ok_or_else(not_found)?;
    Ok(taken.map(|(text, sent)| json!({ "text": text, "sent": sent })).unwrap_or(Value::Null))
}

/// Retry (`text` None) or Edit of a member's last message (Orchestra::rewind):
/// its chat goes back to before it, and it goes again with what it brought.
#[tauri::command]
pub fn orchestra_retry(app: AppHandle, id: String, member: String, message: String, text: Option<String>, from_device: Option<bool>) -> Result<(), String> {
    asked_from(&id, from_device);
    let wakes = with(Some(&app), &id, |o| {
        let (said, sent, keep) = o.rewind(&member, &message, text.as_deref())?;
        let (chat, attached) = {
            let m = o.member(&member).expect("rewound");
            (chat_of(m), m.last_attached.clone())
        };
        chat.rewind(keep * 2);
        let wakes = o.deliver_with("user", &member, &said, sent, None)?;
        if let Some(m) = o.member_mut(&member) {
            let line = m.mail.last().map(|x| x.line.clone()).unwrap_or_default();
            m.attached = attached.into_iter().map(|(_, c, s)| (line.clone(), c, s)).collect();
        }
        Ok::<bool, String>(wakes)
    })
    .ok_or_else(not_found)??;
    if wakes {
        wake(&app, &id, &member);
    }
    Ok(())
}

/// "/compact", or the island seeing a local model's context nearly full: the
/// member's conversation is compacted now, or before its next turn when one runs.
#[tauri::command]
pub async fn orchestra_compact(app: AppHandle, id: String, member: String) -> Result<(), String> {
    let now = with(None, &id, |o| {
        let m = o.member_mut(&member)?;
        if m.running {
            m.compact_due = true;
            return Some(None);
        }
        Some(Some((chat_of(m), m.pick.clone())))
    })
    .flatten()
    .ok_or_else(not_found)?;
    let Some((chat, pick)) = now else { return Ok(()) };
    let settings = settings_for(&app, &pick);
    if is_cli(&settings.chat_provider) {
        return Err(crate::i18n::t("This provider compacts the chat itself: send /compact."));
    }
    compact_member(&app, &id, &member, &chat, &settings).await;
    Ok(())
}

/// The island kept what a member's turn did (the files it made or changed,
/// the commands it ran, how fast its local model wrote): with its answer.
/// How full a member's context is, as its last answer said (chat-usage): kept
/// on disk with the project, not sent to the island again (it has it).
#[tauri::command]
pub fn orchestra_keep_context(id: String, member: String, used: u64, total: u64) -> Result<(), String> {
    with(None, &id, |o| {
        let m = o.member_mut(&member)?;
        if m.context == Some((used, total)) {
            return Some(());
        }
        m.context = Some((used, total));
        save(o);
        Some(())
    })
    .flatten()
    .ok_or_else(not_found)
}

#[tauri::command]
pub fn orchestra_keep_answer(app: AppHandle, id: String, member: String, message: String, answer: Value) -> Result<(), String> {
    let Value::Object(fields) = answer else { return Err("Not an answer's details.".into()) };
    with(Some(&app), &id, |o| {
        let line = o.member_mut(&member)?.messages.iter_mut().find(|m| m.id == message && m.kind == "assistant")?;
        let mut kept = match line.answer.take() {
            Some(Value::Object(k)) => k,
            _ => serde_json::Map::new(),
        };
        for (k, v) in fields.into_iter().filter(|(k, _)| matches!(k.as_str(), "files" | "commands" | "speed" | "warning")) {
            // The turn's own problem stays over what a text it read tried (outside.rs).
            if k == "warning" && kept.contains_key(&k) {
                continue;
            }
            kept.insert(k, v);
        }
        line.answer = Some(Value::Object(kept));
        Some(())
    })
    .flatten()
    .ok_or_else(not_found)
}

#[tauri::command]
pub fn orchestra_answer(app: AppHandle, id: String, member: String, message: String, choice: usize, from_device: Option<bool>) -> Result<(), String> {
    asked_from(&id, from_device);
    let wakes = with(Some(&app), &id, |o| o.answer(&member, &message, choice)).ok_or_else(not_found)??;
    if wakes {
        wake(&app, &id, &member);
    }
    Ok(())
}

#[tauri::command]
pub fn orchestra_stop(app: AppHandle, id: String, member: Option<String>) -> Result<(), String> {
    with(Some(&app), &id, |o| {
        let members: Vec<String> = match member {
            // A led project's plan runs in the coordinator's turn.
            Some(_) if o.agy_led() => vec![COORDINATOR.to_string()],
            Some(m) => vec![m],
            None => std::iter::once(COORDINATOR.to_string()).chain(o.threads.iter().map(|t| t.id.clone())).collect(),
        };
        for m in members {
            stop_member(o, &m);
        }
    })
    .ok_or_else(not_found)
}

/// The user resolves thread `member` (`on`) or reopens it.
#[tauri::command]
pub fn orchestra_resolve(app: AppHandle, id: String, member: String, on: bool) -> Result<(), String> {
    with(Some(&app), &id, |o| o.resolve(&member, on, "user")).ok_or_else(not_found)?
}

/// The user deletes thread `member` for good: only the user can, the coordinator has no tool for it.
#[tauri::command]
pub fn orchestra_delete_thread(app: AppHandle, id: String, member: String) -> Result<(), String> {
    let chat = with(Some(&app), &id, |o| o.delete_thread(&member)).ok_or_else(not_found)??;
    if let Some(map) = CHATS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.remove(&chat);
    }
    Ok(())
}

#[tauri::command]
pub fn orchestra_delete(id: String) {
    let o = with(None, &id, |o| {
        for m in std::iter::once(COORDINATOR.to_string()).chain(o.threads.iter().map(|t| t.id.clone())).collect::<Vec<_>>() {
            stop_member(o, &m);
        }
        std::iter::once(o.coordinator.chat.clone()).chain(o.threads.iter().map(|t| t.chat.clone())).collect::<Vec<_>>()
    });
    if let Some(chats) = o {
        if let Some(map) = CHATS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for c in &chats {
                map.remove(c);
            }
        }
    }
    if let Some(map) = all().as_mut() {
        map.remove(&id);
    }
    let _ = std::fs::remove_file(file_of(&id));
    crate::workspace::delete(&format!("{PREFIX}{id}"));
}

#[derive(Serialize)]
pub struct FileText {
    name: String,
    path: String,
    text: String,
}

/// A file a thread shared, for the reader beside the chat: only one of the orchestra's folder.
#[tauri::command]
pub fn orchestra_read_file(id: String, path: String) -> Result<FileText, String> {
    let folder = crate::workspace::dir(&format!("{PREFIX}{id}"));
    // One of its folder, or one a member handed over by its full path (share_file).
    let handed = with(None, &id, |o| o.shared.iter().any(|p| p == &path)).unwrap_or(false);
    let full = inside(&folder, &path)
        .or_else(|| handed.then(|| full_file(&path)).flatten())
        .ok_or_else(|| crate::i18n::t("This file is not in the project's folder."))?;
    let bytes = std::fs::read(&full).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(1_000_000)]).to_string();
    let name = full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(FileText { name, path: full.to_string_lossy().to_string(), text })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orchestra() -> Orchestra {
        Orchestra::new("abc", Pick::default(), Pick { provider: "ollama".into(), model: "qwen".into(), effort: String::new() })
    }

    #[test]
    fn a_project_led_by_antigravity_cli_shows_its_plans_as_threads() {
        use crate::agy_project::{End, Plan};
        let agy = Pick { provider: crate::antigravity_cli::PROVIDER.into(), model: "gemini-pro-orchestrator-neon".into(), effort: String::new() };
        let mut o = Orchestra::new("o1", agy, Pick::default());
        // agy leads only over ACP: headless, its Orchestrator as any of its models coordinates as Claude Code does.
        assert_eq!(o.agy_led(), !crate::antigravity_cli::headless());
        let hydrogen = Pick { provider: crate::antigravity_cli::PROVIDER.into(), model: "gemini-4-hydrogen-medium".into(), effort: String::new() };
        assert_eq!(Orchestra::new("o2", hydrogen, Pick::default()).agy_led(), !crate::antigravity_cli::headless());
        assert_eq!(o.snapshot()["led"], if o.agy_led() { crate::antigravity_cli::PROVIDER } else { "" });
        let mut plan = Plan {
            plan: "1. Read the leases.".into(),
            model: "gemini-4-hydrogen-medium".into(),
            steps: vec![("Read the leases".into(), "in_progress".into())],
            files: vec![("read".into(), "C:\\L\\a.pdf".into()), ("edit".into(), "C:\\L\\a.md".into())],
            activity: Some(("read".into(), "a.pdf".into())),
            ..Plan::default()
        };
        assert!(o.follow_plans(std::slice::from_ref(&plan), false));
        assert_eq!(o.threads.len(), 1);
        let t = &o.threads[0];
        assert_eq!((t.id.as_str(), t.title.as_str(), t.state.as_str()), ("plan1", "Plan 1", "working"));
        assert_eq!(t.pick.model, "gemini-4-hydrogen-medium");
        assert_eq!(t.plan, vec![Step { step: "Read the leases".into(), status: "in_progress".into(), id: String::new() }]);
        assert_eq!(t.activity, Some(Activity { kind: "read".into(), detail: "a.pdf".into() }));
        assert_eq!(t.messages.iter().map(|m| m.kind.as_str()).collect::<Vec<_>>(), vec!["relay", "file"], "the plan given, the file written");
        assert_eq!(t.messages[1].file.as_ref().map(|f| f.name.as_str()), Some("a.md"));
        // The coordinator's chat: the plan it made and the thread it opened.
        let c: Vec<(&str, &str)> = o.coordinator.messages.iter().map(|m| (m.kind.as_str(), m.text.as_str())).collect();
        assert_eq!(c, vec![("assistant", "1. Read the leases."), ("note", "Plan 1")]);
        assert!(!o.follow_plans(std::slice::from_ref(&plan), false), "the same transcript changes nothing");
        // Its answer, then the turn ends: done, its last words after its files.
        plan.said = vec!["Done: a.md".into()];
        plan.activity = None;
        assert!(o.follow_plans(std::slice::from_ref(&plan), true));
        let t = &o.threads[0];
        assert_eq!(t.state, "done");
        assert_eq!(t.activity, None);
        assert_eq!(t.messages.last().map(|m| (m.kind.as_str(), m.text.as_str())), Some(("assistant", "Done: a.md")));
        // A second plan, after the first was handed back.
        let back = Plan { said: vec!["a.pdf is a scan.".into()], end: End::HandedBack, ..plan.clone() };
        let next = Plan { plan: "Read it as an image.".into(), ..Plan::default() };
        assert!(o.follow_plans(&[back, next], false));
        assert_eq!(o.threads.iter().map(|t| t.state.as_str()).collect::<Vec<_>>(), vec!["done", "working"]);
        assert!(o.coordinator.messages.iter().any(|m| m.id == "plan1-back" && m.kind == "relay" && m.text == "a.pdf is a scan."));
        assert_eq!(o.threads[1].title, "Plan 2");
    }

    #[test]
    fn a_led_projects_agy_is_told_the_project_not_lumos_tools() {
        let agy = Pick { provider: crate::antigravity_cli::PROVIDER.into(), ..Pick::default() };
        let mut o = Orchestra::new("o1", agy, Pick::default());
        o.follow_plans(&[crate::agy_project::Plan { plan: "x".into(), ..Default::default() }], false);
        assert!(o.led_note().contains("they write to you directly"));
        assert!(!o.led_note().contains("start_thread"), "no tools of Lumo's projects");
    }

    #[test]
    fn a_member_chat_names_its_orchestra_and_shares_its_folder() {
        let chat = member_chat("abc", "t2");
        assert_eq!(parse_chat(&chat), Some(("abc", "t2")));
        assert_eq!(shared_folder(&chat), "orch-abc");
        assert_eq!(shared_folder(&member_chat("abc", COORDINATOR)), "orch-abc");
        assert_eq!(shared_folder("chat-123"), "chat-123");
        assert_eq!(parse_chat("orch-abc"), None);
    }

    #[test]
    fn the_coordinator_starts_threads_with_their_task_as_first_message() {
        let mut o = orchestra();
        let id = o.start_thread("Analisi CSV", "Leggi vendite.csv e riassumi").unwrap();
        assert_eq!(id, "t1");
        let t = o.member("t1").unwrap();
        assert_eq!(t.pick.provider, "ollama", "a thread takes the thread pick");
        assert_eq!(t.mail.len(), 1);
        assert_eq!(t.messages[0].kind, "relay");
        assert_eq!(t.messages[0].from, COORDINATOR);
        // The coordinator's chat says the thread started, once.
        assert_eq!(o.coordinator.messages.len(), 1);
        assert_eq!(o.coordinator.messages[0].note.as_deref(), Some("started"));
        assert_eq!(o.start_thread("Grafici", "x").unwrap(), "t2");
        assert!(o.start_thread("", "x").is_err());
    }

    #[test]
    fn a_thread_is_resolved_and_reopened_by_the_coordinator_or_the_user() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.take_mail("t1", "woke");
        o.member_mut("t1").unwrap().state = "done".into();
        // The coordinator resolves it: put away, a line in its own log, nothing for it to read.
        o.resolve("t1", true, COORDINATOR).unwrap();
        let t = o.member("t1").unwrap();
        assert_eq!(t.resolved.as_ref().map(|r| r.by.as_str()), Some(COORDINATOR));
        assert_eq!(o.coordinator.messages.last().unwrap().note.as_deref(), Some("resolved"));
        assert!(o.coordinator.mail.is_empty());
        assert_eq!(o.snapshot()["threads"][0]["resolved"]["by"], COORDINATOR);
        assert!(o.resolve("t1", true, "user").is_err(), "already resolved");
        assert!(o.resolve(COORDINATOR, true, "user").is_err(), "only a thread");
        // A message to it reopens it.
        o.deliver(COORDINATOR, "t1", "un'ultima cosa").unwrap();
        assert!(o.member("t1").unwrap().resolved.is_none());
        assert!(o.coordinator.messages.iter().any(|m| m.note.as_deref() == Some("reopened")));
        // The user resolves it: the coordinator reads it in its list of threads, nothing wakes it.
        o.resolve("t1", true, "user").unwrap();
        assert!(o.coordinator.mail.is_empty());
        assert!(note_for(&o, COORDINATOR, false).contains("- t1 \"A\": a (idle, resolved by the user)"), "a message reopened it, so it waits");
        o.resolve("t1", false, "user").unwrap();
        assert!(o.member("t1").unwrap().resolved.is_none());
    }

    #[test]
    fn a_resolved_thread_leaves_its_place_and_closes_its_cards() {
        let mut o = orchestra();
        for n in 0..MAX_THREADS {
            o.start_thread(&format!("T{n}"), "x").unwrap();
        }
        assert!(o.start_thread("Uno di troppo", "x").is_err());
        let card = Card { question: "?".into(), options: vec![Opt::default(), Opt::default()], ..Default::default() };
        o.push("t1", Message { kind: "card".into(), from: "t1".into(), card: Some(card), ..Default::default() });
        o.member_mut("t1").unwrap().state = "waiting".into();
        o.resolve("t1", true, COORDINATOR).unwrap();
        let t = o.member("t1").unwrap();
        assert!(!t.waits_for_user() && t.state != "waiting", "its card is closed");
        // Resolved threads don't count against the open ones.
        assert_eq!(o.start_thread("Al suo posto", "x").unwrap(), format!("t{}", MAX_THREADS + 1));
    }

    #[test]
    fn only_the_user_deletes_a_thread_and_its_id_is_never_given_again() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.start_thread("B", "b").unwrap();
        let chat = o.delete_thread("t2").unwrap();
        assert_eq!(chat, "orch-abc-m-t2");
        assert!(o.member("t2").is_none() && o.threads.len() == 1);
        // No line in the coordinator's log, nothing that wakes it: it is gone from its list of threads.
        assert!(!o.coordinator.messages.iter().any(|m| m.from == "t2" && m.note.as_deref() != Some("started")));
        assert!(o.coordinator.mail.is_empty());
        assert!(!note_for(&o, COORDINATOR, false).contains("\"B\""));
        assert!(o.delete_thread(COORDINATOR).is_err());
        assert!(o.delete_thread("t9").is_err());
        assert_eq!(o.start_thread("C", "c").unwrap(), "t3", "t2 is never given again");
        // The coordinator has no tool to delete a thread.
        assert!(!NAMES.iter().any(|n| n.contains("delete") || n.contains("remove")));
    }

    #[test]
    fn a_message_to_a_working_member_waits_for_its_next_step() {
        let mut o = orchestra();
        o.start_thread("A", "task").unwrap();
        assert_eq!(o.take_mail("t1", "woke").as_deref(), Some("[From the coordinator]\ntask"));
        o.member_mut("t1").unwrap().running = true;
        let wakes = o.deliver("user", "t1", "usa anche il file 2").unwrap();
        assert!(!wakes, "it is working: no new turn");
        let line = o.member("t1").unwrap().messages.last().unwrap().clone();
        assert_eq!((line.kind.as_str(), line.delivered.as_deref()), ("user", Some("queued")));
        assert_eq!(o.member("t1").unwrap().mail.len(), 1);
        assert_eq!(o.take_mail("t1", "mid-turn").as_deref(), Some("usa anche il file 2"));
        assert_eq!(o.member("t1").unwrap().messages.last().unwrap().delivered.as_deref(), Some("mid-turn"));
        assert_eq!(o.take_mail("t1", "mid-turn"), None);
    }

    #[test]
    fn threads_write_to_each_other_and_both_chats_show_it() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.start_thread("B", "b").unwrap();
        o.take_mail("t1", "woke");
        o.take_mail("t2", "woke");
        assert!(o.deliver("t1", "t2", "ho finito lo schema").unwrap());
        let sent = o.member("t1").unwrap().messages.last().unwrap();
        assert_eq!((sent.kind.as_str(), sent.to.as_deref()), ("relay", Some("t2")));
        assert_eq!(o.take_mail("t2", "woke").as_deref(), Some("[From thread \"A\" (t1)]\nho finito lo schema"));
        assert_eq!(o.find_thread("b").as_deref(), Some("t2"), "by title too");
    }

    #[test]
    fn a_file_another_working_thread_changes_is_refused_and_the_coordinator_told() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.start_thread("B", "b").unwrap();
        o.take_mail(COORDINATOR, "woke");
        o.member_mut("t1").unwrap().running = true;
        o.member_mut("t2").unwrap().running = true;
        o.member_mut(COORDINATOR).unwrap().running = true;
        assert!(o.claim("t1", "src\\App.ts").is_ok());
        assert!(o.claim("t1", "src/app.ts").is_ok(), "its own lock");
        let refused = o.claim("t2", "./src/app.ts").unwrap_err();
        assert!(refused.contains("\"A\" (t1)"), "{refused}");
        assert_eq!(o.member("t2").unwrap().messages.last().unwrap().note.as_deref(), Some("lock"));
        assert_eq!(o.coordinator.mail.len(), 1, "the coordinator hears of it");
        // A turn that ended lets its files go.
        o.release("t1");
        assert!(o.claim("t2", "src/app.ts").is_ok());
        // A holder whose turn is over doesn't keep it either.
        o.member_mut("t2").unwrap().running = false;
        assert!(o.claim("t1", "src/app.ts").is_ok());
        assert_eq!(o.locks.len(), 1);
        assert_eq!(o.locks[0].member, "t1");
    }

    #[test]
    fn a_cli_that_changed_a_file_another_thread_is_changing_is_told_after() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.start_thread("B", "b").unwrap();
        o.take_mail("t2", "woke");
        o.member_mut("t1").unwrap().running = true;
        o.member_mut("t2").unwrap().running = true;
        assert!(o.claim_as("t1", "C:\\proj\\main.rs", true).is_ok());
        let told = o.claim_as("t2", "c:/proj/main.rs", true).unwrap_err();
        assert!(told.starts_with("You changed"), "{told}");
        assert_eq!(o.member("t2").unwrap().mail.len(), 1, "a CLI hears it as a message");
        assert_eq!(o.coordinator.mail.len(), 1);
    }

    #[test]
    fn a_message_waiting_for_its_member_can_be_taken_back_and_waits_for_the_turn_its_files_go_with() {
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        let t = o.start_thread("T", "x").unwrap();
        o.take_mail(&t, "woke");
        o.member_mut(&t).unwrap().running = true;
        o.deliver("user", &t, "prima").unwrap();
        let sent = vec![json!({ "kind": "file", "label": "a.pdf" })];
        o.deliver_with("user", &t, "seconda", sent, None).unwrap();
        let first = o.member(&t).unwrap().mail[0].line.clone();
        let second = o.member(&t).unwrap().mail[1].line.clone();
        o.member_mut(&t).unwrap().attached.push((second.clone(), None, Some(ScreenContext::default())));
        // With a file waiting, nothing is read mid-turn: it all goes with the next turn,
        // but for a member that reads files by their path, which has them now.
        assert_eq!(o.take_mail(&t, "mid-turn"), None);
        let before = o.member(&t).unwrap().mail.clone();
        let (text, with) = o.take_mail_attached(&t).unwrap();
        assert!(text.contains("prima") && text.contains("seconda") && with.len() == 1);
        let m = o.member_mut(&t).unwrap();
        m.attached = with;
        m.mail = before;
        // Edit: the second goes back with what it brought, and its file with it.
        let (text, sent) = o.unqueue(&t, &second).unwrap();
        assert_eq!((text.as_str(), sent.len()), ("seconda", 1));
        let m = o.member(&t).unwrap();
        assert!(m.attached.is_empty() && m.mail.len() == 1 && !m.messages.iter().any(|x| x.id == second));
        // Now the first is read at the next step; once read, it can't be taken back.
        assert_eq!(o.take_mail(&t, "mid-turn").as_deref(), Some("prima"));
        assert!(o.unqueue(&t, &first).is_none());
        assert!(o.member(&t).unwrap().messages.iter().any(|x| x.id == first));
    }

    #[test]
    fn retry_takes_back_a_members_last_message_and_its_answer_while_nothing_came_of_it() {
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        o.start_thread("Via Roma", "Leggi il contratto").unwrap();
        let t = o.threads[0].id.clone();
        o.deliver("user", &t, "Quanto costa?").unwrap();
        let asked = o.member(&t).unwrap().messages.last().unwrap().id.clone();
        o.take_mail(&t, "woke");
        o.push(&t, Message { kind: "assistant".into(), from: t.clone(), text: "820 €".into(), ..Default::default() });
        o.member_mut(&t).unwrap().history.push(("Quanto costa?".into(), "820 €".into()));
        // Its answer sent on to the coordinator, still unread: taken back with it.
        o.forward_reply(&t, "820 €", Some("Quanto costa?"));
        assert_eq!(o.coordinator.mail.len(), 1);
        let (said, _, keep) = o.rewind(&t, &asked, Some("Quanto costa al mese?")).unwrap();
        assert_eq!((said.as_str(), keep), ("Quanto costa al mese?", 0));
        assert!(o.member(&t).unwrap().messages.iter().all(|m| m.id != asked && m.kind != "assistant"));
        assert!(o.coordinator.mail.is_empty() && !o.coordinator.messages.iter().any(|m| m.note.as_deref() == Some("reply")));
        // Once the thread wrote to another, it went on: no Retry.
        o.deliver("user", &t, "Riprova").unwrap();
        let again = o.member(&t).unwrap().messages.last().unwrap().id.clone();
        o.take_mail(&t, "woke");
        o.deliver(&t, COORDINATOR, "Ho finito").unwrap();
        assert!(o.rewind(&t, &again, None).is_err());
        // Nor an older message than the last.
        assert!(o.rewind(&t, &asked, None).is_err());
    }

    #[test]
    fn what_the_user_attached_goes_with_the_turn_that_reads_it() {
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        // Only a file, nothing written: it goes, as a chat's question may.
        let sent = vec![json!({ "kind": "file", "label": "lease.pdf" })];
        assert!(o.deliver_with("user", COORDINATOR, "", sent, None).is_ok());
        assert_eq!(o.coordinator.messages.last().map(|m| m.sent.len()), Some(1));
        assert!(o.deliver_with("user", COORDINATOR, "  ", Vec::new(), None).is_err());
        // A "/tool" command: the chat shows what was typed, the member reads what it is asked.
        o.deliver_with("user", COORDINATOR, "/pdfcraft merge", Vec::new(), Some("Use my Lumo tool \"PDF craft\" for this.\n\nmerge")).unwrap();
        assert_eq!(o.coordinator.messages.last().map(|m| m.text.as_str()), Some("/pdfcraft merge"));
        assert!(o.coordinator.mail.last().is_some_and(|m| m.text.starts_with("Use my Lumo tool")));
        // Two messages read in one turn: the first file is the chat's file, the second goes with the rest.
        let file = |n: &str| Some(ChatContext::File { name: n.into(), path: format!("C:/chats/{n}") });
        let shot = ScreenContext { shots: vec![ShotRef { name: "Screen 1".into(), path: "C:/shot.png".into() }], ..Default::default() };
        let (context, screen) = merge_attached(vec![("l1".into(), file("a.pdf"), None), ("l2".into(), file("b.pdf"), Some(shot))]);
        assert!(matches!(context, Some(ChatContext::File { ref name, .. }) if name == "a.pdf"));
        let screen = screen.expect("the rest");
        assert_eq!(screen.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["b.pdf"]);
        assert_eq!(screen.shots.len(), 1);
        assert!(merge_attached(Vec::new()).1.is_none());
    }

    #[test]
    fn after_a_restart_a_member_has_its_conversation_and_the_message_it_was_answering() {
        let mut m = Member::new("t1", "o1", "Via Roma 12", "Leggi il contratto", Pick::default());
        m.history.push(("Leggi il contratto".into(), "Fatto: 6 mesi di preavviso.".into()));
        m.state = "working".into();
        m.turn = "Controlla anche la cedolare secca".into();
        let saved = serde_json::to_string(&m).unwrap();
        let mut m: Member = serde_json::from_str(&saved).unwrap();
        interrupted(&mut m);
        assert_eq!(m.state, "stopped");
        assert!(m.turn.is_empty());
        assert_eq!(m.mail.len(), 1);
        assert!(m.mail[0].text.contains("Lumo closed") && m.mail[0].text.ends_with("Controlla anche la cedolare secca"));
        // Its chat's turns, as the chat takes them back: the user's message, then the answer.
        let turns = turns_of(&m.history);
        assert_eq!(turns, vec![("user".to_string(), "Leggi il contratto".to_string()), ("assistant".to_string(), "Fatto: 6 mesi di preavviso.".to_string())]);
        // A member that was not answering anything has nothing given back.
        let mut idle = Member::new("t2", "o1", "Corso Italia 3", "x", Pick::default());
        interrupted(&mut idle);
        assert!(idle.mail.is_empty() && idle.state == "idle");
        // Only its own message given back: it stays stopped until someone writes to it.
        assert!(!m.unread && !idle.unread);
        // Written to while it worked, Lumo closing before it read it: it goes on when Lumo starts again, once.
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        o.start_thread("Via Roma 12", "Leggi il contratto").unwrap();
        o.start_thread("Corso Italia 3", "x").unwrap();
        o.deliver(COORDINATOR, "t1", "Guarda anche la clausola 4").unwrap();
        o.deliver(COORDINATOR, "t2", "Aspetta il limite").unwrap();
        for (t, state) in [("t1", "working"), ("t2", "paused")] {
            let m = o.member_mut(t).unwrap();
            m.state = state.into();
            m.turn = "Leggi il contratto".into();
        }
        let saved = serde_json::to_string(&o).unwrap();
        let mut o: Orchestra = serde_json::from_str(&saved).unwrap();
        for m in std::iter::once(&mut o.coordinator).chain(o.threads.iter_mut()) {
            interrupted(m);
        }
        assert!(o.member("t1").unwrap().mail[0].text.contains("Lumo closed"));
        // A usage limit holds the other: it goes on when the limit resets, as planned.
        assert_eq!(unread_members(&mut o), ["t1"]);
        assert!(unread_members(&mut o).is_empty());
        // Nothing new is saved for a member without a CLI session or a turn running.
        let plain = serde_json::to_value(&idle).unwrap();
        assert!(plain.get("cli").is_none() && plain.get("turn").is_none());
    }

    #[test]
    fn what_a_cli_member_answers_by_itself_shows_in_its_chat_and_reaches_the_coordinator() {
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        o.start_thread("Mantissa", "Analizza i margini").unwrap();
        o.member_mut("t1").unwrap().history.push(("Analizza i margini".into(), "Lancio il test in background.".into()));
        // Its command in the background ended: Claude Code answered by itself.
        assert!(o.own_answer("t1", "  Il test è finito: margine 44.  "));
        let t1 = o.member("t1").unwrap();
        assert_eq!(t1.messages.last().map(|m| (m.kind.as_str(), m.text.as_str())), Some(("assistant", "Il test è finito: margine 44.")));
        assert_eq!(t1.history.last().unwrap().1, "Lancio il test in background.\n\nIl test è finito: margine 44.");
        assert!(o.coordinator.mail.last().is_some_and(|m| m.from == "t1" && m.text.contains("margine 44")));
        // Nothing written: nothing shown; the coordinator's own, kept to itself when quiet.
        assert!(!o.own_answer("t1", "  "));
        let before = o.coordinator.messages.len();
        assert!(!o.own_answer(COORDINATOR, "[quiet] nothing new"));
        assert_eq!(o.coordinator.messages.len(), before);
    }

    #[test]
    fn a_thread_that_only_wrote_to_the_coordinator_has_that_as_its_answer() {
        let mut o = Orchestra::new("o1", Pick::default(), Pick::default());
        o.start_thread("Mantissa", "Analizza i margini").unwrap();
        o.deliver(COORDINATOR, "t1", "Perché la C è passata da 44 a 10?").unwrap();
        let since = now();
        o.deliver("t1", COORDINATOR, "La C misura un'altra cosa: ecco perché.").unwrap();
        // A local model's turn: its tokens and how fast go under that answer, as under a chat's.
        o.member_mut("t1").unwrap().speed = Some(json!({ "tokens": 7404, "secs": 274.2, "totalSecs": 301.0 }));
        assert_eq!(o.answer_from_report("t1", since).as_deref(), Some("La C misura un'altra cosa: ecco perché."));
        let last = o.member("t1").unwrap().messages.last().unwrap().clone();
        assert_eq!((last.kind.as_str(), last.to.as_deref()), ("assistant", None));
        assert_eq!(last.answer, Some(json!({ "speed": { "tokens": 7404, "secs": 274.2, "totalSecs": 301.0 } })));
        assert!(o.member("t1").unwrap().speed.is_none(), "kept once, with that answer");
        // The coordinator's chat still has it from the thread; nothing written this turn: nothing.
        assert!(o.coordinator.messages.iter().any(|m| m.kind == "relay" && m.from == "t1"));
        assert!(o.answer_from_report("t1", now() + 1).is_none());
        assert!(o.answer_from_report(COORDINATOR, 0).is_none());
    }

    #[test]
    fn a_cards_options_keep_only_the_cards_own_letters() {
        assert_eq!(bare_label("D: kernel più veloce"), "kernel più veloce");
        assert_eq!(bare_label("E) più potenza alla GPU"), "più potenza alla GPU");
        assert_eq!(bare_label("(B) Sì"), "Sì");
        assert_eq!(bare_label("2. Fermiamoci qui"), "Fermiamoci qui");
        assert_eq!(bare_label("C - cache nel contesto"), "cache nel contesto");
        assert_eq!(bare_label("PDF"), "PDF");
        assert_eq!(bare_label("A"), "A");
        assert_eq!(bare_label("No, è normale"), "No, è normale");
        assert_eq!(bare_label("4K: video"), "4K: video");
        assert_eq!(bare_label("2026: il piano"), "2026: il piano");
        assert_eq!(bare_label("D:"), "D:");
    }

    #[test]
    fn a_card_answered_goes_back_to_who_asked_once() {
        let mut o = orchestra();
        let card = Card { question: "Quale formato?".into(), options: vec![Opt { label: "PDF".into(), consequence: "".into() }, Opt { label: "MD".into(), consequence: "".into() }], recommended: 1, chose: None, words: false };
        let line = o.push(COORDINATOR, Message { kind: "card".into(), from: COORDINATOR.into(), card: Some(card), ..Default::default() }).unwrap();
        assert_eq!(o.coordinator.settled(), "waiting");
        assert!(o.answer(COORDINATOR, &line, 1).unwrap());
        assert_eq!(o.coordinator.messages[0].card.as_ref().unwrap().chose, Some(1));
        assert!(o.take_mail(COORDINATOR, "woke").unwrap().contains("MD"));
        assert_eq!(o.coordinator.settled(), "idle");
        assert!(o.answer(COORDINATOR, &line, 0).is_err());
    }

    #[test]
    fn the_projects_memory_keeps_one_note_per_subject_and_every_member_reads_it() {
        let mut o = orchestra();
        o.start_thread("Analisi", "x").unwrap();
        assert!(!note_for(&o, "t1", false).contains("<project-memory>"));
        o.remember("t1", "Preferenze dell'utente", "Risposte brevi, in italiano.").unwrap();
        o.remember(COORDINATOR, "preferenze dell'UTENTE", "Risposte brevi, in italiano. Niente emoji.").unwrap();
        assert_eq!(o.memory.len(), 1, "the same subject, whatever its case");
        assert_eq!((o.memory[0].by.as_str(), o.memory[0].text.as_str()), (COORDINATOR, "Risposte brevi, in italiano. Niente emoji."));
        for member in [COORDINATOR, "t1"] {
            let note = note_for(&o, member, false);
            assert!(note.contains("<project-memory>\n## Preferenze dell'utente\nRisposte brevi, in italiano. Niente emoji.\n</project-memory>"), "{member}");
        }
        assert!(o.snapshot()["memory"][0]["subject"] == "Preferenze dell'utente");
        // An empty text forgets it; a subject is needed.
        assert!(o.remember("t1", "Preferenze dell'utente", " ").unwrap().starts_with("Forgot"));
        assert!(o.memory.is_empty());
        assert!(o.remember("t1", "  ", "x").is_err());
    }

    #[test]
    fn a_wake_up_asked_is_kept_until_it_comes_and_a_stop_drops_it() {
        let mut o = orchestra();
        let t = o.start_thread("Deploy", "x").unwrap();
        o.member_mut(&t).unwrap().wake_at = Some((now() + 600_000, "Guarda se il deploy è finito".into()));
        let saved: Orchestra = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(saved.member(&t).unwrap().wake_at.as_ref().map(|w| w.1.as_str()), Some("Guarda se il deploy è finito"), "kept across a restart");
        assert!(o.snapshot()["threads"][0]["wakeAt"].is_u64());
        // How full its context was, kept for the usage menu after a restart.
        o.member_mut(&t).unwrap().context = Some((12_000, 200_000));
        assert_eq!(o.snapshot()["threads"][0]["context"], json!({ "used": 12_000, "total": 200_000 }));
        stop_member(&mut o, &t);
        assert!(o.member(&t).unwrap().wake_at.is_none());
    }

    #[test]
    fn a_card_answered_in_words_closes_and_the_member_is_told() {
        let mut o = orchestra();
        let card = Card { question: "Quale formato?".into(), options: vec![Opt { label: "PDF".into(), consequence: "".into() }, Opt { label: "MD".into(), consequence: "".into() }], recommended: 1, chose: None, words: false };
        let line = o.push(COORDINATOR, Message { kind: "card".into(), from: COORDINATOR.into(), card: Some(card), ..Default::default() }).unwrap();
        assert_eq!(o.coordinator.settled(), "waiting");
        o.deliver("user", COORDINATOR, "Fai un HTML").unwrap();
        let card = o.coordinator.messages[0].card.clone().unwrap();
        assert!(card.words && card.chose.is_none() && !card.open());
        assert_eq!(o.coordinator.settled(), "idle", "no longer waiting for the user");
        let read = o.take_mail(COORDINATOR, "woke").unwrap();
        assert!(read.starts_with("Fai un HTML") && read.contains("\"Quale formato?\" is closed"));
        // Closed, its options answer nothing; a message from another member closes nothing.
        assert!(o.answer(COORDINATOR, &line, 0).is_err());
    }

    #[test]
    fn the_coordinator_has_only_its_own_tools_and_threads_no_agents() {
        let mut tools = vec![("workspace_write".to_string(), String::new(), json!({})), (crate::api_agents::RUN.to_string(), String::new(), json!({}))];
        shape_tools(&member_chat("abc", COORDINATOR), &mut tools);
        let names: Vec<&str> = tools.iter().map(|t| t.0.as_str()).collect();
        assert!(names.contains(&START_THREAD) && names.contains(&ASK_USER));
        assert!(!names.contains(&"workspace_write") && !names.contains(&crate::api_agents::RUN));
        let mut tools = vec![(crate::api_agents::RUN.to_string(), String::new(), json!({}))];
        shape_tools(&member_chat("abc", "t1"), &mut tools);
        let names: Vec<&str> = tools.iter().map(|t| t.0.as_str()).collect();
        assert!(!names.contains(&crate::api_agents::RUN));
        assert!(names.contains(&crate::workspace::WRITE) && names.contains(&MESSAGE_COORDINATOR) && names.contains(&SHARE_FILE));
        let mut plain = vec![(crate::api_agents::RUN.to_string(), String::new(), json!({}))];
        shape_tools("chat-1", &mut plain);
        assert_eq!(plain.len(), 1, "a normal chat is left as it is");
    }

    #[test]
    fn claude_code_as_coordinator_goes_without_its_own_tools() {
        let args = claude_code_args(&member_chat("abc", COORDINATOR), vec!["-p".into(), "--allowedTools".into(), "mcp__lumo__set_timer".into()]);
        let at = args.iter().position(|a| a == "--allowedTools").unwrap();
        assert_eq!(at, args.len() - 2, "its list stays last");
        assert!(args[at + 1].contains("mcp__lumo__set_timer") && args[at + 1].contains("mcp__lumo__start_thread"));
        assert_eq!(args[at - 2], "--disallowedTools");
        assert!(args[at - 1].contains("Bash") && args[at - 1].contains("Edit"));
        let thread = claude_code_args(&member_chat("abc", "t1"), vec!["-p".into()]);
        assert_eq!(thread, ["-p", "--allowedTools", &thread[2]]);
        assert!(thread[2].contains("mcp__lumo__message_coordinator") && !thread.iter().any(|a| a == "--disallowedTools"));
        assert_eq!(claude_code_args("chat-1", vec!["-p".into()]), ["-p"]);
    }

    #[test]
    fn the_snapshot_leaves_the_conversations_out() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        o.member_mut("t1").unwrap().history.push(("q".into(), "a".into()));
        let s = o.snapshot();
        assert!(s["threads"][0].get("history").is_none());
        assert_eq!(s["threads"][0]["queued"], 1);
        assert_eq!(s["coordinator"]["chat"], "orch-abc-m-coordinator");
    }

    fn project(title: &str) -> Project {
        Project {
            title: title.into(),
            icon: "code".into(),
            color: "#A78BFA".into(),
            goal: "Add features, always with a concept first.".into(),
            folder: String::new(),
            repos: Vec::new(),
            coordinator: Pick { provider: "claude-code".into(), model: "opus".into(), effort: "high".into() },
            thread: Pick { provider: "codex".into(), model: "gpt-5.5".into(), effort: "medium".into() },
            resume: true,
        }
    }

    #[test]
    fn a_project_is_what_its_form_says_and_its_threads_follow_the_models() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        assert!(o.apply(project("  ")).is_err(), "a name is needed");
        let mut far = project("Lumo");
        far.folder = "Code\\Lumo".into();
        assert!(o.apply(far).is_err(), "a folder is a full path");
        let mut p = project("Lumo");
        p.icon = "code\"><script>".into();
        p.goal = "x".repeat(GOAL_MAX + 50);
        o.apply(p).unwrap();
        assert_eq!(o.title, "Lumo");
        assert_eq!(o.icon, "codescript", "only the letters of an icon's name");
        assert_eq!(o.color, "#a78bfa");
        assert_eq!(o.goal.chars().count(), GOAL_MAX);
        assert!(o.resume);
        assert_eq!(o.coordinator.pick.provider, "claude-code");
        assert_eq!(o.member("t1").unwrap().pick.provider, "codex", "a thread already started takes the new model");
        assert_eq!(o.thread_pick.model, "gpt-5.5");
        let mut bad = project("Lumo");
        bad.color = "red; background:url(x)".into();
        o.apply(bad).unwrap();
        assert_eq!(o.color, "", "only a #rrggbb colour");
        let s = o.snapshot();
        assert_eq!(s["icon"], "code");
        assert_eq!(s["threadPick"]["provider"], "codex");
    }

    #[test]
    fn every_member_is_told_the_goal_and_the_folder() {
        let mut o = orchestra();
        let mut p = project("Contratti");
        p.goal = "Confrontare i contratti.".into();
        p.folder = if cfg!(windows) { "C:\\Docs\\Contratti".into() } else { "/docs/contratti".into() };
        o.apply(p).unwrap();
        o.start_thread("A", "a").unwrap();
        let coord = note_for(&o, COORDINATOR, false);
        assert!(coord.contains("\"Contratti\"") && coord.contains("<project-goal>\nConfrontare i contratti.\n</project-goal>"));
        assert!(coord.contains("tell them which files"));
        assert!(note_for(&o, "t1", false).contains("workspace_copy"), "an API thread copies from the folder");
        assert!(note_for(&o, "t1", true).contains("work on the files there"), "a CLI works in it");
        let bare = orchestra();
        assert!(!note_for(&bare, COORDINATOR, false).contains("project's folder"));
    }

    #[test]
    fn every_member_writes_to_the_user_in_the_users_language() {
        crate::i18n::set_for_test("it");
        let mut o = orchestra();
        o.start_thread("Gioco", "Build a complete game in one HTML file.").unwrap();
        let coord = note_for(&o, COORDINATOR, false);
        assert!(coord.contains("Write in the user's language") && coord.contains("Italian, the language Lumo shows"), "{coord}");
        assert!(coord.contains("each thread's task and your messages to the threads"), "the tasks it writes too");
        for cli in [false, true] {
            let thread = note_for(&o, "t1", cli);
            assert!(thread.contains("Talk to the user in their language") && thread.contains("Italian, the language Lumo shows"), "{thread}");
            assert!(thread.contains("even when your task, the coordinator or another thread is written in another one"));
        }
        crate::i18n::set_for_test("en");
        assert!(note_for(&o, "t1", false).contains("English, the language Lumo shows"));
    }

    #[test]
    fn the_list_says_where_each_project_stands() {
        let mut o = orchestra();
        o.apply(project("Lumo")).unwrap();
        assert_eq!(o.summary().state, "idle");
        o.start_thread("A", "a").unwrap();
        o.start_thread("B", "b").unwrap();
        o.member_mut("t1").unwrap().state = "working".into();
        let s = o.summary();
        assert_eq!((s.state.as_str(), s.working), ("working", 1));
        o.member_mut("t2").unwrap().state = "waiting".into();
        let s = o.summary();
        assert_eq!((s.state.as_str(), s.asking.as_str()), ("waiting", "t2"));
        for t in o.threads.iter_mut() {
            t.state = "done".into();
        }
        o.plan = vec![Step { step: "a".into(), status: "completed".into(), ..Default::default() }, Step { step: "b".into(), status: "pending".into(), ..Default::default() }];
        let s = o.summary();
        assert_eq!((s.state.as_str(), s.plan_done, s.plan_total), ("done", 1, 2));
        assert_eq!(s.thread.provider, "codex");
        o.member_mut("t1").unwrap().state = "paused".into();
        assert_eq!(o.summary().state, "paused");
    }

    #[test]
    fn a_usage_limit_waits_for_the_time_it_says() {
        let now = 1_764_270_000;
        // Claude Code: the reset as seconds since the epoch, after a bar.
        assert_eq!(limit_wait("Claude AI usage limit reached|1764273600", now, 0), Some(3600 + 60));
        // "resets 3pm", at 13:10 local time: 1 h 50 min, and a minute more.
        assert_eq!(limit_wait("5-hour limit reached ∙ resets 3pm", now, 13 * 60 + 10), Some(110 * 60 + 60));
        assert_eq!(limit_wait("You've hit your limit · resets 3:30 pm (Europe/Rome)", now, 15 * 60), Some(30 * 60 + 60));
        // Past it today: tomorrow.
        assert_eq!(limit_wait("usage limit reached, resets at 08:00", now, 9 * 60), Some(23 * 3600 + 60));
        assert_eq!(limit_wait("Rate limit exceeded: try again in 2 minutes", now, 0), Some(120 + 60));
        // Compact Go/Antigravity CLI durations and multi-unit durations.
        assert_eq!(
            limit_wait("Antigravity CLI: Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 1h58m35s.", now, 0),
            Some(7115 + 60)
        );
        assert_eq!(limit_wait("Antigravity CLI: Individual quota reached. Resets in 54m14s.", now, 0), Some(54 * 60 + 14 + 60));
        assert_eq!(limit_wait("Antigravity CLI: Individual quota reached. Resets in 22m4s.", now, 0), Some(22 * 60 + 4 + 60));
        assert_eq!(limit_wait("Quota reached. Resets in 45s.", now, 0), Some(60 + 60));
        assert_eq!(limit_wait("Quota reached. Resets in 1d2h.", now, 0), Some(24 * 3600 + 60));
        assert_eq!(limit_wait("Rate limit exceeded: try again in 1h 58m 35s", now, 0), Some(7115 + 60));
        assert_eq!(limit_wait("Rate limit exceeded: try again in 2 hours 30 minutes", now, 0), Some(9000 + 60));
        assert_eq!(limit_wait("Rate limit exceeded: try again in 1 hour and 15 minutes", now, 0), Some(4500 + 60));
        // RFC 3339 timestamp: 1764270000 is 2025-11-27T19:00:00Z; +1h is 2025-11-27T20:00:00Z.
        assert_eq!(limit_wait("RESOURCE_EXHAUSTED: resets at 2025-11-27T20:00:00Z", now, 0), Some(3600 + 60));
        assert_eq!(limit_wait("429 Too Many Requests", now, 0), Some(LIMIT_RETRY + 60), "no time said: tried again later");
        assert_eq!(limit_wait_detail("429 Too Many Requests", now, 0), Some((LIMIT_RETRY + 60, false)));
        assert_eq!(blind_limit_wait(0), LIMIT_RETRY + 60);
        assert_eq!(blind_limit_wait(1), LIMIT_RETRY * 2 + 60);
        assert_eq!(blind_limit_wait(2), LIMIT_RETRY * 4 + 60);
        // Not a limit: a failure as any other.
        assert_eq!(limit_wait("The model is not loaded.", now, 0), None);
        assert_eq!(limit_wait("prompt is too long: 210000 tokens > 200000 maximum", now, 0), None);
        assert_eq!(limit_wait("connection lost, 5 hours of work", now, 0), None);
    }

    #[test]
    fn repeated_limits_update_in_place_and_resume_stays_internal_and_deduplicated() {
        let mut o = orchestra();
        let until_1 = now() + 60_000;
        let until_2 = now() + 180_000;
        // First limit appends one note.
        o.record_limit(COORDINATOR, "429 Too Many Requests".into(), Some(until_1));
        assert_eq!(o.coordinator.messages.len(), 1);
        assert_eq!(o.coordinator.messages[0].note.as_deref(), Some("limit"));
        assert_eq!(o.coordinator.messages[0].until, Some(until_1));
        // Pause and resume: internal mail only, no English relay in messages, deduplicated.
        o.coordinator.state = "paused".into();
        o.coordinator.resume_at = Some(until_1);
        assert_eq!(o.queue_resumed(COORDINATOR, until_1), Some(true));
        assert_eq!(o.coordinator.messages.len(), 1, "no raw English relay added to UI");
        assert_eq!(o.coordinator.mail.len(), 1);
        assert!(is_resumed(&o.coordinator.mail[0]));
        assert!(o.coordinator.mail[0].line.is_empty());
        // Calling queue_resumed again while RESUMED is already queued does not duplicate it.
        o.coordinator.state = "paused".into();
        o.coordinator.resume_at = Some(until_2);
        assert_eq!(o.queue_resumed(COORDINATOR, until_2), Some(true));
        assert_eq!(o.coordinator.mail.len(), 1, "RESUMED is never duplicated in mail");
        // Another limit error right after updates the existing trailing limit note in-place.
        o.record_limit(COORDINATOR, "429 still limited".into(), Some(until_2));
        assert_eq!(o.coordinator.messages.len(), 1, "limit note updated in-place, not stacked");
        assert_eq!(o.coordinator.messages[0].text, "429 still limited");
        assert_eq!(o.coordinator.messages[0].until, Some(until_2));
    }

    #[test]
    fn a_member_stopped_by_a_limit_stays_stopped_when_the_user_stops_it() {
        let mut o = orchestra();
        o.start_thread("A", "a").unwrap();
        let m = o.member_mut("t1").unwrap();
        m.state = "paused".into();
        m.resume_at = Some(now() + 60_000);
        stop_member(&mut o, "t1");
        let m = o.member("t1").unwrap();
        assert_eq!((m.state.as_str(), m.resume_at), ("stopped", None));
    }

    #[test]
    fn a_cli_members_own_plan_tools_make_its_plan() {
        let mut plan = Vec::new();
        let steps = |p: &[Step]| p.iter().map(|s| format!("{}:{}", s.step, s.status)).collect::<Vec<_>>();
        // Claude Code's tasks: created one by one, then moved on by their ids.
        apply_plan_call(&mut plan, "TaskCreate", &json!({ "subject": "Read the PDF", "taskId": "1" }));
        apply_plan_call(&mut plan, "TaskCreate", &json!({ "subject": "Find the fees", "taskId": "2" }));
        apply_plan_call(&mut plan, "TaskCreate", &json!({ "subject": "Find the fees", "taskId": "2" }));
        apply_plan_call(&mut plan, "TaskUpdate", &json!({ "taskId": "1", "status": "completed" }));
        apply_plan_call(&mut plan, "TaskUpdate", &json!({ "taskId": 2, "status": "in_progress" }));
        assert_eq!(steps(&plan), ["Read the PDF:completed", "Find the fees:in_progress"]);
        apply_plan_call(&mut plan, "TaskUpdate", &json!({ "taskId": "2", "status": "deleted" }));
        assert_eq!(steps(&plan), ["Read the PDF:completed"]);
        // TodoWrite, or another CLI's update_plan: the whole plan.
        apply_plan_call(&mut plan, "TodoWrite", &json!({ "todos": [{ "content": "A", "status": "completed" }, { "content": "B", "status": "in_progress" }, { "content": "C", "status": "pending" }] }));
        assert_eq!(steps(&plan), ["A:completed", "B:in_progress", "C:pending"]);
        apply_plan_call(&mut plan, "update_plan", &json!({ "plan": [{ "step": "D", "status": "completed" }] }));
        assert_eq!(steps(&plan), ["D:completed"]);
        // A call with no step leaves it as it is.
        apply_plan_call(&mut plan, "update_plan", &json!({ "plan": [] }));
        assert_eq!(steps(&plan), ["D:completed"]);
    }

    #[test]
    fn a_threads_answer_reaches_the_coordinator_which_may_say_nothing() {
        let mut o = orchestra();
        o.start_thread("Via Roma", "task").unwrap();
        o.take_mail(COORDINATOR, "woke");
        // With what the user had written to it, marked as its answer in its own chat.
        assert!(o.forward_reply("t1", "Penali a pagina 6.", Some("Dove sono le penali?")));
        let line = o.coordinator.messages.last().unwrap().clone();
        assert_eq!((line.kind.as_str(), line.from.as_str(), line.note.as_deref(), line.text.as_str()), ("relay", "t1", Some("reply"), "Penali a pagina 6."));
        let mail = o.take_mail(COORDINATOR, "woke").unwrap();
        assert!(mail.starts_with("[From thread \"Via Roma\" (t1)]\n(Its answer in its own chat"), "{mail}");
        assert!(mail.contains("The user had written to it:\nDove sono le penali?") && mail.ends_with("It answered:\nPenali a pagina 6."), "{mail}");
        // Nothing in the thread's own chat: its answer is there already.
        assert!(o.member("t1").unwrap().messages.iter().all(|m| m.to.is_none()));
        // The coordinator at work, or stopped by the user, is not woken; an empty answer goes nowhere.
        o.coordinator.running = true;
        assert!(!o.forward_reply("t1", "Fatto.", None));
        o.coordinator.running = false;
        o.coordinator.state = "stopped".into();
        assert!(!o.forward_reply("t1", "Fatto.", None));
        assert!(!o.forward_reply("t1", "  ", None));
        assert_eq!(o.coordinator.mail.len(), 2);
        // The coordinator's own answer never goes back to it.
        assert!(!o.forward_reply(COORDINATOR, "x", None));
        // The coordinator is told how to say nothing.
        assert!(note_for(&o, COORDINATOR, false).contains(QUIET));
    }

    fn step(text: &str, status: &str) -> Step {
        Step { step: text.into(), status: status.into(), ..Default::default() }
    }

    #[test]
    fn a_turn_stopped_at_its_last_round_of_tools_goes_on_by_itself_a_few_times() {
        let mut o = orchestra();
        o.start_thread("Test", "prova il gioco").unwrap();
        let capped = chat::ChatReply { capped: Some(25), ..chat::ChatReply::answer("Uso il browser.".into(), None) };
        let plain = chat::ChatReply::answer("Uso il browser di Lumo.".into(), None);
        let m = o.member_mut("t1").unwrap();
        m.mail.clear();
        m.plan = vec![step("a", "completed"), step("b", "in_progress"), step("c", "pending")];
        assert!(goes_on(m, &capped));
        assert!(!goes_on(m, &plain), "it ended its turn itself, plan or not: the coordinator decides");
        m.went_on = GO_ON_MAX;
        assert!(!goes_on(m, &capped), "not forever: it waits for someone to write");
        m.went_on = 0;
        m.done = true;
        assert!(!goes_on(m, &capped), "it said its task is done");
        // Lumo's own message does not count as someone writing to it; any other does.
        assert!(is_go_on(&Mail { from: "lumo".into(), text: GO_ON_ROUNDS.into(), line: String::new() }));
        assert!(!is_go_on(&Mail { from: "lumo".into(), text: RESUMED.into(), line: String::new() }));
        assert!(!is_go_on(&Mail { from: "user".into(), text: GO_ON_ROUNDS.into(), line: String::new() }));
        // The line asking the user to say continue goes when it goes on by itself.
        let text = crate::claude::capped_answer(vec!["Provo Chrome.".into()], Some("Uso il browser di Lumo.".into()), 25);
        assert_eq!(without_capped_note(&text, 25), "Provo Chrome.\n\nUso il browser di Lumo.");
        assert_eq!(without_capped_note("Solo testo.", 25), "Solo testo.");
    }

    #[test]
    fn the_coordinator_hears_when_a_thread_stops_with_its_plan_unfinished() {
        let mut o = orchestra();
        o.start_thread("Test", "prova il gioco").unwrap();
        o.take_mail(COORDINATOR, "woke");
        o.member_mut("t1").unwrap().plan = vec![step("a", "completed"), step("b", "in_progress")];
        o.forward_reply("t1", "Uso il browser di Lumo.", None);
        let mail = o.take_mail(COORDINATOR, "woke").unwrap();
        assert!(mail.contains("its plan at 1 of 2 steps") && mail.contains("message_thread"), "{mail}");
        o.member_mut("t1").unwrap().plan[1].status = "completed".into();
        o.forward_reply("t1", "Fatto.", None);
        assert!(!o.take_mail(COORDINATOR, "woke").unwrap().contains("its plan at"), "finished: nothing to add");
    }

    #[test]
    fn a_threads_own_model_is_its_only_and_the_coordinators_is_the_projects() {
        let mut o = orchestra();
        o.start_thread("A", "x").unwrap();
        o.start_thread("B", "x").unwrap();
        let mine = Pick { provider: "codex".into(), model: "gpt-6".into(), effort: "high".into() };
        o.set_pick("t1", mine.clone()).unwrap();
        assert_eq!(o.member("t1").unwrap().pick, mine);
        assert_eq!(o.member("t2").unwrap().pick, o.thread_pick, "the others keep the project's");
        let started = o.start_thread("C", "x").unwrap();
        assert_eq!(o.member(&started).unwrap().pick, o.thread_pick, "and so do those to come");
        let coord = Pick { provider: "claude-code".into(), model: "opus".into(), effort: String::new() };
        o.set_pick(COORDINATOR, coord.clone()).unwrap();
        assert_eq!(o.summary().coordinator, coord, "the coordinator's is the project's");
        assert!(o.set_pick("t9", coord).is_err());
        // The project's thread model saved again: the thread with its own keeps it.
        let fields = Project { title: "P".into(), coordinator: o.coordinator.pick.clone(), thread: Pick { provider: "ollama".into(), model: "llama".into(), effort: String::new() }, ..Default::default() };
        o.apply(fields).unwrap();
        assert_eq!(o.member("t1").unwrap().pick, mine);
        assert_eq!(o.member("t2").unwrap().pick.model, "llama");
    }

    #[test]
    fn its_environment_holds_the_users_repositories_each_in_a_folder_of_its_own() {
        let mut o = orchestra();
        let mut p = project("P");
        p.repos = vec!["Rccrd12/Lumo".into(), "https://github.com/rccrd12/lumo".into(), "acme/lumo.git".into(), "x".into(), "acme/site".into()];
        o.apply(p.clone()).unwrap();
        assert_eq!(o.repos, ["Rccrd12/Lumo", "acme/lumo", "acme/site"], "once each, by owner/name, anything else left out");
        // In its own folder of Lumo's while it has none; two of the same name by their owner too.
        let dirs = repo_dirs(&o);
        assert!(dirs[0].1.ends_with(Path::new("repos").join("Rccrd12-Lumo")), "{:?}", dirs[0].1);
        assert!(dirs[1].1.ends_with("acme-lumo") && dirs[2].1.ends_with("site"));
        // In its folder once it has one; every member is told where they are.
        p.folder = if cfg!(windows) { "C:\\Progetti\\P".into() } else { "/home/u/P".into() };
        o.apply(p).unwrap();
        assert!(repo_dirs(&o)[2].1.starts_with(&o.folder));
        let words = note_for(&o, "t1", true);
        assert!(words.contains("acme/site (cloned at ") && words.contains("branch of your own"), "{words}");
        assert!(note_for(&o, COORDINATOR, false).contains("tell each which repository"));
        assert!(o.snapshot()["repos"].as_array().is_some_and(|r| r.len() == 3));
    }

    #[test]
    fn queued_user_message_moves_below_finished_answer_when_woken() {
        let mut o = orchestra();
        o.coordinator.running = true;
        // Turn 1 opened a thread and was still writing its answer when the user wrote.
        o.push(COORDINATOR, Message { kind: "note".into(), from: "t1".into(), note: Some("started".into()), text: "T1".into(), ..Default::default() });
        o.deliver("user", COORDINATOR, "How does the rail shrink?").unwrap();
        // Turn 1 finishes and commits its answer after deliver() already queued the user message.
        o.push(COORDINATOR, Message { kind: "assistant".into(), from: COORDINATOR.into(), text: "Started thread T1.".into(), ..Default::default() });
        // Turn 2 wakes and reads the queued user message: it must move to the bottom, after turn 1's answer.
        let read = o.take_mail(COORDINATOR, "woke").unwrap();
        assert_eq!(read, "How does the rail shrink?");
        let kinds: Vec<(&str, &str)> = o.coordinator.messages.iter().map(|m| (m.kind.as_str(), m.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![("note", "T1"), ("assistant", "Started thread T1."), ("user", "How does the rail shrink?")]
        );
        assert_eq!(o.coordinator.messages.last().unwrap().delivered.as_deref(), Some("woke"));
    }

    #[test]
    fn mid_turn_user_message_consolidates_pre_step_streamed_text_above_it() {
        let mut o = orchestra();
        o.coordinator.running = true;
        o.coordinator.live_shown = "Checking the files first...".into();
        o.deliver("user", COORDINATOR, "Also check dark mode").unwrap();
        let read = o.take_mail(COORDINATOR, "mid-turn").unwrap();
        assert_eq!(read, "Also check dark mode");
        let kinds: Vec<(&str, &str)> = o.coordinator.messages.iter().map(|m| (m.kind.as_str(), m.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![("assistant", "Checking the files first..."), ("user", "Also check dark mode")]
        );
        assert_eq!(o.coordinator.messages[1].delivered.as_deref(), Some("mid-turn"));
        assert_eq!(o.coordinator.live_split, "Checking the files first...".len());
    }
}
