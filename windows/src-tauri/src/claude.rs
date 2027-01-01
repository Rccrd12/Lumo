// Claude API client: multi-turn chat with web search, and files sent as
// document/image/text blocks.
//
// Everything happens here rather than in the island: the API key never leaves
// the credential store, and file bytes never cross the IPC boundary.
//
// LUMO_ANTHROPIC_BASE_URL points the chat at an Anthropic-compatible gateway
// instead (issue #180). Only that variable is read: Claude Code's own
// ANTHROPIC_BASE_URL may name a proxy the user never meant to hand this key to.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Url;
use serde_json::{json, Value};

use tauri::AppHandle;

use crate::chat::{self, Chat, ChatContext, ChatReply, ModelInfo, News};
use crate::chat_usage::{self, ChatUsage};
use crate::i18n::{t, tf};
use crate::{net, secrets};

/// Credential store entry of the Anthropic API key.
pub const KEY: &str = "anthropic-api-key";
const DEFAULT_ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const BASE_URL_VAR: &str = "LUMO_ANTHROPIC_BASE_URL";
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// Server-side fallback: on a policy decline the API retries the same request on
/// a fallback model inside the same call, so the island never shows a dead end.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The room of a supervisor's review (`complete`): a short verdict.
const REVIEW_MAX_TOKENS: u32 = 4096;
/// The room of a chat answer when the model's own ceiling isn't known (a
/// gateway without the model list): the answer streams in, so a long one
/// costs no wait for the whole of it.
const FALLBACK_MAX_TOKENS: u64 = 32_000;
/// Asked again with this room when the model refuses the one it was given.
const SMALL_MAX_TOKENS: u64 = 8_192;
/// The most of one tool result kept in conversation history between turns.
const KEPT_RESULT_CHARS: usize = 12_000;
/// Tool results shorter than this are not pruned on context overflow.
const PRUNE_MIN_CHARS: usize = 400;
/// What replaces an old tool result when pruning mid-turn to avoid context overflow.
const PRUNED_RESULT: &str = "(Earlier tool result pruned to free context space. Re-run the tool if needed.)";
/// The answer streams in: no limit on the whole of it, only on this long with
/// nothing from the API, which sends a `ping` every few seconds while it works.
const SILENCE: Duration = Duration::from_secs(180);
/// How long a request whose connection failed (no answer, or an answer cut
/// off halfway) waits before it is sent again, each time: a Wi-Fi that drops
/// for a few seconds, or a reset on the way, no longer ends a long answer.
const NETWORK_RETRIES: [Duration; 4] = [Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(16)];
/// The text shown while streaming goes out at most this often.
const DELTA_INTERVAL: Duration = Duration::from_millis(1000 / 15);
/// Ceilings on one event line and on a whole streamed answer.
const MAX_EVENT: usize = 8 * 1024 * 1024;
const MAX_STREAM: usize = 64 * 1024 * 1024;
/// Text and code files are inlined; anything larger is skipped.
const MAX_INLINE_TEXT: u64 = 200_000;
/// An image whose base64 fits the API's 5 MB (5 × 1024 × 1024 characters).
const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024 / 4 * 3;
/// A PDF whose base64 leaves room in the API's 32 MB request.
const MAX_PDF_BYTES: u64 = 22 * 1024 * 1024;

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The Messages endpoint: Anthropic's, or the gateway in LUMO_ANTHROPIC_BASE_URL.
/// Read once; the gateway's host (never the key) goes to the log once.
fn endpoint() -> Result<Url, String> {
    static ENDPOINT: OnceLock<Result<Url, String>> = OnceLock::new();
    ENDPOINT
        .get_or_init(|| {
            let raw = std::env::var(BASE_URL_VAR).ok().filter(|v| !v.trim().is_empty());
            let resolved = match raw {
                None => Ok(Url::parse(DEFAULT_ENDPOINT).expect("valid default endpoint")),
                Some(raw) => net::anthropic_endpoint(&raw),
            };
            match &resolved {
                Ok(url) if url.as_str() != DEFAULT_ENDPOINT => crate::log::line(format!(
                    "chat: Claude requests go to {} ({BASE_URL_VAR})",
                    net::host_for_log(url)
                )),
                Err(err) => crate::log::line(format!("chat: {err}")),
                _ => {}
            }
            resolved
        })
        .clone()
}

/// The model list endpoint next to the Messages one.
fn models_endpoint(messages: &Url) -> Url {
    let mut url = messages.clone();
    let path = url.path().trim_end_matches("/messages").to_string();
    url.set_path(&format!("{path}/models"));
    url.set_query(Some("limit=100"));
    url
}

/// The user's content blocks for one turn. The window context rides along with
/// the first message only, like ClaudeService.chat(); a file with the question
/// asked after it was added (chat::turn_context).
fn user_content(first: bool, context: Option<&ChatContext>, query: &str) -> Vec<Value> {
    let mut content: Vec<Value> = Vec::new();
    match chat::turn_context(first, context) {
        Some(ChatContext::File { name, path }) => {
            if let Some(block) = file_block(path) {
                content.push(block);
            }
            content.push(json!({ "type": "text", "text": format!("File: {name}") }));
        }
        Some(ChatContext::Window { app_name, title, url }) => {
            let line = chat::window_line(app_name, title, url.as_deref());
            content.push(json!({ "type": "text", "text": line }));
        }
        None => {}
    }
    // Only a file sent, nothing written: the API refuses an empty text block.
    if !query.trim().is_empty() || content.is_empty() {
        content.push(json!({ "type": "text", "text": query }));
    }
    content
}

/// Screenshots the user shared from the chat's screen button (screen.rs), as
/// image blocks ahead of the question, on whichever turn they were added.
fn image_blocks(images: &[String]) -> Vec<Value> {
    images.iter().filter_map(|path| file_block(path)).collect()
}

/// The gateway in LUMO_ANTHROPIC_BASE_URL refused `cache_control`: no
/// request asks for the cache again until Lumo starts again.
static NO_CACHE: AtomicBool = AtomicBool::new(false);

fn request_body(model: &str, system: &str, history: &[Value], user: &Value, max_tokens: u64) -> Value {
    let mut messages = history.to_vec();
    // A chat saved with a server tool's call cut from its result is answered again.
    if pair_server_calls(&mut messages) {
        crate::log::line("chat: Claude history had a server tool call without its result: left out");
    }
    messages.push(user.clone());
    json!({
        "model": model,
        "max_tokens": max_tokens,
        // The tools and Lumo's instructions are the same in every chat: read
        // from the cache by any chat that asks within its five minutes, a
        // new one too, instead of being written again with each conversation.
        "system": [{ "type": "text", "text": system, "cache_control": { "type": "ephemeral" } }],
        "tools": [{ "type": "web_search_20260209", "name": "web_search", "max_uses": 5 }],
        "fallbacks": "default",
        "messages": messages,
        // Prompt caching: the conversation so far is read from the cache on
        // the next message (and the next round of tools), at a fraction of
        // the price (a tenth, a twentieth on the newest models), instead of
        // being paid for again in full. The API moves this breakpoint to the
        // last block by itself.
        "cache_control": { "type": "ephemeral" },
    })
}

/// `body` without the cache: a gateway that doesn't take it, or a question
/// asked once (nothing to read back from a cache, which costs more to write).
fn without_cache(body: &mut Value) {
    let Some(b) = body.as_object_mut() else { return };
    b.remove("cache_control");
    if let Some(text) = b.get("system").and_then(|s| s.pointer("/0/text")).and_then(Value::as_str).map(str::to_string) {
        b.insert("system".into(), json!(text));
    }
    if let Some(messages) = b.get_mut("messages").and_then(Value::as_array_mut) {
        without_marks(messages);
    }
}

/// Takes the `cache_control` breakpoints off `messages`.
fn without_marks(messages: &mut [Value]) {
    for block in messages.iter_mut().filter_map(|m| m["content"].as_array_mut()).flatten() {
        if let Some(obj) = block.as_object_mut() {
            obj.remove("cache_control");
        }
    }
}

/// Moves the message-level `cache_control` breakpoints, so the next request
/// reads from the cache all that it has in common with this one. The API
/// writes the cache only where a breakpoint is, and from each looks back over
/// 20 blocks at most for what an earlier request wrote. So one goes on:
///   * the last message, which the next round goes on from;
///   * the question being answered, which stays as it is when the rounds after
///     it change (`keep_last_screenshots`, `prune_old_tool_results`);
///   * when the question is the last message, the user's message before it, the
///     last one asked with before its answer, which may be more than 20 blocks.
///
/// With the instructions' that is three at most: the API takes four.
fn refresh_cache_control(body: &mut Value) {
    if !cached(body) {
        return;
    }
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return };
    without_marks(messages);
    let Some(last) = messages.len().checked_sub(1) else { return };
    let has_results = |m: &Value| m["content"].as_array().is_some_and(|b| b.iter().any(|b| b["type"] == "tool_result"));
    let question = messages.iter().rposition(|m| m["role"] == "user" && !has_results(m));
    let before = question.filter(|q| *q == last).and_then(|q| messages[..q].iter().rposition(|m| m["role"] == "user"));
    for at in [Some(last), question, before].into_iter().flatten() {
        if let Some(obj) = messages[at]["content"].as_array_mut().and_then(|b| b.last_mut()).and_then(Value::as_object_mut) {
            obj.insert("cache_control".into(), json!({ "type": "ephemeral" }));
        }
    }
}

/// The request asks for the cache.
fn cached(body: &Value) -> bool {
    body.get("cache_control").is_some() || body.pointer("/system/0/cache_control").is_some()
}

/// A 400 that says the request's `cache_control` is not taken (a gateway's).
fn refuses_cache(body: &Value, error: &str) -> bool {
    cached(body) && error.contains("cache_control")
}

/// The island's tools (island_tools.rs) and the user's that are on and
/// reviewed (tools.rs), as the Messages API takes them, after its web search.
fn with_user_tools(mut body: Value, tools: &[(String, String, Value)]) -> Value {
    if let Some(list) = body["tools"].as_array_mut() {
        for (id, description, schema) in tools.iter().filter(|(id, _, _)| id != "web_search") {
            list.push(json!({ "name": id, "description": description, "input_schema": schema }));
        }
    }
    body
}

/// A tool_result block: the text, with a picture before it when the tool
/// gave one (browser_screenshot, PNG; the coordinator's read_file, any of the four types).
fn tool_result(id: &str, text: String, failed: bool, image: Option<String>) -> Value {
    match image {
        Some(png) if png.len() as u64 <= MAX_IMAGE_BYTES * 4 / 3 => json!({
            "type": "tool_result",
            "tool_use_id": id,
            "content": [
                { "type": "image", "source": { "type": "base64", "media_type": lumo_local::guard::picture_mime(&png), "data": png } },
                { "type": "text", "text": text },
            ],
            "is_error": failed,
        }),
        Some(_) => json!({ "type": "tool_result", "tool_use_id": id, "content": format!("{text}\n\n{TOO_LARGE}"), "is_error": failed }),
        None => json!({ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": failed }),
    }
}

/// What a screenshot too large for the API leaves in its place.
const TOO_LARGE: &str = "(The screenshot is too large to send: use browser_read to see the page as text.)";
/// What an earlier screenshot, left out of the request, leaves in its place.
const EARLIER: &str = "(Its screenshot was left out to keep the request small: take another to see the page now.)";

/// Removes `thinking` and `redacted_thinking` blocks from every assistant
/// message at index `>= from_index`. Keeps all other blocks (`text`,
/// `tool_use`, …); if an assistant message would become empty, puts a short
/// non-empty text block in its place so the API never rejects it.
/// Returns `true` if at least one block was removed.
fn strip_thinking_from(messages: &mut [Value], from_index: usize) -> bool {
    let mut removed = false;
    for msg in messages.iter_mut().skip(from_index).filter(|m| m["role"] == "assistant") {
        let Some(blocks) = msg.get_mut("content").and_then(Value::as_array_mut) else { continue };
        let before = blocks.len();
        blocks.retain(|b| !matches!(b.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking")));
        if blocks.len() < before {
            removed = true;
            if blocks.is_empty() {
                blocks.push(json!({ "type": "text", "text": "..." }));
            }
        }
    }
    removed
}

/// Removes all `thinking` and `redacted_thinking` blocks from `body["messages"]`.
fn strip_thinking_all(body: &mut Value) -> bool {
    body.get_mut("messages")
        .and_then(Value::as_array_mut)
        .is_some_and(|msgs| strip_thinking_from(msgs, 0))
}

/// Whether a 400 error from Anthropic reports an invalid/mismatched `thinking`
/// block signature (prefix changed after the block was created).
fn is_thinking_signature_error(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    (e.contains("signature") && e.contains("thinking"))
        || e.contains("block_binding")
        || e.contains("prefix_mismatch")
        || e.contains("bound to a different conversation")
}

/// The most pictures a request carries, the user's with the tools': past 20,
/// the API takes only smaller ones.
const MAX_PICTURES: usize = 18;
/// The most the tools' pictures weigh in a request (base64), of the API's 32 MB.
const MAX_PICTURES_BYTES: usize = 12 * 1024 * 1024;

/// How many pictures the request carries, the user's and the tools', and what the tools' weigh.
fn pictures_in(body: &Value) -> (usize, usize, usize) {
    let (mut users, mut tools, mut bytes) = (0, 0, 0);
    for block in body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_array()).flatten() {
        users += usize::from(block["type"] == "image");
        for part in block["content"].as_array().into_iter().flatten().filter(|p| block["type"] == "tool_result" && p["type"] == "image") {
            tools += 1;
            bytes += part["source"]["data"].as_str().map_or(0, str::len);
        }
    }
    (users, tools, bytes)
}

/// Keeps the request under the API's limits in a long turn: once it carries
/// more than `MAX_PICTURES` pictures, or they weigh too much, only the
/// newest `KEEP_PICTURES` screenshots stay. They go all at once, never one a
/// round: taking one out changes the conversation where it was, and the API
/// reads all that follows again instead of from its cache.
fn spare_screenshots(body: &mut Value) {
    let keep = lumo_local::guard::KEEP_PICTURES;
    let (users, tools, bytes) = pictures_in(body);
    if tools > MAX_PICTURES.saturating_sub(users).max(keep) || bytes > MAX_PICTURES_BYTES {
        keep_last_screenshots(body, keep);
    }
}

/// Only the newest `keep` screenshots of the tools' answers stay in the
/// request; the older ones are said in words.
/// Any `thinking` / `redacted_thinking` blocks in assistant messages after the
/// first modified message are stripped so Anthropic's signature binding stays valid.
fn keep_last_screenshots(body: &mut Value, keep: usize) {
    let Some(messages) = body["messages"].as_array_mut() else { return };
    let mut kept = 0;
    let mut first_changed: Option<usize> = None;
    for (idx, message) in messages.iter_mut().enumerate().rev() {
        if message["role"] != "user" {
            continue;
        }
        for block in message["content"].as_array_mut().into_iter().flatten().rev().filter(|b| b["type"] == "tool_result") {
            let Some(parts) = block["content"].as_array_mut() else { continue };
            if !parts.iter().any(|p| p["type"] == "image") {
                continue;
            }
            if kept < keep {
                kept += 1;
                continue;
            }
            parts.retain(|p| p["type"] != "image");
            parts.push(json!({ "type": "text", "text": EARLIER }));
            first_changed = Some(first_changed.map_or(idx, |prev| prev.min(idx)));
        }
    }
    if let Some(first) = first_changed {
        strip_thinking_from(messages, first + 1);
    }
}

/// Whether an API error message indicates the request exceeded the context window.
pub(crate) fn is_context_overflow(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("prompt is too long")
        || e.contains("context_length_exceeded")
        || e.contains("context length")
        || e.contains("maximum context")
        || e.contains("too many tokens")
        || e.contains("exceeds the maximum")
        || e.contains("token limit")
        || e.contains("input is too long")
        || e.contains("request too large")
}

/// Replaces large `tool_result` contents in older rounds with a short
/// placeholder, keeping the newest `keep_recent` tool-result messages intact.
/// Returns `true` if any block was pruned.
fn prune_old_tool_results(body: &mut Value, keep_recent: usize) -> bool {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return false };
    let tool_msg_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m["role"] == "user"
                && m["content"].as_array().is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_result"))
        })
        .map(|(i, _)| i)
        .collect();
    let prune_count = tool_msg_indices.len().saturating_sub(keep_recent);
    if prune_count == 0 {
        return false;
    }
    let mut changed = false;
    let mut first_changed: Option<usize> = None;
    for &idx in &tool_msg_indices[..prune_count] {
        let Some(blocks) = messages[idx]["content"].as_array_mut() else { continue };
        for block in blocks.iter_mut().filter(|b| b["type"] == "tool_result") {
            let should_prune = match &block["content"] {
                Value::String(s) => s.chars().count() > PRUNE_MIN_CHARS && s != PRUNED_RESULT,
                Value::Array(parts) => {
                    parts.iter().any(|p| p["type"] == "image")
                        || parts
                            .iter()
                            .filter_map(|p| p["text"].as_str())
                            .map(|t| t.chars().count())
                            .sum::<usize>()
                            > PRUNE_MIN_CHARS
                }
                _ => false,
            };
            if should_prune {
                block["content"] = json!(PRUNED_RESULT);
                changed = true;
                first_changed = Some(first_changed.map_or(idx, |prev| prev.min(idx)));
            }
        }
    }
    if let Some(first) = first_changed {
        strip_thinking_from(messages, first + 1);
    }
    changed
}

/// Extracts the tool rounds appended after `from` in `messages` for cross-turn
/// memory (`Chat::commit_with_rounds`), keeping only complete `(assistant, user)`
/// tool pairs, stripping images, and truncating very large tool outputs.
fn kept_rounds(messages: &[Value], from: usize) -> Vec<Value> {
    let slice = messages.get(from..).unwrap_or_default();
    let mut out = Vec::new();
    let mut i = 0;
    while i < slice.len() {
        if slice[i]["role"] != "assistant" {
            i += 1;
            continue;
        }
        // An answer handed back halfway (pause_turn) goes on in the next
        // assistant message, which may open with the result of a server tool
        // called in the first: one answer, kept whole.
        let end = i + slice[i..].iter().take_while(|m| m["role"] == "assistant").count();
        let Some(u) = slice.get(end) else { break };
        let a = json!({ "role": "assistant", "content": assistant_blocks(&slice[i..end]) });
        let is_tool_use = a["content"].as_array().is_some_and(|b| b.iter().any(|x| x["type"] == "tool_use"));
        let is_tool_res = u["role"] == "user"
            && u["content"].as_array().is_some_and(|b| b.iter().any(|x| x["type"] == "tool_result"));
        if is_tool_use && is_tool_res {
            let mut a = a.clone();
            // Strip thinking/redacted_thinking from saved tool rounds so cross-turn
            // truncation or image stripping never invalidates thinking signatures.
            if let Some(blocks) = a["content"].as_array_mut() {
                blocks.retain(|b| !matches!(b.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking")));
                if blocks.is_empty() {
                    blocks.push(json!({ "type": "text", "text": "..." }));
                }
            }
            out.push(a);
            let mut u = u.clone();
            if let Some(blocks) = u["content"].as_array_mut() {
                for block in blocks.iter_mut().filter(|b| b["type"] == "tool_result") {
                    if let Some(obj) = block.as_object_mut() {
                        obj.remove("cache_control");
                    }
                    match &mut block["content"] {
                        Value::String(s) if s.chars().count() > KEPT_RESULT_CHARS => {
                            let head: String = s.chars().take(KEPT_RESULT_CHARS).collect();
                            *s = format!("{head}\n\n(Lumo: the rest of this result was left out of the conversation. Run the tool again if you need it.)");
                        }
                        Value::Array(parts) => {
                            let text: String = parts
                                .iter()
                                .filter(|p| p["type"] == "text")
                                .filter_map(|p| p["text"].as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            let text = if text.chars().count() > KEPT_RESULT_CHARS {
                                let head: String = text.chars().take(KEPT_RESULT_CHARS).collect();
                                format!("{head}\n\n(Lumo: the rest of this result was left out of the conversation. Run the tool again if you need it.)")
                            } else if text.is_empty() {
                                EARLIER.to_string()
                            } else {
                                text
                            };
                            block["content"] = json!(text);
                        }
                        _ => {}
                    }
                }
            }
            out.push(u);
            i = end + 1;
        } else {
            i = end;
        }
    }
    out
}

/// The blocks of consecutive assistant messages, in order: one answer that
/// paused (pause_turn) and went on.
fn assistant_blocks(messages: &[Value]) -> Vec<Value> {
    messages.iter().flat_map(|m| m["content"].as_array().cloned().unwrap_or_default()).collect()
}

/// The answers that paused (pause_turn) at the end of `messages`, after
/// `from`: the beginning of the last answer, whose rest the final response is.
fn paused_tail(messages: &[Value], from: usize) -> Vec<Value> {
    let slice = messages.get(from..).unwrap_or_default();
    let tail = slice.iter().rev().take_while(|m| m["role"] == "assistant").count();
    assistant_blocks(&slice[slice.len() - tail..])
}

/// The conversation as it was sent, `messages` (a turn that began after
/// `from`), then `answer`: what the next question goes after while the cache
/// lasts (`Chat::keep_sent`). The pieces of an answer that paused are in `answer`.
fn as_sent(mut messages: Vec<Value>, from: usize, answer: Value) -> Vec<Value> {
    while messages.len() > from && messages.last().is_some_and(|m| m["role"] == "assistant") {
        messages.pop();
    }
    without_marks(&mut messages);
    messages.push(json!({ "role": "assistant", "content": answer }));
    messages
}

/// What a request is asked with besides the conversation: with any of it
/// changed the API's cache is of no use, and the reasoning it signed isn't
/// taken back.
fn asked_with(key: &str, model: &str, system: &str, tools: &[(String, String, Value)], effort: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key, model, system, effort).hash(&mut h);
    for (id, description, schema) in tools {
        (id, description, schema.to_string()).hash(&mut h);
    }
    h.finish()
}

/// A server tool's result (web_search_tool_result, code_execution_tool_result…),
/// not the tool_result Lumo sends for its own tools.
fn is_server_result(block: &Value) -> bool {
    block["type"].as_str().is_some_and(|t| t.ends_with("_tool_result") && t != "tool_result")
}

/// Whether `blocks` hold a server tool's call or result.
fn has_server_blocks(blocks: &[Value]) -> bool {
    blocks.iter().any(|b| b["type"] == "server_tool_use" || is_server_result(b))
}

/// `blocks` without thinking, never empty: what a kept answer is stored as.
fn without_thinking(mut blocks: Vec<Value>) -> Vec<Value> {
    blocks.retain(|b| !matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking")));
    if blocks.is_empty() {
        blocks.push(json!({ "type": "text", "text": "..." }));
    }
    blocks
}

/// Takes out of a saved conversation every server tool call left without its
/// result, and every result left without its call (with the calls of Lumo's
/// tools made from inside one, and their results): the API refuses the whole
/// request for one of them ("`code_execution` tool use … without a
/// corresponding `code_execution_tool_result` block"), so a chat saved that
/// way could never be answered again. True when something was taken out.
fn pair_server_calls(messages: &mut [Value]) -> bool {
    let blocks = |messages: &[Value]| -> Vec<Value> { messages.iter().flat_map(|m| m["content"].as_array().cloned().unwrap_or_default()).collect() };
    let all = blocks(messages);
    let ids = |pick: &dyn Fn(&Value) -> Option<String>| -> std::collections::HashSet<String> { all.iter().filter_map(pick).collect() };
    let calls = ids(&|b| (b["type"] == "server_tool_use").then(|| b["id"].as_str().map(str::to_string)).flatten());
    let results = ids(&|b| is_server_result(b).then(|| b["tool_use_id"].as_str().map(str::to_string)).flatten());
    let open: std::collections::HashSet<String> = calls.difference(&results).cloned().collect();
    let lone: std::collections::HashSet<String> = results.difference(&calls).cloned().collect();
    if open.is_empty() && lone.is_empty() {
        return false;
    }
    // Lumo's own tools called from inside a call taken out (programmatic calls).
    let inner = ids(&|b| {
        (b["type"] == "tool_use" && b.pointer("/caller/tool_id").and_then(Value::as_str).is_some_and(|c| open.contains(c)))
            .then(|| b["id"].as_str().map(str::to_string))
            .flatten()
    });
    for message in messages.iter_mut() {
        let Some(content) = message["content"].as_array_mut() else { continue };
        let before = content.len();
        content.retain(|b| {
            let id = |field: &str| b[field].as_str().unwrap_or_default().to_string();
            !((b["type"] == "server_tool_use" && open.contains(&id("id")))
                || (is_server_result(b) && lone.contains(&id("tool_use_id")))
                || (b["type"] == "tool_use" && inner.contains(&id("id")))
                || (b["type"] == "tool_result" && inner.contains(&id("tool_use_id"))))
        });
        if content.is_empty() && before > 0 {
            content.push(json!({ "type": "text", "text": "..." }));
        }
    }
    true
}

/// Read-only tools that can safely execute in parallel within a single round.
pub(crate) fn is_parallel_read_only(name: &str) -> bool {
    matches!(
        name,
        crate::pc_tools::READ
            | crate::pc_tools::GLOB
            | crate::pc_tools::GREP
            | crate::web_search::SEARCH
            | crate::web_search::FETCH
    )
}

/// Polls all futures concurrently in the current task (no spawn, so borrowed
/// references work and dropping this cancels all of them) and returns their
/// outputs in original order.
pub(crate) async fn join_all<T>(futs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + '_>>>) -> Vec<T> {
    let mut futs: Vec<Option<std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + '_>>>> = futs.into_iter().map(Some).collect();
    let mut done: Vec<Option<T>> = (0..futs.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut all_done = true;
        for i in 0..futs.len() {
            if let Some(f) = futs[i].as_mut() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => {
                        done[i] = Some(v);
                        futs[i] = None;
                    }
                    std::task::Poll::Pending => all_done = false,
                }
            }
        }
        if all_done {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    done.into_iter().map(|d| d.expect("every future completed")).collect()
}

/// What the island says while the model writes a call of `name`: its input
/// isn't all there yet, the tool alone says enough.
fn calling(name: &str) -> crate::claude_code::Activity {
    if name == crate::api_agents::RUN {
        crate::claude_code::Activity::new("subtask", "")
    } else {
        tool_activity(name, &Value::Null)
    }
}

/// The island says which tool runs, in place of Thinking….
fn tool_activity(name: &str, input: &Value) -> crate::claude_code::Activity {
    if crate::web_search::NAMES.contains(&name) {
        crate::web_search::activity(name)
    } else if crate::github_tools::NAMES.contains(&name) {
        crate::github_tools::activity(name, input)
    } else if crate::browser::NAMES.contains(&name) {
        crate::browser::activity(input)
    } else if crate::orchestra_reads::NAMES.contains(&name) {
        crate::orchestra_reads::activity(name, input)
    } else if crate::pc_tools::NAMES.contains(&name) {
        crate::pc_tools::activity(name, input)
    } else {
        crate::claude_code::Activity::new("tool", crate::claude_code::pretty_tool(name))
    }
}

/// The tool calls of an answer that stopped for them, as the next user turn's
/// tool_result blocks: consecutive read-only calls run in parallel, while
/// side-effect calls run sequentially in order.
async fn run_user_tools(
    app: &AppHandle,
    chat: &Chat,
    blocks: &[Value],
    offered: &[(String, String, Value)],
    asking: crate::tools::Asking,
    sandbox_high: bool,
    launch: &Launch,
) -> Vec<Value> {
    let calls: Vec<&Value> = blocks.iter().filter(|b| b["type"] == "tool_use").collect();
    let mut results = Vec::with_capacity(calls.len());
    let mut i = 0;
    while i < calls.len() {
        // Batch consecutive read-only offered calls and run them in parallel.
        let mut end = i;
        while end < calls.len() {
            let name = calls[end]["name"].as_str().unwrap_or_default();
            if name != "web_search" && crate::tools::offered_in(offered, name) && is_parallel_read_only(name) {
                end += 1;
            } else {
                break;
            }
        }
        if end > i + 1 {
            let batch = &calls[i..end];
            if let Some(first) = batch.first() {
                chat.events().activity(app, tool_activity(first["name"].as_str().unwrap_or_default(), &first["input"]));
            }
            let futs = batch
                .iter()
                .map(|b| {
                    let id = b["id"].as_str().unwrap_or_default().to_string();
                    let name = b["name"].as_str().unwrap_or_default().to_string();
                    let input = b["input"].clone();
                    Box::pin(async move {
                        let (text, failed, image) = crate::tools::call_for_chat(app, chat.id(), crate::chat::ANTHROPIC, None, &name, input, asking, sandbox_high).await;
                        tool_result(&id, text, failed, image)
                    }) as std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + '_>>
                })
                .collect();
            results.extend(join_all(futs).await);
            i = end;
            continue;
        }
        let b = calls[i];
        i += 1;
        let id = b["id"].as_str().unwrap_or_default();
        let name = b["name"].as_str().unwrap_or_default();
        // Only a tool offered in this turn runs (its web search is the API's own).
        if name == "web_search" || !crate::tools::offered_in(offered, name) {
            results.push(json!({ "type": "tool_result", "tool_use_id": id, "content": crate::tools::not_offered(name), "is_error": true }));
            continue;
        }
        // Agents of its own (api_agents.rs): they run here, and their reports are the result.
        if name == crate::api_agents::RUN {
            chat.events().activity(app, crate::claude_code::Activity::new("subtask", ""));
            let turn: crate::api_agents::Turn = Box::new(move |task, sink| Box::pin(agent_turn(app, chat.id(), launch, task, sink)));
            let run = Box::pin(crate::api_agents::run(app, chat.id(), chat::ANTHROPIC, &b["input"], crate::api_agents::MAX_AGENTS, &launch.budget, turn));
            let (text, failed) = crate::chat_agents::alive_while(app, chat.id(), run).await;
            let text = if crate::orchestra::is_member_chat(chat.id()) {
                crate::orchestra::with_mail(app, chat.id(), text)
            } else {
                crate::chat::with_mid_turn_mail(app, chat.id(), text)
            };
            results.push(json!({ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": failed }));
            continue;
        }
        chat.events().activity(app, tool_activity(name, &b["input"]));
        let (text, failed, image) = crate::tools::call_for_chat(app, chat.id(), crate::chat::ANTHROPIC, None, name, b["input"].clone(), asking, sandbox_high).await;
        results.push(tool_result(id, text, failed, image));
    }
    results
}

/// The API searched the web by itself in this answer: chat `chat_id` has read pages (outside.rs).
fn note_searched(chat_id: &str, blocks: &[Value]) {
    for found in blocks.iter().filter(|b| b["type"].as_str().is_some_and(|t| t.starts_with("web_") && t.ends_with("_tool_result"))) {
        crate::outside::note_read(chat_id, &found["content"].to_string());
    }
}

/// What an agent of the chat runs with (api_agents.rs): the chat's model, key and tools.
struct Launch {
    endpoint: Url,
    key: String,
    model: String,
    max_tokens: u64,
    context: u64,
    effort: Option<String>,
    tools: Vec<(String, String, Value)>,
    asking: crate::tools::Asking,
    sandbox_high: bool,
    /// Tracks how many agents this answer has started (unlimited).
    budget: crate::api_agents::Budget,
}

/// One agent's whole turn: its task alone, the chat's tools (no more
/// agents), unlimited rounds of tools, and its last word as the report.
async fn agent_turn(app: &AppHandle, chat_id: &str, l: &Launch, task: crate::api_agents::Task, sink: crate::api_agents::Sink) -> Result<String, String> {
    let user = json!({ "role": "user", "content": task.task });
    let mut body = with_user_tools(request_body(&l.model, crate::api_agents::SYSTEM, &[], &user, l.max_tokens), &l.tools);
    // A gateway that refused the cache (the chat found out, or another agent): asked without it.
    if NO_CACHE.load(Ordering::Relaxed) {
        without_cache(&mut body);
    }
    if let Some(effort) = &l.effort {
        body["output_config"] = json!({ "effort": effort });
    }
    let mut said: Vec<String> = Vec::new();
    let (mut smaller, mut retried, mut limited) = (false, false, 0);
    loop {
        refresh_cache_control(&mut body);
        let response = match stream_call(&l.endpoint, &l.key, &body, &mut None, |_| sink.chunk(), || sink.chunk()).await {
            Ok(response) => response,
            Err(Failed::Status(400, e)) if !smaller && e.contains("max_tokens") => {
                smaller = true;
                body["max_tokens"] = json!(SMALL_MAX_TOKENS);
                continue;
            }
            Err(Failed::Status(400, e)) if body.get("output_config").is_some() && e.contains("effort") => {
                body.as_object_mut().map(|b| b.remove("output_config"));
                continue;
            }
            // A gateway (LUMO_ANTHROPIC_BASE_URL) that doesn't take the cache, as in `send`.
            Err(Failed::Status(400, e)) if refuses_cache(&body, &e) => {
                NO_CACHE.store(true, Ordering::Relaxed);
                crate::log::line("agents: the Claude endpoint refused cache_control: asked without the cache");
                without_cache(&mut body);
                continue;
            }
            Err(Failed::Status(400 | 413, e)) if is_context_overflow(&e) && (prune_old_tool_results(&mut body, 2) || prune_old_tool_results(&mut body, 1) || prune_old_tool_results(&mut body, 0)) => {
                crate::log::line("agents: Claude context overflow mid-turn: pruned old tool results and retrying");
                continue;
            }
            Err(Failed::Status(400, e)) if is_thinking_signature_error(&e) && strip_thinking_all(&mut body) => {
                crate::log::line("agents: Claude refused thinking signature: stripped thinking blocks and retrying");
                continue;
            }
            // Agents at once may meet the rate limit: each waits it out a few times.
            Err(Failed::Status(429, _)) if limited < AGENT_BACKOFF.len() => {
                sink.rate_limited(true);
                tokio::time::sleep(AGENT_BACKOFF[limited]).await;
                limited += 1;
                sink.rate_limited(false);
                continue;
            }
            Err(Failed::Status(500 | 502 | 503 | 504 | 529, _)) if !retried => {
                retried = true;
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        if let Some(n) = chat_usage::context_tokens(&response["usage"]) {
            sink.tokens(n);
            if l.context > 0 && n >= l.context * 85 / 100 {
                prune_old_tool_results(&mut body, 2);
            }
        }
        let stop = response["stop_reason"].as_str().unwrap_or_default();
        let blocks = response["content"].as_array().cloned().unwrap_or_default();
        let for_tools = stop == "tool_use" && !l.tools.is_empty();
        if !(for_tools || stop == "pause_turn") {
            said.extend(response_text(&blocks));
            let report = said.join("\n\n");
            return if report.trim().is_empty() { Err(t("No response text.")) } else { Ok(report) };
        }
        said.extend(response_text(&blocks));
        let calls: Vec<&Value> = blocks.iter().filter(|b| for_tools && b["type"] == "tool_use").collect();
        let mut results = Vec::with_capacity(calls.len());
        let mut i = 0;
        while i < calls.len() {
            let mut end = i;
            while end < calls.len() {
                let name = calls[end]["name"].as_str().unwrap_or_default();
                if name != "web_search" && crate::tools::offered_in(&l.tools, name) && is_parallel_read_only(name) {
                    end += 1;
                } else {
                    break;
                }
            }
            if end > i + 1 {
                let batch = &calls[i..end];
                if let Some(first) = batch.first() {
                    sink.step(tool_activity(first["name"].as_str().unwrap_or_default(), &first["input"]));
                }
                let futs = batch
                    .iter()
                    .map(|b| {
                        let id = b["id"].as_str().unwrap_or_default().to_string();
                        let name = b["name"].as_str().unwrap_or_default().to_string();
                        let input = b["input"].clone();
                        let sink_ref = sink.clone();
                        Box::pin(async move {
                            let call = crate::tools::call_for_chat(app, chat_id, crate::chat::ANTHROPIC, Some(sink_ref.id()), &name, input, l.asking, l.sandbox_high);
                            let (text, failed, image) = sink_ref.alive_while(Box::pin(call)).await;
                            tool_result(&id, text, failed, image)
                        }) as std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + '_>>
                    })
                    .collect();
                results.extend(join_all(futs).await);
                i = end;
                continue;
            }
            let b = calls[i];
            i += 1;
            let id = b["id"].as_str().unwrap_or_default();
            let name = b["name"].as_str().unwrap_or_default();
            if name == "web_search" || !crate::tools::offered_in(&l.tools, name) {
                results.push(json!({ "type": "tool_result", "tool_use_id": id, "content": crate::tools::not_offered(name), "is_error": true }));
                continue;
            }
            sink.step(tool_activity(name, &b["input"]));
            let call = crate::tools::call_for_chat(app, chat_id, crate::chat::ANTHROPIC, Some(sink.id()), name, b["input"].clone(), l.asking, l.sandbox_high);
            let (text, failed, image) = sink.alive_while(Box::pin(call)).await;
            results.push(tool_result(id, text, failed, image));
        }
        if let Some(messages) = body["messages"].as_array_mut() {
            messages.push(json!({ "role": "assistant", "content": blocks }));
            if !results.is_empty() {
                messages.push(json!({ "role": "user", "content": results }));
            }
        }
        spare_screenshots(&mut body);
    }
}

/// How long an agent waits each time it meets the rate limit, before it fails.
const AGENT_BACKOFF: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];

/// The assistant's full text from a Messages API content array. Web search
/// answers interleave text with tool blocks, and citations split a sentence
/// across adjacent text blocks: every text block is kept, joined as is, and
/// only the whole trimmed.
pub fn response_text(content: &[Value]) -> Option<String> {
    let text: String = content
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The content blocks to keep in the history and the text to show, or why there are none.
fn interpret(response: &Value) -> Result<(Vec<Value>, String), String> {
    // A policy decline comes back as HTTP 200 with stop_reason "refusal".
    if response.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        let why = response
            .pointer("/stop_details/explanation")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| t("Claude declined this one."));
        return Err(why);
    }
    let blocks = response
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| t("Unexpected API response."))?;
    let cut = response.get("stop_reason").and_then(Value::as_str) == Some("max_tokens");
    let text = response_text(&blocks).ok_or_else(|| {
        if cut {
            t("The model used all its room reasoning and wrote no answer: ask again, or turn reasoning down.")
        } else {
            t("No response text.")
        }
    })?;
    Ok((blocks, text))
}

/// A tool call the content leaves without its result: a `tool_use` (or a
/// server tool's) cut off by the length limit. Kept in the history, every
/// later request of the chat would be refused by the API.
fn calls_left_open(blocks: &[Value]) -> bool {
    let answered: std::collections::HashSet<&str> = blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str).is_some_and(|t| t.ends_with("tool_result")))
        .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str))
        .collect();
    blocks.iter().any(|b| {
        matches!(b.get("type").and_then(Value::as_str), Some("tool_use" | "server_tool_use"))
            && !b.get("id").and_then(Value::as_str).is_some_and(|id| answered.contains(id))
    })
}

/// The answer under the line that says it was cut at the length limit.
fn with_cut_note(text: String, response: &Value) -> String {
    if response.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        format!("{text}\n\n_{}_", t("The answer was cut off at the length limit: ask to continue."))
    } else {
        text
    }
}

/// One chat turn. Returns the assistant's text, or a message the island shows
/// in the note view. `usage` gets the rate limits the answer came back with
/// (chat_usage.rs), a refused one included, and how full the context is.
/// `effort`: the reasoning effort picked ("" the model's own); `mode` and
/// `sandbox`: the chat's permissions, as with a local model (tools.rs Asking).
#[allow(clippy::too_many_arguments)]
pub async fn send(
    app: &AppHandle,
    chat: &Chat,
    model: &str,
    effort: &str,
    mode: &str,
    sandbox: &str,
    computer: bool,
    query: String,
    context: Option<ChatContext>,
    images: &[String],
    usage: &mut Option<ChatUsage>,
) -> Result<ChatReply, String> {
    let key = secrets::get(KEY).ok_or_else(|| t("API key missing. Open settings."))?;
    let endpoint = endpoint()?;

    let mut turn = chat.begin(chat::ANTHROPIC);
    // Lumo's email tools, usable only while this turn runs.
    let mail = crate::mail::ai_tools(app);
    let _mail = (!mail.is_empty()).then(crate::mail::agent_turn);
    let mode = crate::tools::chat_mode(mode);
    let asking = crate::tools::Asking::for_api(mode);
    crate::tools::turn_begins(chat.id(), mode);
    let sandbox_high = sandbox != "low";
    let use_computer = computer && mode != "plan" && cfg!(windows);
    let grid = crate::computer::uses_grid(chat::ANTHROPIC, model);
    let browser = tauri::async_runtime::spawn_blocking(crate::browser::enabled).await.unwrap_or(false);
    let mut all = tauri::async_runtime::spawn_blocking(move || crate::tools::chat_tools(mail, false, false, browser)).await.unwrap_or_default();
    // web_fetch for Anthropic in addition to its native web_search tool.
    all.extend(crate::web_search::api_tools().into_iter().filter(|(id, _, _)| id == crate::web_search::FETCH));
    // The user's files and commands on this PC, as a CLI has them; this model judges its own commands (pc_tools.rs).
    all.extend(crate::pc_tools::api_tools());
    if use_computer {
        all.extend(crate::computer::api_tools());
    }
    crate::pc_tools::turn_model(chat.id(), chat::ANTHROPIC, model);
    crate::outside::turn(chat.id(), turn.first, &query, matches!(context, Some(ChatContext::File { .. })) || !images.is_empty());
    let mut tools = crate::tools::tools_for_mode(all, mode);
    let plan = if mode == "plan" { crate::tools::PLAN_ONLY_NOTE } else { "" };
    let known = model_facts(&endpoint, &key, model).await;
    // Agents of its own, with the chat's tools but none that start more (api_agents.rs).
    let launch = Launch {
        endpoint: endpoint.clone(),
        key: key.clone(),
        model: model.to_string(),
        max_tokens: known.max_tokens,
        context: known.context,
        effort: known.efforts.iter().any(|e| e == effort).then(|| effort.to_string()),
        tools: crate::api_agents::sub_tools(&tools),
        asking,
        sandbox_high,
        budget: Default::default(),
    };
    tools.push(crate::api_agents::tool());
    // A member of an orchestra: its role's tools and words (orchestra.rs).
    crate::orchestra::shape_tools(chat.id(), &mut tools);
    // The work on the screen handed to the models picked for it (computer_handoff.rs).
    let hands = if use_computer { crate::computer_handoff::hands_now(app, chat.id(), chat::ANTHROPIC) } else { crate::computer_handoff::Hands::Own };
    if use_computer {
        crate::computer_handoff::shape_tools(chat.id(), hands, &mut tools);
    }
    let browsing = if browser && mode != "plan" { crate::browser::note() } else { String::new() };
    let system = format!(
        "{}{}{browsing}{plan}{}{}",
        chat::system_prompt_in(chat, true, true),
        chat::api_tools_note(mail),
        crate::api_agents::NOTE,
        crate::orchestra::note(chat.id(), true)
    );
    let system = if use_computer { format!("{}{}", crate::computer::with_note(&system, grid, true), crate::computer_handoff::note(chat.id(), hands)) } else { system };
    let computer_turn = use_computer.then(|| crate::computer::OtherTurn::begin(app, chat::ANTHROPIC, chat.id(), "anthropic", mode, grid));
    // The effort picked, when the model takes it (its list says which; one
    // that refuses it after all is asked again at its own). One picked for
    // another provider (Claude Code's) that this model doesn't take: its own.
    let effort = known.efforts.iter().any(|e| e == effort).then_some(effort);
    // While the cache lasts the question goes after the very messages it
    // holds; later, after what the chat keeps of them, which is shorter.
    let with = asked_with(&key, model, &system, &tools, effort.unwrap_or_default());
    let again = if NO_CACHE.load(Ordering::Relaxed) { None } else { chat.sent_again(with) };
    let sent_as_it_was = again.is_some();
    if let Some(messages) = again {
        turn.history = messages;
    }
    let mut content = image_blocks(images);
    content.extend(chat::cwd_note(chat.id(), &turn.history).map(|note| json!({ "type": "text", "text": note })));
    content.extend(user_content(turn.first, context.as_ref(), &query));
    let user = json!({ "role": "user", "content": content });
    let mut body = with_user_tools(request_body(model, &system, &turn.history, &user, known.max_tokens), &tools);
    // The screenshots kept as they were sent, with the pictures of this question.
    spare_screenshots(&mut body);
    if NO_CACHE.load(Ordering::Relaxed) {
        without_cache(&mut body);
    }
    if let Some(effort) = effort {
        body["output_config"] = json!({ "effort": effort });
    }

    // Streamed: the text shows as it is written, and Stop keeps what showed.
    let shown = Mutex::new(String::new());
    let events = chat.events();
    let mut said: Vec<String> = Vec::new();
    let rounds_from = turn.history.len() + 1;
    let body_cell = Mutex::new(body);
    // When the last request left: the cache lasts from there.
    let asked_at = Mutex::new(Instant::now());
    let answer = async {
        let mut smaller = false;
        let mut retried = false;
        loop {
            let req = {
                let mut b = body_cell.lock().unwrap_or_else(|p| p.into_inner());
                refresh_cache_control(&mut b);
                b.clone()
            };
            *asked_at.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
            // Each request is news (the first, a retry, the round after the tools).
            events.signal(app);
            let before = said.join("\n\n");
            let show = |news: News<'_>| {
                let text = match news {
                    News::Text(text) => text.trim_start(),
                    News::Doing(activity) => return events.activity(app, activity),
                };
                let all = if before.is_empty() { text.to_string() } else if text.is_empty() { before.clone() } else { format!("{before}\n\n{text}") };
                let mut had = shown.lock().unwrap_or_else(|p| p.into_inner());
                // The same text again is no news: it would take away what the answer is doing.
                if !all.is_empty() && *had != all {
                    events.delta(app, &all);
                }
                *had = all;
            };
            let response = match crate::act_stream::reading(chat.id(), stream_call(&endpoint, &key, &req, usage, show, || events.signal(app))).await {
                Ok(response) => response,
                // A model with a smaller ceiling than its list said (or a gateway's).
                Err(Failed::Status(400, e)) if !smaller && e.contains("max_tokens") => {
                    smaller = true;
                    body_cell.lock().unwrap_or_else(|p| p.into_inner())["max_tokens"] = json!(SMALL_MAX_TOKENS);
                    continue;
                }
                // A model that takes no effort, or not this one: at its own.
                Err(Failed::Status(400, e)) if req.get("output_config").is_some() && e.contains("effort") => {
                    body_cell.lock().unwrap_or_else(|p| p.into_inner()).as_object_mut().map(|b| b.remove("output_config"));
                    continue;
                }
                // A gateway (LUMO_ANTHROPIC_BASE_URL) that doesn't take the cache: without it, from now on.
                Err(Failed::Status(400, e)) if refuses_cache(&req, &e) => {
                    NO_CACHE.store(true, Ordering::Relaxed);
                    crate::log::line("chat: the Claude endpoint refused cache_control: asked without the cache");
                    without_cache(&mut body_cell.lock().unwrap_or_else(|p| p.into_inner()));
                    continue;
                }
                // Mid-turn context overflow: prune older tool results and continue automatically.
                Err(Failed::Status(400 | 413, e)) if is_context_overflow(&e) => {
                    let pruned = {
                        let mut b = body_cell.lock().unwrap_or_else(|p| p.into_inner());
                        prune_old_tool_results(&mut b, 2) || prune_old_tool_results(&mut b, 1) || prune_old_tool_results(&mut b, 0)
                    };
                    if pruned {
                        crate::log::line("chat: Claude context overflow mid-turn: pruned old tool results and retrying");
                        continue;
                    }
                    return Err(Failed::Status(400, e).to_string());
                }
                // Invalid thinking signature (prefix changed): strip thinking blocks and retry once.
                Err(Failed::Status(400, e)) if is_thinking_signature_error(&e) => {
                    let stripped = strip_thinking_all(&mut body_cell.lock().unwrap_or_else(|p| p.into_inner()));
                    if stripped {
                        crate::log::line("chat: Claude refused thinking signature: stripped thinking blocks and retrying");
                        continue;
                    }
                    return Err(Failed::Status(400, e).to_string());
                }
                // The API failed on its side, or is overloaded (529): asked once more, a moment later.
                Err(Failed::Status(500 | 502 | 503 | 504 | 529, _)) if !retried => {
                    retried = true;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            // How full the context is: this request and its answer, the last round's.
            if let Some(n) = chat_usage::context_tokens(&response["usage"]) {
                chat_usage::with_context(usage, chat::ANTHROPIC, chat.id(), n, known.context);
                if known.context > 0 && n >= known.context * 85 / 100 {
                    let mut b = body_cell.lock().unwrap_or_else(|p| p.into_inner());
                    if prune_old_tool_results(&mut b, 2) {
                        crate::log::line("chat: Claude context above 85% mid-turn: pruned older tool results");
                    }
                }
            }
            let stop = response["stop_reason"].as_str().unwrap_or_default();
            let stopped_for_tools = stop == "tool_use" && !tools.is_empty();
            // A long web search hands the turn back halfway: sent again as it is, it goes on.
            let paused = stop == "pause_turn";
            if !(stopped_for_tools || paused) {
                return Ok::<_, String>(response);
            }
            let blocks = response["content"].as_array().cloned().unwrap_or_default();
            note_searched(chat.id(), &blocks);
            if let Some(text) = response_text(&blocks) {
                said.push(text);
            }
            let results = if stopped_for_tools { Box::pin(run_user_tools(app, chat, &blocks, &tools, asking, sandbox_high, &launch)).await } else { Vec::new() };
            {
                let mut b = body_cell.lock().unwrap_or_else(|p| p.into_inner());
                // The code a web search ran goes on in the same container.
                if let Some(id) = response.pointer("/container/id").and_then(Value::as_str) {
                    b["container"] = json!(id);
                }
                if let Some(messages) = b["messages"].as_array_mut() {
                    messages.push(json!({ "role": "assistant", "content": blocks }));
                    if !results.is_empty() {
                        messages.push(json!({ "role": "user", "content": results }));
                    }
                }
                spare_screenshots(&mut b);
            }
        }
    };
    let plain = chat::plain_question(turn.first, context.as_ref(), &query);
    // The turn just kept, as it was sent too, for a question asked before the cache is over.
    let keep_sent = |messages: Vec<Value>, answer: Value| {
        if NO_CACHE.load(Ordering::Relaxed) {
            return;
        }
        let at = *asked_at.lock().unwrap_or_else(|p| p.into_inner());
        chat.keep_sent(&turn, with, at, as_sent(messages, rounds_from, answer));
        // Held no longer than it is of use: it may be many screenshots.
        let (app, id) = (app.clone(), chat.id().to_string());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(chat::SENT_LASTS).await;
            if let Some(chat) = tauri::Manager::try_state::<chat::Chats>(&app).and_then(|c| c.find(&id)) {
                chat.forget_sent();
            }
        });
    };
    let Some(response) = chat.unless_stopped(answer).await else {
        // Stopped: what showed stays, in the chat and in the conversation.
        let computer = computer_turn.and_then(|t| t.finish(true));
        let shown = shown.into_inner().unwrap_or_else(|p| p.into_inner()).trim().to_string();
        let messages = body_cell.into_inner().unwrap_or_else(|p| p.into_inner())["messages"].as_array().cloned().unwrap_or_default();
        let kept = kept_rounds(&messages, rounds_from);
        if !shown.is_empty() || !kept.is_empty() {
            let text = if shown.is_empty() { "(Stopped.)".to_string() } else { shown.clone() };
            chat.commit_with_rounds(&turn, user, kept, json!({ "role": "assistant", "content": text }), &plain, &shown);
            keep_sent(messages, json!(text));
        }
        return Ok(ChatReply { computer, ..ChatReply::stopped(shown, None) });
    };
    let computer = computer_turn.and_then(|t| t.finish(false));
    let response = response?;
    let (blocks, text) = match interpret(&response) {
        // An empty last word after the tools: what was said before them stays.
        Err(_) if !said.is_empty() && response["stop_reason"] != "refusal" => (Vec::new(), String::new()),
        other => other?,
    };
    let said_now = text.clone();
    let text = with_cut_note(text, &response);
    let messages = body_cell.into_inner().unwrap_or_else(|p| p.into_inner())["messages"].as_array().cloned().unwrap_or_default();
    let kept = kept_rounds(&messages, rounds_from);
    // The whole last answer: what it wrote before pausing, then the rest. A
    // server tool's result may come in a later response than its call (after
    // a pause, or after Lumo's tools ran): kept as the API gave it, never
    // only its text, or the call would be left without it.
    let mut whole = paused_tail(&messages, rounds_from);
    whole.extend(blocks.iter().cloned());

    // Store the whole content — tool_use / tool_result blocks included — so the
    // next turn has the right context. When tools ran, their rounds stay with
    // the conversation via commit_with_rounds.
    if said.is_empty() && kept.is_empty() {
        // An answer cut while it was still writing a tool call keeps only its
        // text: the call never ran, and left open it would break the chat.
        let content = if calls_left_open(&whole) { json!(said_now) } else { json!(whole) };
        // Reasoning signed after messages the chat keeps shorter doesn't go with those.
        let stored = match &content {
            Value::Array(blocks) if sent_as_it_was => json!(without_thinking(blocks.clone())),
            _ => content.clone(),
        };
        chat.commit(&turn, user, json!({ "role": "assistant", "content": stored }), &plain, &text);
        keep_sent(messages, content);
        return Ok(ChatReply { computer, ..ChatReply::answer(text, None) });
    }
    said.push(text);
    let text = said.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
    let answered = !calls_left_open(&whole) && response_text(&whole).is_some();
    let sent_answer = answered.then(|| json!(whole.clone()));
    let final_msg = if has_server_blocks(&whole) && !calls_left_open(&whole) {
        json!(without_thinking(whole))
    } else if said_now.trim().is_empty() {
        json!(text.clone())
    } else {
        json!(said_now)
    };
    chat.commit_with_rounds(&turn, user, kept, json!({ "role": "assistant", "content": final_msg }), &plain, &text);
    keep_sent(messages, sent_answer.unwrap_or(final_msg));
    Ok(ChatReply { computer, ..ChatReply::answer(text, None) })
}

/// The answer of a turn whose tools ran for all of MAX_TOOL_ROUNDS: what
/// was said along the way and in the last answer, then why it ends there.
#[cfg(test)]
pub(crate) fn capped_answer(mut said: Vec<String>, last: Option<String>, rounds: usize) -> String {
    said.extend(last.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()));
    said.push(capped_note(rounds));
    said.join("\n\n")
}

/// The line under such an answer: why it ends there.
pub(crate) fn capped_note(rounds: usize) -> String {
    format!("_{}_", tf("Lumo stopped the tools after {count} rounds: ask to continue.", &[("count", &rounds.to_string())]))
}

/// /compact: the conversation summed up, streamed with the model's whole room
/// (a reasoning model thinks first, and a long chat's summary is long). No
/// tools. A summary cut at the length limit is an error, not a summary.
pub async fn summarize(model: &str, system: &str, prompt: &str) -> Result<String, String> {
    let key = secrets::get(KEY).ok_or_else(|| t("API key missing. Open settings."))?;
    let endpoint = endpoint()?;
    let known = model_facts(&endpoint, &key, model).await;
    let user = json!({ "role": "user", "content": prompt });
    let mut body = request_body(model, system, &[], &user, known.max_tokens);
    // Asked once: nothing to read back from a cache, which costs more to write.
    without_cache(&mut body);
    body.as_object_mut().map(|b| b.remove("tools"));
    let mut smaller = false;
    let mut retried = false;
    let response = loop {
        match stream_call(&endpoint, &key, &body, &mut None, |_| {}, || {}).await {
            Ok(response) => break response,
            Err(Failed::Status(400, e)) if !smaller && e.contains("max_tokens") => {
                smaller = true;
                body["max_tokens"] = json!(SMALL_MAX_TOKENS);
            }
            Err(Failed::Status(500 | 502 | 503 | 504 | 529, _)) if !retried => {
                retried = true;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let (_, text) = interpret(&response)?;
    if response["stop_reason"] == "max_tokens" {
        return Err(t("The summary was cut off at the length limit. Try again."));
    }
    Ok(text)
}

/// One question with no conversation and no tools: the supervisor's review
/// of a tool (tool_review.rs).
pub async fn complete(model: &str, system: &str, prompt: &str) -> Result<String, String> {
    let key = secrets::get(KEY).ok_or_else(|| t("API key missing. Open settings."))?;
    let endpoint = endpoint()?;
    let body = json!({
        "model": model,
        "max_tokens": REVIEW_MAX_TOKENS,
        "system": system,
        "messages": [{ "role": "user", "content": prompt }],
    });
    let response = call(&endpoint, &key, &body, &mut None).await?;
    Ok(interpret(&response)?.1)
}

/// One question about a picture (`jpeg`, base64), with no conversation and
/// no tools: a quick look at the screen (computer_handoff.rs `check`).
pub async fn look(model: &str, system: &str, question: &str, jpeg: &str) -> Result<String, String> {
    let key = secrets::get(KEY).ok_or_else(|| t("API key missing. Open settings."))?;
    let endpoint = endpoint()?;
    let body = json!({
        "model": model,
        "max_tokens": REVIEW_MAX_TOKENS,
        "system": system,
        "messages": [{ "role": "user", "content": [
            { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": jpeg } },
            { "type": "text", "text": question },
        ] }],
    });
    let response = call(&endpoint, &key, &body, &mut None).await?;
    Ok(interpret(&response)?.1)
}

async fn call(endpoint: &Url, key: &str, body: &Value, usage: &mut Option<ChatUsage>) -> Result<Value, String> {
    let response = net::client(endpoint, Duration::from_secs(90))?
        .post(endpoint.clone())
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .header("anthropic-beta", FALLBACK_BETA)
        .header("content-type", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|e| tf("Network error: {error}", &[("error", &e.to_string())]))?;

    // Every answer, a 429 too, says what is left: no call of its own for it.
    *usage = chat_usage::from_anthropic(response.headers());
    let status = response.status();
    if !status.is_success() {
        // Surface the API's own message, which is what makes a bad key obvious.
        let body = net::read_capped(response, net::MAX_ERROR_BODY).await.unwrap_or_default();
        return Err(format!("Claude API {status}: {}", net::error_detail(&body)));
    }
    let bytes = net::read_capped(response, net::MAX_BODY).await?;
    serde_json::from_slice(&bytes).map_err(|e| tf("Bad API response: {error}", &[("error", &e.to_string())]))
}

/// Why a streamed answer failed: the API refused it (its status and words),
/// or the answer didn't arrive whole.
#[derive(Debug)]
enum Failed {
    Status(u16, String),
    /// The connection failed: no answer came, or it broke off halfway. Sent again (`NETWORK_RETRIES`).
    Network(String),
    Other(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::Status(status, detail) => {
                let status = reqwest::StatusCode::from_u16(*status).map(|s| s.to_string()).unwrap_or_else(|_| status.to_string());
                write!(f, "Claude API {status}: {detail}")
            }
            Failed::Network(e) | Failed::Other(e) => f.write_str(e),
        }
    }
}

/// A failed connection, said with its causes.
fn network_error(e: &reqwest::Error) -> String {
    tf("Network error: {error}", &[("error", &net::with_causes(e))])
}

/// The silence of `SILENCE`, said.
fn silent() -> String {
    tf("The server sent nothing for {minutes} minutes: the answer was stopped.", &[("minutes", &(SILENCE.as_secs() / 60).to_string())])
}

/// One request, its answer read as it streams in (`stream: true`), put back
/// together as the Messages API gives it whole. `on_news` gets the answer's
/// text so far, at most 15 times a second and once more at the end, and what
/// the model does while it writes none;
/// `on_chunk`, every piece of the stream that comes, even one that adds
/// nothing to the text (reasoning, a tool call's input): the chat's sign of
/// life (chat_agents.rs), so a model that thinks for long isn't taken for stuck.
/// A connection that fails, before the answer or halfway through it, is
/// asked again a few times (`NETWORK_RETRIES`): the text then starts over.
async fn stream_call(
    endpoint: &Url,
    key: &str,
    body: &Value,
    usage: &mut Option<ChatUsage>,
    mut on_news: impl FnMut(News<'_>),
    on_chunk: impl Fn(),
) -> Result<Value, Failed> {
    let mut tries = 0;
    loop {
        match stream_once(endpoint, key, body, usage, &mut on_news, &on_chunk).await {
            Err(Failed::Network(e)) if tries < NETWORK_RETRIES.len() => {
                let wait = NETWORK_RETRIES[tries];
                tries += 1;
                crate::log::line(format!("chat: Claude API: {e} (sent again in {} s, {tries}/{})", wait.as_secs(), NETWORK_RETRIES.len()));
                // Still at work: the wait is no silence.
                on_chunk();
                tokio::time::sleep(wait).await;
            }
            other => return other,
        }
    }
}

/// One try of `stream_call`.
async fn stream_once(
    endpoint: &Url,
    key: &str,
    body: &Value,
    usage: &mut Option<ChatUsage>,
    mut on_news: impl FnMut(News<'_>),
    on_chunk: impl Fn(),
) -> Result<Value, Failed> {
    let mut body = body.clone();
    body["stream"] = json!(true);
    let mut response = net::streaming_client(endpoint, SILENCE)
        .map_err(Failed::Other)?
        .post(endpoint.clone())
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .header("anthropic-beta", FALLBACK_BETA)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        // A connection that could not be made, even in time, is asked again; an
        // answer that never began in all of SILENCE is not.
        .map_err(|e| if e.is_timeout() && !e.is_connect() { Failed::Other(silent()) } else { Failed::Network(network_error(&e)) })?;

    // Every answer, a 429 too, says what is left: no call of its own for it.
    *usage = chat_usage::from_anthropic(response.headers());
    let status = response.status();
    if !status.is_success() {
        let body = net::read_capped(response, net::MAX_ERROR_BODY).await.unwrap_or_default();
        return Err(Failed::Status(status.as_u16(), net::error_detail(&body)));
    }

    let mut answer = Assembly::default();
    let mut pending: Vec<u8> = Vec::new();
    let mut total = 0usize;
    let mut last = Instant::now().checked_sub(DELTA_INTERVAL).unwrap_or_else(Instant::now);
    let mut unsent = false;
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) if e.is_timeout() => return Err(Failed::Other(silent())),
            Err(e) => return Err(Failed::Network(network_error(&e))),
        };
        on_chunk();
        total += chunk.len();
        if total > MAX_STREAM {
            return Err(Failed::Other(t("The server's answer is too large.")));
        }
        pending.extend_from_slice(&chunk);
        // Whole lines only: a chunk may end in the middle of one, or of a character.
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            unsent |= answer.line(String::from_utf8_lossy(&line).trim_end()).map_err(|e| answer.failed(e))?;
            if let Some(doing) = answer.doing.take() {
                // What was written goes before what is done next, in order.
                if std::mem::take(&mut unsent) {
                    last = Instant::now();
                    on_news(News::Text(&answer.text));
                }
                on_news(News::Doing(doing));
            }
        }
        if pending.len() > MAX_EVENT {
            return Err(Failed::Other(t("The server's answer is too large.")));
        }
        if unsent && last.elapsed() >= DELTA_INTERVAL {
            unsent = false;
            last = Instant::now();
            on_news(News::Text(&answer.text));
        }
        if answer.over {
            break;
        }
    }
    // A last line without its newline.
    answer.line(String::from_utf8_lossy(&pending).trim_end()).map_err(|e| answer.failed(e))?;
    on_news(News::Text(&answer.text));
    answer.finish()
}

/// A streamed answer put back together: the message of `message_start`, its
/// content blocks as their `content_block_*` events build them, and the stop
/// reason of `message_delta`.
#[derive(Default)]
struct Assembly {
    message: Option<Value>,
    blocks: Vec<Value>,
    /// The JSON of each tool call's input, as its pieces come (`input_json_delta`).
    inputs: HashMap<usize, String>,
    /// The text of the answer so far, every text block's.
    text: String,
    /// What the model just began that shows no text, until it is told.
    doing: Option<crate::claude_code::Activity>,
    /// `message_stop` came.
    over: bool,
    /// The stream ended on the API's own failure (overloaded, an internal
    /// error) before anything was written: worth asking once more, as a 529.
    retryable: bool,
}

impl Assembly {
    /// A stream's `error` event as the call's failure: the API's own trouble,
    /// with nothing written yet, goes the way of a 529 (asked once more).
    fn failed(&self, e: String) -> Failed {
        if self.retryable {
            Failed::Status(529, e)
        } else {
            Failed::Other(e)
        }
    }

    /// One line of the event stream; true when the text grew.
    fn line(&mut self, line: &str) -> Result<bool, String> {
        // An act being written, read as it comes (act_stream.rs `reading`).
        lumo_local::transport::heard(line);
        let Some(data) = line.strip_prefix("data:") else { return Ok(false) };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { return Ok(false) };
        self.event(&event)
    }

    /// One event; true when the text grew.
    fn event(&mut self, event: &Value) -> Result<bool, String> {
        let index = event["index"].as_u64().map(|i| i as usize);
        match event["type"].as_str().unwrap_or_default() {
            // Only objects are kept: writing into anything else would panic.
            "message_start" => self.message = event["message"].is_object().then(|| event["message"].clone()),
            "content_block_start" => {
                let Some(i) = index.filter(|i| *i < 4096) else { return Ok(false) };
                while self.blocks.len() <= i {
                    self.blocks.push(Value::Null);
                }
                let block = &event["content_block"];
                self.blocks[i] = if block.is_object() { block.clone() } else { Value::Null };
                match block["type"].as_str() {
                    Some("tool_use" | "server_tool_use") => self.doing = Some(calling(block["name"].as_str().unwrap_or_default())),
                    Some("thinking" | "redacted_thinking") => self.doing = Some(crate::claude_code::Activity::thinking()),
                    _ => {}
                }
                // A text block may open with text of its own.
                if let Some(text) = self.blocks[i]["text"].as_str().filter(|t| !t.is_empty() && self.blocks[i]["type"] == "text") {
                    self.text.push_str(text);
                    return Ok(true);
                }
            }
            "content_block_delta" => {
                let Some(block) = index.and_then(|i| self.blocks.get_mut(i)) else { return Ok(false) };
                let delta = &event["delta"];
                let add = |block: &mut Value, field: &str, more: &str| {
                    let joined = format!("{}{more}", block[field].as_str().unwrap_or_default());
                    block[field] = json!(joined);
                };
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let more = delta["text"].as_str().unwrap_or_default();
                        add(block, "text", more);
                        self.text.push_str(more);
                        return Ok(!more.is_empty());
                    }
                    "input_json_delta" => {
                        let i = index.unwrap_or_default();
                        self.inputs.entry(i).or_default().push_str(delta["partial_json"].as_str().unwrap_or_default());
                    }
                    "thinking_delta" => add(block, "thinking", delta["thinking"].as_str().unwrap_or_default()),
                    "signature_delta" => add(block, "signature", delta["signature"].as_str().unwrap_or_default()),
                    "citations_delta" => {
                        if !block["citations"].is_array() {
                            block["citations"] = json!([]);
                        }
                        if let Some(list) = block["citations"].as_array_mut() {
                            list.push(delta["citation"].clone());
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some(i) = index {
                    if let (Some(json), Some(block)) = (self.inputs.remove(&i), self.blocks.get_mut(i)) {
                        block["input"] = if json.trim().is_empty() { json!({}) } else { serde_json::from_str(&json).unwrap_or_else(|_| json!({})) };
                    }
                }
            }
            "message_delta" => {
                if let Some(message) = self.message.as_mut() {
                    if let Some(delta) = event["delta"].as_object() {
                        for (k, v) in delta {
                            message[k] = v.clone();
                        }
                    }
                    if let Some(used) = event["usage"].as_object() {
                        if !message["usage"].is_object() {
                            message["usage"] = json!({});
                        }
                        for (k, v) in used {
                            message["usage"][k] = v.clone();
                        }
                    }
                }
            }
            "message_stop" => self.over = true,
            "error" => {
                let message = event.pointer("/error/message").and_then(Value::as_str).unwrap_or("error");
                let kind = event.pointer("/error/type").and_then(Value::as_str).unwrap_or_default();
                self.retryable = matches!(kind, "overloaded_error" | "api_error") && self.text.is_empty() && self.blocks.is_empty();
                return Err(format!("Claude API: {message}"));
            }
            _ => {}
        }
        Ok(false)
    }

    /// The whole message, as the API gives it unstreamed.
    fn finish(mut self) -> Result<Value, Failed> {
        let Some(mut message) = self.message.take().filter(|_| self.over) else {
            return Err(Failed::Network(tf("Network error: {error}", &[("error", "the answer stopped halfway")])));
        };
        // Pieces of a tool call whose block never closed.
        for (i, json) in std::mem::take(&mut self.inputs) {
            if let Some(block) = self.blocks.get_mut(i) {
                block["input"] = serde_json::from_str(&json).unwrap_or_else(|_| json!({}));
            }
        }
        message["content"] = Value::Array(self.blocks.into_iter().filter(|b| !b.is_null()).collect());
        Ok(message)
    }
}

/// What the model list says of `model`: the longest answer it may write
/// (`max_tokens`, the whole of it is the answer's room), its context
/// (`max_input_tokens`, 0 when not said) and the effort levels it takes,
/// asked once per model.
#[derive(Clone)]
struct ModelFacts {
    max_tokens: u64,
    context: u64,
    efforts: Vec<String>,
}

impl ModelFacts {
    fn unknown() -> Self {
        ModelFacts { max_tokens: FALLBACK_MAX_TOKENS, context: 0, efforts: Vec::new() }
    }
}

/// How long a model the list said nothing of is not asked about again: a
/// gateway without the model list would cost every turn its 10 s otherwise.
const UNKNOWN_FOR: Duration = Duration::from_secs(10 * 60);

async fn model_facts(endpoint: &Url, key: &str, model: &str) -> ModelFacts {
    static KNOWN: LazyLock<Mutex<HashMap<String, ModelFacts>>> = LazyLock::new(Default::default);
    static UNKNOWN: LazyLock<Mutex<HashMap<String, std::time::Instant>>> = LazyLock::new(Default::default);
    if let Some(facts) = KNOWN.lock().unwrap_or_else(|p| p.into_inner()).get(model) {
        return facts.clone();
    }
    if UNKNOWN.lock().unwrap_or_else(|p| p.into_inner()).get(model).is_some_and(|at| at.elapsed() < UNKNOWN_FOR) {
        return ModelFacts::unknown();
    }
    let facts = model_entry(endpoint, key, model).await.and_then(|json| {
        let max_tokens = json["max_tokens"].as_u64().filter(|n| *n >= 1024)?;
        Some(ModelFacts { max_tokens, context: json["max_input_tokens"].as_u64().unwrap_or(0), efforts: efforts(&json) })
    });
    let Some(facts) = facts else {
        let mut unknown = UNKNOWN.lock().unwrap_or_else(|p| p.into_inner());
        unknown.retain(|_, at| at.elapsed() < UNKNOWN_FOR);
        unknown.insert(model.to_string(), std::time::Instant::now());
        return ModelFacts::unknown();
    };
    KNOWN.lock().unwrap_or_else(|p| p.into_inner()).insert(model.to_string(), facts.clone());
    facts
}

async fn model_entry(endpoint: &Url, key: &str, model: &str) -> Option<Value> {
    let mut url = models_endpoint(endpoint);
    url.set_query(None);
    url.path_segments_mut().ok()?.push(model);
    let response = net::client(&url, Duration::from_secs(10))
        .ok()?
        .get(url.clone())
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = net::read_capped(response, net::MAX_ERROR_BODY).await.ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

/// The models on the user's Anthropic account, newest first, as the API lists them.
pub async fn models(key: &str) -> Result<Vec<ModelInfo>, String> {
    let url = models_endpoint(&endpoint()?);
    let response = net::client(&url, Duration::from_secs(10))?
        .get(url.clone())
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .send()
        .await
        .map_err(|e| tf("Network error: {error}", &[("error", &e.to_string())]))?;
    let status = response.status();
    if !status.is_success() {
        let body = net::read_capped(response, net::MAX_ERROR_BODY).await.unwrap_or_default();
        return Err(format!("Claude API {status}: {}", net::error_detail(&body)));
    }
    let bytes = net::read_capped(response, net::MAX_BODY).await?;
    let json: Value = serde_json::from_slice(&bytes).map_err(|_| t("Unexpected API response."))?;
    Ok(parse_models(&json))
}

fn parse_models(json: &Value) -> Vec<ModelInfo> {
    json.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.to_string();
            let label = m.get("display_name").and_then(Value::as_str).unwrap_or(&id).to_string();
            Some(ModelInfo { id, label, reasoning: efforts(m), context: m["max_input_tokens"].as_u64().unwrap_or(0), older: false, ..Default::default() })
        })
        .collect()
}

/// The effort levels a model of the list takes (`capabilities.effort`), in order.
fn efforts(m: &Value) -> Vec<String> {
    let effort = &m["capabilities"]["effort"];
    if effort["supported"].as_bool() != Some(true) {
        return Vec::new();
    }
    EFFORTS.iter().filter(|level| effort[**level]["supported"].as_bool() == Some(true)).map(|level| level.to_string()).collect()
}

/// The Messages API's effort levels (`output_config.effort`), lowest first.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// PDF → document block, image → image block, text/code → inline text.
pub(crate) fn file_block(path: &str) -> Option<Value> {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let media_type = match ext.as_str() {
        "pdf" => Some(("document", "application/pdf")),
        "jpg" | "jpeg" => Some(("image", "image/jpeg")),
        "png" => Some(("image", "image/png")),
        "gif" => Some(("image", "image/gif")),
        "webp" => Some(("image", "image/webp")),
        _ => None,
    };

    if let Some((block_type, media)) = media_type {
        // Past what the API takes, the whole turn would be refused: the
        // model is told instead, and the question still goes.
        let len = std::fs::metadata(path).ok()?.len();
        if len > max_attachment(block_type) {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            return Some(json!({ "type": "text", "text": too_large_note(&name, len, max_attachment(block_type)) }));
        }
        let bytes = std::fs::read(path).ok()?;
        return Some(json!({
            "type": block_type,
            "source": { "type": "base64", "media_type": media, "data": base64(&bytes) },
        }));
    }

    let len = std::fs::metadata(path).ok()?.len();
    if len > MAX_INLINE_TEXT {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(json!({ "type": "text", "text": format!("File contents:\n{text}") }))
}

/// The largest file of `block_type` the Messages API takes: an image's
/// base64 may be 5 MB, a request 32 MB (a PDF's base64 with the rest).
fn max_attachment(block_type: &str) -> u64 {
    if block_type == "image" {
        MAX_IMAGE_BYTES
    } else {
        MAX_PDF_BYTES
    }
}

/// What the model reads in place of a file too large to send.
fn too_large_note(name: &str, len: u64, max: u64) -> String {
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1_000_000.0);
    format!("(The file {name} was not sent: it is {}, and the API takes at most {}. Tell the user it is too large and ask for a smaller copy if it matters.)", mb(len), mb(max))
}

/// Small standalone base64 encoder — not worth another dependency.
/// Also used for Stripe's basic auth and the images sent to other providers.
pub(crate) fn base64_for(bytes: &[u8]) -> String {
    base64(bytes)
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overloaded_stream_is_asked_again_only_before_any_text() {
        let start = r#"data: {"type":"message_start","message":{"id":"m","content":[],"usage":{}}}"#;
        let overloaded = r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let mut a = Assembly::default();
        a.line(start).unwrap();
        let e = a.line(overloaded).unwrap_err();
        assert!(matches!(a.failed(e), Failed::Status(529, _)));
        // Text already shown: the failure is told, not asked again.
        let mut a = Assembly::default();
        a.line(start).unwrap();
        a.line(r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#).unwrap();
        a.line(r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Ciao"}}"#).unwrap();
        let e = a.line(overloaded).unwrap_err();
        assert!(matches!(a.failed(e), Failed::Other(_)));
        // Any other error neither.
        let mut a = Assembly::default();
        let e = a.line(r#"data: {"type":"error","error":{"type":"invalid_request_error","message":"bad"}}"#).unwrap_err();
        assert!(matches!(a.failed(e), Failed::Other(_)));
    }

    #[test]
    fn a_tool_call_cut_at_the_length_limit_is_never_kept_open() {
        let text = json!({ "type": "text", "text": "Sending it now." });
        let call = json!({ "type": "tool_use", "id": "toolu_1", "name": "send_email", "input": {} });
        assert!(calls_left_open(&[text.clone(), call]), "a tool_use with no result");
        // Web search: the server's call and its result come back together.
        let search = json!({ "type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {} });
        let found = json!({ "type": "web_search_tool_result", "tool_use_id": "srvtoolu_1", "content": [] });
        assert!(!calls_left_open(&[search.clone(), found, text.clone()]));
        assert!(calls_left_open(&[search, text.clone()]), "a search cut before its result");
        assert!(!calls_left_open(&[text]));
    }

    /// The chat of the report: a web search ran code (dynamic filtering)
    /// while Lumo's own tool ran, and the code's result came in the next
    /// response, which was saved as its text only.
    fn chat_cut_from_its_result() -> Vec<Value> {
        vec![
            json!({"role":"user","content":[{"type":"text","text":"Qwen?"}]}),
            json!({"role":"assistant","content":[
                {"type":"server_tool_use","id":"srvtoolu_1","name":"code_execution","input":{"code":"print(1)"}},
                {"type":"tool_use","id":"toolu_1","name":"web_fetch","input":{"url":"https://e.x"}}
            ]}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"page"}]}),
            json!({"role":"assistant","content":"It depends."}),
        ]
    }

    #[test]
    fn a_chat_saved_with_a_server_call_cut_from_its_result_is_answered_again() {
        let user = json!({"role":"user","content":[{"type":"text","text":"And now?"}]});
        let body = request_body("claude-x", "sys", &chat_cut_from_its_result(), &user, 64_000);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 5, "no message is taken out: the turns stay in order");
        assert_eq!(messages[1]["content"], json!([{"type":"tool_use","id":"toolu_1","name":"web_fetch","input":{"url":"https://e.x"}}]));
        assert_eq!(messages[2], chat_cut_from_its_result()[2], "Lumo's own tool and its result stay");
        assert_eq!(messages[4], user);
        // Kept whole, a call and its result are left as they are, in two responses too.
        let mut whole = chat_cut_from_its_result();
        whole[3] = json!({"role":"assistant","content":[
            {"type":"code_execution_tool_result","tool_use_id":"srvtoolu_1","content":{"stdout":"1"}},
            {"type":"text","text":"It depends."}
        ]});
        let mut same = whole.clone();
        assert!(!pair_server_calls(&mut same));
        assert_eq!(same, whole);
    }

    #[test]
    fn a_server_result_without_its_call_and_the_calls_made_from_inside_one_are_taken_out() {
        let mut messages = vec![
            json!({"role":"user","content":"a"}),
            json!({"role":"assistant","content":[
                {"type":"server_tool_use","id":"srvtoolu_2","name":"code_execution","input":{}},
                {"type":"tool_use","id":"toolu_2","name":"read_file","input":{},"caller":{"type":"code_execution_20260120","tool_id":"srvtoolu_2"}}
            ]}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_2","content":"x"}]}),
            json!({"role":"assistant","content":[
                {"type":"web_search_tool_result","tool_use_id":"srvtoolu_gone","content":[]},
                {"type":"text","text":"Done."}
            ]}),
        ];
        assert!(pair_server_calls(&mut messages));
        assert_eq!(messages[1]["content"], json!([{"type":"text","text":"..."}]), "never an empty message");
        assert_eq!(messages[2]["content"], json!([{"type":"text","text":"..."}]));
        assert_eq!(messages[3]["content"], json!([{"type":"text","text":"Done."}]));
    }

    #[test]
    fn an_answer_that_paused_is_kept_whole_with_the_result_it_went_on_with() {
        let call = json!({"type":"server_tool_use","id":"srvtoolu_3","name":"code_execution","input":{}});
        let result = json!({"type":"code_execution_tool_result","tool_use_id":"srvtoolu_3","content":{}});
        let fetch = json!({"type":"tool_use","id":"toolu_3","name":"web_fetch","input":{}});
        let fetched = json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_3","content":"page"}]});
        let messages = vec![
            json!({"role":"user","content":"q"}),
            json!({"role":"assistant","content":[call.clone()]}),
            json!({"role":"assistant","content":[result.clone(), fetch.clone()]}),
            fetched.clone(),
            json!({"role":"assistant","content":[call.clone()]}),
        ];
        let kept = kept_rounds(&messages, 1);
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert_eq!(kept[0]["content"], json!([call.clone(), result, fetch]));
        assert_eq!(kept[1], fetched);
        assert_eq!(paused_tail(&messages, 1), vec![call.clone()], "the last answer's beginning, before its rest");
        assert!(paused_tail(&messages[..4], 1).is_empty());
        assert!(has_server_blocks(&[call]));
        assert!(!has_server_blocks(&[json!({"type":"tool_result","tool_use_id":"toolu_3"})]));
    }

    #[test]
    fn an_answer_still_at_its_tools_after_every_round_keeps_what_was_said() {
        let text = capped_answer(vec!["Looking.".into()], Some("One more search.".into()), 25);
        assert!(text.starts_with("Looking.\n\nOne more search.\n\n_"), "{text}");
        assert!(text.contains("25"), "{text}");
        // Nothing said at all: only why it ends there, never "No response text."
        let text = capped_answer(Vec::new(), None, 25);
        assert!(text.starts_with('_') && text.contains("25"), "{text}");
    }

    #[test]
    fn a_picture_or_pdf_too_large_for_the_api_is_told_not_sent() {
        let dir = std::env::temp_dir().join(format!("lumo-claude-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.png");
        std::fs::write(&small, vec![0u8; 1000]).unwrap();
        assert_eq!(file_block(small.to_str().unwrap()).unwrap()["type"], "image");
        let big = dir.join("photo.jpg");
        std::fs::write(&big, vec![0u8; MAX_IMAGE_BYTES as usize + 1]).unwrap();
        let block = file_block(big.to_str().unwrap()).unwrap();
        assert_eq!(block["type"], "text");
        assert!(block["text"].as_str().unwrap().contains("photo.jpg was not sent"));
        // Its base64 fits the API's 5 MB.
        assert!(MAX_IMAGE_BYTES.div_ceil(3) * 4 <= 5 * 1024 * 1024);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    fn texts(parts: &[&str]) -> Vec<Value> {
        parts.iter().map(|t| json!({ "type": "text", "text": t })).collect()
    }

    #[test]
    fn every_text_block_is_kept_in_order_without_added_separators() {
        assert_eq!(response_text(&texts(&["Simple answer."])).as_deref(), Some("Simple answer."));
        let content = vec![
            json!({"type":"text","text":"I'll look that up.\n"}),
            json!({"type":"server_tool_use","id":"srvtoolu_01","name":"web_search","input":{"query":"test"}}),
            json!({"type":"web_search_tool_result","tool_use_id":"srvtoolu_01","content":[]}),
            json!({"type":"text","text":"The answer is 42."}),
        ];
        assert_eq!(response_text(&content).as_deref(), Some("I'll look that up.\nThe answer is 42."));
        // An empty leading block does not hide the answer.
        let content = vec![
            json!({"type":"text","text":""}),
            json!({"type":"web_search_tool_result","tool_use_id":"b","content":[]}),
            json!({"type":"text","text":"Here is the actual answer."}),
        ];
        assert_eq!(response_text(&content).as_deref(), Some("Here is the actual answer."));
        // Citations split a sentence across blocks: no newline is inserted.
        assert_eq!(
            response_text(&texts(&["Paris is the ", "capital", " of France."])).as_deref(),
            Some("Paris is the capital of France.")
        );
        // Search result text never leaks into the answer.
        let content = vec![
            json!({"type":"text","text":"Answer."}),
            json!({"type":"web_search_tool_result","tool_use_id":"a","content":[{"type":"web_search_result","title":"Page","text":"Leak"}]}),
        ];
        assert_eq!(response_text(&content).as_deref(), Some("Answer."));
        assert_eq!(response_text(&[json!({"type":"server_tool_use","id":"x"})]), None);
        assert_eq!(response_text(&texts(&["", "  \n"])), None);
    }

    /// The lines of a stream, fed one by one, then the whole message.
    fn assemble(lines: &[&str]) -> (Result<Value, Failed>, Vec<String>) {
        let mut a = Assembly::default();
        let mut texts = Vec::new();
        for line in lines {
            if a.line(line).unwrap() {
                texts.push(a.text.clone());
            }
        }
        (a.finish(), texts)
    }

    #[test]
    fn a_streamed_answer_is_put_back_together_as_the_whole_one() {
        let (message, texts) = assemble(&[
            "event: message_start",
            r#"data: {"type":"message_start","message":{"id":"m","role":"assistant","content":[],"stop_reason":null,"usage":{"input_tokens":10,"output_tokens":1}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            "event: ping",
            r#"data: {"type":"ping"}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use","id":"s1","name":"web_search","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\": \"ta"}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"uri\"}"}}"#,
            r#"data: {"type":"content_block_stop","index":1}"#,
            r#"data: {"type":"content_block_start","index":2,"content_block":{"type":"web_search_tool_result","tool_use_id":"s1","content":[{"type":"web_search_result","title":"T","url":"https://e.x"}]}}"#,
            r#"data: {"type":"content_block_stop","index":2}"#,
            r#"data: {"type":"content_block_start","index":3,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"Tauri 2.6 "}}"#,
            r#"data: {"type":"content_block_delta","index":3,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://e.x"}}}"#,
            r#"data: {"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"adds windows."}}"#,
            r#"data: {"type":"content_block_stop","index":3}"#,
            r#"data: {"type":"content_block_start","index":4,"content_block":{"type":"tool_use","id":"t1","name":"read_file","input":{}}}"#,
            r#"data: {"type":"content_block_stop","index":4}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":42}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        let message = message.unwrap();
        assert_eq!(texts, ["Tauri 2.6 ", "Tauri 2.6 adds windows."]);
        assert_eq!(message["stop_reason"], "tool_use");
        assert_eq!(message["usage"]["output_tokens"], 42);
        assert_eq!(message["usage"]["input_tokens"], 10);
        let content = message["content"].as_array().unwrap();
        assert_eq!(content.len(), 5);
        assert_eq!(content[0], json!({"type":"thinking","thinking":"","signature":"sig"}));
        assert_eq!(content[1]["input"], json!({"query":"tauri"}));
        assert_eq!(content[2]["content"][0]["title"], "T");
        assert_eq!(content[3]["text"], "Tauri 2.6 adds windows.");
        assert_eq!(content[3]["citations"][0]["url"], "https://e.x");
        assert_eq!(content[4]["input"], json!({}), "a call with no input pieces");
        assert_eq!(response_text(content).as_deref(), Some("Tauri 2.6 adds windows."));
    }

    #[test]
    fn a_stream_that_breaks_off_or_errs_is_an_error() {
        let (message, _) = assemble(&[
            r#"data: {"type":"message_start","message":{"content":[]}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":"Half"}}"#,
        ]);
        assert!(message.is_err(), "no message_stop: the answer stopped halfway");
        let mut a = Assembly::default();
        let e = a.line(r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#).unwrap_err();
        assert_eq!(e, "Claude API: Overloaded");
    }

    #[test]
    fn a_stream_of_thinking_alone_is_still_a_sign_of_life() {
        // No text shows while the model thinks: each piece that comes says it is at work all the same.
        use crate::net::tests::serve_once;
        let body = [
            r#"data: {"type":"message_start","message":{"content":[]}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]
        .iter()
        .map(|l| format!("{l}\n\n"))
        .collect::<String>();
        let u = serve_once("200 OK", "Content-Type: text/event-stream\r\n", body.into_bytes());
        let endpoint = Url::parse(&u).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let signals = std::cell::Cell::new(0);
        let answer = rt.block_on(stream_call(&endpoint, "k", &json!({ "model": "m" }), &mut None, |_| {}, || signals.set(signals.get() + 1)));
        assert!(answer.is_ok());
        assert!(signals.get() >= 1);
    }

    #[test]
    fn what_the_model_does_after_its_text_is_told_as_it_begins() {
        // A sentence, then it reasons, then it writes a call whose input takes long.
        use crate::claude_code::Activity;
        use crate::net::tests::serve_once;
        let body = [
            r#"data: {"type":"message_start","message":{"content":[]}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"I read the logs."}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"data: {"type":"content_block_stop","index":1}"#,
            r#"data: {"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"pc_run","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"dir\"}"}}"#,
            r#"data: {"type":"content_block_stop","index":2}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]
        .iter()
        .map(|l| format!("{l}\n\n"))
        .collect::<String>();
        let u = serve_once("200 OK", "Content-Type: text/event-stream\r\n", body.into_bytes());
        let endpoint = Url::parse(&u).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut told: Vec<Result<String, Activity>> = Vec::new();
        let answer = rt.block_on(stream_call(
            &endpoint,
            "k",
            &json!({ "model": "m" }),
            &mut None,
            |n| {
                let n = match n {
                    News::Text(t) => Ok(t.to_string()),
                    News::Doing(a) => Err(a),
                };
                // The text goes out once more at the end: the chat takes the same text for no news.
                if !told.contains(&n) {
                    told.push(n);
                }
            },
            || {},
        ));
        assert!(answer.is_ok());
        assert_eq!(told, [Ok("I read the logs.".to_string()), Err(Activity::thinking()), Err(Activity::new("command", ""))]);
        assert_eq!(calling(crate::api_agents::RUN), Activity::new("subtask", ""));
    }

    #[test]
    fn a_connection_dropped_before_the_answer_is_asked_again() {
        // The first connection is closed as soon as the request is in (a reset
        // on the way, a Wi-Fi that drops): the request goes again and is answered.
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let body = [
            r#"data: {"type":"message_start","message":{"content":[]}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":"Ok"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]
        .iter()
        .map(|l| format!("{l}\n\n"))
        .collect::<String>();
        std::thread::spawn(move || {
            let (mut first, _) = listener.accept().unwrap();
            let _ = first.set_read_timeout(Some(Duration::from_secs(10)));
            crate::net::tests::read_request(&mut first);
            drop(first);
            let (mut second, _) = listener.accept().unwrap();
            let _ = second.set_read_timeout(Some(Duration::from_secs(10)));
            crate::net::tests::read_request(&mut second);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let _ = second.write_all(head.as_bytes());
            let _ = second.write_all(body.as_bytes());
            let _ = second.flush();
            let _ = second.shutdown(std::net::Shutdown::Write);
            let mut sink = [0u8; 8192];
            while matches!(std::io::Read::read(&mut second, &mut sink), Ok(n) if n > 0) {}
        });
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut texts = Vec::new();
        let answer = rt.block_on(stream_call(&endpoint, "k", &json!({ "model": "m" }), &mut None, |n| if let News::Text(t) = n { texts.push(t.to_string()) }, || {}));
        let answer = answer.expect("asked again after the dropped connection");
        assert_eq!(response_text(answer["content"].as_array().unwrap()).as_deref(), Some("Ok"));
        assert_eq!(texts.last().map(String::as_str), Some("Ok"));
    }

    #[test]
    fn a_stream_cut_halfway_is_a_network_failure_asked_again() {
        let (message, _) = assemble(&[
            r#"data: {"type":"message_start","message":{"content":[]}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":"Half"}}"#,
        ]);
        assert!(matches!(message, Err(Failed::Network(_))));
    }

    #[test]
    fn a_stream_of_the_wrong_shapes_is_no_panic() {
        // A proxy set through the base address may send anything: values that
        // are not objects where objects go are left out, never written into.
        let (message, texts) = assemble(&[
            r#"data: {"type":"message_start","message":{"content":[],"usage":5}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":"text"}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"citations_delta","citation":1}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert_eq!(texts, ["Hi"]);
        let message = message.unwrap();
        assert_eq!(message["usage"]["output_tokens"], 2);
        assert_eq!(message["content"][0]["text"], "Hi");
        let (message, _) = assemble(&[r#"data: {"type":"message_start","message":[1]}"#, r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#, r#"data: {"type":"message_stop"}"#]);
        assert!(message.is_err(), "no message to put together");
    }

    #[test]
    fn an_answer_cut_at_the_length_limit_says_so() {
        let cut = json!({"stop_reason":"max_tokens","content":[{"type":"text","text":"Half of it"}]});
        let (_, text) = interpret(&cut).unwrap();
        assert_eq!(with_cut_note(text, &cut), "Half of it\n\n_The answer was cut off at the length limit: ask to continue._");
        let whole = json!({"stop_reason":"end_turn","content":[{"type":"text","text":"All of it"}]});
        assert_eq!(with_cut_note("All of it".into(), &whole), "All of it");
        let thought_only = json!({"stop_reason":"max_tokens","content":[{"type":"thinking","thinking":"","signature":"s"}]});
        assert!(interpret(&thought_only).unwrap_err().contains("reasoning"));
    }

    #[test]
    fn a_status_failure_reads_like_the_unstreamed_one() {
        assert_eq!(Failed::Status(400, "max_tokens: too large".into()).to_string(), "Claude API 400 Bad Request: max_tokens: too large");
    }

    #[test]
    fn a_refusal_or_an_empty_answer_is_an_error() {
        let refusal = json!({"stop_reason":"refusal","stop_details":{"explanation":"Not this."},"content":[]});
        assert_eq!(interpret(&refusal).unwrap_err(), "Not this.");
        assert_eq!(interpret(&json!({"stop_reason":"refusal"})).unwrap_err(), "Claude declined this one.");
        assert_eq!(interpret(&json!({"id":"x"})).unwrap_err(), "Unexpected API response.");
        assert_eq!(interpret(&json!({"content":[]})).unwrap_err(), "No response text.");
        let (blocks, text) = interpret(&json!({"content":[{"type":"text","text":" Hi "}]})).unwrap();
        assert_eq!(text, "Hi");
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn the_request_carries_history_web_search_and_the_new_turn_last() {
        let history = vec![json!({"role":"user","content":"a"}), json!({"role":"assistant","content":"b"})];
        let user = json!({"role":"user","content":[{"type":"text","text":"c"}]});
        let body = request_body("claude-x", "sys", &history, &user, 64_000);
        assert_eq!(body["model"], "claude-x");
        assert_eq!(body["system"], json!([{ "type": "text", "text": "sys", "cache_control": { "type": "ephemeral" } }]));
        assert_eq!(body["max_tokens"], 64_000);
        assert_eq!(body["tools"][0]["name"], "web_search");
        assert_eq!(body["messages"].as_array().unwrap().len(), 3);
        assert_eq!(body["messages"][2], user);
        // The conversation is cached for the next message.
        assert_eq!(body["cache_control"], json!({ "type": "ephemeral" }));
        assert!(cached(&body));
    }

    #[test]
    fn a_gateway_refusing_the_cache_is_asked_again_without_it_once() {
        // Chat and agents alike (`send`, `agent_turn`): a 400 naming cache_control on a request that asks for it.
        let mut body = request_body("claude-x", "sys", &[], &json!({"role":"user","content":"c"}), 1_000);
        let error = r#"{"type":"invalid_request_error","message":"cache_control: Extra inputs are not permitted"}"#;
        assert!(refuses_cache(&body, error));
        assert!(!refuses_cache(&body, "max_tokens: too large"));
        without_cache(&mut body);
        // Asked without it, the same error again is not retried for ever.
        assert!(!refuses_cache(&body, error));
    }

    #[test]
    fn a_request_without_the_cache_asks_for_none_and_keeps_its_instructions() {
        let user = json!({"role":"user","content":"c"});
        let mut body = request_body("claude-x", "sys", &[], &user, 1_000);
        without_cache(&mut body);
        assert_eq!(body["system"], "sys");
        assert!(body.get("cache_control").is_none());
        assert!(!cached(&body));
        // Twice changes nothing.
        without_cache(&mut body);
        assert_eq!(body["system"], "sys");
    }

    #[test]
    fn screenshots_become_image_blocks() {
        let dir = std::env::temp_dir().join(format!("lumo-claude-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("screenshot-screen1.png");
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        let blocks = image_blocks(&[png.to_string_lossy().to_string(), "/no/such.png".into()]);
        assert_eq!(blocks.len(), 1, "a missing file is skipped");
        assert_eq!(blocks[0]["type"], "image");
        assert_eq!(blocks[0]["source"]["media_type"], "image/png");
        assert!(image_blocks(&[]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_is_sent_with_the_first_turn_only() {
        let ctx = ChatContext::Window { app_name: "Edge".into(), title: "Docs".into(), url: Some("https://x.dev".into()) };
        let first = user_content(true, Some(&ctx), "q");
        assert_eq!(first.len(), 2);
        assert_eq!(first[0]["text"], "Context — App: Edge, Window: Docs, URL: https://x.dev");
        assert_eq!(user_content(false, Some(&ctx), "q"), vec![json!({"type":"text","text":"q"})]);
        // A file that cannot be read still names itself.
        let ctx = ChatContext::File { name: "gone.pdf".into(), path: "/no/such/gone.pdf".into() };
        assert_eq!(user_content(true, Some(&ctx), "q")[0]["text"], "File: gone.pdf");
    }

    #[test]
    fn a_file_sent_alone_has_no_empty_text_block() {
        // The API refuses an empty text block: only the file's name goes.
        let ctx = ChatContext::File { name: "gone.pdf".into(), path: "/no/such/gone.pdf".into() };
        assert_eq!(user_content(true, Some(&ctx), ""), vec![json!({"type":"text","text":"File: gone.pdf"})]);
        assert_eq!(user_content(true, Some(&ctx), "  \n"), vec![json!({"type":"text","text":"File: gone.pdf"})]);
    }

    #[test]
    fn the_model_list_sits_next_to_the_messages_endpoint() {
        let url = Url::parse(DEFAULT_ENDPOINT).unwrap();
        assert_eq!(models_endpoint(&url).as_str(), "https://api.anthropic.com/v1/models?limit=100");
        let url = net::anthropic_endpoint("https://gw.example.com/anthropic").unwrap();
        assert_eq!(models_endpoint(&url).as_str(), "https://gw.example.com/anthropic/v1/models?limit=100");
        let list = json!({"data":[{"id":"claude-opus-5","display_name":"Claude Opus 5"},{"id":"claude-x"},{"nope":1}]});
        assert_eq!(
            parse_models(&list),
            vec![
                ModelInfo { id: "claude-opus-5".into(), label: "Claude Opus 5".into(), ..Default::default() },
                ModelInfo { id: "claude-x".into(), label: "claude-x".into(), ..Default::default() },
            ]
        );
    }

    #[test]
    fn the_list_says_each_models_efforts_and_context() {
        let list = json!({"data":[
            {"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","max_input_tokens":1_000_000,"capabilities":{"effort":{"supported":true,
                "low":{"supported":true},"medium":{"supported":true},"high":{"supported":true},"xhigh":{"supported":true},"max":{"supported":true}}}},
            {"id":"claude-opus-4-6","max_input_tokens":1_000_000,"capabilities":{"effort":{"supported":true,
                "low":{"supported":true},"medium":{"supported":true},"high":{"supported":true},"xhigh":{"supported":false},"max":{"supported":true}}}},
            {"id":"claude-haiku-4-5","max_input_tokens":200_000,"capabilities":{"effort":{"supported":false}}}
        ]});
        let models = parse_models(&list);
        assert_eq!(models[0].reasoning, ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(models[0].context, 1_000_000);
        assert_eq!(models[1].reasoning, ["low", "medium", "high", "max"], "only the levels it takes");
        assert!(models[2].reasoning.is_empty(), "no effort: no slider");
        assert_eq!(models[2].context, 200_000);
    }

    #[test]
    fn a_screenshot_goes_back_as_a_picture_in_the_tools_answer() {
        let plain = tool_result("t1", "done".into(), false, None);
        assert_eq!(plain, json!({ "type": "tool_result", "tool_use_id": "t1", "content": "done", "is_error": false }));
        let shot = tool_result("t2", "Tab 1".into(), false, Some("iVBOR".into()));
        assert_eq!(shot["content"][0]["source"], json!({ "type": "base64", "media_type": "image/png", "data": "iVBOR" }));
        assert_eq!(shot["content"][1], json!({ "type": "text", "text": "Tab 1" }));
        // Too large for the API: the words alone.
        let huge = "A".repeat((MAX_IMAGE_BYTES * 4 / 3) as usize + 4);
        assert_eq!(tool_result("t3", "Tab 1".into(), false, Some(huge))["content"], format!("Tab 1\n\n{TOO_LARGE}"));
        // A long turn keeps only the newest.
        let round = |n: u32| json!({ "role": "user", "content": [tool_result(&format!("t{n}"), format!("Tab {n}"), false, Some(format!("P{n}")))] });
        let mut body = json!({ "messages": [{ "role": "user", "content": "Hi" }, round(1), round(2), round(3)] });
        keep_last_screenshots(&mut body, 2);
        let first = &body["messages"][1]["content"][0]["content"];
        assert_eq!(first.as_array().unwrap().len(), 2);
        assert_eq!(first[1]["text"], EARLIER);
        assert_eq!(body["messages"][2]["content"][0]["content"][0]["source"]["data"], "P2");
        assert_eq!(body["messages"][3]["content"][0]["content"][0]["source"]["data"], "P3");
        keep_last_screenshots(&mut body, 2);
        assert_eq!(body["messages"][1]["content"][0]["content"].as_array().unwrap().len(), 2, "said once");
    }

    #[test]
    fn tool_result_detects_real_image_mime_types() {
        assert_eq!(tool_result("t1", "img".into(), false, Some("iVBORw0KGgo=".into()))["content"][0]["source"]["media_type"], "image/png");
        assert_eq!(tool_result("t2", "img".into(), false, Some("/9j/4AAQSkZJRg==".into()))["content"][0]["source"]["media_type"], "image/jpeg");
        assert_eq!(tool_result("t3", "img".into(), false, Some("UklGRh4AAABXRUJQ".into()))["content"][0]["source"]["media_type"], "image/webp");
        assert_eq!(tool_result("t4", "img".into(), false, Some("R0lGODlhAQAB".into()))["content"][0]["source"]["media_type"], "image/gif");
    }

    #[test]
    fn refresh_cache_control_moves_breakpoint_to_last_round_and_without_cache_clears_all() {
        let mut body = request_body("claude-x", "sys", &[], &json!({"role":"user","content":[{"type":"text","text":"q"}]}), 1000);
        refresh_cache_control(&mut body);
        assert_eq!(body["messages"][0]["content"][0]["cache_control"], json!({"type":"ephemeral"}));
        body["messages"].as_array_mut().unwrap().push(json!({"role":"assistant","content":[{"type":"tool_use","id":"1","name":"pc_read","input":{}}]}));
        body["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":[tool_result("1", "ok".into(), false, None)]}));
        body["messages"].as_array_mut().unwrap().push(json!({"role":"assistant","content":[{"type":"tool_use","id":"2","name":"pc_read","input":{}}]}));
        body["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":[tool_result("2", "ok".into(), false, None)]}));
        refresh_cache_control(&mut body);
        assert_eq!(marked(&body), [0, 4], "the question and the last round, not the one between");
        without_cache(&mut body);
        assert!(marked(&body).is_empty(), "without_cache strips message breakpoints too");
    }

    /// The messages with a cache breakpoint.
    fn marked(body: &Value) -> Vec<usize> {
        let has = |m: &Value| m["content"].as_array().is_some_and(|b| b.iter().any(|b| b.get("cache_control").is_some()));
        body["messages"].as_array().unwrap().iter().enumerate().filter(|(_, m)| has(m)).map(|(i, _)| i).collect()
    }

    #[test]
    fn a_new_question_finds_the_cache_past_a_long_answer() {
        // An answer with a web search is made of many blocks, more than the 20 the API looks back over.
        let answer: Vec<Value> = (0..30).map(|i| json!({ "type": "text", "text": format!("cited {i}") })).collect();
        let history = [
            json!({ "role": "user", "content": [{ "type": "text", "text": "first" }] }),
            json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "1", "name": "pc_read", "input": {} }] }),
            json!({ "role": "user", "content": [tool_result("1", "ok".into(), false, None)] }),
            json!({ "role": "assistant", "content": answer }),
        ];
        let mut body = request_body("claude-x", "sys", &history, &json!({ "role": "user", "content": [{ "type": "text", "text": "second" }] }), 1000);
        refresh_cache_control(&mut body);
        // With the instructions', and the one the API puts on the last block: four at most.
        assert_eq!(marked(&body), [2, 4]);
    }

    #[test]
    fn screenshots_go_many_at_once_so_most_rounds_read_the_cache() {
        let round = |n: usize| {
            [
                json!({ "role": "assistant", "content": [{ "type": "thinking", "thinking": "t", "signature": "s" }, { "type": "tool_use", "id": format!("t{n}"), "name": "screenshot", "input": {} }] }),
                json!({ "role": "user", "content": [tool_result(&format!("t{n}"), format!("Screen {n}"), false, Some(format!("P{n}")))] }),
            ]
        };
        let mut body = json!({ "messages": [{ "role": "user", "content": [{ "type": "text", "text": "go" }] }] });
        let mut changed = 0;
        for n in 1..=60 {
            let before = body["messages"].as_array().unwrap().clone();
            body["messages"].as_array_mut().unwrap().extend(round(n));
            spare_screenshots(&mut body);
            let (_, pictures, _) = pictures_in(&body);
            assert!((1..=MAX_PICTURES).contains(&pictures), "{pictures} at round {n}");
            changed += usize::from(!body["messages"].as_array().unwrap().starts_with(&before));
        }
        assert_eq!(changed, 3, "60 screenshots: the conversation changed three times, not 57");

        // The user's own pictures count, and heavy ones go before they are many.
        let mut with_users = json!({ "messages": [{ "role": "user", "content": vec![json!({ "type": "image" }); 12] }] });
        for n in 1..=7 {
            with_users["messages"].as_array_mut().unwrap().extend(round(n));
            spare_screenshots(&mut with_users);
        }
        assert_eq!(pictures_in(&with_users), (12, 3, 6));
        let heavy = "P".repeat(MAX_PICTURES_BYTES / 4);
        let mut body = json!({ "messages": [] });
        for n in 1..=5 {
            body["messages"].as_array_mut().unwrap().push(json!({ "role": "user", "content": [tool_result(&format!("t{n}"), "s".into(), false, Some(heavy.clone()))] }));
            spare_screenshots(&mut body);
        }
        assert_eq!(pictures_in(&body).1, 3);
    }

    #[test]
    fn the_next_question_goes_after_the_very_messages_sent() {
        let with = asked_with("k", "m", "sys", &[], "high");
        let chat = Chat::new("as-sent");
        let ask = |text: &str| json!({ "role": "user", "content": [{ "type": "text", "text": text }] });
        let thought = |id: &str| json!({ "type": "thinking", "thinking": "hm", "signature": id });
        // A question answered after a tool whose result the chat keeps shorter.
        let turn = chat.begin(chat::ANTHROPIC);
        let mut body = request_body("m", "sys", &turn.history, &ask("one"), 1000);
        let round = [
            json!({ "role": "assistant", "content": [thought("s1"), { "type": "tool_use", "id": "1", "name": "pc_read", "input": {} }] }),
            json!({ "role": "user", "content": [tool_result("1", "r".repeat(KEPT_RESULT_CHARS + 1), false, Some("iVBOR".into()))] }),
        ];
        body["messages"].as_array_mut().unwrap().extend(round);
        refresh_cache_control(&mut body);
        let messages = body["messages"].as_array().unwrap().clone();
        let answer = json!([thought("s2"), { "type": "text", "text": "done" }]);
        chat.commit_with_rounds(&turn, ask("one"), kept_rounds(&messages, 1), json!({ "role": "assistant", "content": "done" }), "one", "done");
        chat.keep_sent(&turn, with, Instant::now(), as_sent(messages.clone(), 1, answer.clone()));

        // The next one, in time: all that was sent is there, as it was.
        let history = chat.sent_again(with).expect("the cache lasts");
        let mut next = request_body("m", "sys", &history, &ask("two"), 1000);
        let mut before = messages;
        without_marks(&mut before);
        without_marks(next["messages"].as_array_mut().unwrap());
        assert_eq!(next["messages"].as_array().unwrap()[..3], before[..]);
        assert_eq!(next["messages"][3]["content"], answer, "the answer with its reasoning");
        // With anything else changed the cache is of no use: the chat's shorter one goes.
        for other in [asked_with("k2", "m", "sys", &[], "high"), asked_with("k", "m2", "sys", &[], "high"), asked_with("k", "m", "sys2", &[], "high"), asked_with("k", "m", "sys", &[("t".into(), "d".into(), json!({}))], "high"), asked_with("k", "m", "sys", &[], "")] {
            assert!(chat.sent_again(other).is_none());
        }
        let kept = chat.begin(chat::ANTHROPIC).history;
        assert!(!json!(kept).to_string().contains("iVBOR") && !json!(kept).to_string().contains("signature"));
    }

    #[test]
    fn what_was_sent_leaves_an_answer_that_paused_to_the_answer() {
        let messages = vec![
            json!({ "role": "user", "content": [{ "type": "text", "text": "q", "cache_control": { "type": "ephemeral" } }] }),
            json!({ "role": "assistant", "content": [{ "type": "text", "text": "half" }] }),
        ];
        let sent = as_sent(messages, 1, json!([{ "type": "text", "text": "half" }, { "type": "text", "text": " and half" }]));
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["content"][0], json!({ "type": "text", "text": "q" }));
        assert_eq!(sent[1]["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn prune_old_tool_results_and_context_overflow_detection() {
        assert!(is_context_overflow("prompt is too long: 210000 tokens > 200000 maximum"));
        assert!(is_context_overflow("context_length_exceeded"));
        assert!(!is_context_overflow("invalid_api_key"));
        let big = "x".repeat(PRUNE_MIN_CHARS + 50);
        let mut body = json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "go"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "1", "name": "pc_read", "input": {}}]},
                {"role": "user", "content": [tool_result("1", big.clone(), false, None)]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "2", "name": "pc_read", "input": {}}]},
                {"role": "user", "content": [tool_result("2", big.clone(), false, None)]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "3", "name": "pc_read", "input": {}}]},
                {"role": "user", "content": [tool_result("3", big.clone(), false, None)]},
            ]
        });
        assert!(prune_old_tool_results(&mut body, 2));
        assert_eq!(body["messages"][2]["content"][0]["content"], PRUNED_RESULT);
        assert_eq!(body["messages"][4]["content"][0]["content"], big);
        assert_eq!(body["messages"][6]["content"][0]["content"], big);
        assert!(!prune_old_tool_results(&mut body, 2), "already pruned");
        assert!(prune_old_tool_results(&mut body, 1));
        assert_eq!(body["messages"][4]["content"][0]["content"], PRUNED_RESULT);
    }

    #[test]
    fn kept_rounds_preserves_pairs_truncates_large_results_and_strips_images() {
        let huge = "a".repeat(KEPT_RESULT_CHARS + 100);
        let messages = vec![
            json!({"role": "user", "content": "q"}),
            json!({"role": "assistant", "content": [{"type": "tool_use", "id": "1", "name": "pc_read", "input": {}}]}),
            json!({"role": "user", "content": [tool_result("1", huge, false, None)]}),
            json!({"role": "assistant", "content": [{"type": "tool_use", "id": "2", "name": "pc_read", "input": {}}]}),
            json!({"role": "user", "content": [tool_result("2", "caption".into(), false, Some("iVBOR".into()))]}),
        ];
        let kept = kept_rounds(&messages, 1);
        assert_eq!(kept.len(), 4);
        let first_text = kept[1]["content"][0]["content"].as_str().unwrap();
        assert!(first_text.contains("left out of the conversation"));
        assert!(first_text.chars().count() < KEPT_RESULT_CHARS + 200);
        assert_eq!(kept[3]["content"][0]["content"], "caption", "images stripped in cross-turn memory");
    }

    #[test]
    fn parallel_read_only_classification_and_join_all_order() {
        assert!(is_parallel_read_only(crate::pc_tools::READ));
        assert!(is_parallel_read_only(crate::pc_tools::GLOB));
        assert!(is_parallel_read_only(crate::pc_tools::GREP));
        assert!(is_parallel_read_only(crate::web_search::SEARCH));
        assert!(is_parallel_read_only(crate::web_search::FETCH));
        assert!(!is_parallel_read_only(crate::pc_tools::WRITE));
        assert!(!is_parallel_read_only(crate::pc_tools::EDIT));
        assert!(!is_parallel_read_only(crate::pc_tools::RUN));

        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let peak = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let out = rt.block_on(async {
            let futs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = usize> + Send>>> = (0..3usize)
                .map(|i| {
                    let (a, p) = (active.clone(), peak.clone());
                    Box::pin(async move {
                        let now = a.fetch_add(1, Ordering::SeqCst) + 1;
                        p.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis((3 - i as u64) * 10)).await;
                        a.fetch_sub(1, Ordering::SeqCst);
                        i
                    }) as std::pin::Pin<Box<dyn std::future::Future<Output = usize> + Send>>
                })
                .collect();
            join_all(futs).await
        });
        assert_eq!(out, vec![0, 1, 2], "original order preserved");
        assert_eq!(peak.load(Ordering::SeqCst), 3, "all ran concurrently");
    }

    #[test]
    fn keep_last_screenshots_and_pruning_strip_subsequent_thinking_blocks() {
        // After keep_last_screenshots modifies message 2, thinking/redacted_thinking in
        // later assistant messages (3, 5) are stripped, while earlier assistant message 1 keeps its thinking.
        let mut body = json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "go"}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "early", "signature": "sig0"},
                    {"type": "tool_use", "id": "1", "name": "screenshot", "input": {}}
                ]},
                {"role": "user", "content": [tool_result("1", "s1".into(), false, Some("iVBOR1".into()))]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "mid", "signature": "sig1"},
                    {"type": "redacted_thinking", "data": "enc"},
                    {"type": "tool_use", "id": "2", "name": "screenshot", "input": {}}
                ]},
                {"role": "user", "content": [tool_result("2", "s2".into(), false, Some("iVBOR2".into()))]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "only-thought", "signature": "sig2"}
                ]},
            ]
        });
        keep_last_screenshots(&mut body, 1);
        assert_eq!(body["messages"][1]["content"].as_array().unwrap().len(), 2, "earlier thinking stays");
        let mid = body["messages"][3]["content"].as_array().unwrap();
        assert_eq!(mid.len(), 1);
        assert_eq!(mid[0]["type"], "tool_use", "thinking & redacted_thinking stripped after changed message");
        let last = body["messages"][5]["content"].as_array().unwrap();
        assert_eq!(last, &vec![json!({"type": "text", "text": "..."})], "empty assistant replaced with non-empty text");

        // prune_old_tool_results strips thinking in subsequent assistant messages too.
        let big = "x".repeat(PRUNE_MIN_CHARS + 50);
        let mut body2 = json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "go"}]},
                {"role": "assistant", "content": [{"type": "thinking", "thinking": "t0", "signature": "s0"}, {"type": "tool_use", "id": "1", "name": "pc_read", "input": {}}]},
                {"role": "user", "content": [tool_result("1", big.clone(), false, None)]},
                {"role": "assistant", "content": [{"type": "thinking", "thinking": "t1", "signature": "s1"}, {"type": "tool_use", "id": "2", "name": "pc_read", "input": {}}]},
                {"role": "user", "content": [tool_result("2", big, false, None)]},
            ]
        });
        assert!(prune_old_tool_results(&mut body2, 1));
        assert_eq!(body2["messages"][1]["content"].as_array().unwrap().len(), 2, "before first_changed stays");
        let after = body2["messages"][3]["content"].as_array().unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0]["type"], "tool_use");

        // kept_rounds strips thinking blocks from saved assistant messages.
        let kept = kept_rounds(body2["messages"].as_array().unwrap(), 1);
        assert_eq!(kept[0]["content"].as_array().unwrap().len(), 1);
        assert_eq!(kept[0]["content"][0]["type"], "tool_use");
    }

    #[test]
    fn thinking_signature_400_detection_and_strip_all_fallback() {
        let real_err = "messages.43.content.0: Invalid 'signature' in 'thinking' block. The block is bound to a different conversation. Remove the block, or set 'thinking.block_binding.prefix_mismatch_behavior' to \"drop_block\".";
        assert!(is_thinking_signature_error(real_err));
        assert!(is_thinking_signature_error("thinking.block_binding error"));
        assert!(is_thinking_signature_error("prefix_mismatch_behavior"));
        assert!(is_thinking_signature_error("The block is bound to a different conversation"));
        assert!(!is_thinking_signature_error("max_tokens: too large"));

        let mut body = json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "hi"}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "hmm", "signature": "bad"},
                    {"type": "redacted_thinking", "data": "abc"},
                    {"type": "text", "text": "hello"}
                ]}
            ]
        });
        assert!(strip_thinking_all(&mut body));
        assert_eq!(body["messages"][1]["content"], json!([{"type": "text", "text": "hello"}]));
        assert!(!strip_thinking_all(&mut body), "no thinking blocks left: never loops");
    }
}
