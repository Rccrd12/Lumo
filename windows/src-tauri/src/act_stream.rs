// Lumo's `act` tool (several computer actions in one call, computer.rs),
// read while Claude Code writes it.
//
// The chat's Claude Code streams each tool call's input in pieces
// (`input_json_delta`, with --include-partial-messages). For a call to
// `mcp__lumo__act`, every action of its `actions` array is whole long before
// the call ends: this reader hands each one on as soon as its closing brace
// arrives, so Lumo can start it while the next ones are still being written
// (freefall's trick: a command runs as soon as it is written). Pure: no
// clock, no app; computer.rs `streamed` decides whether anything runs.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

/// What the stream said about an `act` call being written.
#[derive(Debug, Clone, PartialEq)]
pub enum Streamed {
    /// Its action `index` (from 0) is whole: `item`, as written.
    Item { key: String, index: usize, item: Value },
    /// The call is written whole: no more actions will come.
    End { key: String },
}

/// One call being written: its key, its input so far, how many actions were handed on.
#[derive(Debug, Default)]
struct Call {
    /// The parent tool call (a subagent's) and the block's index: where its pieces come.
    at: (String, u64),
    key: String,
    input: String,
    given: usize,
}

/// The `act` calls being written, in the main conversation and in its agents.
#[derive(Debug, Default)]
pub struct ActStream {
    calls: Vec<Call>,
}

/// Whether the tool `name` is Lumo's `act`: Claude Code's name for it, or
/// the API providers' and local models' own.
pub fn is_act(name: &str) -> bool {
    name == "mcp__lumo__act" || name == "act"
}

impl ActStream {
    /// One line of Claude Code's stream; what it says about `act` calls.
    pub fn feed(&mut self, line: &Value) -> Vec<Streamed> {
        if line.get("type").and_then(Value::as_str) != Some("stream_event") {
            return Vec::new();
        }
        let parent = line.get("parent_tool_use_id").and_then(Value::as_str).unwrap_or("");
        self.feed_event(parent, &line["event"])
    }

    /// One event of the Messages API's stream (of the agent `parent`'s, "" for the main conversation).
    pub fn feed_event(&mut self, parent: &str, event: &Value) -> Vec<Streamed> {
        let at = (parent.to_string(), event["index"].as_u64().unwrap_or(0));
        match event["type"].as_str() {
            Some("message_start") => {
                self.calls.retain(|c| c.at.0 != at.0);
                Vec::new()
            }
            Some("content_block_start") => {
                self.calls.retain(|c| c.at != at);
                let block = &event["content_block"];
                if block["type"] == "tool_use" && block["name"].as_str().is_some_and(is_act) {
                    let key = block["id"].as_str().unwrap_or("").to_string();
                    self.calls.push(Call { at, key, ..Call::default() });
                }
                Vec::new()
            }
            Some("content_block_delta") if event["delta"]["type"] == "input_json_delta" => {
                let Some(call) = self.calls.iter_mut().find(|c| c.at == at) else { return Vec::new() };
                call.input.push_str(event["delta"]["partial_json"].as_str().unwrap_or(""));
                let whole = whole_actions(&call.input);
                let out = whole
                    .into_iter()
                    .enumerate()
                    .skip(call.given)
                    .map(|(index, item)| Streamed::Item { key: call.key.clone(), index, item })
                    .collect::<Vec<_>>();
                call.given += out.len();
                out
            }
            Some("content_block_stop") => {
                let Some(pos) = self.calls.iter().position(|c| c.at == at) else { return Vec::new() };
                let call = self.calls.remove(pos);
                let mut out: Vec<Streamed> = Vec::new();
                // What the last piece closed, if the pieces said nothing more.
                if let Ok(v) = serde_json::from_str::<Value>(&call.input) {
                    let items = v["actions"].as_array().cloned().unwrap_or_default();
                    for (index, item) in items.into_iter().enumerate().skip(call.given) {
                        out.push(Streamed::Item { key: call.key.clone(), index, item });
                    }
                }
                out.push(Streamed::End { key: call.key });
                out
            }
            _ => Vec::new(),
        }
    }
}

/// A call being written in an OpenAI chat completion's stream.
#[derive(Debug, Default)]
struct Piecewise {
    index: Option<u64>,
    id: String,
    key: String,
    act: bool,
    arguments: String,
    given: usize,
}

/// Reads the `act` calls of a model's stream line by line, as they come:
/// the Messages API's events (Anthropic) and the chat completions' chunks
/// (OpenAI, Google AI, OpenRouter, the local models' servers).
#[derive(Debug, Default)]
pub struct Lines {
    messages: ActStream,
    calls: Vec<Piecewise>,
}

/// Calls with no id of their own, numbered: one count for every stream, so
/// that two of them never share a key (computer.rs `streamed`).
static UNNAMED: AtomicU64 = AtomicU64::new(0);

impl Lines {
    /// One line of the stream (`data: {…}`); what it says about `act` calls.
    pub fn line(&mut self, line: &str) -> Vec<Streamed> {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Vec::new() };
        // Most lines are text: only those that may be about a call are read.
        let maybe = ["tool", "input_json", "content_block_stop", "message_start", "finish_reason"];
        if !maybe.iter().any(|m| data.contains(m)) {
            return Vec::new();
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { return Vec::new() };
        if v.get("choices").is_none() && v.get("type").and_then(Value::as_str).is_some() {
            return self.messages.feed_event("", &v);
        }
        self.chunk(&v)
    }

    /// One chunk of a chat completion.
    fn chunk(&mut self, v: &Value) -> Vec<Streamed> {
        let Some(choice) = v.pointer("/choices/0") else { return Vec::new() };
        let mut out = Vec::new();
        for piece in choice.pointer("/delta/tool_calls").and_then(Value::as_array).into_iter().flatten() {
            let index = piece["index"].as_u64();
            let id = piece["id"].as_str().filter(|id| !id.is_empty());
            // Its call: the one at its index (unless another id says it is a
            // new one), else the one of its id, else the last one.
            let at = match (index, id) {
                (Some(i), _) => self.calls.iter().rposition(|c| c.index == Some(i) && id.is_none_or(|id| c.id.is_empty() || c.id == id)),
                (None, Some(id)) => self.calls.iter().rposition(|c| c.id == id),
                (None, None) => self.calls.len().checked_sub(1),
            };
            let at = match at {
                Some(at) => at,
                None => {
                    let key = match id {
                        Some(id) => id.to_string(),
                        None => format!("act-{}", UNNAMED.fetch_add(1, Ordering::Relaxed) + 1),
                    };
                    self.calls.push(Piecewise { index, id: id.unwrap_or("").to_string(), key, ..Piecewise::default() });
                    self.calls.len() - 1
                }
            };
            let call = &mut self.calls[at];
            if let Some(name) = piece.pointer("/function/name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
                call.act = is_act(name);
            }
            match piece.pointer("/function/arguments") {
                Some(Value::String(more)) => call.arguments.push_str(more),
                // Some servers give the arguments whole, as an object.
                Some(whole @ Value::Object(_)) => call.arguments = whole.to_string(),
                _ => {}
            }
            if call.act {
                let whole = whole_actions(&call.arguments);
                for (index, item) in whole.into_iter().enumerate().skip(call.given) {
                    out.push(Streamed::Item { key: call.key.clone(), index, item });
                    call.given = index + 1;
                }
            }
        }
        if choice["finish_reason"].as_str().is_some() {
            for call in std::mem::take(&mut self.calls).into_iter().filter(|c| c.act) {
                if let Ok(v) = serde_json::from_str::<Value>(&call.arguments) {
                    for (index, item) in v["actions"].as_array().cloned().unwrap_or_default().into_iter().enumerate().skip(call.given) {
                        out.push(Streamed::Item { key: call.key.clone(), index, item });
                    }
                }
                out.push(Streamed::End { key: call.key });
            }
        }
        out
    }
}

/// `fut`, a model's stream for the chat `chat`, with Lumo reading its `act`
/// calls as they are written (computer.rs `streamed`), so each action can
/// start before the call is whole.
pub async fn reading<F: std::future::Future>(chat: &str, fut: F) -> F::Output {
    let chat = chat.to_string();
    let lines = std::sync::Mutex::new(Lines::default());
    let read: std::sync::Arc<dyn Fn(&str) + Send + Sync> = std::sync::Arc::new(move |line: &str| {
        let said = lines.lock().unwrap_or_else(|e| e.into_inner()).line(line);
        for s in said {
            crate::computer::streamed(&chat, s);
        }
    });
    lumo_local::transport::LINES.scope(read, fut).await
}

/// `fut` with no reader of the streams in it: an agent's turn within a
/// chat's, whose streams are not the chat's own.
pub async fn unread<F: std::future::Future>(fut: F) -> F::Output {
    let none: std::sync::Arc<dyn Fn(&str) + Send + Sync> = std::sync::Arc::new(|_: &str| {});
    lumo_local::transport::LINES.scope(none, fut).await
}

/// The whole objects of the `actions` array in `input`, a JSON object being
/// written: those whose closing brace has come. Nothing until `"actions"`
/// and its `[` have come; an action that doesn't read as JSON ends the list.
pub fn whole_actions(input: &str) -> Vec<Value> {
    let Some(start) = array_start(input) else { return Vec::new() };
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut from = None;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                if depth == 0 && b == b'{' {
                    from = Some(i);
                }
                depth += 1;
            }
            b'}' | b']' => {
                if depth == 0 {
                    // The array's own `]`: the list is over.
                    break;
                }
                depth -= 1;
                if depth == 0 && b == b'}' {
                    let Some(f) = from.take() else { break };
                    match serde_json::from_str::<Value>(&input[f..=i]) {
                        Ok(v) if v.is_object() => out.push(v),
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Where the inside of the top-level `"actions": [` starts, once it has come.
fn array_start(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut key_from: Option<usize> = None;
    let mut last_key: Option<&str> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => {
                    in_string = false;
                    if depth == 1 {
                        last_key = key_from.map(|f| &input[f..i]);
                    }
                }
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                key_from = Some(i + 1);
            }
            b'{' => depth += 1,
            b'[' if depth == 1 && last_key == Some("actions") => return Some(i + 1),
            b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn delta(parent: Option<&str>, index: u64, piece: &str) -> Value {
        json!({ "type": "stream_event", "parent_tool_use_id": parent, "event": { "type": "content_block_delta", "index": index, "delta": { "type": "input_json_delta", "partial_json": piece } } })
    }

    fn start(parent: Option<&str>, index: u64, name: &str, id: &str) -> Value {
        json!({ "type": "stream_event", "parent_tool_use_id": parent, "event": { "type": "content_block_start", "index": index, "content_block": { "type": "tool_use", "id": id, "name": name, "input": {} } } })
    }

    fn stop(parent: Option<&str>, index: u64) -> Value {
        json!({ "type": "stream_event", "parent_tool_use_id": parent, "event": { "type": "content_block_stop", "index": index } })
    }

    #[test]
    fn each_action_is_handed_on_as_soon_as_it_is_whole() {
        let mut s = ActStream::default();
        assert!(s.feed(&start(None, 1, "mcp__lumo__act", "toolu_1")).is_empty());
        assert!(s.feed(&delta(None, 1, r#"{"actions": [{"action": "left_cl"#)).is_empty());
        let got = s.feed(&delta(None, 1, r#"ick", "coordinate": [10, 20]}, {"action": "key", "text": "ctrl+a"#));
        assert_eq!(got, [Streamed::Item { key: "toolu_1".into(), index: 0, item: json!({ "action": "left_click", "coordinate": [10, 20] }) }]);
        // A brace or a bracket inside a text is text.
        let got = s.feed(&delta(None, 1, r#""}, {"action": "type", "text": "a {b} [c] \"}\""}"#));
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], Streamed::Item { key: "toolu_1".into(), index: 2, item: json!({ "action": "type", "text": "a {b} [c] \"}\"" }) });
        assert!(s.feed(&delta(None, 1, r#"]}"#)).is_empty());
        assert_eq!(s.feed(&stop(None, 1)), [Streamed::End { key: "toolu_1".into() }]);
    }

    #[test]
    fn only_lumos_act_is_read_and_each_agent_apart() {
        let mut s = ActStream::default();
        s.feed(&start(None, 0, "mcp__lumo__left_click", "toolu_x"));
        assert!(s.feed(&delta(None, 0, r#"{"actions": [{"action": "key", "text": "a"}]}"#)).is_empty());
        // A subagent's act, written while the main conversation writes its own.
        s.feed(&start(Some("toolu_agent"), 0, "mcp__lumo__act", "toolu_sub"));
        s.feed(&start(None, 2, "mcp__lumo__act", "toolu_main"));
        let sub = s.feed(&delta(Some("toolu_agent"), 0, r#"{"actions":[{"action":"key","text":"Return"}"#));
        let main = s.feed(&delta(None, 2, r#"{"actions":[{"action":"type","text":"hi"}"#));
        assert!(matches!(&sub[..], [Streamed::Item { key, .. }] if key == "toolu_sub"));
        assert!(matches!(&main[..], [Streamed::Item { key, .. }] if key == "toolu_main"));
    }

    #[test]
    fn nothing_comes_before_the_actions_array_and_its_end_ends_the_list() {
        assert!(whole_actions(r#"{"note": "{\"action\": 1}", "act"#).is_empty());
        assert!(whole_actions(r#"{"other": [{"action": "key"}], "actions": "#).is_empty());
        assert_eq!(whole_actions(r#"{"other": [{"a": 1}], "actions": [{"action": "key", "text": "x"}], "z": [{"b": 2}]}"#).len(), 1);
        assert_eq!(whole_actions(r#"{"actions":[{"action":"left_click_drag","start_coordinate":[1,2],"coordinate":[3,4]},{"action":"#).len(), 1);
    }

    #[test]
    fn a_call_whose_last_piece_closed_everything_still_gives_every_action() {
        let mut s = ActStream::default();
        s.feed(&start(None, 0, "mcp__lumo__act", "t"));
        // Claude Code may send the input in one piece, at the end.
        let mut got = s.feed(&delta(None, 0, r#"{"actions":[{"action":"key","text":"a"},{"action":"key","text":"b"}]}"#));
        got.extend(s.feed(&stop(None, 0)));
        assert_eq!(got.len(), 3);
        assert_eq!(got[2], Streamed::End { key: "t".into() });
    }

    fn data(v: Value) -> String {
        format!("data: {v}")
    }

    #[test]
    fn the_messages_api_stream_is_read_too() {
        let mut l = Lines::default();
        let mut got = Vec::new();
        for line in [
            data(json!({ "type": "message_start", "message": {} })),
            data(json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "act", "input": {} } })),
            data(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"actions\": [{\"action\": \"key\", \"text\": \"ctrl+a\"}, {\"act" } })),
            data(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Ciao" } })),
            data(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "ion\": \"type\", \"text\": \"x\"}]}" } })),
            data(json!({ "type": "content_block_stop", "index": 1 })),
        ] {
            got.extend(l.line(&line));
        }
        assert_eq!(got[0], Streamed::Item { key: "toolu_1".into(), index: 0, item: json!({ "action": "key", "text": "ctrl+a" }) });
        assert_eq!(got[1], Streamed::Item { key: "toolu_1".into(), index: 1, item: json!({ "action": "type", "text": "x" }) });
        assert_eq!(got[2], Streamed::End { key: "toolu_1".into() });
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn a_chat_completion_stream_hands_each_action_on_as_it_is_written() {
        let mut l = Lines::default();
        let piece = |index: u64, id: Option<&str>, name: Option<&str>, args: &str| {
            let mut call = json!({ "index": index, "function": { "arguments": args } });
            if let Some(id) = id {
                call["id"] = json!(id);
            }
            if let Some(name) = name {
                call["function"]["name"] = json!(name);
            }
            data(json!({ "choices": [{ "delta": { "tool_calls": [call] }, "finish_reason": null }] }))
        };
        assert!(l.line(&piece(0, Some("c0"), Some("screenshot"), "{}")).is_empty(), "another tool");
        assert!(l.line(&piece(1, Some("c1"), Some("act"), "{\"actions\": [{\"action\": \"left_click\", ")).is_empty());
        let got = l.line(&piece(1, None, None, "\"coordinate\": [5, 6]}, {\"action\": \"type\""));
        assert_eq!(got, [Streamed::Item { key: "c1".into(), index: 0, item: json!({ "action": "left_click", "coordinate": [5, 6] }) }]);
        assert!(l.line(&data(json!({ "choices": [{ "delta": { "content": "x" }, "finish_reason": null }] }))).is_empty());
        let got = l.line(&piece(1, None, None, ", \"text\": \"ciao\"}]}"));
        assert_eq!(got, [Streamed::Item { key: "c1".into(), index: 1, item: json!({ "action": "type", "text": "ciao" }) }]);
        let end = l.line(&data(json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] })));
        assert_eq!(end, [Streamed::End { key: "c1".into() }]);
        assert!(l.line("data: [DONE]").is_empty() && l.line(": ping").is_empty());
    }

    #[test]
    fn arguments_given_whole_and_calls_without_an_id_still_count() {
        let mut l = Lines::default();
        // Google's way: a call whole in one chunk, no index; the end with it.
        let whole = data(json!({ "choices": [{ "delta": { "tool_calls": [{ "id": "", "function": { "name": "act", "arguments": "{\"actions\":[{\"action\":\"key\",\"text\":\"Return\"}]}" } }] }, "finish_reason": "stop" }] }));
        let got = l.line(&whole);
        let Streamed::Item { key, .. } = &got[0] else { panic!("{got:?}") };
        assert_eq!(got[0], Streamed::Item { key: key.clone(), index: 0, item: json!({ "action": "key", "text": "Return" }) });
        assert_eq!(got[1], Streamed::End { key: key.clone() });
        // Another chat's stream: its call isn't this one, though neither has an id.
        let other = Lines::default().line(&whole);
        assert!(matches!(&other[0], Streamed::Item { key: k, .. } if k != key), "{other:?}");
        // Arguments as an object, at an index another id had: a new call.
        let mut l = Lines::default();
        l.line(&data(json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "a", "function": { "name": "act", "arguments": "" } }] } }] })));
        let got = l.line(&data(json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "b", "function": { "name": "act", "arguments": { "actions": [{ "action": "wait", "duration": 1 }] } } }] } }] })));
        assert_eq!(got, [Streamed::Item { key: "b".into(), index: 0, item: json!({ "action": "wait", "duration": 1 }) }]);
    }
}
