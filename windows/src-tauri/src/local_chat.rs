// Chat with a model server the user runs: Ollama, LM Studio, or any other
// server that speaks the OpenAI API (vLLM, llama.cpp, Unsloth…).
//
// The answer is streamed token by token. Each step goes to the island as a
// `chat-delta` event carrying the text visible so far, and the island shows it
// growing; the reply of the command is the finished text. `<think>` blocks of
// reasoning models stay hidden while open and are dropped from the answer.
//
// What the model can do decides what goes with a question (local_models.rs
// caps): pictures (screenshots, a dropped image) to a model that sees them,
// the island's tools and the user's (the Tools tab, each call asked for on the
// island) to one that calls tools, and the reasoning level picked to one that
// reasons. A server that says nothing is sent the tools all the same, and a
// model that refuses them is asked again without.
//
// A plan the model shows on the Plan island (update_plan) is kept up to date:
// lumo-local reminds the model when its tools go past it, sends it back once,
// unseen, when it answers with the plan behind, and shows a list of steps it wrote
// as the plan, and asks for one when a job takes several rounds of changes
// with none (lumo_local::plan). The plan tool is always offered, so a plan
// doesn't wait for the question to ask for one; each new question in a chat
// whose plan isn't done says where it stands.
//
// The chat's permission modes hold here too, as Unsloth Studio names them
// (tools.rs Asking): Ask for approval is a card for each call of the user's
// tools, even one they trust, and for each web search or page read; Approve
// for me asks for a tool they trust only when it looks risky (it reaches the
// internet, writes or touches the system, or the supervisor said to be
// careful with it), and in the Windows sandbox only when it reaches the
// internet; Run automatically doesn't ask for one that runs in the Windows
// sandbox; Plan only gives the model none of the user's tools, only
// the island's timer and listening. A tool they didn't trust (Ask every time)
// always asks.
//
// Nothing leaves the machine unless the user pointed the server address
// somewhere else: that address is the only place this module talks to.

use std::time::Duration;

use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::chat::{self, Chat, ChatContext, ChatReply, ModelInfo};
use crate::claude_code::Activity;
use crate::local_models::Caps;
use crate::local_profile as profile;
use crate::settings::Settings;
use crate::tools::tools_for_mode;
use crate::i18n::{t, tf};
use crate::{net, secrets};
use lumo_local::guard::{answer_room, append_text};
use lumo_local::{Doing, End, Endpoint, Failure, Loaded, Outcome};

/// Credential store entry of the key of the user's own OpenAI-compatible server.
pub const CUSTOM_KEY: &str = "openai-compatible-key";
/// Unsloth Studio's key (`sk-unsloth-…`, its Settings → API), bound to its address too.
pub const UNSLOTH_KEY: &str = "unsloth-studio-key";

/// The credential store entry of a server's key: only the custom server and
/// Unsloth Studio take one.
pub fn key_entry(id: &str) -> Option<&'static str> {
    match id {
        "custom" => Some(CUSTOM_KEY),
        "unsloth" => Some(UNSLOTH_KEY),
        _ => None,
    }
}

/// What a model that takes no tools is told while the Email pill lets the AI
/// read the mailbox: Lumo's email tools are how the AI reads it, and it has none.
const NO_MAIL_TOOLS: &str = "\n\nYou can't read the user's email: this model takes no tools, and Lumo's email tools are how the AI reads it. If they ask about their email, say so plainly and suggest a model that uses tools; never say there is no email.";

const MAX_TOKENS: u32 = 4096;
/// Rounds of tools one answer may take before it must answer: Settings →
/// Local models (`localToolRounds`), one of these. A local model costs
/// nothing a round, and a coding job (read, edit, run the tests, fix, again)
/// took 25 in a few minutes and stopped mid-work, so its default is well
/// above the API providers' (claude.rs, openai_compat.rs: 25).
pub const TOOL_ROUNDS: [u64; 5] = [25, 50, 100, 200, 500];
const DEFAULT_TOOL_ROUNDS: u64 = 100;

/// The rounds the setting gives (anything not offered reads as the default).
pub fn tool_rounds(setting: u64) -> usize {
    (if TOOL_ROUNDS.contains(&setting) { setting } else { DEFAULT_TOOL_ROUNDS }) as usize
}
/// A dropped file's text, sent inline up to this many characters when the
/// model's context isn't known; the rest is cut.
const MAX_INLINE_CHARS: usize = 24_000;
/// How much of the context a dropped file's text may fill, with what the
/// chat already holds: the rest stays for the answer and its reasoning.
const FILE_SHARE_PCT: u64 = 60;
/// The least and the most of a file's text sent, whatever the context.
const MIN_FILE_CHARS: usize = 4_000;
const MAX_FILE_CHARS: usize = 1_000_000;

/// How many characters of a dropped file's text go to a model with `context`
/// tokens (0: not known), `taken` of them by the instructions, the tools and
/// the conversation: up to 60 % of the context, at about 3 characters a token.
fn file_chars(context: u64, taken: u64) -> usize {
    if context == 0 {
        return MAX_INLINE_CHARS;
    }
    let tokens = (context * FILE_SHARE_PCT / 100).saturating_sub(taken);
    usize::try_from(tokens.saturating_mul(3)).unwrap_or(MAX_FILE_CHARS).clamp(MIN_FILE_CHARS, MAX_FILE_CHARS)
}
/// Ollama and LM Studio ignore the key, but some clients insist on sending one.
const NO_KEY: &str = "ollama";
/// Models that embed or rank rather than chat are left out of the list.
const NOT_CHAT: &[&str] = &["embed", "bge-", "all-minilm", "clip", "rerank"];

// ── The custom server's key ───────────────────────────────────────────────────
//
// The key is stored together with the one address it was entered for, and is
// only ever sent there. The address in the settings, or the one given to
// "Connect", can be changed from the page; the key cannot follow it. And a key
// never goes over plain http to another machine.

#[derive(Serialize, serde::Deserialize)]
struct BoundKey {
    url: String,
    key: String,
}

fn may_carry_key(url: &Url) -> bool {
    url.scheme() == "https" || net::is_loopback_url(url)
}

/// Settings → Local models: stores `id`'s key for the address typed next to it.
pub fn set_key(id: &str, typed_url: &str, key: &str) -> Result<(), String> {
    let entry = key_entry(id).ok_or_else(|| format!("{id} takes no key"))?;
    let url = net::normalise_server_url(typed_url)?;
    if !may_carry_key(&url) {
        return Err(t("A key is only sent over https, or to a server on this computer."));
    }
    let bound = BoundKey { url: url.as_str().trim_end_matches('/').to_string(), key: key.trim().to_string() };
    let value = serde_json::to_string(&bound).map_err(|e| e.to_string())?;
    secrets::set(entry, &value)
}

/// `id`'s key, if it was entered for exactly this address.
fn key_of(id: &str, url: &Url) -> Option<String> {
    let stored = secrets::get(key_entry(id)?)?;
    key_for(&stored, url)
}

fn key_for(stored: &str, url: &Url) -> Option<String> {
    let bound: BoundKey = serde_json::from_str(stored).ok()?;
    (may_carry_key(url) && bound.url == url.as_str().trim_end_matches('/') && !bound.key.is_empty())
        .then_some(bound.key)
}

/// Whether `provider` is a model server of the user's (Ollama, LM Studio,
/// Unsloth Studio, a custom one).
pub fn is_local(provider: &str) -> bool {
    matches!(provider, "ollama" | "lmstudio" | "unsloth" | "mantissa" | "custom")
}

/// A model server as the settings describe it.
pub struct Server {
    pub id: &'static str,
    pub name: &'static str,
    /// As stored: empty until the user connects it.
    pub url: String,
    pub key: Option<String>,
    /// Mantissa keeps Chinese, Japanese and Korean characters out of its answers (`block_cjk`).
    pub block_cjk: bool,
}

/// Ollama, LM Studio, Unsloth Studio, Mantissa or "custom", from the settings; None for any other id.
pub fn server(settings: &Settings, id: &str) -> Option<Server> {
    let mantissa_url = if id == "mantissa" { crate::mantissa::url(settings) } else { String::new() };
    let (id, name, url, key) = match id {
        "ollama" => ("ollama", "Ollama", &settings.ollama_url, None),
        "lmstudio" => ("lmstudio", "LM Studio", &settings.lmstudio_url, None),
        "unsloth" => {
            let key = net::normalise_server_url(&settings.unsloth_url).ok().and_then(|u| key_of("unsloth", &u));
            ("unsloth", "Unsloth Studio", &settings.unsloth_url, key)
        }
        // Lumo's own Mantissa (mantissa.rs), on this computer: a key only
        // when Qwen4's config asks for one.
        // One the user started on its own port: talked to there.
        "mantissa" => ("mantissa", "Mantissa", &mantissa_url, crate::mantissa::key(settings)),
        "custom" => {
            let key = net::normalise_server_url(&settings.custom_url).ok().and_then(|u| key_of("custom", &u));
            ("custom", crate::i18n::n_("OpenAI-compatible server"), &settings.custom_url, key)
        }
        _ => return None,
    };
    let block_cjk = id == "mantissa" && settings.mantissa_block_cjk;
    Some(Server { id, name, url: url.clone(), key, block_cjk })
}

/// The usual address of a server on this machine; none for "custom". Ollama's
/// own OLLAMA_HOST wins when it is set, as the Ollama CLI does.
fn usual_address(id: &str) -> Option<String> {
    match id {
        "ollama" => Some(
            std::env::var("OLLAMA_HOST")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|v| with_ollama_port(&v))
                .unwrap_or_else(|| "http://127.0.0.1:11434".into()),
        ),
        "lmstudio" => Some("http://127.0.0.1:1234".into()),
        // Unsloth Studio says which port it took; 8888 most often, else 8000 (connect tries both).
        "unsloth" => Some("http://127.0.0.1:8888".into()),
        _ => None,
    }
}

/// OLLAMA_HOST as the Ollama CLI reads it: a host without a port
/// (`0.0.0.0`, `http://myhost`, `[::1]`) means Ollama's port, 11434, not 80.
fn with_ollama_port(v: &str) -> String {
    let v = v.trim();
    let (scheme, rest) = match v.split_once("://") {
        Some((s, r)) => (format!("{s}://"), r),
        None => ("http://".to_string(), v),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    let host = auth.rsplit('@').next().unwrap_or(auth);
    let has_port = match host.rfind(']') {
        Some(i) => host[i + 1..].starts_with(':'),
        None => host.contains(':'),
    };
    if has_port {
        v.to_string()
    } else {
        format!("{scheme}{auth}:11434{tail}")
    }
}

pub(crate) fn bearer(key: Option<&str>) -> String {
    format!("Bearer {}", key.filter(|k| !k.is_empty()).unwrap_or(NO_KEY))
}

pub(crate) fn unreachable(url: &Url) -> String {
    tf("Cannot reach {url}. Is the server running?", &[("url", url.as_str().trim_end_matches('/'))])
}

pub(crate) fn base_url(server: &Server) -> Result<Url, String> {
    if server.url.trim().is_empty() {
        return Err(tf("Connect {name} in Settings → Local models first.", &[("name", &t(server.name))]));
    }
    net::normalise_server_url(&server.url)
}

/// What the "Connect" button reports: the address as it will be stored, the
/// chat models the server has, and whether the address is this machine.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connected {
    pub url: String,
    pub models: Vec<String>,
    pub loopback: bool,
}

/// Settings → Local models → Connect: does the server answer, and which models
/// does it have? An empty address means the usual one on this machine.
pub async fn connect(id: &str, typed: &str) -> Result<Connected, String> {
    let raw = if typed.trim().is_empty() { usual_address(id).unwrap_or_default() } else { typed.to_string() };
    let mut url = net::normalise_server_url(&raw)?;
    let mut models = list(id, &url, key_of(id, &url).as_deref()).await;
    // Unsloth Studio on its other usual port.
    if id == "unsloth" && typed.trim().is_empty() && models.is_err() {
        let other = net::normalise_server_url("http://127.0.0.1:8000")?;
        if let Ok(found) = list(id, &other, key_of(id, &other).as_deref()).await {
            url = other;
            models = Ok(found);
        }
    }
    let models = models?;
    Ok(Connected {
        url: url.as_str().trim_end_matches('/').to_string(),
        models: models.into_iter().map(|m| m.id).collect(),
        loopback: net::is_loopback_url(&url),
    })
}

/// The models of a connected server, for the picker in the chat view.
pub async fn models(server: &Server) -> Result<Vec<ModelInfo>, String> {
    let url = base_url(server)?;
    let models = list(server.id, &url, server.key.as_deref()).await?;
    if models.is_empty() {
        return Err(tf("No models yet. Download one in {name} first.", &[("name", &t(server.name))]));
    }
    Ok(models)
}

/// `GET /v1/models`, chat models only, or why the server can't be reached.
async fn list(id: &str, base: &Url, key: Option<&str>) -> Result<Vec<ModelInfo>, String> {
    let response = net::client(base, Duration::from_secs(5))?
        .get(net::join(base, "v1/models"))
        .header("Authorization", bearer(key))
        .send()
        .await
        .map_err(|_| unreachable(base))?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(t("The server refused the key. Check it, then connect again."));
    }
    if !response.status().is_success() {
        return Err(unreachable(base));
    }
    let bytes = net::read_capped(response, net::MAX_BODY).await?;
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| unreachable(base))?;
    let models = parse_models(&body).ok_or_else(|| unreachable(base))?;
    Ok(if id == "unsloth" { unsloth_models(models) } else { models.into_iter().map(|(id, _)| ModelInfo { label: id.clone(), id, ..Default::default() }).collect() })
}

/// The chat models of a `/v1/models` answer: each id, with its row.
fn parse_models(body: &Value) -> Option<Vec<(String, Value)>> {
    let items = body.get("data")?.as_array()?;
    Some(
        items
            .iter()
            // Unsloth Studio names its speech and music models' `task`: they don't chat.
            .filter(|m| m.get("task").is_none_or(Value::is_null))
            .filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), m.clone())))
            .filter(|(id, _)| !NOT_CHAT.iter().any(|n| id.to_lowercase().contains(n)))
            .collect(),
    )
}

/// Unsloth Studio lists a repo with several quants once bare (its default
/// quant) and once per quant (`repo:Q4_K_M`), so the same file can come
/// twice. One row per repo and `quant`, in the place of the first listed,
/// shown as "display_name · quant". Its id is the one that names the quant
/// when the list has it: the bare id means whichever quant Unsloth Studio
/// prefers when it loads (the one in memory, else its own pick), so a model
/// picked by it could come back as another quant, with other settings. A
/// bare id picked before becomes its quant's (providers.ts pickModel).
fn unsloth_models(models: Vec<(String, Value)>) -> Vec<ModelInfo> {
    let ids: std::collections::HashMap<String, String> = models.iter().map(|(id, _)| (id.to_lowercase(), id.clone())).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (id, row) in models {
        let quant = row.get("quant").and_then(Value::as_str).map(str::trim).filter(|q| !q.is_empty());
        let repo = quant
            .and_then(|q| {
                let (base, pinned) = id.rsplit_once(':')?;
                pinned.eq_ignore_ascii_case(q).then_some(base)
            })
            .unwrap_or(&id)
            .to_string();
        // The bare id, when the list names its quant too: that one instead.
        let id = match quant {
            Some(q) if repo == id => ids.get(&format!("{id}:{q}").to_lowercase()).cloned().unwrap_or(id),
            _ => id,
        };
        let repo = repo.as_str();
        if !seen.insert((repo.to_lowercase(), quant.map(str::to_lowercase))) {
            continue;
        }
        let name = row
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| repo.rsplit('/').next().unwrap_or(repo));
        let label = match quant {
            Some(q) => format!("{name} · {q}"),
            None => name.to_string(),
        };
        out.push(ModelInfo { label, id, ..Default::default() });
    }
    out
}

// ── Messages ──────────────────────────────────────────────────────────────────

/// What a dropped file adds to its message: text inline (cut), a PDF's text
/// (pdf_text.rs), anything else by name only.
fn file_note(name: &str, path: &str, chars: usize) -> String {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let binary = matches!(ext.as_str(), "pdf" | "jpg" | "jpeg" | "png" | "gif" | "webp");
    // Read no more than the inline limit can use (4 bytes per character at most).
    if ext == "pdf" {
        return match crate::pdf_text::text_cut(path, chars) {
            Some(text) => format!("File: {name}\nFile contents:\n{text}"),
            None => format!("File: {name}\n{}", crate::openai_compat::PDF_UNREAD),
        };
    }
    let text = if binary { None } else { read_prefix(path, chars.saturating_mul(4)) };
    match text {
        Some(text) if !text.is_empty() => {
            let mut body: String = text.chars().take(chars).collect();
            if body.len() < text.len() {
                body.push('\n');
                body.push_str(crate::pdf_text::CUT);
            }
            format!("File: {name}\nFile contents:\n{body}")
        }
        _ => format!("File: {name}"),
    }
}

/// The first `limit` bytes of a file as UTF-8 text (a character cut in half at
/// the end is dropped), or None for a file that is not text.
fn read_prefix(path: &str, limit: usize) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(limit as u64).read_to_end(&mut bytes).ok()?;
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(e) if e.utf8_error().error_len().is_none() => {
            let valid = e.utf8_error().valid_up_to();
            let mut bytes = e.into_bytes();
            bytes.truncate(valid);
            String::from_utf8(bytes).ok()
        }
        Err(_) => None,
    }
}

fn user_text(first: bool, context: Option<&ChatContext>, query: &str, chars: usize) -> String {
    match chat::turn_context(first, context) {
        Some(ChatContext::File { name, path }) => format!("{}\n\n{query}", file_note(name, path, chars)),
        Some(ChatContext::Window { app_name, title, url }) => {
            format!("{}\n\n{query}", chat::window_line(app_name, title, url.as_deref()))
        }
        None => query.to_string(),
    }
}

/// How long `message` reads to a model, in characters: a picture in it
/// (base64, hundreds of thousands of them) counts as the page it is, some
/// PAGE_TOKENS tokens, not as its text.
pub(crate) fn chars_of(message: &Value) -> usize {
    let mut pictures = 0;
    let mut plain = message.clone();
    if let Some(parts) = plain["content"].as_array_mut() {
        for part in parts.iter_mut().filter(|p| p["type"] == "image_url") {
            pictures += 1;
            part["image_url"]["url"] = Value::String(String::new());
        }
    }
    plain.to_string().len() + pictures * (crate::openai_compat::PAGE_TOKENS as usize) * 3
}

fn request_body(model: &str, system: &str, history: &[Value], user: &Value) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(history.iter().cloned());
    messages.push(user.clone());
    json!({ "model": model, "messages": messages, "stream": true, "max_tokens": MAX_TOKENS })
}

/// Whether `path` is a picture a model that sees can be sent.
pub(crate) fn is_image(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp")
}

/// The user's message: text only, or with its pictures for a model that
/// sees them. `shared`: the screenshots and the files shared from the screen
/// button (a model that doesn't see gets the text of the text files only).
#[cfg(test)]
fn user_message(vision: bool, first: bool, context: Option<&ChatContext>, query: &str, shared: &[String]) -> Value {
    user_message_in(vision, crate::openai_compat::MAX_PDF_PAGES, MAX_INLINE_CHARS, first, context, query, shared)
}

/// `user_message`, with at most `pages` of a PDF drawn for a model that sees,
/// and at most `chars` of a dropped file's text.
fn user_message_in(vision: bool, pages: u32, chars: usize, first: bool, context: Option<&ChatContext>, query: &str, shared: &[String]) -> Value {
    use crate::openai_compat::PdfAs;
    // A PDF: pictures of its pages for a model that sees, when it has few; else its text.
    let pdf = if vision { PdfAs::TextAndPages { pages, chars } } else { PdfAs::Text };
    let dropped = matches!(chat::turn_context(first, context), Some(ChatContext::File { path, .. }) if is_image(path) || crate::openai_compat::is_pdf(path));
    let user = if vision && dropped {
        crate::openai_compat::user_message(first, context, query, pdf)
    } else {
        json!({ "role": "user", "content": user_text(first, context, query, chars) })
    };
    let shared: Vec<String> = shared.iter().filter(|p| vision || !is_image(p)).cloned().collect();
    crate::openai_compat::with_images(user, &shared, pdf)
}

/// What the server said, in the user's language where Lumo knows it.
fn server_error(server: &Server, e: String) -> String {
    // The server dropped the answer halfway, or its model process ended
    // ("terminated", LM Studio): said as such, in the user's language.
    if lumo_local::Failure::Server(e.clone()).is_cut_short() {
        return tf(
            "{name} stopped the answer before it was over: the model may have crashed or run out of memory. Look at {name}, then ask again.",
            &[("name", &t(server.name))],
        );
    }
    if e.trim().is_empty() {
        return tf("{name} answered with an error and gave no reason. Look at {name}, then ask again.", &[("name", &t(server.name))]);
    }
    if server.id == "unsloth" && e.contains("No model loaded") {
        return t("No model is loaded in Unsloth Studio. Pick one above the chat box, and Lumo loads it.");
    }
    e
}

/// What went wrong, in the user's language.
fn failure(server: &Server, model: &str, base: &Url, f: Failure) -> String {
    match f {
        Failure::NotInstalled => tf("{model} isn't installed. Pick another model above the chat box.", &[("model", model)]),
        Failure::Unreachable => unreachable(base),
        Failure::TooLarge => t("The server's answer is too large."),
        Failure::CutShort => server_error(server, "terminated".into()),
        Failure::Status(_, e) | Failure::Server(e) => server_error(server, e),
    }
}

/// Where the requests of a chat go, with the clients for them.
pub(crate) fn endpoint(server: &Server, base: &Url) -> Result<Endpoint, String> {
    Ok(Endpoint {
        url: net::join(base, "v1/chat/completions"),
        authorization: bearer(server.key.as_deref()),
        // No limit on an answer that streams in, only on five minutes of silence.
        streaming: net::streaming_client(base, Duration::from_secs(300))?,
        whole: net::client(base, Duration::from_secs(600))?,
        // Once the answer flows, a minute of silence is a stream that hung.
        stall: Duration::from_secs(60),
        // Mantissa says what its model is doing: a silence is asked about, and
        // never answered by the same request again, whole.
        status: (server.id == "mantissa").then(|| net::join(base, "status")),
    })
}

/// What the server last said each chat's conversation takes, after an
/// answer with no tools: its tokens, and how many messages go before the next
/// question (the system message, the history, then this question and its
/// answer). The ring's live guess starts from there (`Rules::before`); a
/// conversation that changed since (compacted, rewound, stopped halfway) has
/// another length, and is guessed whole.
static COUNTED: std::sync::Mutex<Option<std::collections::HashMap<String, (u64, usize)>>> = std::sync::Mutex::new(None);

/// What each chat's last turn sent besides its conversation, in characters:
/// the system message and the tools. A compaction leaves them as they are
/// (chat.rs `compact`, the ring's estimate after it).
static FIXED: std::sync::Mutex<Option<std::collections::HashMap<String, usize>>> = std::sync::Mutex::new(None);

fn note_fixed(chat: &str, chars: usize) {
    FIXED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(std::collections::HashMap::new).insert(chat.to_string(), chars);
}

/// The system message and tools `chat`'s last turn sent (characters), once it had one since Lumo started.
pub fn fixed_chars(chat: &str) -> Option<usize> {
    FIXED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(chat).copied()
}

/// The tokens `chat`'s conversation took, when it is the same `messages` long as then.
fn counted_before(chat: &str, messages: usize) -> Option<u64> {
    COUNTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(chat).filter(|(_, n)| *n == messages).map(|(t, _)| *t)
}

/// What a turn left counted: the tokens and the messages before the next
/// question, or nothing to start from (its tools ran: their rounds aren't kept as sent).
fn note_counted(chat: &str, counted: Option<(u64, usize)>) {
    let mut map = COUNTED.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(std::collections::HashMap::new);
    match counted {
        Some(c) => map.insert(chat.to_string(), c),
        None => map.remove(chat),
    };
}

/// The app, for a turn (lumo-local's `Hooks`): the island shows the answer
/// and what it is doing, and Lumo's tools run and load.
struct Island<'a, P> {
    app: &'a AppHandle,
    chat: &'a Chat,
    events: &'a chat::ChatEvents,
    /// What the island shows: kept if Stop is pressed mid-answer.
    shown: &'a mut String,
    /// The tools called in this answer, for the conversation to keep (`ran_note`).
    ran: &'a mut Vec<String>,
    all: &'a [(String, String, Value)],
    /// The system message, for the tools loaded (and none, for a model that takes none).
    prompt_for: &'a P,
    asking: crate::tools::Asking,
    /// The user's tools run in the Windows sandbox when they can (Sandbox High).
    sandbox_high: bool,
    /// The server's id, as the ring knows it.
    server: &'static str,
    /// The context the model is loaded with, in tokens (0: not said), for the ring.
    context: u64,
    /// The model puts its plan right after its answer: its tools say nothing.
    hushed: bool,
    /// What its agents run with (run_agents, api_agents.rs).
    launch: &'a Launch<'a>,
    /// The screenshots the browser took in this round, for the model to see.
    pictures: Pictures,
}

/// What an agent of a local model's chat runs with (api_agents.rs): the
/// chat's server, model and tools. As many of its agents run together as the
/// server writes answers at once (its slots, local_models.rs `slots`): more
/// would only wait in the server's own line, or split the machine between them.
struct Launch<'a> {
    server: &'a Server,
    base: &'a Url,
    to: &'a Endpoint,
    model: &'a str,
    effort: Option<&'static str>,
    context: u64,
    workspace: bool,
    tools: Vec<(String, String, Value)>,
    asking: crate::tools::Asking,
    sandbox_high: bool,
    /// The model sees pictures, as far as its server says.
    sees: bool,
    /// What the answer has left of api_agents.rs MAX_ANSWER_AGENTS.
    budget: crate::api_agents::Budget,
}

/// How hard the model reasons (`level`, local_models.rs reasoning_effort) in
/// a request to server `server`. Unsloth Studio turns thinking on and off with
/// its own switch, and its `reasoning_effort` field never reaches a template
/// that reads the level itself (Inkling 2 Mini's maps "minimal" to 0.1, "max"
/// to 0.99, and takes 0.9 when it gets none): the level goes to the template
/// too, which one that doesn't read it leaves aside.
/// What a request to `server` asks of its answers besides the model's own:
/// Mantissa's `block_cjk`, its tokens of Chinese, Japanese and Korean
/// characters banned (a server without it ignores the field).
fn set_server_options(body: &mut Value, server: &Server) {
    if server.block_cjk {
        body["block_cjk"] = json!(true);
    }
}

fn set_reasoning(body: &mut Value, server: &str, level: &str) {
    body["reasoning_effort"] = json!(level);
    if server == "unsloth" {
        body["enable_thinking"] = json!(level != "none");
        body["chat_template_kwargs"] = json!({ "reasoning_effort": level });
    }
}

/// The least reasoning `caps` offers, as a request says it: Off, else the
/// lowest level; None for a model that doesn't say.
/// The longest answer to ask `server` for (`max_tokens`). None for Mantissa:
/// a request without one gets all its context leaves, measured by the server
/// itself on every round of tools. Asking for that room as Lumo guessed it at
/// the question failed once the turn's tools grew the prompt: a Mantissa the
/// user started without `--fit-max-tokens` (its own dashboard's, on 8080)
/// refused a prompt of 12,399 tokens + 122,872 asked, past its 131,072.
/// Another server, which may refuse an answer longer than its room, gets most
/// of it (`answer_room`), lowered as the turn goes (lumo_local `Rules::context`).
fn room_for(server: &str, context: u64, taken: u64) -> Option<u64> {
    (server != "mantissa").then(|| answer_room(context, taken))
}

/// `body`'s `max_tokens` as `room_for` has it: none at all for Mantissa,
/// whose answer then has all its context leaves. `request_body`'s 4 096 must
/// not stay: kept, it cut a long answer of Qwen4 at a high effort inside its
/// reasoning, before a word of the answer.
fn set_answer_room(body: &mut Value, server: &str, context: u64, taken: u64) {
    match room_for(server, context, taken) {
        Some(room) => body["max_tokens"] = json!(room),
        None => {
            if let Some(fields) = body.as_object_mut() {
                fields.remove("max_tokens");
            }
        }
    }
}

fn least_reasoning(caps: &crate::local_models::Caps) -> Option<&'static str> {
    ["off", "minimal", "low", "medium", "on"].into_iter().find_map(|l| crate::local_models::reasoning_effort(caps, l))
}

/// One agent's whole turn: its task alone, the chat's tools (no more
/// agents), its rounds of tools, and its last word as the report.
async fn agent_turn(app: &AppHandle, chat_id: &str, l: &Launch<'_>, task: crate::api_agents::Task, sink: crate::api_agents::Sink) -> Result<String, String> {
    let user = json!({ "role": "user", "content": task.task });
    let mut body = request_body(l.model, crate::api_agents::SYSTEM, &[], &user);
    set_server_options(&mut body, l.server);
    let tools = if l.tools.is_empty() { Value::Null } else { crate::openai_compat::function_tools(&l.tools) };
    let prompt_chars = crate::api_agents::SYSTEM.len() + task.task.len() + if tools.is_null() { 0 } else { tools.to_string().len() };
    set_answer_room(&mut body, l.server.id, l.context, (prompt_chars / 3) as u64);
    if !tools.is_null() {
        body["tools"] = tools;
    }
    if let Some(level) = l.effort {
        set_reasoning(&mut body, l.server.id, level);
    }
    if matches!(l.server.id, "ollama" | "lmstudio" | "unsloth") {
        body["stream_options"] = json!({ "include_usage": true });
    }
    let rules = lumo_local::Rules {
        key: format!("{}\u{0}{}", l.server.id, l.model),
        query: &task.task,
        workspace: l.workspace,
        changes: &[crate::workspace::WRITE, crate::workspace::EDIT, crate::workspace::DELETE, crate::terminal::RUN],
        max_rounds: crate::api_agents::MAX_AGENT_ROUNDS,
        pause: Duration::from_secs(1),
        text_only: None,
        plan: None,
        before: None,
        context: l.context,
        // An agent writes to the chat's model, not to the user.
        after_tools: None,
    };
    let names: Vec<String> = l.tools.iter().map(|(id, _, _)| id.clone()).collect();
    let mut hooks = AgentHooks { app, chat_id, server: l.server.id, names, asking: l.asking, sandbox_high: l.sandbox_high, sink, pictures: Pictures::default(), sees: l.sees, settled: 0 };
    // Its own streams, not the chat's: no act of the chat's read in them.
    let outcome = crate::act_stream::unread(lumo_local::run(l.to, &mut body, &rules, &mut hooks)).await.map_err(|f| failure(l.server, l.model, l.base, f))?;
    let answer = without_note(&outcome.answer());
    if answer.trim().is_empty() {
        return Err(t("No response text."));
    }
    Ok(answer)
}

/// An agent's turn, as lumo-local runs it: its signs of life and steps go to its row.
struct AgentHooks<'a> {
    app: &'a AppHandle,
    chat_id: &'a str,
    server: &'static str,
    names: Vec<String>,
    asking: crate::tools::Asking,
    sandbox_high: bool,
    sink: crate::api_agents::Sink,
    /// The screenshots the browser took in this round, for the model to see.
    pictures: Pictures,
    /// The model sees pictures, as far as its server says.
    sees: bool,
    /// The most tokens a request of its took, as the server said at its end:
    /// the row's count, which a live one (`filling`) only goes above.
    settled: u64,
}

/// The screenshots a round's browser calls took (PNG, base64), kept for
/// lumo-local to send after the round's answers.
type Pictures = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// Runs one of the chat's tools for a turn of a local model, keeping the
/// screenshot it may take in `pictures` (`None`: a model that sees none,
/// told so): what it answered, and whether it failed.
#[allow(clippy::too_many_arguments)]
async fn run_tool(app: &AppHandle, chat: &str, server: &'static str, agent: Option<&str>, name: &str, input: Value, asking: crate::tools::Asking, high: bool, pictures: Option<&Pictures>) -> (String, bool) {
    let (text, failed, image) = crate::tools::call_for_chat(app, chat, server, agent, name, input, asking, high).await;
    match (image, pictures) {
        (Some(png), Some(pictures)) => pictures.lock().unwrap_or_else(|e| e.into_inner()).push(png),
        (Some(_), None) => return (format!("{text}\n\n{}", no_pictures_note(name)), failed),
        (None, _) => {}
    }
    (text, failed)
}

/// What a model that sees no pictures is told in place of the one a tool gave:
/// for the browser, to read the page as text; for a picture a project's
/// coordinator read (orchestra_reads.rs), that it can't see it.
fn no_pictures_note(tool: &str) -> &'static str {
    if tool == crate::orchestra_reads::READ_FILE {
        NO_PICTURE_READ
    } else {
        lumo_local::guard::NO_PICTURES
    }
}

const NO_PICTURE_READ: &str = "(This model doesn't see pictures: the picture can't be shown to you. Don't guess what it shows: tell the user, or start a thread whose model sees pictures to look at it.)";

/// What an agent's row says its model does between two steps: reads the
/// prompt, reasons, writes a call. The island keeps these kinds out of its
/// steps (src/core/chat-agents.ts PASSING). None for the rest (a retry…),
/// which leaves the row as it was.
fn agent_doing(doing: Doing) -> Option<Activity> {
    match doing {
        Doing::Prompt | Doing::Reading { .. } => Some(Activity::new("prompt", "")),
        Doing::Thinking | Doing::Reasoning => Some(Activity::new("reasoning", "")),
        Doing::Calling(name) => Some(Activity::new("calling", crate::claude_code::pretty_tool(&name))),
        _ => None,
    }
}

/// What the island says a tool is doing, for the tools every chat has.
fn tool_activity(name: &str, input: &Value) -> Activity {
    if crate::web_search::NAMES.contains(&name) {
        crate::web_search::activity(name)
    } else if crate::browser::NAMES.contains(&name) {
        crate::browser::activity(input)
    } else if crate::workspace::NAMES.contains(&name) {
        crate::workspace::activity(name, input)
    } else if crate::terminal::NAMES.contains(&name) {
        crate::terminal::activity(input)
    } else if crate::github_tools::NAMES.contains(&name) {
        crate::github_tools::activity(name, input)
    } else if crate::orchestra_reads::NAMES.contains(&name) {
        crate::orchestra_reads::activity(name, input)
    } else {
        Activity::new("tool", crate::claude_code::pretty_tool(name))
    }
}

impl lumo_local::Hooks for AgentHooks<'_> {
    fn shown(&mut self, _text: &str) {
        self.sink.chunk();
    }

    fn doing(&mut self, doing: Doing) {
        // Between its steps its row says what the model does, not the step
        // before (a long reasoning showed a command long over).
        match agent_doing(doing) {
            Some(now) => self.sink.doing(now),
            None => self.sink.chunk(),
        }
    }

    fn used(&mut self, tokens: u64) {
        self.settled = self.settled.max(tokens);
        self.sink.settled(self.settled);
    }

    fn filling(&mut self, now: lumo_local::Filling) {
        // Its tokens rise as the model reads and writes, not only at a request's end.
        self.sink.filling(self.settled.max(now.used));
    }

    fn without_tools(&mut self) -> String {
        crate::api_agents::SYSTEM.to_string()
    }

    fn load(&mut self, _name: &str, _input: &Value, _offered: &[String]) -> Option<Loaded> {
        None
    }

    fn known(&self) -> Vec<String> {
        self.names.clone()
    }

    fn signal(&mut self) {
        self.sink.chunk();
    }

    fn call(&mut self, name: &str, input: Value) -> impl std::future::Future<Output = (String, bool)> + Send {
        self.sink.step(tool_activity(name, &input));
        let (app, chat, server, asking, high, name, sink, pictures) = (self.app, self.chat_id.to_string(), self.server, self.asking, self.sandbox_high, name.to_string(), self.sink.clone(), self.sees.then(|| self.pictures.clone()));
        async move {
            let agent = sink.id().to_string();
            sink.alive_while(Box::pin(run_tool(app, &chat, server, Some(&agent), &name, input, asking, high, pictures.as_ref()))).await
        }
    }

    fn pictures(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.pictures.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl<P: Fn(&[String], bool) -> String + Sync> lumo_local::Hooks for Island<'_, P> {
    fn shown(&mut self, text: &str) {
        text.clone_into(self.shown);
        self.events.delta(self.app, text);
    }

    /// The ring follows each round of tools, not only the end of the answer.
    fn used(&mut self, tokens: u64) {
        let usage = crate::chat_usage::ChatUsage {
            provider: self.server.to_string(),
            context: Some(crate::chat_usage::ContextUse { chat: self.chat.id().to_string(), used: tokens, total: self.context }),
            tokens: None,
            requests: None,
            credits: None,
        };
        let _ = self.app.emit("chat-usage", usage);
    }

    /// The ring while the answer runs (concepts/contesto-locale-dal-vivo):
    /// the prompt as far as the server has read it, then the tokens made on
    /// top; about, where the prompt's size is guessed. `live`: the count at
    /// the end replaces it, and the chat isn't compacted by it.
    fn filling(&mut self, now: lumo_local::Filling) {
        let mut context = json!({ "chat": self.chat.id(), "used": now.used, "total": self.context, "live": true });
        if now.estimate {
            context["estimate"] = json!(true);
        }
        if let Some((read, of)) = now.reading {
            context["reading"] = json!([read, of]);
        }
        let _ = self.app.emit("chat-usage", json!({ "provider": self.server, "context": context }));
    }

    /// The tokens the model made in this turn and how fast: the line under
    /// the answer (views/chat.ts, Settings → Chat → Local models).
    fn made(&mut self, made: lumo_local::Made) {
        if !self.hushed {
            let speed = json!({
                "chat": self.chat.id(),
                "tokens": made.tokens,
                "secs": made.secs,
                "reasoning": made.reasoning,
                "promptTokens": made.prompt_tokens,
                "promptSecs": made.prompt_secs,
                "totalSecs": made.total_secs,
            });
            // A project's member: kept for its answer (orchestra.rs).
            if crate::orchestra::is_member_chat(self.chat.id()) {
                let mut kept = speed.clone();
                if let Some(o) = kept.as_object_mut() {
                    o.remove("chat");
                }
                crate::orchestra::made(self.chat.id(), &kept);
            }
            let _ = self.app.emit("chat-tokens", speed);
        }
    }

    fn doing(&mut self, doing: Doing) {
        self.events.signal(self.app);
        self.events.activity(self.app, match doing {
            Doing::Prompt => Activity::new("prompt", ""),
            // "read/total/cache/ms": the percentage, the tokens and how fast (views/chat-messages.ts timedLabel).
            Doing::Reading { read, total, cache, ms } => Activity::new("prompt", format!("{read}/{total}/{cache}/{ms}")),
            Doing::Thinking => Activity::thinking(),
            Doing::Reasoning => Activity::new("reasoning", ""),
            Doing::Calling(name) => Activity::new("calling", crate::claude_code::pretty_tool(&name)),
            Doing::Retrying { attempt, of } => Activity::new("retry", format!("{attempt}/{of}")),
            Doing::Whole => Activity::new("whole", ""),
            Doing::Correcting(why) => Activity::new("correcting", match why {
                lumo_local::Correction::Written => "written",
                lumo_local::Correction::SaidDone => "done",
                lumo_local::Correction::Stopped => "stopped",
            }),
        });
    }

    fn without_tools(&mut self) -> String {
        (self.prompt_for)(&[], false)
    }

    fn load(&mut self, name: &str, input: &Value, offered: &[String]) -> Option<Loaded> {
        // More of Lumo's tools, from now on in this chat: asked for by name,
        // or called straight from the catalog.
        let wanted = if name == profile::MORE {
            profile::asked(self.all, input)
        } else if profile::in_catalog(self.all, offered, name) {
            vec![name.to_string()]
        } else {
            return None;
        };
        let now = profile::loaded(self.chat.id(), &wanted);
        let tools = profile::pick(self.all, &now);
        Some(Loaded {
            wanted,
            tools: crate::openai_compat::function_tools(&tools),
            names: tools.iter().map(|(id, _, _)| id.clone()).collect(),
            system: (self.prompt_for)(&now, true),
        })
    }

    fn known(&self) -> Vec<String> {
        self.all.iter().map(|(id, _, _)| id.clone()).collect()
    }

    fn show_plan(&mut self, input: &Value) {
        crate::tools::show_plan(self.app, self.chat.id(), self.server, input);
    }

    fn hush(&mut self, on: bool) {
        self.hushed = on;
    }

    /// The island's sign of life (chat_agents.rs): once a second at most, so every piece of the stream may call it.
    fn signal(&mut self) {
        self.events.signal(self.app);
    }

    fn call(&mut self, name: &str, input: Value) -> impl std::future::Future<Output = (String, bool)> + Send {
        if !self.hushed {
            self.events.activity(self.app, tool_activity(name, &input));
        }
        self.ran.push(if name == crate::web_search::SEARCH {
            let query = input.get("query").and_then(Value::as_str).unwrap_or("").trim().chars().take(120).collect::<String>();
            format!("{name} \"{query}\"")
        } else {
            name.to_string()
        });
        let (app, chat, server, asking, high, name, pictures) = (self.app, self.chat.id().to_string(), self.server, self.asking, self.sandbox_high, name.to_string(), self.launch.sees.then(|| self.pictures.clone()));
        let launch = self.launch;
        async move {
            // Agents of its own (api_agents.rs): as many together as the
            // server writes answers at once (local_models.rs slots), the
            // others in line; one at a time when it doesn't say. Their reports are the result.
            if name == crate::api_agents::RUN {
                let at_once = crate::local_models::slots(launch.server, launch.model).await.map_or(1, |s| s.room(crate::api_agents::MAX_AGENTS));
                let chat_id = chat.clone();
                let turn: crate::api_agents::Turn = Box::new(move |task, sink| {
                    let chat_id = chat_id.clone();
                    Box::pin(async move { agent_turn(app, &chat_id, launch, task, sink).await })
                });
                let run = Box::pin(crate::api_agents::run(app, &chat, launch.server.id, &input, at_once, &launch.budget, turn));
                return crate::chat_agents::alive_while(app, &chat, run).await;
            }
            run_tool(app, &chat, server, None, &name, input, asking, high, pictures.as_ref()).await
        }
    }

    fn pictures(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.pictures.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// A context from which an answer's tool rounds stay in the conversation
/// (`kept_rounds`): a model with a smaller one gets their names only
/// (`ran_note`), as its context would fill with them.
const KEEP_ROUNDS_FROM: u64 = 32_768;
/// The most of one tool result kept for the turns after (a long file read):
/// the rest is cut, with a line that says how to get it again.
const KEPT_RESULT_CHARS: usize = 12_000;

/// The tool rounds of an answer, to go to the model again with the next
/// questions: its calls and their results as it was sent them, from the
/// messages after the question (`from`). Only those: Lumo's own notes to it
/// (a correction, the plan's reminder), and the pictures a tool took, stay
/// in their turn. A long result is cut to `KEPT_RESULT_CHARS`.
fn kept_rounds(messages: &[Value], from: usize) -> Vec<Value> {
    let mut out = Vec::new();
    for m in messages.iter().skip(from) {
        let call = m["role"] == "assistant" && m["tool_calls"].as_array().is_some_and(|c| !c.is_empty());
        if call {
            out.push(m.clone());
        } else if m["role"] == "tool" {
            let mut m = m.clone();
            if let Some(text) = m["content"].as_str().filter(|t| t.chars().count() > KEPT_RESULT_CHARS) {
                let head: String = text.chars().take(KEPT_RESULT_CHARS).collect();
                m["content"] = json!(format!("{head}\n\n(Lumo: the rest of this result was left out of the conversation. Run the tool again if you need it.)"));
            }
            out.push(m);
        }
    }
    out
}

/// What stays in the conversation of the tools an answer called: their
/// results don't (they would fill a small context), so without it the model
/// takes its earlier searches for never made, and agrees when told so. It
/// goes after the question (`asked_with`), not in the answer: a small model
/// that saw it at the end of its own answers wrote it again in its new ones.
fn ran_note(ran: &[String]) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let calls: Vec<&str> = ran.iter().filter(|c| seen.insert(c.as_str())).map(String::as_str).take(10).collect();
    (!calls.is_empty()).then(|| format!("(Lumo's note, not shown to the user: the tools called to answer this: {}.)", calls.join(", ")))
}

/// What the model is told of its answer that failed halfway (`error`, as the
/// island says it), after the question as `ran_note`: what it wrote and did
/// is kept, so it goes on from there.
fn interrupted_note(error: &str) -> String {
    let error: String = error.split(crate::chat::ERROR_DETAIL).next().unwrap_or(error).trim().chars().take(300).collect();
    format!("(Lumo's note, not shown to the user: the answer to this was cut off before it was over ({error}). What it wrote and what the tools did are kept: when asked to continue, check what is done and go on from there.)")
}

/// The question as the conversation keeps it: with Lumo's notes on its answer after it.
fn asked_with(mut user: Value, notes: impl IntoIterator<Item = String>) -> Value {
    for note in notes {
        append_text(&mut user, &note);
    }
    user
}

/// An answer without Lumo's notes, should a model write one again (lumo-local sse.rs).
fn without_note(answer: &str) -> String {
    lumo_local::sse::without_notes(answer)
}

/// The log's line for a turn: what it sent, what it took, how it ended.
fn log_turn(server: &Server, model: &str, prompt: usize, tools: usize, outcome: &Result<Outcome, Failure>) {
    let how = match outcome {
        Ok(o) => {
            let end = match o.end {
                End::Answer => "answered",
                End::Cut => "cut at the length limit",
                End::Rounds => "stopped after the last round of tools",
            };
            let used = o.used.map(|u| format!(", {u} tokens used")).unwrap_or_default();
            let fixes = if o.fixes.is_empty() { String::new() } else { format!(", put right: {}", o.fixes.join(", ")) };
            let notes = if o.notes.is_empty() { String::new() } else { format!(", on the way: {}", o.notes.join(" | ")) };
            format!("{end}{} after {} rounds{used}{fixes}{notes}", if o.whole { " whole" } else { "" }, o.rounds)
        }
        Err(f) => format!("failed: {f:?}"),
    };
    crate::log::line(format!("[local] {} {model}: ~{prompt} tokens of prompt, {tools} tools; {how}", server.id));
}

/// `work` (a model's load), with a sign of life for the chat every
/// chat_agents::HEARTBEAT while it runs: Ollama's load answers nothing until the model
/// is in, which can take minutes, and the island would take it for stuck. The
/// timer lives only as long as the load (no CPU while the island is idle).
async fn alive_while<T>(app: &AppHandle, events: &chat::ChatEvents, work: impl std::future::Future<Output = T> + Unpin) -> T {
    crate::chat_agents::alive_while(app, events.chat_id(), work).await
}

/// One chat turn with a model server.
#[allow(clippy::too_many_arguments)]
pub async fn send(
    app: &AppHandle,
    chat: &Chat,
    server: &Server,
    model: &str,
    caps: &Caps,
    effort: &str,
    mode: &str,
    sandbox: &str,
    query: String,
    context: Option<ChatContext>,
    shared: &[String],
    usage: &mut Option<crate::chat_usage::ChatUsage>,
) -> Result<ChatReply, String> {
    // The screen, when Security lets the AI use it, for a model that takes
    // tools and sees pictures.
    let sees = caps.tools != Some(false) && caps.vision != Some(false);
    let screen = if model.is_empty() { None } else { crate::computer::api_turn(app, server.id, chat.id(), crate::tools::chat_mode(mode), model, sees) };
    let note = screen.as_ref().map(|(_, note)| note.clone());
    let reply = Box::pin(send_turn(app, chat, server, model, caps, effort, mode, sandbox, query, context, shared, usage, note.as_deref())).await;
    crate::computer::with_recap(screen.map(|(turn, _)| turn), reply)
}

/// `send`'s turn; `screen`: the computer note, when the turn may use it.
#[allow(clippy::too_many_arguments)]
async fn send_turn(
    app: &AppHandle,
    chat: &Chat,
    server: &Server,
    model: &str,
    caps: &Caps,
    effort: &str,
    mode: &str,
    sandbox: &str,
    query: String,
    context: Option<ChatContext>,
    shared: &[String],
    usage: &mut Option<crate::chat_usage::ChatUsage>,
    screen: Option<&str>,
) -> Result<ChatReply, String> {
    let base = base_url(server)?;
    if model.is_empty() {
        return Err(t("Pick a model above the chat box first."));
    }
    let turn = chat.begin(server.id);
    crate::outside::turn(chat.id(), turn.first, &query, matches!(context, Some(ChatContext::File { .. })) || !shared.is_empty());
    // The chat's plan, when it isn't done: said with the question.
    let open_plan = if caps.tools == Some(false) { None } else { crate::island_tools::open_plan(chat.id()) };
    // The tools, unless the server says the model takes none.
    // Run automatically ("off") is the local chat's own mode; the rest read as the CLIs'.
    let mode = crate::tools::chat_mode(mode);
    // Lumo's email tools, usable only while this turn runs.
    let mail = if caps.tools == Some(false) { "" } else { crate::mail::ai_tools(app) };
    let _mail = (!mail.is_empty()).then(crate::mail::agent_turn);
    // Lumo's own web search, when the user turned it on (web_search.rs).
    let web = caps.tools != Some(false) && tauri::async_runtime::spawn_blocking(crate::web_search::enabled).await.unwrap_or(false);
    // How many rounds of tools it may take (Settings → Local models).
    let max_rounds = tauri::async_runtime::spawn_blocking(|| tool_rounds(crate::settings::load().local_tool_rounds))
        .await
        .unwrap_or(DEFAULT_TOOL_ROUNDS as usize);
    // The agents' browser, when the user let them browse (browser.rs).
    let browser = caps.tools != Some(false) && tauri::async_runtime::spawn_blocking(crate::browser::enabled).await.unwrap_or(false);
    let computer = screen.is_some();
    // The work on the screen handed to the models picked for it (computer_handoff.rs).
    let hands = if computer { crate::computer_handoff::hands_now(app, chat.id(), server.id) } else { crate::computer_handoff::Hands::Own };
    // Every tool the chat could have; a local model starts with the core ones
    // and those of the groups the question names (local_profile.rs).
    let all = if caps.tools == Some(false) {
        Vec::new()
    } else {
        let sandbox_high = sandbox != "low";
        let all = tauri::async_runtime::spawn_blocking(move || {
            let mut all = crate::tools::chat_tools(mail, web, true, browser);
            // The screen, for a turn that may use it (computer.rs).
            if computer {
                all.extend(crate::computer::api_tools());
            }
            // Commands in its folder, in the Windows sandbox, when the user let it (terminal.rs).
            if crate::terminal::offered(sandbox_high) {
                all.push(crate::terminal::api_tool());
            }
            all
        })
        .await
        .unwrap_or_default();
        let mut all = tools_for_mode(all, mode);
        // Agents of its own, one at a time (api_agents.rs).
        all.push(crate::api_agents::tool());
        // A member of an orchestra: its role's tools (orchestra.rs).
        crate::orchestra::shape_tools(chat.id(), &mut all);
        // The work on the screen handed to the models picked for it (computer_handoff.rs).
        if computer {
            crate::computer_handoff::shape_tools(chat.id(), hands, &mut all);
        }
        all
    };
    let user_tools: Vec<_> = all.iter().filter(|(id, _, _)| profile::group_of(id) == Some(profile::Group::User)).cloned().collect();
    let mut named = profile::named_groups(&query, &user_tools);
    // The plan tool always, for a model that takes tools: it makes a plan
    // for a job of more than one step without being asked to (as Claude
    // Code does), not only when the question says "plan".
    if (mode == "plan" || caps.tools != Some(false)) && !named.contains(&profile::Group::Plan) {
        named.push(profile::Group::Plan);
    }
    if chat.is_workshop() {
        named.push(profile::Group::User);
    }
    let loaded = profile::loaded(chat.id(), &profile::in_groups(&all, &named));
    let tools = profile::pick(&all, &loaded);
    let web = web && tools.iter().any(|(id, _, _)| crate::web_search::NAMES.contains(&id.as_str()));
    let asking = crate::tools::Asking::for_local(mode);
    crate::tools::turn_begins(chat.id(), mode);
    let sandbox_high = sandbox != "low";
    let workspace = tools.iter().any(|(id, _, _)| id == crate::workspace::COPY);
    let terminal = tools.iter().any(|(id, _, _)| id == crate::terminal::RUN);
    let today = profile::today();
    let mail_on = !crate::mail::ai_tools(app).is_empty();
    // What the model is told, for the tools it has loaded (and none, when the
    // server takes none: then, with email on, that it can't read it).
    let orchestra_note = crate::orchestra::note(chat.id(), false);
    let prompt_for = |loaded: &[String], tools: bool| {
        let groups: Vec<profile::Group> = profile::Group::ALL.into_iter().filter(|g| loaded.iter().any(|id| profile::group_of(id) == Some(*g))).collect();
        let catalog = profile::catalog(&all, loaded);
        let mut prompt = profile::system_prompt(&profile::Prompt {
            today: &today,
            tools,
            web: web && tools,
            timer: tools,
            workspace: workspace && tools,
            terminal: terminal && tools,
            groups: &groups,
            catalog: &catalog,
            mail: if mode == "plan" && !mail.is_empty() { "mail" } else { mail },
            plan: mode == "plan",
            workshop: chat.is_workshop(),
        });
        if !tools && mail_on {
            prompt.push_str(NO_MAIL_TOOLS);
        }
        // A member of an orchestra: its role (orchestra.rs).
        prompt.push_str(&orchestra_note);
        // The screen, for a turn that may use it (computer.rs).
        if tools {
            prompt.push_str(screen.unwrap_or_default());
            if computer {
                prompt.push_str(crate::computer_handoff::note(chat.id(), hands));
            }
        }
        prompt
    };
    let mut system = prompt_for(&loaded, !tools.is_empty());
    // No email goes with the question by itself (mail.rs): a model that takes
    // no tools can't read it, and says so instead of finding no email.
    if caps.tools == Some(false) && mail_on && !system.ends_with(NO_MAIL_TOOLS) {
        system.push_str(NO_MAIL_TOOLS);
    }
    // Built once the model is in memory, when its server says what it can do.
    let mut user = Value::Null;
    let mut body = Value::Null;

    // What the island shows so far: kept if Stop is pressed mid-answer. What
    // was said before each round of tools stays above the round after it.
    let mut shown = String::new();
    let mut ran: Vec<String> = Vec::new();
    // The model's context, once known: a big one keeps the tool rounds (`kept_rounds`).
    let mut context_known: u64 = 0;
    let events = chat.events();
    let answer = async {
        // A model not in memory is loaded first, so the island can say so
        // (with how far, when LM Studio tells); a local model then reads the
        // whole prompt before it writes, which takes a while too.
        // The picker is loading this model already: that load is waited for,
        // with its percent, rather than taken for a model in memory.
        let mut caps = caps.clone();
        // Each step of the load is a sign of life: a big model takes minutes,
        // and one whose server tells no percent still gives one now and then.
        if let Some(load) = crate::local_models::picker_load(server, model) {
            events.signal(app);
            events.activity(app, Activity::new("loading", ""));
            let waited = Box::pin(crate::local_models::wait_for_picker(load, |percent| {
                events.signal(app);
                events.activity(app, Activity::new("loading", percent.to_string()));
            }));
            alive_while(app, &events, waited).await;
            caps = crate::local_models::caps(server, model).await;
        }
        if caps.loaded == Some(false) {
            events.signal(app);
            events.activity(app, Activity::new("loading", ""));
            let loading = Box::pin(crate::local_models::load(server, model, |percent| {
                events.signal(app);
                events.activity(app, Activity::new("loading", percent.to_string()));
            }));
            let loaded = alive_while(app, &events, loading).await;
            if let Err(e) = loaded {
                crate::log::line(format!("[local] loading {model}: {e}"));
                // Unsloth Studio answers nothing until a model is in: its reason, said.
                if server.id == "unsloth" {
                    return Err(tf("Unsloth Studio couldn't load the model: {error}", &[("error", &e)]));
                }
            }
            caps = crate::local_models::caps(server, model).await;
        }
        // Pictures go unless the server says the model doesn't see them; one
        // that refuses them is asked again without (below).
        // A PDF's pages go as pictures as far as the context leaves room for
        // them, past the instructions, the tools, the conversation and the answer.
        let context_size = if caps.loaded_context > 0 { caps.loaded_context } else { caps.max_context };
        context_known = context_size;
        let fixed_chars = system.len() + if tools.is_empty() { 0 } else { crate::openai_compat::function_tools(&tools).to_string().len() };
        note_fixed(chat.id(), fixed_chars);
        let taken_chars = fixed_chars + turn.history.iter().map(chars_of).sum::<usize>() + query.len();
        let taken = (taken_chars / 3) as u64 + u64::from(MAX_TOKENS);
        let pages = crate::openai_compat::pages_that_fit(context_size, taken);
        let chars = file_chars(context_size, (taken_chars / 3) as u64);
        user = user_message_in(caps.vision != Some(false), pages, chars, turn.first, context.as_ref(), &query, shared);
        // The same for a model that doesn't see: what goes if the server refuses the pictures.
        let mut text_only = user_message_in(false, 0, chars, turn.first, context.as_ref(), &query, shared);
        // A dropped file, to work on: where it is, to copy it.
        if workspace {
            if let Some(ChatContext::File { path, .. }) = chat::turn_context(turn.first, context.as_ref()) {
                let note = format!("(This file is at {path}: copy it with {} to work on it, or to read all of it.)", crate::workspace::COPY);
                append_text(&mut user, &note);
                append_text(&mut text_only, &note);
            }
        }
        if let Some(plan) = open_plan.as_ref().filter(|_| tools.iter().any(|(id, _, _)| id == crate::island_tools::UPDATE_PLAN)) {
            let note = lumo_local::plan::turn_note(plan);
            append_text(&mut user, &note);
            append_text(&mut text_only, &note);
        }
        body = request_body(model, &system, &turn.history, &user);
        set_server_options(&mut body, server);
        // As long an answer as the context leaves room for, not 4 096 tokens.
        // The question counts as sent: the file's text, and a picture as the page it is.
        let prompt_chars = taken_chars - query.len() + chars_of(&user);
        set_answer_room(&mut body, server.id, context_size, (prompt_chars / 3) as u64);
        if !tools.is_empty() {
            body["tools"] = crate::openai_compat::function_tools(&tools);
        }
        if let Some(level) = crate::local_models::reasoning_effort(&caps, effort) {
            set_reasoning(&mut body, server.id, level);
        }
        // How much of the context the chat fills comes with the last event (the ring).
        if matches!(server.id, "ollama" | "lmstudio" | "unsloth") {
            body["stream_options"] = json!({ "include_usage": true });
        }
        // How far it has read the prompt, while it reads it: llama.cpp's llama-server says so when
        // asked (Unsloth Studio serves its endpoints), Mantissa too; LM Studio and Ollama have no such field.
        if matches!(server.id, "mantissa" | "unsloth" | "custom") {
            body["return_progress"] = json!(true);
        }
        let to = endpoint(server, &base)?;
        let rules = lumo_local::Rules {
            key: format!("{}\u{0}{model}", server.id),
            query: &query,
            workspace,
            changes: &[crate::workspace::WRITE, crate::workspace::EDIT, crate::workspace::DELETE, crate::terminal::RUN],
            max_rounds,
            pause: Duration::from_secs(1),
            text_only: (text_only != user).then_some(text_only),
            plan: open_plan.clone(),
            before: counted_before(chat.id(), 1 + turn.history.len()),
            context: context_size,
            after_tools: Some(profile::after_tools(&query)),
        };
        let effort_level = crate::local_models::reasoning_effort(&caps, effort);
        let launch = Launch {
            server,
            base: &base,
            to: &to,
            model,
            effort: effort_level,
            context: context_size,
            workspace,
            tools: crate::api_agents::sub_tools(&tools).into_iter().filter(|(id, _, _)| id != profile::MORE).collect(),
            asking,
            sandbox_high,
            sees: caps.vision != Some(false),
            budget: Default::default(),
        };
        let mut island = Island { app, chat, events: &events, shown: &mut shown, ran: &mut ran, all: &all, prompt_for: &prompt_for, asking, sandbox_high, server: server.id, context: context_size, hushed: false, launch: &launch, pictures: Pictures::default() };
        // An act read as it is written (act_stream.rs), its actions started at once.
        let outcome = crate::act_stream::reading(chat.id(), lumo_local::run(&to, &mut body, &rules, &mut island)).await;
        log_turn(server, model, prompt_chars / 3, tools.len(), &outcome);
        outcome.map_err(|f| failure(server, model, &base, f))
    };
    let streamed = chat.unless_stopped(answer).await;
    let plain = chat::plain_question(turn.first, context.as_ref(), &query);
    // The question as it went, without the pictures a server refused.
    let user = match body["messages"].get(1 + turn.history.len()) {
        Some(sent) if !sent.is_null() => sent.clone(),
        _ => user,
    };
    // What it read and ran stays for the next questions, in a big context;
    // else their names only.
    let rounds = if context_known >= KEEP_ROUNDS_FROM {
        body["messages"].as_array().map(|m| kept_rounds(m, 2 + turn.history.len())).unwrap_or_default()
    } else {
        Vec::new()
    };
    let note = if rounds.is_empty() { ran_note(&ran) } else { None };
    let Some(outcome) = streamed else {
        // The connection is closed. What was written stays in the conversation.
        if !shown.is_empty() {
            chat.commit_with_rounds(&turn, asked_with(user, note), rounds, json!({ "role": "assistant", "content": shown }), &plain, &shown);
        }
        return Ok(ChatReply::stopped(shown, None));
    };
    let outcome = match outcome {
        Ok(outcome) => outcome,
        // It failed after its tools ran or its words came (the server lost
        // the model halfway, even when asked again): what was done stays in
        // the conversation, the model told it was cut off, and the island
        // says so under it, so "continue" goes on from there instead of
        // starting over. Files the tools changed are changed either way.
        Err(e) if !ran.is_empty() || !shown.trim().is_empty() => {
            let user = asked_with(user, note.into_iter().chain([interrupted_note(&e)]));
            chat.commit_with_rounds(&turn, user, rounds, json!({ "role": "assistant", "content": shown }), &plain, &shown);
            let mut reply = ChatReply::answer(shown, None);
            reply.warning = Some(crate::chat::ChatWarning { kind: "interrupted".into(), message: e });
            return Ok(reply);
        }
        Err(e) => return Err(e),
    };
    // Where the next turn's live ring starts from (an answer with no tools).
    note_counted(chat.id(), outcome.used.filter(|_| outcome.rounds == 0).map(|used| (used, 1 + turn.history.len() + 2)));
    // How full the context is, out of what the model is loaded with now.
    if let Some(used) = outcome.used {
        let now = crate::local_models::caps(server, model).await;
        let total = if now.loaded_context > 0 { now.loaded_context } else { now.max_context };
        *usage = Some(crate::chat_usage::ChatUsage {
            provider: server.id.to_string(),
            context: Some(crate::chat_usage::ContextUse { chat: chat.id().to_string(), used, total }),
            tokens: None,
            requests: None,
            credits: None,
        });
    }
    // After the tools, what was said before each call comes first; an answer
    // stopped at the length limit says so under it.
    let mut answer = without_note(&outcome.answer());
    if outcome.end == End::Cut {
        // Cut before a word of it: the context was full, or its reasoning took all the room.
        let full = usage.as_ref().and_then(|u| u.context.as_ref()).is_some_and(|c| c.total > 0 && c.used * 10 >= c.total * 9);
        let why = if !answer.trim().is_empty() {
            t("The answer was cut off at the length limit: ask to continue.")
        } else if full {
            t("The context is full and the model had no room left to answer: compact the chat from the context ring, then ask again.")
        } else {
            t("The model used all its room reasoning and wrote no answer: ask again, or turn reasoning down.")
        };
        answer = format!("{answer}\n\n_{why}_").trim_start().to_string();
    }
    // Still at its tools after all its rounds: its last calls never ran, and
    // the chat says so under what it wrote, as an API model's does.
    let capped = (outcome.end == End::Rounds).then_some(max_rounds);
    if let Some(rounds) = capped {
        answer = [answer.trim(), &crate::claude::capped_note(rounds)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
    }
    if answer.is_empty() {
        return Err(t("No response text."));
    }
    chat.commit_with_rounds(&turn, asked_with(user, note), rounds, json!({ "role": "assistant", "content": answer }), &plain, &answer);
    Ok(ChatReply { capped, ..ChatReply::answer(answer, None) })
}

/// A web search made by Unsloth Studio itself (its `web_search` tool, with
/// the model it has in memory), for a chat with it: its engines answer where
/// Lumo's own are taken for a robot. Only with a key: a caller without one
/// gets no tools, and its model would answer from memory. An answer with no
/// link is taken for a search that didn't happen.
pub async fn unsloth_search(query: &str, range: &str) -> Result<String, String> {
    let settings = crate::settings::load();
    let server = server(&settings, "unsloth").ok_or_else(|| "Unsloth Studio isn't connected".to_string())?;
    if server.key.is_none() {
        // Why, for the log: no key at all, or one kept for another address.
        let why = match secrets::get(UNSLOTH_KEY).and_then(|s| serde_json::from_str::<BoundKey>(&s).ok()) {
            None => "no key is stored".to_string(),
            Some(b) if b.key.is_empty() => "the stored key is empty".to_string(),
            Some(b) => format!("the key is stored for {} and Unsloth Studio is at {}", b.url, settings.unsloth_url.trim()),
        };
        return Err(format!("Unsloth Studio gives its tools only with a key, and {why}"));
    }
    let base = base_url(&server)?;
    let model = crate::local_models::loaded("unsloth").await?.into_iter().next().map(|m| m.handle).ok_or_else(|| "no model in memory".to_string())?;
    let when = match range {
        "day" => " Only pages from the last day.",
        "week" => " Only pages from the last week.",
        "month" => " Only pages from the last month.",
        "year" => " Only pages from the last year.",
        _ => "",
    };
    let system = format!(
        "Today is {}. Search the web with web_search for what the user writes, then report what the pages found say: the facts, names, numbers and dates, each with the link of its page as a Markdown link. Only what the pages say, nothing from memory; if they don't answer, say so. No introduction.",
        profile::today()
    );
    let user = json!({ "role": "user", "content": format!("{query}{when}") });
    let mut body = request_body(&model, &system, &[], &user);
    body["enable_tools"] = json!(true);
    body["enabled_tools"] = json!(["web_search"]);
    body["permission_mode"] = json!("off");
    body["enable_thinking"] = json!(false);
    body["max_tokens"] = json!(2_048);
    let to = endpoint(&server, &base)?;
    let answer = lumo_local::transport::stream(&to, &body, |_| {}).await.map_err(|f| failure(&server, &model, &base, f))?.text;
    let answer = answer.trim();
    if !answer.contains("http") {
        return Err("it answered with no link: no search was made".into());
    }
    Ok(format!("Web search by Unsloth Studio for \"{query}\" (its engines, its summary of the pages):\n\n{answer}"))
}

/// One question about a picture (`jpeg`, base64), with the least reasoning
/// the model takes: a quick look at the screen (computer_handoff.rs `check`).
pub async fn look(server: &Server, model: &str, system: &str, question: &str, jpeg: &str) -> Result<String, String> {
    let base = base_url(server)?;
    if model.is_empty() {
        return Err(t("Pick a model above the chat box first."));
    }
    let user = json!({ "role": "user", "content": [
        { "type": "text", "text": question },
        { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{jpeg}") } },
    ] });
    let mut body = request_body(model, system, &[], &user);
    set_server_options(&mut body, server);
    if server.id == "mantissa" {
        set_answer_room(&mut body, server.id, 0, 0);
    }
    let caps = crate::local_models::caps(server, model).await;
    if let Some(level) = least_reasoning(&caps) {
        set_reasoning(&mut body, server.id, level);
    }
    let to = endpoint(server, &base)?;
    let answer = lumo_local::transport::stream(&to, &body, |_| {}).await.map_err(|f| failure(server, model, &base, f))?.text;
    if answer.is_empty() {
        return Err(t("No response text."));
    }
    Ok(answer)
}

/// One question with no conversation: the supervisor's review of a tool
/// (tool_review.rs), a chat's name (chat_title.rs), its summary (chat.rs).
/// `light`: with the least reasoning the model takes, for a job that needs
/// none (a model like Inkling 2 Mini reasons as hard as it can when no level
/// is said, and a name it takes a minute over comes too late).
pub async fn complete(server: &Server, model: &str, system: &str, prompt: &str, light: bool) -> Result<String, String> {
    let base = base_url(server)?;
    if model.is_empty() {
        return Err(t("Pick a model above the chat box first."));
    }
    let user = json!({ "role": "user", "content": prompt });
    let mut body = request_body(model, system, &[], &user);
    set_server_options(&mut body, server);
    // Mantissa: no cap here either, the server fits the answer to its context.
    if server.id == "mantissa" {
        set_answer_room(&mut body, server.id, 0, 0);
    }
    if light {
        let caps = crate::local_models::caps(server, model).await;
        if let Some(level) = least_reasoning(&caps) {
            set_reasoning(&mut body, server.id, level);
        }
    }
    let to = endpoint(server, &base)?;
    let answer = lumo_local::transport::stream(&to, &body, |_| {}).await.map_err(|f| failure(server, model, &base, f))?.text;
    if answer.is_empty() {
        return Err(t("No response text."));
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::tests::serve_once;

    #[test]
    fn an_answers_calls_and_results_are_kept_without_lumos_notes() {
        let call = json!({ "role": "assistant", "content": "Reading.", "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "workspace_read", "arguments": "{}" } }] });
        let long = "x".repeat(KEPT_RESULT_CHARS + 50);
        let messages = vec![
            json!({ "role": "system", "content": "s" }),
            json!({ "role": "user", "content": "before" }),
            json!({ "role": "assistant", "content": "earlier" }),
            json!({ "role": "user", "content": "read it" }),
            call.clone(),
            json!({ "role": "tool", "tool_call_id": "c1", "name": "workspace_read", "content": long }),
            json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:," } }] }),
            json!({ "role": "assistant", "content": "It's done." }),
            json!({ "role": "user", "content": "(Lumo: you said it was done, but you called no tool.)" }),
        ];
        let kept = kept_rounds(&messages, 4);
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert_eq!(kept[0], call);
        let text = kept[1]["content"].as_str().unwrap();
        assert!(text.starts_with(&"x".repeat(KEPT_RESULT_CHARS)) && text.ends_with("Run the tool again if you need it.)"), "{text}");
        assert!(kept_rounds(&messages[..4], 4).is_empty(), "no tools: nothing");
    }

    #[test]
    fn the_rounds_of_tools_are_the_ones_offered() {
        assert_eq!(tool_rounds(25), 25);
        assert_eq!(tool_rounds(500), 500);
        assert_eq!(tool_rounds(0), 100, "unset or 0: the default");
        assert_eq!(tool_rounds(7), 100, "a value Settings doesn't offer: the default");
    }

    #[test]
    fn the_conversation_keeps_which_tools_an_answer_called() {
        assert_eq!(ran_note(&[]), None);
        let ran = ["web_search \"a\"".to_string(), "web_fetch".into(), "web_search \"a\"".into()];
        let note = ran_note(&ran).unwrap();
        assert_eq!(note, "(Lumo's note, not shown to the user: the tools called to answer this: web_search \"a\", web_fetch.)");
        // After the question, never in the answer the model would copy it from.
        let user = asked_with(json!({ "role": "user", "content": "Cerca a" }), Some(note.clone()));
        assert_eq!(user["content"], format!("Cerca a\n\n{note}"));
        let user = asked_with(json!({ "role": "user", "content": [{ "type": "text", "text": "Questa?" }] }), [note.clone(), interrupted_note("Timeout")]);
        assert_eq!(user["content"].as_array().map(Vec::len), Some(3));
        // One a model wrote again anyway never shows, wherever it is.
        assert_eq!(without_note(&format!("{note}Found it.")), "Found it.");
        assert_eq!(without_note(&format!("Found it.\n\n{note}")), "Found it.");
    }

    #[test]
    fn mantissa_gets_all_the_room_its_context_leaves() {
        // Inkling at a high effort, 64K: all of what is left, not 32K.
        assert_eq!(room_for("mantissa", 65_536, 1_536), None, "the server fits it, every round");
        assert_eq!(room_for("mantissa", 0, 100), None);
        assert_eq!(room_for("ollama", 65_536, 1_536), Some(51_200));
    }

    #[test]
    fn mantissa_keeps_cjk_characters_out_only_when_settings_say_so() {
        let user = json!({"role":"user","content":"c"});
        let on = Settings { mantissa_block_cjk: true, mantissa_url: "http://127.0.0.1:18000".into(), ..Settings::default() };
        let mut body = request_body("qwen4-35b-a3b", "sys", &[], &user);
        set_server_options(&mut body, &server(&on, "mantissa").unwrap());
        assert_eq!(body["block_cjk"], true);
        let mut body = request_body("qwen4-35b-a3b", "sys", &[], &user);
        set_server_options(&mut body, &server(&Settings { mantissa_block_cjk: false, ..on.clone() }, "mantissa").unwrap());
        assert!(body.get("block_cjk").is_none(), "off: Mantissa's own Chat settings decide");
        let mut body = request_body("llama3.2", "sys", &[], &user);
        set_server_options(&mut body, &server(&on, "ollama").unwrap());
        assert!(body.get("block_cjk").is_none(), "Mantissa's field only");
    }

    #[test]
    fn mantissa_s_request_has_no_cap_at_all() {
        // request_body's 4 096 cut Qwen4's long answer at a high effort inside its reasoning.
        let user = json!({"role":"user","content":"c"});
        let mut body = request_body("qwen4-35b-a3b", "sys", &[], &user);
        set_answer_room(&mut body, "mantissa", 131_072, 1_000);
        assert!(body.get("max_tokens").is_none(), "{body}");
        let mut body = request_body("llama3.2", "sys", &[], &user);
        set_answer_room(&mut body, "ollama", 65_536, 1_536);
        assert_eq!(body["max_tokens"], 51_200);
    }

    #[test]
    fn a_file_s_text_takes_up_to_60_percent_of_the_context() {
        assert_eq!(file_chars(0, 0), MAX_INLINE_CHARS);
        // 32k context, 2 500 tokens of instructions and tools: some 17k tokens of text.
        assert_eq!(file_chars(32_768, 2_500), (32_768 * 60 / 100 - 2_500) * 3);
        assert_eq!(file_chars(131_072, 2_500), (131_072 * 60 / 100 - 2_500) * 3);
        // A small or full context still gets the start of the file.
        assert_eq!(file_chars(4_096, 4_000), MIN_FILE_CHARS);
        assert_eq!(file_chars(10_000_000, 0), MAX_FILE_CHARS);
    }

    #[test]
    fn a_picture_in_the_conversation_counts_as_a_page_not_as_its_base64() {
        let big = format!("data:image/png;base64,{}", "A".repeat(300_000));
        let message = json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": big } }, { "type": "text", "text": "Cos'è?" }] });
        let chars = chars_of(&message);
        assert!(chars < 10_000, "{chars}");
        assert!(chars >= crate::openai_compat::PAGE_TOKENS as usize * 3);
        assert_eq!(chars_of(&json!({ "role": "user", "content": "Ciao" })), json!({ "role": "user", "content": "Ciao" }).to_string().len());
    }

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    fn url(s: &str) -> Url {
        net::normalise_server_url(s).unwrap()
    }

    #[test]
    fn plan_only_keeps_the_tools_that_only_look_and_none_of_the_users() {
        let tool = |id: &str| (id.to_string(), String::new(), json!({}));
        let all = vec![
            tool(crate::island_tools::SET_TIMER),
            tool(crate::island_tools::UPDATE_PLAN),
            tool("pdfcraft"),
            tool(crate::island_tools::LISTEN),
            tool(crate::github_tools::OVERVIEW),
            tool("mail_read"),
            tool("mail_send"),
        ];
        let ids = |v: Vec<(String, String, Value)>| v.into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(
            ids(tools_for_mode(all.clone(), "plan")),
            vec![
                crate::island_tools::SET_TIMER,
                crate::island_tools::UPDATE_PLAN,
                crate::island_tools::LISTEN,
                crate::github_tools::OVERVIEW,
                "mail_read",
            ]
        );
        assert_eq!(ids(tools_for_mode(all.clone(), "default")).len(), 7);
        assert_eq!(ids(tools_for_mode(all, "auto")).len(), 7);
    }

    #[test]
    fn pictures_go_only_to_a_model_that_sees_them() {
        let dir = std::env::temp_dir().join(format!("lumo-local-vision-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("screenshot.png");
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, "hello").unwrap();
        let shared = vec![png.to_string_lossy().to_string(), txt.to_string_lossy().to_string()];

        let seen = user_message(true, false, None, "what's this?", &shared);
        let kinds: Vec<&str> = seen["content"].as_array().unwrap().iter().map(|p| p["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["image_url", "text", "text"]);
        let blind = user_message(false, false, None, "what's this?", &shared);
        let kinds: Vec<&str> = blind["content"].as_array().unwrap().iter().map(|p| p["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["text", "text"]);
        assert_eq!(user_message(false, false, None, "q", &[]), json!({"role":"user","content":"q"}));

        // A dropped picture: an image part for a model that sees, its name otherwise.
        let ctx = ChatContext::File { name: "pic.png".into(), path: png.to_string_lossy().into() };
        assert_eq!(user_message(true, true, Some(&ctx), "q", &[])["content"][0]["type"], "image_url");
        assert_eq!(user_message(false, true, Some(&ctx), "q", &[])["content"], "File: pic.png\n\nq");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_request_streams_with_system_history_and_the_new_turn() {
        let history = vec![json!({"role":"user","content":"a"}), json!({"role":"assistant","content":"b"})];
        let body = request_body("llama3.2", "sys", &history, &json!({"role":"user","content":"c"}));
        assert_eq!(body["stream"], true);
        assert_eq!(body["model"], "llama3.2");
        assert_eq!(body["messages"].as_array().unwrap().len(), 4);
        assert_eq!(body["messages"][0]["role"], "system");
    }

    #[test]
    fn a_key_is_sent_as_the_bearer_and_without_one_the_placeholder_is() {
        assert_eq!(bearer(Some("sk-abc")), "Bearer sk-abc");
        assert_eq!(bearer(Some("")), "Bearer ollama");
        assert_eq!(bearer(None), "Bearer ollama");
    }

    #[test]
    fn a_server_that_is_not_connected_says_so() {
        let s = Settings::default();
        let ollama = server(&s, "ollama").unwrap();
        assert_eq!(base_url(&ollama).unwrap_err(), "Connect Ollama in Settings → Local models first.");
        assert!(server(&s, "openai").is_none());
        assert_eq!(usual_address("lmstudio").as_deref(), Some("http://127.0.0.1:1234"));
        assert_eq!(usual_address("custom"), None);
    }

    #[test]
    fn ollama_host_without_a_port_means_ollamas_port() {
        assert_eq!(with_ollama_port("0.0.0.0"), "http://0.0.0.0:11434");
        assert_eq!(with_ollama_port("http://0.0.0.0"), "http://0.0.0.0:11434");
        assert_eq!(with_ollama_port(" 127.0.0.1 "), "http://127.0.0.1:11434");
        assert_eq!(with_ollama_port("[::1]"), "http://[::1]:11434");
        assert_eq!(with_ollama_port("https://ollama.lan/api"), "https://ollama.lan:11434/api");
        // A port given stays.
        assert_eq!(with_ollama_port("0.0.0.0:11434"), "0.0.0.0:11434");
        assert_eq!(with_ollama_port("http://myhost:5000"), "http://myhost:5000");
        assert_eq!(with_ollama_port("[::1]:7000"), "[::1]:7000");
        // And what Connect then tries is that port, on this machine.
        let url = net::normalise_server_url(&with_ollama_port("0.0.0.0")).unwrap();
        assert_eq!(url.port_or_known_default(), Some(11434));
    }

    #[test]
    fn the_model_list_leaves_out_embedding_models_and_says_when_nothing_answers() {
        let body = br#"{"data":[{"id":"llama3.2"},{"id":"nomic-embed-text"},{"id":"BGE-large"},{"id":"qwen2.5-coder"}]}"#;
        let u = serve_once("200 OK", &format!("Content-Length: {}\r\n", body.len()), body.to_vec());
        let ids: Vec<String> = block_on(list("ollama", &url(&u), None)).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, vec!["llama3.2", "qwen2.5-coder"]);

        let u = serve_once("500 Internal Server Error", "Content-Length: 2\r\n", b"{}".to_vec());
        assert!(block_on(list("ollama", &url(&u), None)).unwrap_err().starts_with("Cannot reach"));
        let u = serve_once("200 OK", "Content-Length: 8\r\n", b"not json".to_vec());
        assert!(block_on(list("ollama", &url(&u), None)).unwrap_err().starts_with("Cannot reach"));
        assert!(block_on(list("ollama", &url("http://127.0.0.1:1"), None)).unwrap_err().starts_with("Cannot reach"));
        let u = serve_once("401 Unauthorized", "Content-Length: 2\r\n", b"{}".to_vec());
        assert!(block_on(list("ollama", &url(&u), Some("bad"))).unwrap_err().contains("refused the key"));
    }

    #[test]
    fn the_reasoning_level_reaches_unsloth_studio_s_template() {
        let mut body = json!({});
        set_reasoning(&mut body, "unsloth", "minimal");
        assert_eq!(body, json!({ "reasoning_effort": "minimal", "enable_thinking": true, "chat_template_kwargs": { "reasoning_effort": "minimal" } }));
        set_reasoning(&mut body, "unsloth", "none");
        assert_eq!((&body["enable_thinking"], &body["chat_template_kwargs"]["reasoning_effort"]), (&json!(false), &json!("none")));
        // A name or a summary: the least the model takes.
        let caps = |levels: &[&str]| crate::local_models::Caps { reasoning: levels.iter().map(|l| l.to_string()).collect(), ..Default::default() };
        assert_eq!(least_reasoning(&caps(&["off", "minimal", "low", "max"])), Some("none"));
        assert_eq!(least_reasoning(&caps(&["low", "medium", "high"])), Some("low"));
        assert_eq!(least_reasoning(&caps(&["on"])), Some("medium"));
        assert_eq!(least_reasoning(&caps(&[])), None);
        // The other servers: the field alone, as before.
        let mut body = json!({});
        set_reasoning(&mut body, "lmstudio", "low");
        assert_eq!(body, json!({ "reasoning_effort": "low" }));
    }

    #[test]
    fn unsloth_studio_lists_each_file_once_by_its_name_and_quant() {
        // Two quants of Ornith on disk: the bare id is the default one (Q4_K_M),
        // then one row per quant; plus a video model and a model without a quant.
        // The bare id's row is kept where it is, by the id that names its quant.
        let body = json!({ "data": [
            { "id": "AtomicChat/Ornith-1.5-35B-A3B-GGUF", "quant": "Q4_K_M", "display_name": "Ornith-1.5-35B-A3B-GGUF" },
            { "id": "QuantStack/Wan2.2-TI2V-5B-GGUF", "task": "text-to-video", "quant": "Q4_K_M" },
            { "id": "unsloth/gemma-4-26b-GGUF", "quant": "UD-Q4_K_XL", "loaded": true },
            { "id": "AtomicChat/Ornith-1.5-35B-A3B-GGUF:Q4_K_M", "quant": "Q4_K_M", "display_name": "Ornith-1.5-35B-A3B-GGUF" },
            { "id": "AtomicChat/Ornith-1.5-35B-A3B-GGUF:Q4_K", "quant": "Q4_K", "display_name": "Ornith-1.5-35B-A3B-GGUF" },
            { "id": "my-finetune", "display_name": " " },
            { "id": "unsloth/embeddinggemma-300m-GGUF", "quant": "Q8_0" }
        ] });
        let rows = unsloth_models(parse_models(&body).unwrap());
        let shown: Vec<(&str, &str)> = rows.iter().map(|m| (m.id.as_str(), m.label.as_str())).collect();
        assert_eq!(shown, [
            ("AtomicChat/Ornith-1.5-35B-A3B-GGUF:Q4_K_M", "Ornith-1.5-35B-A3B-GGUF · Q4_K_M"),
            // No row of its own for its quant: the bare id is the only one there is.
            ("unsloth/gemma-4-26b-GGUF", "gemma-4-26b-GGUF · UD-Q4_K_XL"),
            ("AtomicChat/Ornith-1.5-35B-A3B-GGUF:Q4_K", "Ornith-1.5-35B-A3B-GGUF · Q4_K"),
            ("my-finetune", "my-finetune"),
        ]);
        // Same repo and quant in another case is still the same file.
        let cased = json!({ "data": [{ "id": "o/m:q4_k_m", "quant": "q4_k_m" }, { "id": "O/M", "quant": "Q4_K_M" }] });
        assert_eq!(unsloth_models(parse_models(&cased).unwrap()).len(), 1);
        // The bare id listed first, as Unsloth Studio does: its quant's id, in the case the list wrote it.
        let bare_first = json!({ "data": [{ "id": "O/M", "quant": "Q3_K_XL" }, { "id": "O/M:Q4_K_XL", "quant": "Q4_K_XL" }, { "id": "O/M:q3_k_xl", "quant": "Q3_K_XL" }] });
        let ids: Vec<String> = unsloth_models(parse_models(&bare_first).unwrap()).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["O/M:q3_k_xl", "O/M:Q4_K_XL"]);
    }

    #[test]
    fn the_list_names_unsloth_models_and_leaves_the_others_as_they_are() {
        let body = br#"{"data":[{"id":"o/m","quant":"Q4_K_M","display_name":"M"},{"id":"o/m:Q4_K_M","quant":"Q4_K_M","display_name":"M"}]}"#;
        let u = serve_once("200 OK", &format!("Content-Length: {}\r\n", body.len()), body.to_vec());
        assert_eq!(block_on(list("unsloth", &url(&u), None)).unwrap(), vec![ModelInfo { id: "o/m:Q4_K_M".into(), label: "M · Q4_K_M".into(), ..Default::default() }]);
        let u = serve_once("200 OK", &format!("Content-Length: {}\r\n", body.len()), body.to_vec());
        let ids: Vec<String> = block_on(list("custom", &url(&u), None)).unwrap().into_iter().map(|m| m.label).collect();
        assert_eq!(ids, ["o/m", "o/m:Q4_K_M"]);
    }

    #[test]
    fn connect_cleans_a_pasted_address_and_reports_whether_it_is_this_machine() {
        let body = br#"{"data":[{"id":"m"}]}"#;
        let u = serve_once("200 OK", &format!("Content-Length: {}\r\n", body.len()), body.to_vec());
        let c = block_on(connect("lmstudio", &format!("{u}/v1/"))).unwrap();
        assert_eq!(c.url, u);
        assert_eq!(c.models, vec!["m"]);
        assert!(c.loopback);
        assert_eq!(block_on(connect("custom", " ")).unwrap_err(), "Enter the server address first.");
        assert!(block_on(connect("custom", "file:///etc")).is_err());
    }

    #[test]
    fn text_files_go_inline_cut_and_everything_else_by_name() {
        let dir = std::env::temp_dir().join(format!("lumo-local-chat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, "é".repeat(MAX_INLINE_CHARS + 500)).unwrap();
        let note = file_note("notes.txt", txt.to_str().unwrap(), MAX_INLINE_CHARS);
        let body = note.strip_prefix("File: notes.txt\nFile contents:\n").expect("inline text");
        let body = body.strip_suffix(&format!("\n{}", crate::pdf_text::CUT)).expect("marked as cut");
        assert_eq!(body.chars().count(), MAX_INLINE_CHARS);

        let small = dir.join("small.md");
        std::fs::write(&small, "# hi").unwrap();
        assert_eq!(file_note("small.md", small.to_str().unwrap(), MAX_INLINE_CHARS), "File: small.md\nFile contents:\n# hi");

        let png = dir.join("pic.png");
        std::fs::write(&png, "not really a picture").unwrap();
        assert_eq!(file_note("pic.png", png.to_str().unwrap(), MAX_INLINE_CHARS), "File: pic.png");
        assert_eq!(file_note("gone.txt", "/no/such/file", MAX_INLINE_CHARS), "File: gone.txt");
        let bin = dir.join("blob.bin");
        std::fs::write(&bin, [0xff, 0xfe, 0x00, 0x80]).unwrap();
        assert_eq!(file_note("blob.bin", bin.to_str().unwrap(), MAX_INLINE_CHARS), "File: blob.bin");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_custom_key_only_goes_to_the_address_it_was_entered_for() {
        let url = |u: &str| net::normalise_server_url(u).unwrap();
        let stored = serde_json::to_string(&BoundKey { url: "https://llm.example.com".into(), key: "sk-1".into() }).unwrap();
        assert_eq!(key_for(&stored, &url("https://llm.example.com")).as_deref(), Some("sk-1"));
        assert_eq!(key_for(&stored, &url("https://attacker.example")), None);
        assert_eq!(key_for(&stored, &url("http://llm.example.com")), None);
        // A plain string (the page can write one through secret_set) binds nothing.
        assert_eq!(key_for("sk-raw", &url("https://llm.example.com")), None);
        let local = serde_json::to_string(&BoundKey { url: "http://127.0.0.1:8080".into(), key: "k".into() }).unwrap();
        assert_eq!(key_for(&local, &url("http://127.0.0.1:8080")).as_deref(), Some("k"));
        assert!(!may_carry_key(&url("http://192.168.1.20:8080")));
    }
}
