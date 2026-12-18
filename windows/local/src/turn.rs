// One turn of the chat: the request, the answer, and as many rounds of tool
// calls as the model makes (up to `Rules::max_rounds`), with the checks that
// send a model back once when it got something wrong, and the reminders that
// keep its plan up to date (plan.rs). The app does what only it can through
// `Hooks`: shows the answer, runs the tools, loads more of them.

use std::future::Future;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::guard::{
    announces, answer_room, asks_change, call_input, claims_change, claims_done, claims_file, has_pictures, keep_last_pictures, pictures_in, pictures_message, without_images, without_pictures, written_call, KEEP_PICTURES, MAX_PICTURES, NO_PICTURES,
};
use crate::native::{calls_in_text, without_cut_call};
use crate::plan::{self, Plan};
use crate::sse::progressive_filter;
use crate::transport::{ask_whole, stream, Endpoint, Failure, Made, Seen};

/// The tool that loads more of Lumo's tools, by name (local_profile.rs).
pub const MORE: &str = "lumo_tools";

/// What the island says the answer is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// The model reads the prompt (streamed: until anything of the answer comes).
    Prompt,
    /// How far it has read it, when the server says (`return_progress`):
    /// `read` of `total` tokens, `cache` of them already held, in `ms`.
    Reading { read: u64, total: u64, cache: u64, ms: u64 },
    /// The model is at work, with nothing more said: it answers whole.
    Thinking,
    /// The model reasons (its reasoning stays hidden).
    Reasoning,
    /// The model writes a call of this tool.
    Calling(String),
    /// The server's engine dropped the request: asked again, `attempt` of `of`.
    Retrying { attempt: u8, of: u8 },
    /// The stream stopped halfway: the same request asked again whole, and
    /// nothing shows until the whole answer comes.
    Whole,
    /// The model got something wrong and is sent back once.
    Correcting(Correction),
}

/// Why the model is sent back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Correction {
    /// It wrote a tool call in its text instead of making it.
    Written,
    /// It said a file changed, or that it was done, and no tool did it. Its
    /// answer stays shown: what it says or does then comes under it.
    SaidDone,
    /// It stopped before the tool it announced, or left the change undone.
    Stopped,
}

/// How many times an engine that dropped a request is asked again.
const ENGINE_RETRIES: u8 = 3;

/// Tools loaded in the middle of a turn, and what the request carries from then on.
pub struct Loaded {
    /// The tools loaded (none when nothing asked for is in the catalog).
    pub wanted: Vec<String>,
    /// The request's `tools`, their names, and its system message.
    pub tools: Value,
    pub names: Vec<String>,
    pub system: String,
}

pub trait Hooks {
    /// The text of the answer so far, as the island shows it.
    fn shown(&mut self, text: &str);
    fn doing(&mut self, doing: Doing);
    /// What a request of the turn took, in tokens, as soon as the server says
    /// (each round of tools has its own): how full the context is now.
    fn used(&mut self, _tokens: u64) {}
    /// What the model made in this turn so far, every streamed round added
    /// up (the prompt's tokens: the last round's), and the seconds since the
    /// turn began: a few times a second while it streams (transport.rs `Seen::Made`).
    fn made(&mut self, _made: Made) {}
    /// How full the context is while a streamed request runs, before the
    /// server says at its end (`used`): the prompt as far as it is read, then
    /// the tokens the model makes on top of it. A few times a second at most.
    fn filling(&mut self, _now: Filling) {}
    /// The system message for a request with no tools (a model that refused them).
    fn without_tools(&mut self) -> String;
    /// More tools for `name` called with `input`: `lumo_tools`, or a tool of
    /// the catalog not loaded yet. None for a tool `offered` has, or none at all.
    fn load(&mut self, name: &str, input: &Value, offered: &[String]) -> Option<Loaded>;
    /// Every tool there is, for a model that made one up.
    fn known(&self) -> Vec<String>;
    /// Runs a tool: what it answered, and whether it failed.
    fn call(&mut self, name: &str, input: Value) -> impl Future<Output = (String, bool)> + Send;
    /// The screenshots the tools of the round just took (PNG, base64), in
    /// order, taken from the app: they go to the model after the round's answers.
    fn pictures(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Shows a plan Lumo made of a list in the answer (`update_plan`'s input),
    /// as if the model had called the tool with it.
    fn show_plan(&mut self, _input: &Value) {}
    /// While on, the tools called say nothing on the island: the model is
    /// putting its plan right after its answer, which stays as it was.
    fn hush(&mut self, _on: bool) {}
    /// The answer moved just now: a piece of the stream came (even one with
    /// nothing to show), a request went, a tool started or ended, and every
    /// WHOLE_HEARTBEAT while a whole answer is awaited. Called often: the app
    /// keeps it cheap (the island's sign of life).
    fn signal(&mut self) {}
}

/// How often a request answered whole (no stream: nothing comes until the
/// whole answer does, a minute or more on a slow model) says it is alive.
pub const WHOLE_HEARTBEAT: Duration = Duration::from_secs(10);

/// How full the context is, live (`Hooks::filling`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filling {
    /// The tokens it takes now.
    pub used: u64,
    /// The prompt's size is Lumo's guess (the server says it only at the
    /// end): about this many.
    pub estimate: bool,
    /// While the server reads the prompt (llama.cpp, Mantissa): how much of what
    /// it had to read is read, out of how much (`Progress::new_part`).
    pub reading: Option<(u64, u64)>,
}

/// Characters a token stands for, about, in Lumo's guesses (local_chat.rs's too).
const CHARS_PER_TOKEN: usize = 3;

/// The characters of a message the model reads as text: its words, its
/// calls' names and arguments. Not its pictures (base64, nothing like their tokens).
fn text_chars(message: &Value) -> usize {
    let content = match &message["content"] {
        Value::String(s) => s.len(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).map(str::len).sum(),
        _ => 0,
    };
    let calls: usize = message["tool_calls"].as_array().map_or(0, |c| c.iter().map(|c| c.pointer("/function/name").and_then(Value::as_str).map_or(0, str::len) + c.pointer("/function/arguments").and_then(Value::as_str).map_or(0, str::len)).sum());
    content + calls
}

/// About how many tokens the prompt of `body` takes: `known` tokens for its
/// first messages (the conversation as the server last counted it, and how
/// many messages that was), and a guess for the rest. With nothing known,
/// a guess for all of it, its tools included.
fn prompt_guess(body: &Value, known: Option<(u64, usize)>) -> u64 {
    let messages = body["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let (tokens, from) = known.unwrap_or_else(|| (body.get("tools").map_or(0, |t| (t.to_string().len() / CHARS_PER_TOKEN) as u64), 0));
    let rest: usize = messages.iter().skip(from).map(text_chars).sum();
    tokens + (rest / CHARS_PER_TOKEN) as u64
}

/// Lowers the request's `max_tokens` to what a context of `context` tokens
/// (0: not known) leaves past a prompt of about `taken` tokens (`answer_room`).
/// It is set for the turn's question alone: once the turn's tool results fill
/// the context it would ask more than is left, and a server that refuses an
/// answer longer than its room (Mantissa without `--fit-max-tokens`) refused
/// the request. Never raised; a request without one (Mantissa's: the server
/// fits the answer itself) gets none.
fn fit_answer(body: &mut Value, context: u64, taken: u64) {
    if context == 0 {
        return;
    }
    if let Some(asked) = body.get("max_tokens").and_then(Value::as_u64) {
        let room = answer_room(context, taken);
        if room < asked {
            body["max_tokens"] = json!(room);
        }
    }
}

/// What a turn goes by.
pub struct Rules<'a> {
    /// Names the server and the model, for what this session remembers of them.
    pub key: String,
    /// The user's question.
    pub query: &'a str,
    /// The chat has a workspace to work on copies in.
    pub workspace: bool,
    /// The tools that change a copy.
    pub changes: &'a [&'a str],
    pub max_rounds: usize,
    /// How long to wait before asking again a server whose engine failed.
    pub pause: Duration,
    /// The question as it goes to a model that doesn't see: what replaces it
    /// when the server refuses its pictures (a PDF's text where its pages
    /// went). None: the pictures are only taken out.
    pub text_only: Option<Value>,
    /// The chat's plan as an earlier turn left it, when it isn't done.
    pub plan: Option<Plan>,
    /// The tokens the conversation took as the server last said, before this
    /// turn's message (its last message): where the live guess starts from.
    pub before: Option<u64>,
    /// The model's context, in tokens (0: not known): each request's
    /// `max_tokens` fits what it leaves as the turn goes (`fit_answer`).
    pub context: u64,
    /// A line put at the end of each round's last tool result, where the
    /// model reads last before it writes again: the language to answer in
    /// (local_profile.rs `after_tools`). None: nothing added.
    pub after_tools: Option<String>,
}

/// How the turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Answer,
    /// At the length limit.
    Cut,
    /// The model still called tools after the last round.
    Rounds,
}

/// A turn's answer, and what it took.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// What the model said before each round of tools, and an answer it was
    /// sent back from for saying it did what no tool did (kept as shown).
    pub said: Vec<String>,
    /// Its last answer.
    pub text: String,
    pub end: End,
    /// The tokens of the last request that said.
    pub used: Option<u64>,
    pub rounds: usize,
    /// Answered whole, the stream having hung.
    pub whole: bool,
    /// What was put right on the way, in order (for the log).
    pub fixes: Vec<&'static str>,
    /// What the server said when it failed on the way, in order (for the log).
    pub notes: Vec<String>,
}

impl Outcome {
    /// The whole answer: what was said before the tools, then the last answer.
    /// The same words said twice in a row (a model that repeats itself
    /// after a tool) are said once.
    pub fn answer(&self) -> String {
        joined(self.said.iter().chain([&self.text]))
    }
}

/// What was said, one paragraph each, the same words said twice in a row once.
fn joined<'a>(said: impl IntoIterator<Item = &'a String>) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for s in said.into_iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if parts.last() != Some(&s) {
            parts.push(s);
        }
    }
    parts.join("\n\n")
}

/// Whether the stream of `key` (server and model) hung in this session, after
/// noting that it did when `now`.
pub fn hung(key: &str, now: bool) -> bool {
    static HUNG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut hung = HUNG.lock().unwrap_or_else(|e| e.into_inner());
    if now && !hung.iter().any(|k| k == key) {
        hung.push(key.to_string());
    }
    hung.iter().any(|k| k == key)
}

/// The names of the tools `body` offers.
fn offered(body: &Value) -> Vec<String> {
    body["tools"].as_array().map(|t| t.iter().filter_map(|t| t.pointer("/function/name").and_then(Value::as_str)).map(str::to_string).collect()).unwrap_or_default()
}

/// An answer the model is sent back from, kept where it was shown: what it
/// says next comes under it, on the island and in the answer.
fn keep(said: &mut Vec<String>, text: &str) {
    if !text.trim().is_empty() {
        said.push(text.to_string());
    }
}

/// A server saying the prompt no longer fits its context (Mantissa: "maximum
/// context length is … leaves no room to answer"; llama.cpp: "exceeds the
/// available context size"; LM Studio, Ollama: "context length", "context
/// window").
pub fn context_full(message: &str) -> bool {
    let m = message.to_lowercase();
    ["context length", "context size", "context window", "leaves no room", "exceeds the available context", "too many tokens"]
        .iter()
        .any(|w| m.contains(w))
}

/// What a tool's result says once it was taken out to free the context.
pub const FREED: &str = "(Lumo: this tool result was removed to free room in the context. Run the tool again if you still need it.)";

/// The context is full: the results of this turn's tools, but the last
/// `keep`, lose their text (FREED says so), the longest first, until about
/// a third of what they held is gone. Whether any did.
fn free_tool_results(body: &mut Value, keep: usize) -> bool {
    let Some(messages) = body["messages"].as_array_mut() else { return false };
    let tools: Vec<usize> = messages.iter().enumerate().filter(|(_, m)| m["role"] == "tool").map(|(i, _)| i).collect();
    let mut old: Vec<(usize, usize)> = tools[..tools.len().saturating_sub(keep)]
        .iter()
        .map(|&i| (i, messages[i]["content"].as_str().map_or(0, str::len)))
        .filter(|&(_, len)| len > FREED.len() * 2)
        .collect();
    if old.is_empty() {
        return false;
    }
    let held: usize = tools.iter().map(|&i| messages[i]["content"].as_str().map_or(0, str::len)).sum();
    old.sort_by_key(|a| std::cmp::Reverse(a.1));
    let mut freed = 0;
    for (i, len) in old {
        messages[i]["content"] = json!(FREED);
        freed += len;
        if freed * 3 >= held {
            break;
        }
    }
    true
}

fn push(body: &mut Value, messages: impl IntoIterator<Item = Value>) {
    if let Some(m) = body["messages"].as_array_mut() {
        m.extend(messages);
    }
}

/// What the rounds before made (`before`) with this round's (`round`) added,
/// as of now. The prompt's tokens add up where the server said what it read
/// each round, its cache aside (Mantissa, llama.cpp): the conversation's
/// whole size at the last round, over the seconds of every read, made a
/// speed of 250 tok/s from reads of 2,400. Elsewhere they are the last
/// round's that says them (each round reads the whole conversation again).
fn added(before: &Made, round: &Made, began: Instant) -> Made {
    let read = round.prompt_read && (before.prompt_read || before.prompt_tokens.is_none());
    let prompt_tokens = match (before.prompt_tokens, round.prompt_tokens) {
        (Some(b), Some(r)) if read => Some(b + r),
        (b, r) => r.or(b),
    };
    Made {
        tokens: before.tokens + round.tokens,
        reasoning: before.reasoning + round.reasoning,
        secs: before.secs + round.secs,
        prompt_tokens,
        prompt_read: if round.prompt_tokens.is_some() { read } else { before.prompt_read },
        prompt_secs: before.prompt_secs + round.prompt_secs,
        total_secs: began.elapsed().as_secs_f64(),
    }
}

/// Runs one turn on `body` (a chat completions request, its last message the
/// user's). The body grows with the turn: whatever ends the turn (its future
/// dropped on Stop included), its user message is still where it was, without
/// its pictures if the server refused them.
pub async fn run<H: Hooks>(to: &Endpoint, body: &mut Value, rules: &Rules<'_>, hooks: &mut H) -> Result<Outcome, Failure> {
    let mut names = offered(body);
    // A model whose stream hung once in this session answers whole from then
    // on; never one whose server says what it does (`Endpoint::status`).
    let mut whole = to.status.is_none() && hung(&rules.key, false);
    let mut said: Vec<String> = Vec::new();
    let mut fixes = Vec::new();
    let mut used = None;
    let mut rounds = 0;
    // Each check sends the model back once a turn.
    let (mut written, mut claimed, mut stopped, mut silent) = (false, false, false, false);
    // A copy changed by a tool in this turn.
    let mut changed = false;
    // A workspace tool ran in this turn: the model is at work on a file.
    let mut on_copy = false;
    let mut notes: Vec<String> = Vec::new();
    // A refusal (400) asked again once as it was; an engine that failed,
    // three times for each request (then once whole): what failed once may
    // not fail again.
    let mut asked_again = false;
    let mut engine_retries: u8 = 0;
    // The calls that changed something, as they were made: one made again
    // the same is not made twice.
    let mut made: Vec<(String, String, String)> = Vec::new();
    // What the island says next, when the loop goes round for a reason of its own.
    let mut next: Option<Doing> = None;
    // The plan as the island shows it, and how up to date it is.
    let mut plan = PlanState { shown: rules.plan.clone(), ..PlanState::default() };
    // The model refused the browser's screenshots once: it gets none again.
    let mut blind = false;
    // A request with screenshots was answered: the model takes them.
    let mut seen = false;
    // What the rounds before this one made, and when the turn began.
    let mut made_so_far = Made::default();
    let turn_began = Instant::now();
    // The conversation as the server last counted it: its tokens, and how
    // many of the messages they cover (all but this turn's question).
    let mut counted: Option<(u64, usize)> = rules.before.map(|t| (t, body["messages"].as_array().map_or(0, |m| m.len().saturating_sub(1))));
    loop {
        // The answer's room as the context has it now, the tool results of
        // the rounds before taking their part.
        fit_answer(body, rules.context, prompt_guess(body, counted));
        // This round's, as the stream says them.
        let mut round = Made::default();
        // The plan's check after the answer is unseen: the answer stays on
        // the island as it was, with nothing said about it.
        let hushed = plan.checking.is_some();
        let doing = next.take().unwrap_or(if whole { Doing::Thinking } else { Doing::Prompt });
        let asked_at = Instant::now();
        // Each request is news, hushed or not (a retry, a model sent back, the round after the tools).
        hooks.signal();
        if !hushed {
            hooks.doing(doing);
        }
        // The island shows what was said as the answer will: the same words
        // said again after a tool, once.
        let before = joined(&said);
        // What the island shows with this round's words after them. None
        // while the words only say again what was said last (a model that
        // repeats itself after a tool): they show once, as in the answer.
        let after_before = |visible: &str| -> Option<String> {
            let words = visible.trim();
            if !words.is_empty() && said.last().is_some_and(|last| last.trim().starts_with(words)) {
                return None;
            }
            Some(if before.is_empty() { visible.to_string() } else { format!("{before}\n\n{visible}") })
        };
        let answer = if whole {
            let mut asked = std::pin::pin!(ask_whole(to, body));
            let answer = loop {
                match tokio::time::timeout(WHOLE_HEARTBEAT, asked.as_mut()).await {
                    Ok(answer) => break answer,
                    // The model is at work: alive, though nothing came yet.
                    Err(_) => hooks.signal(),
                }
            };
            if let Ok(a) = &answer {
                // What it made, as its usage says: all of it at once.
                if let Some(tokens) = a.made.filter(|t| *t > 0) {
                    round = Made { tokens, secs: asked_at.elapsed().as_secs_f64(), ..Made::default() };
                    if !hushed {
                        hooks.made(added(&made_so_far, &round, turn_began));
                    }
                }
                if !a.text.is_empty() && !hushed {
                    if let Some(shown) = after_before(&progressive_filter(&a.text)) {
                        hooks.shown(&shown);
                    }
                }
            }
            answer
        } else {
            // The prompt's tokens: as the server says while it reads, else guessed.
            let guess = prompt_guess(body, counted);
            let mut read: Option<u64> = None;
            stream(to, body, |seen| match seen {
                // Still moving, even while nothing shows.
                Seen::Chunk => hooks.signal(),
                // How far the prompt is read, and the context filling with it
                // (unseen during the plan's check, as all of it).
                Seen::Reading { read: at, total, cache, ms } if !hushed => {
                    read = Some(total);
                    let of = total.saturating_sub(cache);
                    hooks.filling(Filling { used: at, estimate: false, reading: Some((at.saturating_sub(cache).min(of), of)) });
                    hooks.doing(Doing::Reading { read: at, total, cache, ms });
                }
                // The plan's check is unseen: its tokens too.
                Seen::Made(now) if !hushed => {
                    round = now;
                    hooks.made(added(&made_so_far, &now, turn_began));
                    hooks.filling(Filling { used: read.unwrap_or(guess) + now.tokens, estimate: read.is_none(), reading: None });
                }
                // Nothing new yet in this round: the text so far isn't sent
                // again, or the island would drop the dots that say what the
                // answer is doing.
                _ if hushed => {}
                Seen::Text(visible) if visible.is_empty() => {}
                Seen::Text(visible) => {
                    if let Some(shown) = after_before(&visible) {
                        hooks.shown(&shown);
                    }
                }
                Seen::Reasoning => hooks.doing(Doing::Reasoning),
                Seen::Calling(name) => hooks.doing(Doing::Calling(name)),
                Seen::Made(_) | Seen::Reading { .. } => {}
            })
            .await
        };
        // The answer came (a whole one, at once), or the server said no: news too.
        hooks.signal();
        // Every round that answered adds up. One that failed is asked again
        // from the start (answered whole, or again): its tokens go, and the
        // count goes back to the rounds before, so it counts the new one.
        if answer.is_ok() {
            made_so_far = added(&made_so_far, &round, turn_began);
        } else if round.tokens > 0 && !hushed {
            hooks.made(Made { total_secs: turn_began.elapsed().as_secs_f64(), ..made_so_far });
        }
        if let Err(e) = &answer {
            notes.push(format!("{}{e:?}", if whole { "whole: " } else { "" }));
        }
        // The plan's check failing costs nothing: the answer was given.
        if answer.is_err() {
            if let Some(kept) = plan.checking.take() {
                hooks.hush(false);
                return Ok(Outcome { said, text: kept, end: End::Answer, used, rounds, whole, fixes, notes });
            }
        }
        let answer = match answer {
            // LM Studio's engine failed this request ("terminated", "fetch
            // failed"): the same request after a moment, three times, then
            // whole for this turn. Nothing to do with the stream: not remembered.
            // Before the pictures: it comes as a 400 too, and says nothing
            // about whether the model sees.
            Err(e) if e.is_engine() && engine_retries < ENGINE_RETRIES => {
                engine_retries += 1;
                next = Some(Doing::Retrying { attempt: engine_retries, of: ENGINE_RETRIES });
                fixes.push("asked again");
                tokio::time::sleep(rules.pause).await;
                continue;
            }
            Err(e) if e.is_engine() && !whole && to.status.is_none() => {
                whole = true;
                next = Some(Doing::Whole);
                fixes.push("answered whole");
                continue;
            }
            Err(e) if e.is_engine() => return Err(e),
            // A model that doesn't see refuses the browser's screenshots: once
            // more with words in their place, and none sent from now on. Not
            // once it took them: a refusal then is about something else.
            Err(Failure::Status(400 | 422, _)) if !seen && without_pictures(body) => {
                blind = true;
                fixes.push("without pictures");
                continue;
            }
            // A model that doesn't see refuses the pictures: once more with the text alone.
            Err(Failure::Status(400 | 422, _)) if without_images(body) => {
                if let (Some(text), Some(last)) = (&rules.text_only, body["messages"].as_array_mut().and_then(|m| m.last_mut())) {
                    *last = text.clone();
                }
                fixes.push("without pictures");
                continue;
            }
            // The context filled up with this turn's tool results: the older
            // ones lose their text and the same request goes again, as long
            // as there are some to take out (the last two stay whole).
            Err(Failure::Status(400 | 413 | 422, ref m)) if context_full(m) && free_tool_results(body, 2) => {
                fixes.push("older tool results taken out");
                next = Some(Doing::Thinking);
                continue;
            }
            // A refusal may be the server failing to read what the model
            // wrote (a tool call it couldn't parse): the same request once more.
            Err(Failure::Status(400 | 422, _)) if !asked_again => {
                asked_again = true;
                fixes.push("asked again");
                continue;
            }
            // A model that takes no tools refuses the first request with
            // them: once more without. Not once tools have run in this turn.
            Err(Failure::Status(400 | 422, _)) if body.get("tools").is_some() && rounds == 0 => {
                body.as_object_mut().map(|b| b.remove("tools"));
                body["messages"][0]["content"] = json!(hooks.without_tools());
                names.clear();
                fixes.push("without tools");
                continue;
            }
            // The stream hung halfway (LM Studio, on some tool calls with long
            // text in their arguments) or closed with nothing: the same
            // request, not streamed, from then on with this model. Not on a
            // server that says what it does: its model stopped for real, and
            // the turn says so rather than start it over where nothing shows.
            Err(Failure::CutShort) if !whole && to.status.is_none() => {
                whole = hung(&rules.key, true);
                next = Some(Doing::Whole);
                fixes.push("answered whole");
                continue;
            }
            other => other?,
        };
        // The next request has its own retries.
        engine_retries = 0;
        // A request with screenshots was answered: the model takes them.
        seen = seen || has_pictures(body);
        let mut answer = answer;
        // Calls the model wrote in its own format, that the server left in
        // the text (Gemma's `<|tool_call>…`): made into calls.
        if answer.calls.is_empty() && !names.is_empty() {
            if let Some((calls, rest)) = calls_in_text(&answer.text, &names) {
                answer.calls = calls;
                answer.text = rest;
                fixes.push("call read from the text");
                // The plan's check stays unseen: the answer shown stays as it was.
                if !hushed {
                    hooks.shown(&after_before(&answer.text).unwrap_or_else(|| before.clone()));
                }
            }
        }
        if let Some(tokens) = answer.used {
            used = Some(tokens);
            hooks.used(tokens);
            // All of it counted, the answer coming next included.
            counted = Some((tokens, body["messages"].as_array().map_or(0, Vec::len) + 1));
        }
        let tools = body.get("tools").is_some();
        if hushed {
            // Done with the plan: the answer is the one already shown.
            if answer.calls.is_empty() || !tools {
                hooks.hush(false);
                let text = plan.checking.take().unwrap_or_default();
                return Ok(Outcome { said, text, end: End::Answer, used, rounds, whole, fixes, notes });
            }
            // Back at work with other tools: no longer a check, said as any
            // round. The answer it gave stays where it was shown, before this
            // round's words.
            if answer.calls.iter().any(|c| c["name"].as_str() != Some(plan::TOOL)) {
                if let Some(kept) = plan.checking.take().filter(|k| !k.is_empty()) {
                    said.push(kept);
                }
                hooks.hush(false);
            }
        }
        // A tool call written in the answer as text (`[[workspace_edit …]]`)
        // does nothing: the model is told so once, and what it wrote goes.
        if answer.calls.is_empty() && !written && tools {
            if let Some(name) = written_call(&answer.text, &names) {
                written = true;
                fixes.push("call written as text");
                push(body, [
                    json!({ "role": "assistant", "content": answer.text }),
                    json!({ "role": "user", "content": format!("(Lumo: {name} written in your answer is only text: nothing was done. Call the {name} tool itself, as a function call, then answer. Never write a tool call in your answer, and never say something was done when no tool did it.)") }),
                ]);
                hooks.shown(&before);
                next = Some(Doing::Correcting(Correction::Written));
                continue;
            }
        }
        // "I changed the file", or "the file is ready" with a script only in
        // the answer, and no tool that wrote one: the model is told once.
        // Its answer stays shown (it may be right, or say much else of use):
        // the call it makes then, or the sentence that says nothing was
        // done, comes under it.
        let said_written = claims_change(&answer.text) || claims_file(&answer.text);
        if answer.calls.is_empty() && !claimed && rules.workspace && !changed && asks_change(rules.query) && said_written {
            claimed = true;
            fixes.push("change said, not made");
            push(body, [
                json!({ "role": "assistant", "content": answer.text }),
                json!({ "role": "user", "content": "(Lumo: you said a file was made or changed, but no tool wrote or changed one in this answer: no file was saved. Code in your answer is not a file. The user still sees your answer, so don't repeat it. Call workspace_write (a new file, or a whole one) or workspace_edit now, or write only one short sentence telling the user plainly that it wasn't done.)" }),
            ]);
            keep(&mut said, &answer.text);
            next = Some(Doing::Correcting(Correction::SaidDone));
            continue;
        }
        // "It's set" with no tool called in the whole turn, or "Let me read
        // it first" and nothing more: the model is told once.
        // So is a change asked for, a file copied or read, and the answer
        // ending with nothing changed ("I copied it, now I'll read it").
        // Once told about a file, never twice in a turn.
        let nothing_ran = rounds == 0 && !claimed && !claims_change(&answer.text);
        let left_undone = rules.workspace && on_copy && !changed && asks_change(rules.query);
        if answer.calls.is_empty() && tools && !stopped && !answer.cut && ((nothing_ran && claims_done(&answer.text)) || announces(&answer.text) || left_undone) {
            stopped = true;
            let said_done = nothing_ran && claims_done(&answer.text);
            fixes.push(if said_done { "done said, not made" } else { "stopped before the tool" });
            let note = if said_done {
                "(Lumo: you said it was done, but you called no tool: nothing was done. The user still sees your answer, so don't repeat it. Call the tool that does it now, or write only one short sentence telling the user plainly that you can't.)"
            } else {
                "(Lumo: you said what you would do next, but called no tool, so nothing happened and the user is still waiting. Call the tool now and finish the task.)"
            };
            push(body, [json!({ "role": "assistant", "content": answer.text }), json!({ "role": "user", "content": note })]);
            // Said done: the answer stays shown, as above. Only announced
            // ("Now I'll read the file"): what comes next takes its place.
            if said_done {
                keep(&mut said, &answer.text);
            } else {
                hooks.shown(&before);
            }
            next = Some(Doing::Correcting(if said_done { Correction::SaidDone } else { Correction::Stopped }));
            continue;
        }
        // Nothing written after the tools' results (Gemma, at times, with a
        // long search result): the model is asked once for the answer.
        if answer.calls.is_empty() && rounds > 0 && !silent && !answer.cut && answer.text.trim().is_empty() {
            silent = true;
            fixes.push("no answer after the tools");
            push(body, [json!({ "role": "user", "content": "(Lumo: you wrote nothing after the tool results. Answer the user now from what the tools returned; if they didn't answer the question, say so.)" })]);
            hooks.shown(&before);
            next = Some(Doing::Correcting(Correction::Stopped));
            continue;
        }
        // An answer with the plan behind the work: the model puts each step
        // where it stands, once and unseen; its answer stays as it was.
        if answer.calls.is_empty() && tools && !answer.cut && !plan.checked && plan.stale && names.iter().any(|n| n == plan::TOOL) {
            if let Some(note) = plan.shown.as_ref().filter(|p| p.under_way()).map(plan::end_note) {
                plan.checked = true;
                fixes.push("plan behind the work");
                push(body, [json!({ "role": "assistant", "content": answer.text }), json!({ "role": "user", "content": note })]);
                plan.checking = Some(answer.text);
                hooks.hush(true);
                continue;
            }
        }
        if answer.calls.is_empty() || !tools || rounds == rules.max_rounds {
            // Still checking the plan at the last round: the answer given.
            if let Some(kept) = plan.checking.take() {
                hooks.hush(false);
                return Ok(Outcome { said, text: kept, end: End::Answer, used, rounds, whole, fixes, notes });
            }
            let end = if !answer.calls.is_empty() && tools {
                End::Rounds
            } else if answer.cut {
                End::Cut
            } else {
                End::Answer
            };
            // Cut while it wrote a call as text: the half call never shows.
            let text = if end == End::Cut { without_cut_call(&answer.text, &names) } else { answer.text };
            return Ok(Outcome { said, text, end, used, rounds, whole, fixes, notes });
        }
        rounds += 1;
        if !answer.text.is_empty() && plan.checking.is_none() {
            said.push(answer.text.clone());
        }
        // The plan tool called in this round, the other tools, and whether
        // any of those ran after it.
        let mut plan_called = false;
        let mut others = false;
        let mut after_plan = false;
        let calls: Vec<Value> = answer
            .calls
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let id = c["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("call_{rounds}_{i}"));
                json!({ "id": id, "type": "function", "function": { "name": c["name"], "arguments": c["arguments"] } })
            })
            .collect();
        let mut replies = vec![json!({ "role": "assistant", "content": answer.text, "tool_calls": calls })];
        for call in &calls {
            let name = call.pointer("/function/name").and_then(Value::as_str).unwrap_or_default();
            let reply = |text: String| json!({ "role": "tool", "tool_call_id": call["id"], "name": name, "content": text });
            // Arguments that aren't JSON go back to the model, never as `{}` to the tool.
            let Some(input) = call_input(call.pointer("/function/arguments").and_then(Value::as_str).unwrap_or_default()) else {
                fixes.push("arguments not JSON");
                replies.push(reply(format!("The arguments of this {name} call aren't valid JSON (it may have been cut off): nothing was done. Call it again with a JSON object.")));
                continue;
            };
            // More of Lumo's tools, from now on: asked for by name, or called
            // straight from the catalog.
            if let Some(loaded) = hooks.load(name, &input, &names) {
                let text = if loaded.wanted.is_empty() {
                    "None of those is in the catalog: nothing was loaded.".to_string()
                } else if name == MORE {
                    format!("Loaded: {}. Call them now.", loaded.wanted.join(", "))
                } else {
                    format!("{name} is loaded now, nothing was done yet: call it again with its arguments.")
                };
                body["tools"] = loaded.tools;
                body["messages"][0]["content"] = json!(loaded.system);
                names = loaded.names;
                fixes.push("tools loaded");
                replies.push(reply(text));
                continue;
            }
            // A tool the model made up: said as such, with the real ones.
            if !names.iter().any(|n| n == name) {
                fixes.push("made-up tool");
                replies.push(reply(format!(
                    "There is no tool named {name}: nothing was done. These are the only tools: {}. Tell the user plainly if none of them can do it.",
                    hooks.known().join(", ")
                )));
                continue;
            }
            // The same change asked for again: done already, not twice.
            let arguments = input.to_string();
            if let Some((_, _, before)) = made.iter().find(|(n, a, _)| n == name && *a == arguments) {
                fixes.push("same call again");
                replies.push(reply(format!("This exact {name} call already ran in this answer ({before}): nothing was done again. Don't repeat it; answer the user.")));
                continue;
            }
            let given = (name == plan::TOOL).then(|| Plan::from_input(&input)).flatten();
            hooks.signal();
            let (text, failed) = hooks.call(name, input).await;
            hooks.signal();
            if name == plan::TOOL {
                if let Some(p) = given.filter(|_| !failed) {
                    plan.shown = Some(p);
                    plan_called = true;
                }
            } else {
                others = true;
                after_plan = plan_called;
            }
            if !failed && name.starts_with("workspace_") {
                on_copy = true;
            }
            if !failed && rules.changes.contains(&name) {
                changed = true;
                made.push((name.to_string(), arguments, text.clone()));
            }
            replies.push(reply(text));
        }
        let round = Round { text: &answer.text, number: rounds, plan_called, after_plan, others, changed };
        if let Some(note) = plan.after(&round, body, &mut names, hooks, &mut fixes) {
            if let Some(content) = replies.last_mut().filter(|r| r["role"] == "tool").and_then(|r| r.get_mut("content")) {
                *content = json!(format!("{}\n\n{note}", content.as_str().unwrap_or_default()));
            }
        }
        let pictures = hooks.pictures();
        if !pictures.is_empty() && !blind {
            replies.push(pictures_message(&pictures));
        } else if !pictures.is_empty() {
            if let Some(content) = replies.last_mut().filter(|r| r["role"] == "tool").and_then(|r| r.get_mut("content")) {
                *content = json!(format!("{}\n\n{NO_PICTURES}", content.as_str().unwrap_or_default()));
            }
        }
        // The language to answer in, last: after a web search the rule at the
        // top of the instructions sits behind thousands of words of results,
        // and a small model went on in their language. Each round keeps its
        // line: taking one out would make the server read the rest again.
        if let Some(line) = rules.after_tools.as_deref() {
            if let Some(content) = replies.iter_mut().rev().find(|r| r["role"] == "tool").and_then(|r| r.get_mut("content")) {
                *content = json!(format!("{}\n\n{line}", content.as_str().unwrap_or_default()));
            }
        }
        push(body, replies);
        if pictures_in(body) > MAX_PICTURES {
            keep_last_pictures(body, KEEP_PICTURES);
        }
    }
}

/// The plan as the island shows it in this turn (plan.rs), and how up to date it is.
#[derive(Default)]
struct PlanState {
    shown: Option<Plan>,
    /// Rounds of other tools since it was last updated.
    quiet: usize,
    /// The work has gone past it: other tools ran after its last update.
    stale: bool,
    /// Made or updated in this turn.
    planned: bool,
    /// The answer was checked against it (once a turn).
    checked: bool,
    /// The model was asked for one (once a turn).
    asked: bool,
    /// The model was reminded of it (once a turn: each reminder it follows
    /// costs a round of the turn's 25, and the end of the turn checks the plan anyway).
    reminded: bool,
    /// Its answer, kept while the model puts the plan right after it, unseen.
    checking: Option<String>,
}

/// A round of tools, as far as the plan goes.
struct Round<'a> {
    /// What the model said before its calls.
    text: &'a str,
    /// From 1.
    number: usize,
    /// The plan tool was called, other tools ran after it, other tools ran.
    plan_called: bool,
    after_plan: bool,
    others: bool,
    /// A tool changed something in this turn so far.
    changed: bool,
}

impl PlanState {
    /// After a round of tools: what goes under its last result about the
    /// plan, if anything. A list of steps said before the first round's
    /// tools, with no plan made in this turn, is shown as the plan (its tool
    /// loaded, if it wasn't); a job that changes things for `ASK_ROUNDS`
    /// rounds with no plan is asked for one, once; a plan under way, left as
    /// it was for `QUIET_ROUNDS` rounds of other tools, gets a reminder.
    fn after<H: Hooks>(&mut self, round: &Round, body: &mut Value, names: &mut Vec<String>, hooks: &mut H, fixes: &mut Vec<&'static str>) -> Option<String> {
        if round.plan_called {
            // Updated: up to date, unless other tools ran after it.
            self.planned = true;
            self.quiet = usize::from(round.after_plan);
            self.stale = round.after_plan;
            return None;
        }
        if !round.others {
            return None;
        }
        if round.number == 1 && !self.planned {
            if let Some(list) = Plan::from_list(round.text) {
                if !offer(body, names, hooks) {
                    return None;
                }
                hooks.show_plan(&list.to_input());
                let note = plan::list_note(&list);
                self.shown = Some(list);
                self.planned = true;
                // The round's tools worked on its first step already.
                self.quiet = 0;
                self.stale = true;
                fixes.push("list shown as the plan");
                return Some(note);
            }
        }
        // Several rounds of changes and no plan to show for them.
        if round.number >= plan::ASK_ROUNDS && round.changed && !self.planned && !self.asked && !self.shown.as_ref().is_some_and(Plan::open) {
            self.asked = true;
            if offer(body, names, hooks) {
                fixes.push("plan asked for");
                return Some(plan::ask_note());
            }
            return None;
        }
        let shown = self.shown.as_ref().filter(|p| p.under_way() && names.iter().any(|n| n == plan::TOOL))?;
        self.stale = true;
        self.quiet += 1;
        if self.quiet < plan::QUIET_ROUNDS || self.reminded {
            return None;
        }
        let note = plan::reminder(shown, self.quiet);
        self.quiet = 0;
        self.reminded = true;
        fixes.push("plan reminded");
        Some(note)
    }
}

/// Whether the request offers the plan tool, loaded now if it wasn't.
fn offer<H: Hooks>(body: &mut Value, names: &mut Vec<String>, hooks: &mut H) -> bool {
    if names.iter().any(|n| n == plan::TOOL) {
        return true;
    }
    let Some(loaded) = hooks.load(plan::TOOL, &json!({}), names) else {
        return false;
    };
    body["tools"] = loaded.tools;
    body["messages"][0]["content"] = json!(loaded.system);
    *names = loaded.names;
    names.iter().any(|n| n == plan::TOOL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_s_prompt_reads_add_up_where_the_server_said_what_its_cache_held() {
        let began = Instant::now();
        let round = |tokens: u64, read: bool, secs: f64| Made { prompt_tokens: Some(tokens), prompt_read: read, prompt_secs: secs, ..Made::default() };
        // Mantissa: 20,000 read at first, then a tool's 1,200 and 800, the rest in its cache.
        let mut turn = added(&Made::default(), &round(20_000, true, 8.0), began);
        turn = added(&turn, &round(1_200, true, 0.5), began);
        turn = added(&turn, &Made::default(), began);
        turn = added(&turn, &round(800, true, 0.4), began);
        assert_eq!((turn.prompt_tokens, turn.prompt_read), (Some(22_000), true));
        assert!((turn.prompt_secs - 8.9).abs() < 1e-9);
        // A server that says only the whole prompt: its last round's, as before.
        let whole = added(&added(&Made::default(), &round(20_000, false, 8.0), began), &round(21_200, false, 2.0), began);
        assert_eq!((whole.prompt_tokens, whole.prompt_read), (Some(21_200), false));
    }

    #[test]
    fn a_full_context_is_told_apart() {
        assert!(context_full("maximum context length is 131072 tokens; prompt (131299 tokens) leaves no room to answer in the context"));
        assert!(context_full("the request exceeds the available context size, try increasing it"));
        assert!(!context_full("Failed to parse tool call"));
        assert!(!context_full("model not found"));
    }

    #[test]
    fn a_full_context_takes_the_older_tool_results_out_the_longest_first() {
        let long = |n: usize| "x".repeat(n);
        let mut body = json!({ "messages": [
            { "role": "system", "content": "s" },
            { "role": "user", "content": "q" },
            { "role": "tool", "content": long(9_000) },
            { "role": "tool", "content": long(30_000) },
            { "role": "tool", "content": long(5_000) },
            { "role": "tool", "content": long(4_000) },
            { "role": "tool", "content": long(4_000) },
        ] });
        // The last two stay; of the others the longest goes first, until a third of all is out.
        assert!(free_tool_results(&mut body, 2));
        let content = |b: &Value, i: usize| b["messages"][i]["content"].as_str().unwrap().len();
        assert_eq!(body["messages"][3]["content"], FREED);
        assert_eq!((content(&body, 2), content(&body, 4), content(&body, 5), content(&body, 6)), (9_000, 5_000, 4_000, 4_000));
        // Again: the next longest, and so on until none is left to take out.
        assert!(free_tool_results(&mut body, 2));
        assert_eq!(body["messages"][2]["content"], FREED);
        assert!(free_tool_results(&mut body, 2));
        assert!(!free_tool_results(&mut body, 2));
        assert_eq!((content(&body, 5), content(&body, 6)), (4_000, 4_000));
    }
}
