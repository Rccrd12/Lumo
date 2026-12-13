// The lines of an answer streamed as server-sent events (the OpenAI API's
// chat completions, as Ollama, LM Studio and llama.cpp send them), the tool
// calls put back together from their pieces, and `<think>` / `<thought>` blocks taken out.

use serde_json::{json, Value};

/// One server-sent event line.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// `data: [DONE]`: the answer is complete. Some servers (LM Studio) keep
    /// the connection open after it, so the stream ends here, not at its close.
    Done,
    /// A piece of the answer's text.
    Text(String),
    /// Pieces of tool calls, each with its `index` (the OpenAI API streams a
    /// call's arguments in pieces; Ollama sends each call whole), and the
    /// text that came in the same piece, before them (Ollama, and a server
    /// that decodes several tokens at once, send the last words with the
    /// call): empty when none did.
    Calls(Vec<Value>, String),
    /// What the request and its answer took, in tokens (the last event, with
    /// `stream_options.include_usage`).
    Usage(u64),
    /// A piece of the model's reasoning (`reasoning_content`, Ollama's
    /// `reasoning`), never shown: it only says the model is thinking.
    Reasoning,
    /// An error event.
    Error(String),
    /// How far the server has read the prompt (llama.cpp's and Mantissa's
    /// `prompt_progress`, sent when the request asks with `return_progress`):
    /// `read` of `total` tokens, `cache` of them already held, in `ms`.
    Progress { read: u64, total: u64, cache: u64, ms: u64 },
}

/// Whether an event line says the answer is over (`finish_reason` set): only
/// the usage chunk and `[DONE]` may follow.
pub fn finish_reason(line: &str) -> bool {
    finish_reason_of(line).is_some()
}

/// The reason an event line says the answer ended ("stop", "length"…), read
/// from its own field: the same word in the text or a tool's arguments is not it.
pub fn finish_reason_of(line: &str) -> Option<String> {
    let payload = line.strip_prefix("data:").map(str::trim_start)?;
    if !payload.contains("finish_reason") {
        return None;
    }
    let json = serde_json::from_str::<Value>(payload).ok()?;
    json.pointer("/choices/0/finish_reason").and_then(Value::as_str).map(str::to_string)
}

/// One server-sent event line, or None for anything else (other lines, a
/// delta without content).
pub fn parse_sse_line(line: &str) -> Option<Event> {
    let payload = line.strip_prefix("data:")?.trim_start();
    if payload == "[DONE]" {
        return Some(Event::Done);
    }
    let json: Value = serde_json::from_str(payload).ok()?;
    if let Some(msg) = json.pointer("/error/message").and_then(Value::as_str) {
        return Some(Event::Error(msg.to_string()));
    }
    // LM Studio and llama.cpp also say it as `{"error": "…"}`.
    if let Some(error) = json.get("error").filter(|e| !e.is_null()) {
        return Some(Event::Error(error.as_str().map(str::to_string).unwrap_or_default()));
    }
    // The prompt read so far: a chunk with nothing of the answer in it.
    if let Some(p) = json.get("prompt_progress").filter(|p| p.is_object()) {
        let n = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0).map(|v| v as u64);
        if let (Some(read), Some(total)) = (n("processed"), n("total")) {
            let read = read.min(total);
            return Some(Event::Progress { read, total, cache: n("cache").unwrap_or(0).min(read), ms: n("time_ms").unwrap_or(0) });
        }
        return None;
    }
    // What the answer says comes first: the calls and the text of a chunk
    // that also carries the usage (vLLM's continuous usage, a server that
    // ends with both) are read all the same; `usage_of` reads its usage.
    if let Some(delta) = json.pointer("/choices/0/delta") {
        let text = delta.get("content").and_then(Value::as_str).filter(|s| !s.is_empty());
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array).filter(|c| !c.is_empty()) {
            return Some(Event::Calls(calls.clone(), text.unwrap_or_default().to_string()));
        }
        if let Some(text) = text {
            return Some(Event::Text(text.to_string()));
        }
        if ["reasoning_content", "reasoning"].iter().any(|k| delta.get(*k).and_then(Value::as_str).is_some_and(|r| !r.is_empty())) {
            return Some(Event::Reasoning);
        }
    }
    json.pointer("/usage/total_tokens").and_then(Value::as_u64).map(Event::Usage)
}

/// The tokens an event line says the request and its answer took, whatever
/// else it carries.
pub fn usage_of(line: &str) -> Option<u64> {
    let payload = line.strip_prefix("data:").map(str::trim_start)?;
    if !payload.contains("total_tokens") {
        return None;
    }
    let json = serde_json::from_str::<Value>(payload).ok()?;
    json.pointer("/usage/total_tokens").and_then(Value::as_u64)
}

/// What an event line's `usage` says of the tokens, whatever else it carries:
/// the model made (`completion_tokens`), of which reasoning
/// (`completion_tokens_details.reasoning_tokens`), and the prompt it read
/// (`prompt_tokens`), of which its cache already held some
/// (`prompt_tokens_details.cached_tokens`). With them, llama.cpp's and
/// Mantissa's `timings`: the tokens it really read (`prompt_n`) and in how
/// many milliseconds (`prompt_ms`). None when it has no `completion_tokens`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsageCounts {
    pub completion: u64,
    pub reasoning: Option<u64>,
    pub prompt: Option<u64>,
    pub cached: Option<u64>,
    pub read: Option<(u64, f64)>,
}

impl UsageCounts {
    /// The tokens of the prompt the server read this time, without what its
    /// cache held, and whether it said so; else the whole prompt.
    pub fn prompt_read(&self) -> Option<(u64, bool)> {
        if let Some((n, _)) = self.read {
            return Some((n, true));
        }
        let whole = self.prompt?;
        Some(match self.cached {
            Some(cached) => (whole.saturating_sub(cached), true),
            None => (whole, false),
        })
    }
}

pub fn usage_counts(line: &str) -> Option<UsageCounts> {
    let payload = line.strip_prefix("data:").map(str::trim_start)?;
    if !payload.contains("completion_tokens") {
        return None;
    }
    let json = serde_json::from_str::<Value>(payload).ok()?;
    let usage = json.get("usage")?;
    Some(UsageCounts {
        completion: usage.get("completion_tokens").and_then(Value::as_u64)?,
        reasoning: usage.pointer("/completion_tokens_details/reasoning_tokens").and_then(Value::as_u64),
        prompt: usage.get("prompt_tokens").and_then(Value::as_u64),
        cached: usage.pointer("/prompt_tokens_details/cached_tokens").and_then(Value::as_u64),
        read: json.get("timings").and_then(|t| {
            let n = t.get("prompt_n").and_then(Value::as_u64)?;
            let ms = t.get("prompt_ms").and_then(Value::as_f64).filter(|ms| ms.is_finite() && *ms >= 0.0)?;
            Some((n, ms))
        }),
    })
}

/// The tool calls of an answer, put together from their pieces: each one's
/// id, name and arguments (a JSON text), in order.
#[derive(Default)]
pub struct CallParts {
    pub calls: Vec<Value>,
    /// For each `index` the server gave, the call its pieces go to now.
    slots: Vec<(u64, usize)>,
}

/// The most calls one answer is put together from.
const MAX_CALLS: usize = 65;

impl CallParts {
    pub fn feed(&mut self, pieces: &[Value]) {
        for piece in pieces {
            let id = piece["id"].as_str().filter(|id| !id.is_empty());
            let name = piece.pointer("/function/name").and_then(Value::as_str).filter(|n| !n.is_empty());
            let at = match piece["index"].as_u64() {
                Some(index) => match self.slots.iter().find(|(i, _)| *i == index).map(|(_, at)| *at) {
                    // Another id at an index already taken is another call:
                    // Ollama, before it numbered them, sent every call whole
                    // with index 0.
                    Some(at) if id.is_some_and(|id| self.calls[at]["id"].as_str().is_some_and(|had| !had.is_empty() && had != id)) => self.start(Some(index)),
                    Some(at) => Some(at),
                    None => self.start(Some(index)),
                },
                // No index: a piece of a call already begun goes on with it
                // (by its id, or the last one when it has neither id nor
                // name); any other is a call of its own.
                None => match id {
                    Some(id) => self.calls.iter().position(|c| c["id"] == id).or_else(|| self.start(None)),
                    None if name.is_none() => self.calls.len().checked_sub(1),
                    None => self.start(None),
                },
            };
            let Some(at) = at else { continue };
            let call = &mut self.calls[at];
            if let Some(id) = id {
                call["id"] = json!(id);
            }
            if let (Some(name), Some(Value::String(had))) = (name, call.get_mut("name")) {
                // A name sent again whole with each piece is said once.
                if had != name {
                    had.push_str(name);
                }
            }
            match piece.pointer("/function/arguments") {
                Some(Value::String(more)) => {
                    if let Some(Value::String(had)) = call.get_mut("arguments") {
                        had.push_str(more);
                    }
                }
                // Some servers send the arguments as an object.
                Some(v @ Value::Object(_)) => call["arguments"] = json!(v.to_string()),
                _ => {}
            }
        }
    }

    /// A new call, for the server's `index` from now on. None past MAX_CALLS.
    fn start(&mut self, index: Option<u64>) -> Option<usize> {
        if self.calls.len() >= MAX_CALLS {
            return None;
        }
        self.calls.push(json!({ "id": "", "name": "", "arguments": "" }));
        let at = self.calls.len() - 1;
        if let Some(index) = index {
            self.slots.retain(|(i, _)| *i != index);
            self.slots.push((index, at));
        }
        Some(at)
    }

    /// The bytes of the calls so far, their names and arguments.
    pub fn size(&self) -> usize {
        self.calls.iter().flat_map(|c| [&c["name"], &c["arguments"]]).filter_map(Value::as_str).map(str::len).sum()
    }

    pub fn done(self) -> Vec<Value> {
        self.calls.into_iter().filter(|c| c["name"].as_str().is_some_and(|n| !n.is_empty())).collect()
    }
}

/// The tags a model writes its reasoning between, in the text itself:
/// `<think>` (DeepSeek-R1, Qwen) and `<thought>` (Gemma through Google AI).
const THINKING_TAGS: [(&str, &str); 2] = [("<think>", "</think>"), ("<thought>", "</thought>")];

/// The first reasoning block that opens in `text`: where, and its tags.
fn first_opening(text: &str) -> Option<(usize, &'static str, &'static str)> {
    THINKING_TAGS.iter().filter_map(|(open, close)| text.find(open).map(|at| (at, *open, *close))).min_by_key(|(at, _, _)| *at)
}

/// Removes finished reasoning blocks (`<think>…</think>`, `<thought>…</thought>`).
pub fn filter_thinking_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, open, close)) = first_opening(rest) {
        let Some(len) = rest[start + open.len()..].find(close) else { break };
        out.push_str(&rest[..start]);
        rest = &rest[start + open.len() + len + close.len()..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// For the text shown while streaming: finished blocks go, and so does
/// everything after a block that has not been closed yet.
pub fn progressive_filter(text: &str) -> String {
    let cleaned = filter_thinking_blocks(text);
    match first_opening(&cleaned) {
        Some((at, _, _)) => cleaned[..at].trim().to_string(),
        None => cleaned,
    }
}

/// `text` as it streams in, without the start of a reasoning tag it may end
/// with (`<thi`), which the next piece may make a block: never shown halfway.
pub fn without_half_tag(text: &str) -> &str {
    let half = THINKING_TAGS.iter().flat_map(|(open, _)| (1..open.len()).map(|n| &open[..n])).filter(|part| text.ends_with(part)).map(str::len).max();
    match half {
        Some(n) => text[..text.len() - n].trim_end(),
        None => text,
    }
}

/// How Lumo's notes to the model open ("(Lumo's note, not shown to the
/// user: …)", local_chat.rs and plan.rs), with either apostrophe.
const NOTES: [&str; 2] = ["(Lumo's note", "(Lumo’s note"];

/// Where the note that opens at `start` of `text` ends: at its closing
/// parenthesis, else at the first ".)" after it, else at the end (a note
/// still being written).
fn note_end(text: &str, start: usize) -> usize {
    let mut depth = 0usize;
    for (i, c) in text[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return start + i + 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    text[start..].find(".)").map_or(text.len(), |at| start + at + 2)
}

/// `text` without Lumo's notes that a model wrote again in its answer,
/// having seen them in the conversation: never shown to the user. A note
/// not closed yet goes with what follows it.
pub fn without_notes(text: &str) -> String {
    let first = |t: &str| NOTES.iter().filter_map(|n| t.find(n)).min();
    if first(text).is_none() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = first(rest) {
        let before = &rest[..start];
        let kept = before.trim_end();
        out.push_str(kept);
        let after = &rest[note_end(rest, start)..];
        // What was around the note stays apart as it was: by the space before it, or the one after.
        let gap = if before.len() > kept.len() { &before[kept.len()..] } else { &after[..after.len() - after.trim_start().len()] };
        rest = after.trim_start();
        if !out.is_empty() && !rest.is_empty() && first(rest) != Some(0) {
            out.push_str(if gap.is_empty() { " " } else { gap });
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `text` as it streams in, without the start of a note it may end with
/// (`(Lumo's no`), which the next piece may make one: never shown halfway.
pub fn without_half_note(text: &str) -> &str {
    let half = NOTES.iter().flat_map(|note| note.char_indices().skip(1).map(|(n, _)| &note[..n])).filter(|part| text.ends_with(part)).map(str::len).max();
    match half {
        Some(n) => text[..text.len() - n].trim_end(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lumo_s_notes_a_model_writes_again_are_never_shown() {
        let note = "(Lumo's note, not shown to the user: tools called for this answer: browser_open, web_search \"a (b)\", browser_close.)";
        // At the start, glued to the answer, as a small model copies it.
        assert_eq!(without_notes(&format!("{note}Let me check the buttons.")), "Let me check the buttons.");
        assert_eq!(without_notes(&format!("{note}\n\nLet me check.")), "Let me check.");
        // Between two paragraphs, and at the end.
        assert_eq!(without_notes(&format!("Done.\n\n{note}\n\nNext.")), "Done.\n\nNext.");
        assert_eq!(without_notes(&format!("Found it.\n\n{note}")), "Found it.");
        // Two in a row, and the curly apostrophe.
        assert_eq!(without_notes(&format!("{note} {note}Ok")), "Ok");
        assert_eq!(without_notes("(Lumo’s note, not shown to the user: x.) Ok"), "Ok");
        // Still being written: it and what may follow go.
        assert_eq!(without_notes("Ok. (Lumo's note, not shown to the user: tools called for"), "Ok.");
        // A parenthesis left open inside: the note ends at its ".)".
        assert_eq!(without_notes("(Lumo's note: web_search \"a (b\".) Ok"), "Ok");
        // Nothing else is touched.
        assert_eq!(without_notes("A (note) of mine.\n"), "A (note) of mine.\n");
        assert_eq!(without_notes(note), "");
        // While streaming, the start of one waits.
        assert_eq!(without_half_note("Ok. (Lumo's no"), "Ok.");
        assert_eq!(without_half_note("Ok. (L"), "Ok.");
        assert_eq!(without_half_note("Ok. (Lumo’"), "Ok.");
        assert_eq!(without_half_note("Ok. (Luca"), "Ok. (Luca");
    }

    #[test]
    fn content_and_tool_calls_are_taken_from_the_event_stream() {
        let text = |s: &str| Some(Event::Text(s.into()));
        let line = r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#;
        assert_eq!(parse_sse_line(line), text("Hel"));
        let line = r#"data:{"choices":[{"delta":{"content":"lo"}}]}"#;
        assert_eq!(parse_sse_line(line), text("lo"));
        assert_eq!(parse_sse_line("data: [DONE]"), Some(Event::Done));
        assert!(finish_reason(r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#));
        // The reason is its own field's, not a word of the text.
        assert_eq!(finish_reason_of(r#"data: {"choices":[{"delta":{"content":"length"},"finish_reason":"stop"}]}"#).as_deref(), Some("stop"));
        assert_eq!(finish_reason_of(r#"data: {"choices":[{"delta":{},"finish_reason":"length"}]}"#).as_deref(), Some("length"));

        assert!(!finish_reason(r#"data: {"choices":[{"delta":{"content":"x"},"finish_reason":null}]}"#));
        assert_eq!(parse_sse_line(""), None);
        assert_eq!(parse_sse_line(": keep-alive"), None);
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#), None);
        // Reasoning only says the model is thinking (LM Studio's field, then Ollama's).
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"content":null,"reasoning_content":"x"}}]}"#), Some(Event::Reasoning));
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"content":"","reasoning":"x"}}]}"#), Some(Event::Reasoning));
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"content":""}}]}"#), None);
        // The last event says what the request and its answer took.
        assert_eq!(parse_sse_line(r#"data: {"choices":[],"usage":{"prompt_tokens":1200,"completion_tokens":34,"total_tokens":1234}}"#), Some(Event::Usage(1234)));
        assert_eq!(parse_sse_line("data: not json"), None);
        assert_eq!(parse_sse_line(r#"data: {"error":{"message":"out of memory"}}"#), Some(Event::Error("out of memory".into())));
        let line = r#"data: {"choices":[{"delta":{"content":"","tool_calls":[{"index":0,"id":"c1","function":{"name":"set_timer"}}]}}]}"#;
        assert!(matches!(parse_sse_line(line), Some(Event::Calls(c, t)) if c.len() == 1 && t.is_empty()));
        // The last words in the same piece as the call are kept with it.
        let line = r#"data: {"choices":[{"delta":{"content":" uno per uno.","tool_calls":[{"index":0,"id":"c1","function":{"name":"workspace_read"}}]}}]}"#;
        assert!(matches!(parse_sse_line(line), Some(Event::Calls(c, t)) if c.len() == 1 && t == " uno per uno."));
    }

    #[test]
    fn a_tool_call_streamed_in_pieces_is_put_back_together() {
        let mut parts = CallParts::default();
        parts.feed(&[json!({"index":0,"id":"c1","function":{"name":"set_","arguments":""}})]);
        parts.feed(&[json!({"index":0,"function":{"name":"timer","arguments":"{\"min"}})]);
        parts.feed(&[json!({"index":0,"function":{"arguments":"utes\":5}"}}), json!({"index":1,"function":{"name":"listen","arguments":{"source":"x"}}})]);
        // A piece without a name is no call.
        parts.feed(&[json!({"index":2,"function":{"arguments":"{}"}})]);
        let calls = parts.done();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], json!({"id":"c1","name":"set_timer","arguments":"{\"minutes\":5}"}));
        assert_eq!(calls[1]["name"], "listen");
        assert_eq!(calls[1]["arguments"], r#"{"source":"x"}"#);
    }

    #[test]
    fn finished_thinking_blocks_go_and_an_open_one_hides_what_follows() {
        assert_eq!(filter_thinking_blocks("<think>hmm</think>\n\nThe answer."), "The answer.");
        assert_eq!(filter_thinking_blocks("a<think>x</think>b<think>y</think>c"), "abc");
        assert_eq!(filter_thinking_blocks("plain"), "plain");
        // Streaming: nothing of an unfinished block shows.
        assert_eq!(progressive_filter("Sure. <think>let me think"), "Sure.");
        assert_eq!(progressive_filter("<think>still thinking"), "");
        assert_eq!(progressive_filter("<think>done</think>Visible <think>again"), "Visible");
        // A tag that is only half written is not a block yet, but while the
        // answer streams in it isn't shown until it is one or isn't.
        assert_eq!(progressive_filter("text <thi"), "text <thi");
        assert_eq!(without_half_tag("text <thi"), "text");
        assert_eq!(without_half_tag("text <thou"), "text");
        assert_eq!(without_half_tag("text <"), "text");
        assert_eq!(without_half_tag("a <b"), "a <b");
        assert_eq!(without_half_tag("text"), "text");
    }

    #[test]
    fn a_chunk_with_the_usage_keeps_its_calls_and_text() {
        let calls = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"set_timer","arguments":"{}"}}]}}],"usage":{"total_tokens":120}}"#;
        assert!(matches!(parse_sse_line(calls), Some(Event::Calls(c, _)) if c.len() == 1));
        assert_eq!(usage_of(calls), Some(120));
        let text = r#"data: {"choices":[{"delta":{"content":"Ciao"}}],"usage":{"total_tokens":121}}"#;
        assert_eq!(parse_sse_line(text), Some(Event::Text("Ciao".into())));
        assert_eq!(usage_of(text), Some(121));
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"content":""}}],"usage":{"total_tokens":122}}"#), Some(Event::Usage(122)));
        assert_eq!(usage_of(r#"data: {"choices":[{"delta":{"content":"total_tokens"}}]}"#), None);
    }

    #[test]
    fn the_prompt_read_so_far_is_its_own_event() {
        let line = r#"data: {"choices":[{"index":0,"delta":{}}],"prompt_progress":{"total":8772,"cache":120,"processed":3618,"time_ms":15012}}"#;
        assert_eq!(parse_sse_line(line), Some(Event::Progress { read: 3618, total: 8772, cache: 120, ms: 15012 }));
        // No more read than there is, no more held than read; none without its two counts.
        let over = r#"data: {"choices":[],"prompt_progress":{"total":100,"cache":500,"processed":900}}"#;
        assert_eq!(parse_sse_line(over), Some(Event::Progress { read: 100, total: 100, cache: 100, ms: 0 }));
        assert_eq!(parse_sse_line(r#"data: {"choices":[],"prompt_progress":{"processed":5}}"#), None);
    }

    #[test]
    fn the_usage_says_the_tokens_made_their_reasoning_and_the_prompt() {
        let end = r#"data: {"choices":[],"usage":{"prompt_tokens":1840,"completion_tokens":870,"total_tokens":2710,"completion_tokens_details":{"reasoning_tokens":412}}}"#;
        let counts = usage_counts(end).unwrap();
        assert_eq!(counts, UsageCounts { completion: 870, reasoning: Some(412), prompt: Some(1840), cached: None, read: None });
        assert_eq!(counts.prompt_read(), Some((1840, false)), "nothing said of a cache: the whole prompt");
        assert_eq!(usage_counts(r#"data: {"choices":[],"usage":{"completion_tokens":3}}"#), Some(UsageCounts { completion: 3, reasoning: None, prompt: None, cached: None, read: None }));
        assert_eq!(usage_counts(r#"data: {"choices":[{"delta":{"content":"completion_tokens"}}]}"#), None);
    }

    #[test]
    fn the_prompt_read_is_what_the_cache_did_not_hold_by_the_server_s_own_clock() {
        // Mantissa's and llama.cpp's last chunk: OpenAI's cached_tokens, and timings.
        let end = r#"data: {"choices":[],"usage":{"prompt_tokens":106198,"completion_tokens":900,"total_tokens":107098,"prompt_tokens_details":{"cached_tokens":104000}},"timings":{"cache_n":104000,"prompt_n":2198,"prompt_ms":915.8}}"#;
        let counts = usage_counts(end).unwrap();
        assert_eq!(counts.read, Some((2198, 915.8)));
        assert_eq!(counts.prompt_read(), Some((2198, true)));
        // cached_tokens alone (OpenAI's own field).
        let openai = r#"data: {"choices":[],"usage":{"prompt_tokens":5000,"completion_tokens":9,"prompt_tokens_details":{"cached_tokens":4000}}}"#;
        assert_eq!(usage_counts(openai).unwrap().prompt_read(), Some((1000, true)));
    }

    #[test]
    fn calls_all_numbered_0_or_not_numbered_stay_apart() {
        // Ollama before it numbered them: each call whole, every one index 0.
        let mut parts = CallParts::default();
        parts.feed(&[
            json!({"index":0,"id":"a","function":{"name":"set_timer","arguments":"{\"minutes\":1}"}}),
            json!({"index":0,"id":"b","function":{"name":"listen","arguments":"{}"}}),
        ]);
        let calls = parts.done();
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0]["name"].as_str(), calls[1]["name"].as_str()), (Some("set_timer"), Some("listen")));
        assert_eq!(calls[0]["arguments"], "{\"minutes\":1}");
        // No index at all: each call of its own, and its pieces go on with it.
        let mut parts = CallParts::default();
        parts.feed(&[json!({"id":"a","function":{"name":"set_timer","arguments":"{\"min"}})]);
        parts.feed(&[json!({"function":{"arguments":"utes\":2}"}})]);
        parts.feed(&[json!({"id":"b","function":{"name":"listen","arguments":"{}"}})]);
        let calls = parts.done();
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0]["name"].as_str(), calls[0]["arguments"].as_str()), (Some("set_timer"), Some("{\"minutes\":2}")));
        assert_eq!(calls[1]["name"], "listen");
        // A name sent again with each piece of the same call is said once.
        let mut parts = CallParts::default();
        parts.feed(&[json!({"index":0,"id":"a","function":{"name":"set_timer","arguments":"{"}})]);
        parts.feed(&[json!({"index":0,"id":"a","function":{"name":"set_timer","arguments":"}"}})]);
        assert_eq!(parts.done(), [json!({"id":"a","name":"set_timer","arguments":"{}"})]);
    }

    #[test]
    fn gemmas_thought_blocks_go_too() {
        let gemma = "<thought>The user said \"Ciao\".\nPlan:\n1. Greet.</thought>Ciao! Come posso aiutarti oggi?";
        assert_eq!(filter_thinking_blocks(gemma), "Ciao! Come posso aiutarti oggi?");
        assert_eq!(progressive_filter("<thought>The user said"), "");
        assert_eq!(progressive_filter("<think>a</think>Yes <thought>b</thought>and no"), "Yes and no");
        assert_eq!(progressive_filter("Done. <thought>more"), "Done.");
    }
}
