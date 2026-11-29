//! The orchestra's tools (src-tauri/src/orchestra.rs), as an MCP server lists
//! them. One file for both sides, as island_tools.rs: lumo-hook's MCP server
//! offers them to a CLI that is a member of an orchestra (mcp.rs, with
//! `--tools=island`, when `LUMO_CHAT_ID` is a member's chat), and the app
//! reads this very file (`#[path]`) to offer them to its API providers and
//! local models. The coordinator gets its own; a thread its own.
//! Only serde_json here.

use serde_json::{json, Value};

/// Every member's chat id: `orch-<orchestra>-m-<member>`.
pub const PREFIX: &str = "orch-";
pub const MEMBER: &str = "-m-";
pub const COORDINATOR: &str = "coordinator";

pub const START_THREAD: &str = "start_thread";
pub const MESSAGE_THREAD: &str = "message_thread";
pub const READ_THREAD: &str = "read_thread";
pub const LIST_THREADS: &str = "list_threads";
pub const STOP_THREAD: &str = "stop_thread";
pub const RESOLVE_THREAD: &str = "resolve_thread";
pub const REOPEN_THREAD: &str = "reopen_thread";
pub const ASK_USER: &str = "ask_user";
pub const MESSAGE_COORDINATOR: &str = "message_coordinator";
pub const SHARE_FILE: &str = "share_file";
pub const READ_MESSAGES: &str = "read_messages";
pub const WAKE_ME: &str = "wake_me_later";
pub const REMEMBER: &str = "save_memory";
/// Every tool of the orchestra (the plan tool is the chat's own, `update_plan`).
/// None deletes a thread: only the user can, from the island.
pub const NAMES: [&str; 13] = [
    START_THREAD, MESSAGE_THREAD, READ_THREAD, LIST_THREADS, STOP_THREAD, RESOLVE_THREAD, REOPEN_THREAD, ASK_USER, MESSAGE_COORDINATOR, SHARE_FILE, READ_MESSAGES,
    WAKE_ME, REMEMBER,
];
/// The longest a member may sleep before Lumo wakes it (`wake_me_later`), in seconds.
pub const MAX_WAKE_SECONDS: u64 = 24 * 3600;

/// The orchestra and the member of a chat id, when it is a member's.
pub fn parse_chat(chat: &str) -> Option<(&str, &str)> {
    let rest = chat.strip_prefix(PREFIX)?;
    let (id, member) = rest.split_once(MEMBER)?;
    (!id.is_empty() && !member.is_empty()).then_some((id, member))
}

/// One tool: its name, what it does, and the JSON schema of its input.
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
    })
}

fn ask_tool() -> Value {
    tool(
        ASK_USER,
        "Puts a decision in front of the user as a card with 2 to 4 options, one recommended. Use it when a choice would change the user's goal or cannot be undone. The user's choice comes later as a new message: end your turn after calling it unless other work does not depend on the answer.",
        json!({
            "question": { "type": "string", "description": "The question, short." },
            "options": {
                "type": "array", "minItems": 2, "maxItems": 4,
                "items": {
                    "type": "object",
                    "properties": {
                        "label": { "type": "string", "description": "A few words, with no letter or number in front: the card letters the options A, B, C, D itself." },
                        "consequence": { "type": "string", "description": "One sentence: what happens if chosen." },
                    },
                    "required": ["label", "consequence"],
                    "additionalProperties": false,
                },
            },
            "recommended": { "type": "integer", "description": "The index of the option you recommend, from 0." },
        }),
        &["question", "options", "recommended"],
    )
}

fn message_thread_tool() -> Value {
    tool(
        MESSAGE_THREAD,
        "Sends a message to a thread of the orchestra. A thread that is working reads it at its next step; one that is not starts working on it.",
        json!({
            "thread": { "type": "string", "description": "The thread's id (t1, t2…) or its title." },
            "message": { "type": "string" },
        }),
        &["thread", "message"],
    )
}

fn read_messages_tool() -> Value {
    tool(
        READ_MESSAGES,
        "Gives you the messages that came for you since you last read them (from the user, the coordinator, other threads, Lumo). Call it between the steps of a long task, so a change of plan reaches you at once.",
        json!({}),
        &[],
    )
}

fn wake_tool() -> Value {
    tool(
        WAKE_ME,
        "Has Lumo wake you later with a message, so you can end your turn instead of waiting: to look again at something slow (a build, a deploy, a long job), or to go on at a time. Waiting on a pull request, a file or a page: Lumo's listen tool wakes you when it happens instead. A message for you meanwhile wakes you sooner; a new call replaces the one before.",
        json!({
            "seconds": { "type": "integer", "minimum": 60, "maximum": MAX_WAKE_SECONDS, "description": "How long from now: 600 for 10 minutes." },
            "why": { "type": "string", "description": "What to do then, for yourself: it comes back to you in the message." },
        }),
        &["seconds", "why"],
    )
}

fn memory_tool() -> Value {
    tool(
        REMEMBER,
        "Keeps a note in the project's memory, which the coordinator and every thread, now and later, read at the start of each turn: what a new thread would otherwise have to ask the user again (their preferences, decisions taken, how the repository or the folder works). One note per subject: saving a subject replaces its note, an empty text forgets it. Never secrets, never what is only true for this turn.",
        json!({
            "subject": { "type": "string", "description": "A few words: the note's subject, e.g. \"User's preferences\"." },
            "text": { "type": "string", "description": "The whole note for the subject, short; empty to forget it." },
        }),
        &["subject", "text"],
    )
}

/// The coordinator's tools: it plans and hands out the work, nothing else.
pub fn coordinator_tools() -> Vec<Value> {
    vec![
        tool(
            START_THREAD,
            "Starts a thread: a worker with its own chat and model that does one part of the job. It does not see this conversation: give it everything it needs in the task. It reports to you with a message when it is done or blocked.",
            json!({
                "title": { "type": "string", "description": "A short name for the thread, 2 to 4 words." },
                "task": { "type": "string", "description": "The whole task, in the user's language (the user reads it in the thread's chat, and the thread answers in it): goal, context, files, constraints, and what to report." },
            }),
            &["title", "task"],
        ),
        message_thread_tool(),
        tool(
            READ_THREAD,
            "Reads a thread: its state, what it is doing, and its last messages.",
            json!({
                "thread": { "type": "string", "description": "The thread's id (t1, t2…) or its title." },
                "last": { "type": "integer", "description": "How many of its last messages, 6 if left out." },
            }),
            &["thread"],
        ),
        tool(LIST_THREADS, "Lists the threads: their id, title, task, state, what each is doing and the files each is changing.", json!({}), &[]),
        tool(
            STOP_THREAD,
            "Stops a thread's work at once. It keeps its chat and can be given more with message_thread.",
            json!({ "thread": { "type": "string", "description": "The thread's id or title." } }),
            &["thread"],
        ),
        tool(
            RESOLVE_THREAD,
            "Resolves a thread that has nothing left to do: it is put away under Resolved in the user's list, its chat kept, and stopped if it was working. You can't delete a thread: only the user can. Reopen it with reopen_thread; a message to it (message_thread) reopens it too.",
            json!({ "thread": { "type": "string", "description": "The thread's id or title." } }),
            &["thread"],
        ),
        tool(
            REOPEN_THREAD,
            "Reopens a resolved thread: it is back among the open threads. It doesn't start working until it gets a message.",
            json!({ "thread": { "type": "string", "description": "The thread's id or title." } }),
            &["thread"],
        ),
        ask_tool(),
        read_messages_tool(),
        wake_tool(),
        memory_tool(),
    ]
}

/// A thread's tools, besides the chat's own.
pub fn thread_tools() -> Vec<Value> {
    vec![
        tool(
            MESSAGE_COORDINATOR,
            "Sends a message to the coordinator when you need something from it: another thread, a decision about your task, help when you are blocked. Your answers in your chat reach it by themselves. With done true, your task is finished: say what you did and where the results are.",
            json!({
                "message": { "type": "string" },
                "done": { "type": "boolean", "description": "True when your task is finished." },
            }),
            &["message"],
        ),
        message_thread_tool(),
        ask_tool(),
        tool(
            SHARE_FILE,
            "Hands the user and the coordinator a file you made (a report, a plan, a result): it shows as a card they can open. Markdown files open beside the chat. The path: one in the orchestra's shared folder, or a full path.",
            json!({
                "path": { "type": "string", "description": "The file's path." },
                "note": { "type": "string", "description": "Optional: one line on what it is." },
            }),
            &["path"],
        ),
        read_messages_tool(),
        wake_tool(),
        memory_tool(),
    ]
}

/// The coordinator's reading (the app's orchestra_reads.rs): it changes,
/// runs and writes nothing, but it can look at the project's files itself for
/// a quick answer instead of starting a thread for it.
pub const LIST_FILES: &str = "list_files";
pub const READ_FILE: &str = "read_file";
pub const SEARCH_FILES: &str = "search_files";
pub const READ_NAMES: [&str; 3] = [LIST_FILES, READ_FILE, SEARCH_FILES];

/// What the coordinator may read, in each reading tool's words.
const READS_WHAT: &str = "Read-only: the threads' shared folder, the project's folder and repositories, the files the threads shared and the files the user attached in your chat.";

/// The coordinator's reading tools.
pub fn read_tools() -> Vec<Value> {
    let path = |what: &str| json!({ "type": "string", "description": what });
    vec![
        tool(
            LIST_FILES,
            &format!("{READS_WHAT} Without a path, lists those places and what is at the top of each; with one, lists that folder (sizes in bytes; .git, node_modules and build output left out)."),
            json!({ "path": path("A folder: its full path, or a path inside the shared folder. Empty for the places.") }),
            &[],
        ),
        tool(
            READ_FILE,
            &format!("{READS_WHAT} Reads a file: text and code with line numbers (a long one in parts: give the line to start from), a PDF's text, a picture (PNG, JPEG, GIF, WebP) as the picture itself."),
            json!({
                "path": path("The file: its full path, or a path inside the shared folder."),
                "from_line": { "type": "integer", "description": "The first line to read (1 is the first)." },
                "lines": { "type": "integer", "description": "How many lines." },
            }),
            &["path"],
        ),
        tool(
            SEARCH_FILES,
            &format!("{READS_WHAT} Finds the lines of their text files that hold some words (any case)."),
            json!({
                "text": { "type": "string", "description": "The words to find." },
                "path": path("Only in this file or folder. Empty for every place."),
            }),
            &["text"],
        ),
    ]
}

/// The tools of the member whose chat is `chat`; none for another chat.
pub fn tools_for(chat: &str) -> Vec<Value> {
    match parse_chat(chat) {
        Some((_, COORDINATOR)) => coordinator_tools().into_iter().chain(read_tools()).collect(),
        Some(_) => thread_tools(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_gets_its_role_tools_and_another_chat_none() {
        let names = |chat: &str| tools_for(chat).iter().map(|t| t["name"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        let coordinator = names("orch-abc-m-coordinator");
        assert!(coordinator.contains(&START_THREAD.to_string()) && !coordinator.contains(&SHARE_FILE.to_string()));
        // The coordinator resolves and reopens threads, never deletes one; a thread does neither.
        assert!(coordinator.contains(&RESOLVE_THREAD.to_string()) && coordinator.contains(&REOPEN_THREAD.to_string()));
        assert!(!coordinator.iter().chain(&names("orch-abc-m-t2")).any(|n| n.contains("delete") || n.contains("remove")));
        assert!(!names("orch-abc-m-t2").contains(&RESOLVE_THREAD.to_string()));
        let thread = names("orch-abc-m-t2");
        assert!(thread.contains(&MESSAGE_COORDINATOR.to_string()) && !thread.contains(&START_THREAD.to_string()));
        assert!(names("chat-123").is_empty());
        // The coordinator reads the project's files itself; a thread has the chat's own tools for that.
        assert!(READ_NAMES.iter().all(|n| coordinator.contains(&n.to_string()) && !thread.contains(&n.to_string())));
        assert!(!READ_NAMES.iter().any(|n| NAMES.contains(n)));
        for t in read_tools() {
            assert_eq!(t["inputSchema"]["type"], "object");
        }
        assert_eq!(parse_chat("orch-abc-m-t2"), Some(("abc", "t2")));
        // Every tool listed is one of NAMES, and has a schema.
        for t in coordinator_tools().into_iter().chain(thread_tools()) {
            assert!(NAMES.contains(&t["name"].as_str().unwrap()));
            assert_eq!(t["inputSchema"]["type"], "object");
        }
    }
}
