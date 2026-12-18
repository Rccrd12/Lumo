// The Claude plan's usage, asked of Claude Code itself: `claude -p /usage`
// is its own /usage panel printed once, a command of its own that runs no
// model turn and spends no token (`"local_command": "usage"`, `num_turns` 0).
// Claude Code answers with its own sign-in: Lumo reads no credential and
// calls no Anthropic address of its own (the way Ask Anthropic did,
// plan_usage.rs, is off while Anthropic's terms don't allow it).
//
// It runs only while the island is open (views/usage.ts, every 1, 3 or 6
// minutes as Energy says, and the Claude card's Refresh), at most once at a
// time, for 20 s at most, never while Lumo is paused. Claude Code keeps no
// session of it (`--no-session-persistence`), starts none of the user's MCP
// servers (`--strict-mcp-config`), and lumo-hook doesn't show it as a session
// (`LUMO_ISLAND_RUN`).
//
// The answer's text, as Claude Code 2.1 prints it for a Pro or Max plan:
//   Current session: 17% used · resets Nov 30, 12:29am (Europe/Rome)
//   Current week (all models): 59% used · resets Dec 2, 9:59pm (Europe/Rome)
// and since 2.1.351, with how far each window has gone:
//   Current session: 42% used · 4h 34m of 5h · resets Dec 17, 6:40pm (Europe/Rome)
//   Current week (all models): 24% used · day 1 of 7 · resets Dec 23, 10pm (Europe/Rome)
// It reaches the webview whole; core/plan.ts claudeUsageOfText reads it.

use std::process::Stdio;
use std::sync::atomic::{self, AtomicBool};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::antigravity_plan::Output;
use crate::claude_code::kill_tree;
use crate::platform;

/// Claude Code asks Anthropic before it answers: 2 s or so, 20 at most.
const TIMEOUT: Duration = Duration::from_secs(20);
/// The answer is a few kilobytes.
const MAX_OUTPUT: u64 = 256 * 1024;
/// More text than this is not /usage's panel.
const MAX_TEXT: usize = 16 * 1024;

/// Whether Lumo asks Claude Code's /usage at all: one switch, should
/// Anthropic say an app may not.
pub const ASK_CLAUDE_USAGE: bool = true;

static BUSY: AtomicBool = AtomicBool::new(false);

struct NotBusy;
impl Drop for NotBusy {
    fn drop(&mut self) {
        BUSY.store(false, atomic::Ordering::Release);
    }
}

/// The fixed command line: nothing in it comes from outside.
fn args() -> [&'static str; 6] {
    ["-p", "/usage", "--output-format", "json", "--no-session-persistence", "--strict-mcp-config"]
}

/// /usage's text, or `None` when Claude Code is not installed, not signed
/// in, slow, already being asked, or Lumo is paused. Blocking: call it off
/// the main thread.
pub fn read() -> Option<String> {
    if !ASK_CLAUDE_USAGE || crate::integrations::PAUSED.load(atomic::Ordering::Relaxed) {
        return None;
    }
    if BUSY.swap(true, atomic::Ordering::AcqRel) {
        return None;
    }
    let _busy = NotBusy;

    let exe = platform::claude_candidates().into_iter().next()?;
    let dir = platform::local_dir().join("usage");
    std::fs::create_dir_all(&dir).ok()?;
    let mut cmd = crate::claude_code::cli_command(&exe);
    cmd.args(args()).current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Not a session to show in the island (lumo-hook).
    cmd.env("LUMO_ISLAND_RUN", "1");
    platform::no_console(&mut cmd);
    let mut child = cmd.spawn().ok()?;

    let out = Output::read(child.stdout.take(), MAX_OUTPUT);
    let err = Output::read(child.stderr.take(), MAX_OUTPUT);
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                kill_tree(&mut child);
                return None;
            }
        }
    }
    drop(err.after_exit());
    usage_text(&out.text_after_exit())
}

/// The panel's text in Claude Code's answer: its result, when it is the
/// /usage command's and not an error. A JSON line among others is found too.
pub fn usage_text(output: &str) -> Option<String> {
    std::iter::once(output.trim())
        .chain(output.lines().map(str::trim))
        .filter(|s| s.starts_with('{'))
        .filter_map(|s| serde_json::from_str::<Value>(s).ok())
        .find_map(|v| {
            let ok = v["type"] == "result" && v["local_command"] == "usage" && v["is_error"] != true;
            let text = v["result"].as_str()?.trim();
            (ok && !text.is_empty() && text.len() <= MAX_TEXT).then(|| text.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_usage_commands_own_answer_is_kept() {
        let answer = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"local_command":"usage","result":"Current session: 17% used · resets Nov 30, 12:29am (Europe/Rome)\nCurrent week (all models): 59% used · resets Dec 2, 9:59pm (Europe/Rome)"}"#;
        let text = usage_text(answer).unwrap();
        assert!(text.starts_with("Current session: 17% used"));
        // Among other lines, still found.
        assert_eq!(usage_text(&format!("{{\"type\":\"system\"}}\n{answer}\n")).as_deref(), Some(text.as_str()));
        // An error, another command, a model's answer: nothing.
        assert!(usage_text(&answer.replace("\"is_error\":false", "\"is_error\":true")).is_none());
        assert!(usage_text(&answer.replace("\"local_command\":\"usage\"", "\"local_command\":\"cost\"")).is_none());
        assert!(usage_text(r#"{"type":"result","is_error":false,"result":"Current session: 1% used"}"#).is_none());
        assert!(usage_text("not json").is_none());
    }
}
