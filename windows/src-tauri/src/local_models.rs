// The memory and the downloads of the user's model servers, for Settings →
// Local models: which model Ollama or LM Studio holds in memory, freeing it
// with one click, and downloading a model with its progress.
//
// Only the server the user connected is ever asked, at the address in the
// settings, and only when Settings asks: nothing runs in the background.
//
// - Ollama: `GET /api/ps` lists the models in memory; a request with
//   `keep_alive: 0` unloads one; `POST /api/pull` downloads one, its progress
//   streamed as JSON lines, one per layer.
// - LM Studio (0.4 and later, its REST API v1): `GET /api/v1/models` says
//   which models have instances loaded; `POST /api/v1/models/unload` unloads
//   one instance; `POST /api/v1/models/download` starts a download, and
//   `GET /api/v1/models/download/status/<job>` says how far it is.
//
// And what a model can do, for the chat (`caps`): whether it sees pictures,
// calls tools and reasons (with which levels), its longest context and the
// one it is loaded with. Ollama says it in `POST /api/show` (`capabilities`,
// `model_info`) and `GET /api/ps` (`context_length`, Ollama 0.12 and later);
// LM Studio in `GET /api/v1/models` (`capabilities`, `max_context_length`,
// each loaded instance's `config.context_length`). Any other server says
// nothing: the chat tries, and does without what it refuses.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::sync::watch;

use crate::i18n::{t, tf};
use crate::local_chat::{self, Server};
use crate::net;

/// Asking what is loaded, or unloading: answered at once.
const QUICK: Duration = Duration::from_secs(10);
/// Unloading waits for the server to let the model go.
const UNLOAD: Duration = Duration::from_secs(60);
/// A download may stay silent this long (Ollama checks a layer, LM Studio
/// starts) before it is given up on.
const PULL_IDLE: Duration = Duration::from_secs(10 * 60);
/// How often LM Studio is asked how far its download is.
const POLL: Duration = Duration::from_secs(1);
/// The progress goes to Settings at most this often.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// The longest model name Lumo sends.
const MAX_NAME: usize = 300;
/// One line of Ollama's progress.
const MAX_LINE: usize = 64 * 1024;

/// The downloads running, by server.
static PULLING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// A model in memory.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Loaded {
    /// What the server calls it, as shown.
    pub name: String,
    /// What unloads it: Ollama's model name, LM Studio's instance id.
    #[serde(skip)]
    pub handle: String,
    /// Its size in bytes, when the server says (0 otherwise).
    pub size: u64,
    /// How much of it is in the graphics card's memory (Ollama), else 0.
    pub vram: u64,
}

/// How far a download is: bytes so far and in all (0 while unknown).
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub provider: String,
    pub model: String,
    pub completed: u64,
    pub total: u64,
}

/// Ollama or LM Studio, connected; anything else can't do this.
fn server_for(provider: &str) -> Result<(Server, Url), String> {
    let settings = crate::settings::load();
    let server = match provider {
        "ollama" | "lmstudio" | "unsloth" => local_chat::server(&settings, provider),
        _ => None,
    }
    .ok_or_else(|| format!("Unknown model server: {provider}"))?;
    let url = local_chat::base_url(&server)?;
    Ok((server, url))
}

/// A model name we are willing to send: one word as the servers write them
/// (`llama3.2:3b`, `hf.co/user/repo:Q4_K_M`, `openai/gpt-oss-20b`, a Hugging
/// Face link for LM Studio), nothing else.
fn safe_name(name: &str) -> Option<&str> {
    let n = name.trim();
    let ok = !n.is_empty()
        && n.len() <= MAX_NAME
        && !n.starts_with('-')
        && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':' | '/' | '@' | '+'));
    ok.then_some(n)
}

// ── What is in memory ─────────────────────────────────────────────────────────

/// Ollama's `/api/ps`.
fn parse_ollama_ps(body: &Value) -> Vec<Loaded> {
    body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m["name"].as_str().or_else(|| m["model"].as_str())?.to_string();
            let handle = m["model"].as_str().unwrap_or(&name).to_string();
            Some(Loaded { name, handle, size: m["size"].as_u64().unwrap_or(0), vram: m["size_vram"].as_u64().unwrap_or(0) })
        })
        .collect()
}

/// LM Studio's `/api/v1/models`: each loaded instance.
fn parse_lmstudio_models(body: &Value) -> Vec<Loaded> {
    let mut out = Vec::new();
    for m in body["models"].as_array().into_iter().flatten() {
        let name = m["display_name"].as_str().or_else(|| m["key"].as_str()).unwrap_or("").to_string();
        for instance in m["loaded_instances"].as_array().into_iter().flatten() {
            let Some(id) = instance["id"].as_str() else { continue };
            let shown = if name.is_empty() { id.to_string() } else { name.clone() };
            out.push(Loaded { name: shown, handle: id.to_string(), size: m["size_bytes"].as_u64().unwrap_or(0), vram: 0 });
        }
    }
    out
}

async fn get_json(server: &Server, base: &Url, path: &str) -> Result<Value, String> {
    let response = net::client(base, QUICK)?
        .get(net::join(base, path))
        .header("Authorization", local_chat::bearer(server.key.as_deref()))
        .send()
        .await
        .map_err(|_| local_chat::unreachable(base))?;
    let status = response.status();
    let bytes = net::read_capped(response, net::MAX_BODY).await?;
    if status.as_u16() == 404 && server.id == "lmstudio" {
        return Err(t("This needs LM Studio 0.4 or later."));
    }
    if !status.is_success() {
        return Err(tf("{name}: {error}", &[("name", server.name), ("error", &net::error_detail(&bytes))]));
    }
    serde_json::from_slice(&bytes).map_err(|_| local_chat::unreachable(base))
}

async fn post_json(server: &Server, base: &Url, path: &str, body: Value, timeout: Duration) -> Result<Value, String> {
    let response = net::client(base, timeout)?
        .post(net::join(base, path))
        .header("Authorization", local_chat::bearer(server.key.as_deref()))
        .json(&body)
        .send()
        .await
        .map_err(|_| local_chat::unreachable(base))?;
    let status = response.status();
    let bytes = net::read_capped(response, net::MAX_BODY).await?;
    if status.as_u16() == 404 && server.id == "lmstudio" {
        return Err(t("This needs LM Studio 0.4 or later."));
    }
    if matches!(status.as_u16(), 401 | 403) && server.id == "unsloth" {
        return Err(format!(
            "{} — {}",
            t("The server refused the key. Check it, then connect again."),
            t("Its key, sk-unsloth-… (Unsloth Studio → Settings → API)")
        ));
    }
    if !status.is_success() {
        return Err(tf("{name}: {error}", &[("name", server.name), ("error", &net::error_detail(&bytes))]));
    }
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if value.get("_deferred_error").is_some() || value["status"].as_str() == Some("error") {
        if value.pointer("/_deferred_error/status_code").and_then(Value::as_u64).is_some_and(|c| matches!(c, 401 | 403)) && server.id == "unsloth" {
            return Err(format!(
                "{} — {}",
                t("The server refused the key. Check it, then connect again."),
                t("Its key, sk-unsloth-… (Unsloth Studio → Settings → API)")
            ));
        }
        return Err(tf("{name}: {error}", &[("name", server.name), ("error", &net::error_detail(&bytes))]));
    }
    Ok(value)
}

/// The models `provider` holds in memory now.
pub async fn loaded(provider: &str) -> Result<Vec<Loaded>, String> {
    let (server, base) = server_for(provider)?;
    if server.id == "ollama" {
        Ok(parse_ollama_ps(&get_json(&server, &base, "api/ps").await?))
    } else if server.id == "unsloth" {
        let models = get_json(&server, &base, "v1/models").await?;
        Ok(unsloth_loaded(&models).into_iter().map(|id| Loaded { name: id.clone(), handle: id, ..Loaded::default() }).collect())
    } else {
        Ok(parse_lmstudio_models(&get_json(&server, &base, "api/v1/models").await?))
    }
}

/// Frees `provider`'s memory: every model it holds is unloaded. How many were.
pub async fn unload_all(provider: &str) -> Result<usize, String> {
    let (server, base) = server_for(provider)?;
    let models = loaded(provider).await?;
    for m in &models {
        if server.id == "ollama" {
            // Unloaded at once: no prompt, kept alive for no time at all.
            post_json(&server, &base, "api/generate", json!({ "model": m.handle, "keep_alive": 0 }), UNLOAD).await?;
        } else if server.id == "unsloth" {
            unload_unsloth(&server, &base, &m.handle).await?;
        } else {
            post_json(&server, &base, "api/v1/models/unload", json!({ "instance_id": m.handle }), UNLOAD).await?;
        }
    }
    // What was said of its models (in memory) is asked again: the next
    // question loads its model first instead of finding none.
    forget_server(&server);
    Ok(models.len())
}

// ── What a model can do ───────────────────────────────────────────────────────

/// What a local model can do, as its server says; None (or empty) where it
/// says nothing, as an OpenAI-compatible server of another kind never does.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// It reads pictures (screenshots, a dropped image).
    pub vision: Option<bool>,
    /// It calls tools (the island's and the user's).
    pub tools: Option<bool>,
    /// It reasons: the levels it takes, from Lumo's names ("off", "on",
    /// "minimal", "low", "medium", "high", "xhigh", "max"); empty when it
    /// doesn't, or nobody says.
    pub reasoning: Vec<String>,
    /// The longest context it was made for, in tokens (0: not said).
    pub max_context: u64,
    /// The context it is loaded with now, in tokens (0: not loaded, or not said).
    pub loaded_context: u64,
    /// It is in memory now (None: not said), so the chat knows to load it first.
    pub loaded: Option<bool>,
}

/// How long what a server said about a model is kept: it changes when the
/// user loads the model again with another context, and is asked again then.
const CAPS_FRESH: Duration = Duration::from_secs(20);
/// What servers said, by server, address and model.
static CAPS: Mutex<Option<HashMap<String, (std::time::Instant, Caps)>>> = Mutex::new(None);

/// The levels Lumo offers, in order; anything else a server names is left out.
const LEVELS: &[&str] = &["off", "on", "minimal", "low", "medium", "high", "xhigh", "max"];

/// What `server` says `model` can do. Asked at most every few seconds per
/// model; a server that doesn't answer gives the empty Caps (nothing known).
pub async fn caps(server: &Server, model: &str) -> Caps {
    let Some(model) = safe_name(model) else { return Caps::default() };
    if !matches!(server.id, "ollama" | "lmstudio" | "unsloth" | "maya") {
        return Caps::default();
    }
    let Ok(base) = local_chat::base_url(server) else { return Caps::default() };
    let key = format!("{}|{}|{model}", server.id, base.as_str());
    if let Some((at, caps)) = CAPS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)) {
        if at.elapsed() < CAPS_FRESH {
            return caps.clone();
        }
    }
    let caps = if server.id == "ollama" {
        let show = post_json(server, &base, "api/show", json!({ "model": model }), QUICK).await;
        let ps = get_json(server, &base, "api/ps").await;
        match show {
            Ok(show) => parse_ollama_caps(model, &show, ps.as_ref().ok()),
            Err(e) => {
                crate::log::line(format!("[local] {model}: {e}"));
                Caps::default()
            }
        }
    } else if server.id == "maya" {
        // Maya: its model list says the context it was started with and whether it reads pictures.
        match get_json(server, &base, "v1/models").await {
            Ok(models) => parse_maya_caps(model, &models),
            Err(e) => {
                crate::log::line(format!("[local] {model}: {e}"));
                Caps::default()
            }
        }
    } else if server.id == "unsloth" {
        // Unsloth Studio: its model list says what is in memory, and its
        // own status what the model in memory can do.
        let models = get_json(server, &base, "v1/models").await;
        let status = get_json(server, &base, "api/inference/status").await;
        match models {
            Ok(models) => parse_unsloth_caps(model, &models, status.as_ref().ok()),
            Err(e) => {
                crate::log::line(format!("[local] {model}: {e}"));
                Caps::default()
            }
        }
    } else {
        match get_json(server, &base, "api/v1/models").await {
            Ok(body) => parse_lmstudio_caps(model, &body),
            Err(e) => {
                crate::log::line(format!("[local] {model}: {e}"));
                Caps::default()
            }
        }
    };
    CAPS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, (std::time::Instant::now(), caps.clone()));
    caps
}

/// Which of `models` (the chat picker's, as `/v1/models` names them) are in
/// `provider`'s memory now, for the picker's − and + (Ollama's `/api/ps`, LM
/// Studio's loaded instances).
pub async fn loaded_of(provider: &str, models: &[String]) -> Result<Vec<String>, String> {
    let (server, base) = server_for(provider)?;
    if server.id == "ollama" {
        let ps = get_json(&server, &base, "api/ps").await?;
        let names: Vec<String> = ps["models"].as_array().into_iter().flatten().flat_map(|m| [m["name"].as_str(), m["model"].as_str()]).flatten().map(str::to_string).collect();
        let same = |id: &str| names.iter().any(|n| n == id || n.strip_suffix(":latest") == Some(id));
        Ok(models.iter().filter(|id| same(id)).cloned().collect())
    } else if server.id == "unsloth" {
        let body = get_json(&server, &base, "v1/models").await?;
        let loaded = unsloth_loaded(&body);
        Ok(models.iter().filter(|id| unsloth_entry(id, &body).and_then(|m| m["id"].as_str()).is_some_and(|e| loaded.iter().any(|l| l == e))).cloned().collect())
    } else {
        let body = get_json(&server, &base, "api/v1/models").await?;
        Ok(models.iter().filter(|id| lmstudio_entry(id, &body).is_some_and(|(_, instance)| instance.is_some())).cloned().collect())
    }
}

/// The picker's −: `model` leaves `provider`'s memory (every copy LM Studio
/// holds of it).
pub async fn unload(provider: &str, model: &str) -> Result<(), String> {
    let model = safe_name(model).ok_or_else(|| t("Pick a model above the chat box first."))?;
    let (server, base) = server_for(provider)?;
    if server.id == "ollama" {
        post_json(&server, &base, "api/generate", json!({ "model": model, "keep_alive": 0 }), UNLOAD).await?;
    } else if server.id == "unsloth" {
        unload_unsloth(&server, &base, model).await?;
    } else {
        let body = get_json(&server, &base, "api/v1/models").await?;
        let ids: Vec<String> = lmstudio_entry(model, &body)
            .map(|(m, _)| m["loaded_instances"].as_array().into_iter().flatten().filter_map(|i| i["id"].as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        for id in ids {
            post_json(&server, &base, "api/v1/models/unload", json!({ "instance_id": id }), UNLOAD).await?;
        }
    }
    forget(&server, model);
    Ok(())
}

/// The picker's +: `model` is loaded into `provider`'s memory, how far told
/// as `local-load` events (LM Studio's percent; Ollama says nothing until it is in).
pub async fn load_for_picker(app: &AppHandle, provider: &str, model: &str) -> Result<(), String> {
    let (server, _) = server_for(provider)?;
    // Known while it runs, so a question sent meanwhile waits for it (picker_load).
    let loading = picker_key(&server, model).map(PickerLoad::start);
    load(&server, model, |percent| {
        if let Some(loading) = &loading {
            loading.progress(percent);
        }
        let _ = app.emit("local-load", json!({ "provider": provider, "model": model, "percent": percent }));
    })
    .await
}

/// The picker's loads under way, by server, address and model: how far each
/// is (None until the server says). A load's sender goes when it ends, and
/// with it the entry.
static PICKER_LOADS: Mutex<Option<HashMap<String, watch::Receiver<Option<u8>>>>> = Mutex::new(None);

/// The key of `model` on `server`, as CAPS keeps it.
fn picker_key(server: &Server, model: &str) -> Option<String> {
    let model = safe_name(model)?;
    let base = local_chat::base_url(server).ok()?;
    Some(format!("{}|{}|{model}", server.id, base.as_str()))
}

/// One load of the picker, listed while it runs.
struct PickerLoad {
    key: String,
    sender: watch::Sender<Option<u8>>,
}

impl PickerLoad {
    fn start(key: String) -> Self {
        let (sender, receiver) = watch::channel(None);
        PICKER_LOADS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key.clone(), receiver);
        PickerLoad { key, sender }
    }

    fn progress(&self, percent: u8) {
        self.sender.send_replace(Some(percent));
    }
}

impl Drop for PickerLoad {
    fn drop(&mut self) {
        let mut loads = PICKER_LOADS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(all) = loads.as_mut() {
            // Only this load's own entry: a newer one for the same model stays.
            if all.get(&self.key).is_some_and(|r| r.same_channel(&self.sender.subscribe())) {
                all.remove(&self.key);
            }
        }
    }
}

/// The picker is loading `model` on `server` right now: what to wait on.
pub fn picker_load(server: &Server, model: &str) -> Option<watch::Receiver<Option<u8>>> {
    let key = picker_key(server, model)?;
    PICKER_LOADS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key).cloned()
}

/// Waits for the picker's load to end, telling how far it is as it goes.
pub async fn wait_for_picker(mut load: watch::Receiver<Option<u8>>, mut on_progress: impl FnMut(u8)) {
    loop {
        let percent = *load.borrow_and_update();
        if let Some(percent) = percent {
            on_progress(percent);
        }
        if load.changed().await.is_err() {
            return;
        }
    }
}

/// The embedding vectors of `texts` from `provider`'s embedding model, for
/// the web search's ranking (web_search.rs). Only one already in memory is
/// used: nothing is loaded or unloaded for it, the VRAM stays the chat
/// model's. None without one, or when it fails.
pub async fn embed(provider: &str, texts: &[String]) -> Option<Vec<Vec<f32>>> {
    let (server, base) = server_for(provider).ok()?;
    let embedding = |name: &str| {
        let n = name.to_lowercase();
        ["embed", "bge-", "minilm", "e5-", "gte-"].iter().any(|k| n.contains(k))
    };
    let floats = |v: &Value| -> Option<Vec<f32>> { v.as_array()?.iter().map(|x| x.as_f64().map(|f| f as f32)).collect() };
    if server.id == "ollama" {
        let ps = get_json(&server, &base, "api/ps").await.ok()?;
        let model = ps["models"].as_array()?.iter().filter_map(|m| m["name"].as_str()).find(|n| embedding(n))?.to_string();
        let body = post_json(&server, &base, "api/embed", json!({ "model": model, "input": texts, "truncate": true }), QUICK * 3).await.ok()?;
        body["embeddings"].as_array()?.iter().map(floats).collect()
    } else {
        let models = get_json(&server, &base, "api/v1/models").await.ok()?;
        let model = models["models"].as_array()?.iter().find(|m| {
            m["type"] == "embedding" && m["loaded_instances"].as_array().is_some_and(|i| !i.is_empty())
        })?;
        let id = model["loaded_instances"][0]["id"].as_str().or(model["key"].as_str())?.to_string();
        let body = post_json(&server, &base, "v1/embeddings", json!({ "model": id, "input": texts }), QUICK * 3).await.ok()?;
        body["data"].as_array()?.iter().map(|d| floats(&d["embedding"])).collect()
    }
}

/// What was said of `model` is asked again next time: it was just loaded.
pub fn forget(server: &Server, model: &str) {
    let Ok(base) = local_chat::base_url(server) else { return };
    let key = format!("{}|{}|{model}", server.id, base.as_str());
    if let Some(all) = CAPS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        all.remove(&key);
    }
}

/// What was said of every model of `server` is asked again next time.
fn forget_server(server: &Server) {
    let prefix = format!("{}|", server.id);
    if let Some(all) = CAPS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        all.retain(|key, _| !key.starts_with(&prefix));
    }
}

/// How long loading a model may take before it is given up on.
const LOAD: Duration = Duration::from_secs(10 * 60);

/// Loads `model` into memory before the chat's question goes, so the island
/// can say so: LM Studio tells how far it is (`on_progress`, 0–100), through
/// its own chat endpoint's `model_load.progress` events, and the stream is
/// dropped as soon as the model is in (nothing is written); Ollama loads it
/// for a request without a prompt, and says nothing until then. A server that
/// can't is no error: the question loads the model itself.
pub async fn load(server: &Server, model: &str, mut on_progress: impl FnMut(u8)) -> Result<(), String> {
    let model = safe_name(model).ok_or_else(|| t("Pick a model above the chat box first."))?;
    let base = local_chat::base_url(server)?;
    let result = if server.id == "ollama" {
        post_json(server, &base, "api/generate", json!({ "model": model }), LOAD).await.map(|_| ())
    } else if server.id == "lmstudio" {
        load_lmstudio(server, &base, model, &mut on_progress).await
    } else if server.id == "unsloth" {
        load_unsloth(server, &base, model, &mut on_progress).await.map_err(|e| llama_cause(&e))
    } else {
        Ok(())
    };
    forget(server, model);
    result
}

/// Unsloth Studio's words when llama-server didn't start, without the tail
/// of its output it adds (some 25 lines of tensors): what it said, the line
/// that says why (llama.cpp's first error, "E module: why"), and where the
/// whole log is.
fn llama_cause(error: &str) -> String {
    let Some(at) = error.find("llama-server output:") else { return error.to_string() };
    let head = error[..at].trim();
    let output = &error[at..];
    let cause = output.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let _time = words.next()?;
        (words.next()? == "E").then(|| {
            let rest: Vec<&str> = words.collect();
            // The module's name ("llama_init_from_model:") goes; the reason stays.
            let start = usize::from(rest.first().is_some_and(|w| w.ends_with(':')));
            rest[start..].join(" ")
        })
    });
    let log = output.lines().map(str::trim).find(|l| l.starts_with("Full log:"));
    [Some(head.to_string()), cause, log.map(str::to_string)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
}

async fn load_lmstudio(server: &Server, base: &Url, model: &str, on_progress: &mut impl FnMut(u8)) -> Result<(), String> {
    let mut reply = net::streaming_client(base, LOAD)?
        .post(net::join(base, "api/v1/chat"))
        .header("Authorization", local_chat::bearer(server.key.as_deref()))
        .json(&json!({ "model": model, "input": "Hi", "stream": true, "store": false }))
        .send()
        .await
        .map_err(|_| local_chat::unreachable(base))?;
    if !reply.status().is_success() {
        return Err(format!("HTTP {}", reply.status().as_u16()));
    }
    let mut pending = Vec::<u8>::new();
    while let Some(chunk) = reply.chunk().await.map_err(|_| local_chat::unreachable(base))? {
        pending.extend_from_slice(&chunk);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            match load_event(String::from_utf8_lossy(&line).trim_end()) {
                Some(LoadEvent::Progress(p)) => on_progress(p),
                // In memory: the rest of this answer is of no use.
                Some(LoadEvent::Loaded) => return Ok(()),
                Some(LoadEvent::Failed(e)) => return Err(e),
                None => {}
            }
        }
        if pending.len() > MAX_LINE {
            return Ok(());
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum LoadEvent {
    /// How far the model is loaded, 0–100.
    Progress(u8),
    /// It is in memory (it was, or it is now): nothing more to wait for.
    Loaded,
    /// LM Studio said it couldn't (its words): not in memory.
    Failed(String),
}

/// One line of LM Studio's chat stream, as far as loading goes: `data:` lines
/// carry a `type` (model_load.progress with its `progress` from 0 to 1;
/// model_load.end; anything past loading means it is in).
fn load_event(line: &str) -> Option<LoadEvent> {
    let payload = line.strip_prefix("data:")?.trim_start();
    let v: Value = serde_json::from_str(payload).ok()?;
    match v["type"].as_str()? {
        "model_load.progress" => Some(LoadEvent::Progress((v["progress"].as_f64()?.clamp(0.0, 1.0) * 100.0).round() as u8)),
        "chat.start" | "model_load.start" => None,
        "error" => Some(LoadEvent::Failed(
            v.pointer("/error/message").or_else(|| v.get("message")).and_then(Value::as_str).unwrap_or("LM Studio couldn't load the model").to_string(),
        )),
        _ => Some(LoadEvent::Loaded),
    }
}

/// Ollama's `/api/show` of `model`, and its `/api/ps` for the context it is
/// loaded with. Its `capabilities` name "vision", "tools", "thinking"; its
/// `model_info` gives the longest context as `<architecture>.context_length`.
/// gpt-oss takes low, medium and high; Ollama's other thinking models think
/// or don't.
fn parse_ollama_caps(model: &str, show: &Value, ps: Option<&Value>) -> Caps {
    let said: Vec<&str> = show["capabilities"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let has = |c: &str| said.contains(&c);
    let known = !said.is_empty();
    let family = show.pointer("/details/family").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let reasoning: &[&str] = if !has("thinking") {
        &[]
    } else if family.contains("gptoss") || family.contains("gpt-oss") || model.to_lowercase().contains("gpt-oss") {
        &["low", "medium", "high"]
    } else {
        &["off", "on"]
    };
    let max_context = show["model_info"]
        .as_object()
        .and_then(|info| info.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, v)| v.as_u64()))
        .unwrap_or(0);
    // `/api/ps` names a model as it was asked for: "llama3.2" is "llama3.2:latest".
    let same = |name: &str| name == model || name.strip_suffix(":latest") == Some(model);
    let running = ps.and_then(|ps| ps["models"].as_array()).map(|all| {
        all.iter().find(|m| [m["name"].as_str(), m["model"].as_str()].into_iter().flatten().any(same)).cloned()
    });
    let loaded_context = running.clone().flatten().and_then(|m| m["context_length"].as_u64()).unwrap_or(0);
    Caps {
        vision: known.then(|| has("vision")),
        tools: known.then(|| has("tools")),
        reasoning: reasoning.iter().map(|s| s.to_string()).collect(),
        max_context,
        loaded_context,
        loaded: running.map(|m| m.is_some()),
    }
}

/// LM Studio's `/api/v1/models` entry for `model` (as `/v1/models` names it),
/// and its loaded instance if any: the entry whose key or variant is
/// `model`, else the one with a loaded instance by that id (a second copy of
/// a model is "key:2").
fn lmstudio_entry<'a>(model: &str, body: &'a Value) -> Option<(&'a Value, Option<Value>)> {
    let entries = body["models"].as_array()?;
    let instance_of = |m: &Value| m["loaded_instances"].as_array().into_iter().flatten().find(|i| i["id"].as_str() == Some(model)).cloned();
    entries
        .iter()
        .find(|m| m["key"].as_str() == Some(model) || m["selected_variant"].as_str() == Some(model))
        .map(|m| (m, m["loaded_instances"].get(0).cloned()))
        .or_else(|| entries.iter().find_map(|m| instance_of(m).map(|i| (m, Some(i)))))
}

/// LM Studio's `/api/v1/models`: what `model` can do (`lmstudio_entry`).
/// Unsloth Studio: `/v1/models` lists every model it has (`loaded` for the
/// ones in memory, with `context_length` and `max_context_length`), and
/// `/api/inference/status` describes the model in memory (`active_model`,
/// `loaded`): `is_vision`, `supports_tools`, how it reasons
/// (`supports_reasoning`, `reasoning_style`, `reasoning_effort_levels`,
/// `reasoning_always_on`) and its context. What isn't said stays unknown.
fn parse_unsloth_caps(model: &str, models: &Value, status: Option<&Value>) -> Caps {
    let entry = unsloth_entry(model, models);
    let number = |v: &Value| v.as_u64().filter(|n| *n > 0);
    let loaded = entry.map(|m| m["loaded"].as_bool().unwrap_or(false) || m["status"]["value"].as_str() == Some("loaded"));
    let mut caps = Caps {
        max_context: entry.and_then(|m| number(&m["max_context_length"])).unwrap_or(0),
        loaded_context: entry.filter(|_| loaded == Some(true)).and_then(|m| number(&m["context_length"])).unwrap_or(0),
        loaded,
        ..Caps::default()
    };
    // The status is the model in memory's: only taken for it.
    let Some(s) = status.filter(|s| loaded != Some(false) && unsloth_is_active(model, s)) else { return caps };
    caps.loaded = Some(true);
    caps.vision = s["is_vision"].as_bool();
    caps.tools = s["supports_tools"].as_bool();
    if caps.max_context == 0 {
        caps.max_context = number(&s["max_context_length"]).or_else(|| number(&s["native_context_length"])).unwrap_or(0);
    }
    if caps.loaded_context == 0 {
        caps.loaded_context = number(&s["context_length"]).unwrap_or(0);
    }
    if s["supports_reasoning"].as_bool() == Some(true) {
        let named: Vec<&str> = s["reasoning_effort_levels"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let efforts: Vec<String> = LEVELS[2..].iter().filter(|l| named.contains(l)).map(|l| l.to_string()).collect();
        let always = s["reasoning_always_on"].as_bool() == Some(true);
        // A template whose levels start with "none" (or "off") can also not think.
        let can_stop = named.iter().any(|l| matches!(*l, "none" | "off"));
        caps.reasoning = match s["reasoning_style"].as_str() {
            _ if always => Vec::new(),
            Some("reasoning_effort") if efforts.is_empty() => ["low", "medium", "high"].map(String::from).to_vec(),
            Some("reasoning_effort") if can_stop => std::iter::once("off".to_string()).chain(efforts).collect(),
            Some("reasoning_effort") => efforts,
            Some("enable_thinking_effort") if !efforts.is_empty() => std::iter::once("off".to_string()).chain(efforts).collect(),
            _ => ["off", "on"].map(String::from).to_vec(),
        };
    }
    caps
}

/// Inkling 2 Mini's effort levels, as Maya's chat template takes them ("none"
/// to "max"; Off opens the answer at once when no tool is offered).
const MAYA_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "max"];

/// Maya's `/v1/models` (maya.rs): its one model, the context it was started
/// with (`context_length`) and whether its image encoder is on
/// (`architecture.input_modalities`). It calls tools and reasons, always.
fn parse_maya_caps(model: &str, models: &Value) -> Caps {
    let rows = models["data"].as_array().cloned().unwrap_or_default();
    let Some(row) = rows.iter().find(|m| m["id"].as_str() == Some(model)).or(rows.first()) else { return Caps::default() };
    let context = row["context_length"].as_u64().or_else(|| row["meta"]["n_ctx"].as_u64()).unwrap_or(0);
    let vision = row["architecture"]["input_modalities"].as_array().map(|m| m.iter().any(|v| v == "image"));
    Caps {
        vision,
        tools: Some(true),
        reasoning: MAYA_LEVELS.iter().map(|l| l.to_string()).collect(),
        max_context: context,
        loaded_context: context,
        loaded: Some(row["status"]["value"].as_str().is_none_or(|v| v == "loaded")),
    }
}

/// The `/v1/models` row of `model`: its id, or the id without the quant it
/// was pinned to (`repo:Q4_K_M`), any case. Rows of speech or music models
/// (`task`) don't chat.
fn unsloth_entry<'a>(model: &str, models: &'a Value) -> Option<&'a Value> {
    let rows = models["data"].as_array()?;
    let same = |m: &Value| m["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(model));
    rows.iter().find(|m| same(m)).or_else(|| {
        let (base, _) = model.rsplit_once(':')?;
        rows.iter().find(|m| m["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(base)))
    })
}

/// The chat models Unsloth Studio holds in memory, by `/v1/models` id.
fn unsloth_loaded(models: &Value) -> Vec<String> {
    models["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["task"].is_null() && (m["loaded"].as_bool() == Some(true) || m["status"]["value"].as_str() == Some("loaded")))
        .filter_map(|m| m["id"].as_str().map(str::to_string))
        .collect()
}

/// Whether `/api/inference/status` speaks of `model`.
fn unsloth_is_active(model: &str, status: &Value) -> bool {
    let model = model.to_lowercase();
    let base = model.rsplit_once(':').map(|(b, _)| b.to_string()).unwrap_or_else(|| model.clone());
    let named = [&status["active_model"], &status["model_identifier"]]
        .into_iter()
        .chain(status["loaded"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_lowercase);
    named.into_iter().any(|n| n == model || n == base || n.rsplit_once(':').is_some_and(|(b, _)| b == base))
}

/// What Unsloth Studio's `/api/inference/load` takes for `model`: its id,
/// and the quant when the id pins one (`repo:Q4_K_M`) or when `/v1/models`
/// names the on-disk `quant` for the base entry.
fn unsloth_load_body(model: &str, models: Option<&Value>) -> Value {
    let pinned = model.rsplit_once(':').filter(|(base, q)| base.contains('/') && !q.is_empty() && !q.contains('/'));
    if let Some((base, q)) = pinned {
        return json!({ "model_path": base, "gguf_variant": q, "max_seq_length": 0 });
    }
    let catalog_quant = models
        .and_then(|m| unsloth_entry(model, m))
        .and_then(|e| e["quant"].as_str())
        .filter(|q| !q.is_empty());
    match catalog_quant {
        Some(q) => json!({ "model_path": model, "gguf_variant": q, "max_seq_length": 0 }),
        None => json!({ "model_path": model, "max_seq_length": 0 }),
    }
}

/// How far Unsloth Studio's load is, from `/api/inference/load-progress`
/// (`fraction`, 0 to 1), while one is going.
fn unsloth_progress(v: &Value) -> Option<u8> {
    v["phase"].as_str()?;
    Some((v["fraction"].as_f64()?.clamp(0.0, 1.0) * 100.0).round() as u8)
}

async fn unsloth_load_step(
    server: &Server,
    base: &Url,
    path: &str,
    body: Value,
    on_progress: &mut impl FnMut(u8),
) -> (Result<(), String>, bool) {
    let mut load = std::pin::pin!(post_json(server, base, path, body, LOAD));
    let mut saw_progress = false;
    loop {
        if let Ok(done) = tokio::time::timeout(Duration::from_millis(700), &mut load).await {
            return (done.map(|_| ()), saw_progress);
        }
        if let Some(p) = get_json(server, base, "api/inference/load-progress").await.ok().as_ref().and_then(unsloth_progress) {
            saw_progress = true;
            on_progress(p);
        }
    }
}

async fn load_unsloth(server: &Server, base: &Url, model: &str, on_progress: &mut impl FnMut(u8)) -> Result<(), String> {
    // First try `/models/load`, which resolves `/v1/models` catalog ids to their
    // local files, quants (HF cache, ./models, LM Studio, Ollama, scan folders)
    // and saved overrides. Fall back to `/api/inference/load` (with the catalog
    // entry's `quant`) for non-GGUF models or older Unsloth Studio builds.
    let (first, saw_progress) = unsloth_load_step(server, base, "models/load", json!({ "model": model }), on_progress).await;
    if first.is_ok() || saw_progress {
        return first;
    }
    let models = get_json(server, base, "v1/models").await.ok();
    let (second, _) = unsloth_load_step(server, base, "api/inference/load", unsloth_load_body(model, models.as_ref()), on_progress).await;
    second.or(first)
}

async fn unload_unsloth(server: &Server, base: &Url, model: &str) -> Result<(), String> {
    let by_id = post_json(server, base, "models/unload", json!({ "model": model }), UNLOAD).await;
    if by_id.as_ref().ok().and_then(|v| v["unloaded"].as_bool()) == Some(true) {
        return Ok(());
    }
    let path = unsloth_load_body(model, None)["model_path"].as_str().unwrap_or(model).to_string();
    post_json(server, base, "api/inference/unload", json!({ "model_path": path }), UNLOAD).await.map(|_| ())
}

fn parse_lmstudio_caps(model: &str, body: &Value) -> Caps {
    let Some((m, instance)) = lmstudio_entry(model, body) else { return Caps::default() };
    let caps = &m["capabilities"];
    let reasoning = caps["reasoning"]["allowed_options"]
        .as_array()
        .map(|options| {
            let said: Vec<&str> = options.iter().filter_map(Value::as_str).collect();
            LEVELS.iter().filter(|l| said.contains(l)).map(|l| l.to_string()).collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Caps {
        vision: caps["vision"].as_bool(),
        tools: caps["trained_for_tool_use"].as_bool(),
        // A model that only reasons ("on" alone) has nothing to pick.
        reasoning: if reasoning.len() > 1 { reasoning } else { Vec::new() },
        max_context: m["max_context_length"].as_u64().unwrap_or(0),
        loaded_context: instance.as_ref().and_then(|i| i.pointer("/config/context_length").and_then(Value::as_u64)).unwrap_or(0),
        loaded: Some(instance.is_some()),
    }
}

/// What the chat sends as `reasoning_effort` (Ollama and LM Studio both take
/// it on their OpenAI-compatible API) for the level picked, when the model
/// takes that level: "off" is "none", "on" is "medium", the others go by
/// their own name.
pub fn reasoning_effort(caps: &Caps, picked: &str) -> Option<&'static str> {
    if !caps.reasoning.iter().any(|l| l == picked) {
        return None;
    }
    match picked {
        "off" => Some("none"),
        "on" | "medium" => Some("medium"),
        "minimal" => Some("minimal"),
        "low" => Some("low"),
        "high" => Some("high"),
        "xhigh" => Some("xhigh"),
        "max" => Some("max"),
        _ => None,
    }
}

// ── How many answers at once ──────────────────────────────────────────────────
//
// For the agents of a local model's chat (api_agents.rs run_agents): as many
// start together as the server writes answers at once, the others wait in
// line. Asked once, when the model starts them; a server that says nothing
// gets one at a time, as before.
//
// - llama.cpp's llama-server (the custom server) and Unsloth Studio, which
//   serves the same endpoints: `GET /props` says `total_slots` (its
//   `--parallel`), and `GET /slots` which of them are writing now
//   (`is_processing`): another chat or another app keeps those. Unsloth
//   Studio also says `parallel_slots` in `/api/inference/status`. In router
//   mode llama-server wants the model as `?model=`; one model alone ignores it.
// - LM Studio (0.4 and later): `GET /api/v1/models`, the loaded instance's
//   `config.parallel` (Max Concurrent Predictions in its loader, 4 unless
//   changed). It doesn't say which are busy: those it can't take, it queues.
// - Ollama says nothing: its OLLAMA_NUM_PARALLEL, when it is set on this
//   computer and the server is this computer's, as the Ollama CLI reads
//   OLLAMA_HOST.

/// Asking how many: the server has just answered the chat, so it answers at
/// once, or the agents don't wait for it.
const SLOTS_QUICK: Duration = Duration::from_secs(3);

/// The answers a server writes at once for a model, and how many of them it
/// is writing now for someone else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slots {
    pub total: usize,
    pub busy: usize,
}

impl Slots {
    /// How many agents start together: the free slots, at least one (the
    /// server queues what it can't take), at most `max`.
    pub fn room(&self, max: usize) -> usize {
        self.total.saturating_sub(self.busy).clamp(1, max.max(1))
    }
}

/// llama-server's `/props` (or Unsloth Studio's copy of it): its slots.
fn parse_total_slots(props: &Value) -> Option<usize> {
    props["total_slots"].as_u64().filter(|n| *n > 0).map(|n| n as usize)
}

/// llama-server's `/slots`: how many are writing an answer now.
fn parse_busy_slots(slots: &Value) -> usize {
    slots.as_array().into_iter().flatten().filter(|s| s["is_processing"].as_bool() == Some(true)).count()
}

/// Unsloth Studio's `/api/inference/status`: the slots of the model in memory.
fn parse_unsloth_parallel(status: &Value) -> Option<usize> {
    status["parallel_slots"].as_u64().filter(|n| *n > 0).map(|n| n as usize)
}

/// LM Studio's `/api/v1/models`: Max Concurrent Predictions of `model`'s
/// loaded instance (`lmstudio_entry`).
fn parse_lmstudio_parallel(model: &str, body: &Value) -> Option<usize> {
    let (_, instance) = lmstudio_entry(model, body)?;
    instance?["config"]["parallel"].as_u64().filter(|n| *n > 0).map(|n| n as usize)
}

/// Ollama's OLLAMA_NUM_PARALLEL, as set on this computer, for a server on it.
fn ollama_parallel(var: Option<&str>, on_this_computer: bool) -> Option<usize> {
    let n: usize = var?.trim().parse().ok()?;
    (on_this_computer && n > 0).then_some(n)
}

/// `path` with `?model=` (llama-server's router mode).
fn with_model(base: &Url, path: &str, model: &str) -> Option<Url> {
    let mut url = Url::parse(&net::join(base, path)).ok()?;
    url.query_pairs_mut().append_pair("model", model);
    Some(url)
}

async fn get_quick(server: &Server, url: Url) -> Option<Value> {
    let response = net::client(&url, SLOTS_QUICK)
        .ok()?
        .get(url)
        .header("Authorization", local_chat::bearer(server.key.as_deref()))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = net::read_capped(response, net::MAX_BODY).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

// How far a server has read the prompt, while it reads (`return_progress`,
// llama.cpp's `prompt_progress` on the chunks of the stream): Maya always
// says it, llama.cpp's llama-server as the custom server too. Other servers
// may refuse a field they don't know, so it is asked only of those two:
// llama-server is the custom server whose `GET /props` says its slots and
// its settings, asked once a session for each address. Unsloth Studio runs
// llama-server too, behind an API of its own that may not pass it on: not asked.

/// What each custom server's address said it is: llama-server or not.
static LLAMA_SERVERS: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);

/// llama-server's `/props`: its slots and its generation settings.
fn is_llama_props(props: &Value) -> bool {
    props.get("total_slots").is_some_and(Value::is_u64) && props.get("default_generation_settings").is_some_and(Value::is_object)
}

/// Whether `server` says how far it has read the prompt while it reads.
pub async fn tells_progress(server: &Server, model: &str) -> bool {
    match server.id {
        "maya" => true,
        "custom" => {
            let Ok(base) = local_chat::base_url(server) else { return false };
            let key = base.to_string();
            if let Some(known) = LLAMA_SERVERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key).copied()) {
                return known;
            }
            let Some(url) = safe_name(model).and_then(|m| with_model(&base, "props", m)) else { return false };
            // No answer (a server that serves no /props, or not now): asked again next time.
            let Some(props) = get_quick(server, url).await else { return false };
            let llama = is_llama_props(&props);
            LLAMA_SERVERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, llama);
            llama
        }
        _ => false,
    }
}

/// What `server` says of the answers it writes at once for `model`; None
/// when it says nothing (the agents then run one at a time).
pub async fn slots(server: &Server, model: &str) -> Option<Slots> {
    let model = safe_name(model)?;
    let base = local_chat::base_url(server).ok()?;
    let slots = match server.id {
        "lmstudio" => {
            let body = get_quick(server, Url::parse(&net::join(&base, "api/v1/models")).ok()?).await?;
            Some(Slots { total: parse_lmstudio_parallel(model, &body)?, busy: 0 })
        }
        "ollama" => {
            let var = std::env::var("OLLAMA_NUM_PARALLEL").ok();
            Some(Slots { total: ollama_parallel(var.as_deref(), net::is_loopback_url(&base))?, busy: 0 })
        }
        "unsloth" | "maya" | "custom" => {
            let props = get_quick(server, with_model(&base, "props", model)?).await;
            let mut total = props.as_ref().and_then(parse_total_slots);
            if total.is_none() && server.id == "unsloth" {
                let status = get_quick(server, Url::parse(&net::join(&base, "api/inference/status")).ok()?).await;
                total = status.as_ref().and_then(parse_unsloth_parallel);
            }
            let total = total?;
            let busy = if total > 1 {
                get_quick(server, with_model(&base, "slots", model)?).await.map_or(0, |s| parse_busy_slots(&s))
            } else {
                0
            };
            Some(Slots { total, busy })
        }
        _ => None,
    };
    crate::log::line(match slots {
        Some(s) => format!("[local] {} {model}: {} answers at once, {} busy now", server.id, s.total, s.busy),
        None => format!("[local] {} {model}: doesn't say how many answers at once; agents one at a time", server.id),
    });
    slots
}

// ── Downloads ─────────────────────────────────────────────────────────────────

/// Ollama's progress, layer by layer: what each one has, summed.
#[derive(Default)]
struct OllamaPull {
    layers: HashMap<String, (u64, u64)>,
    error: Option<String>,
    success: bool,
}

impl OllamaPull {
    /// One line of `/api/pull`.
    fn feed(&mut self, line: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
        if let Some(e) = v["error"].as_str() {
            self.error = Some(e.to_string());
            return;
        }
        if v["status"].as_str() == Some("success") {
            self.success = true;
        }
        if let (Some(digest), Some(total)) = (v["digest"].as_str(), v["total"].as_u64()) {
            let completed = v["completed"].as_u64().unwrap_or(0).min(total);
            let entry = self.layers.entry(digest.to_string()).or_default();
            *entry = (completed.max(entry.0), total);
        }
    }

    fn sums(&self) -> (u64, u64) {
        self.layers.values().fold((0, 0), |(c, t), (lc, lt)| (c + lc, t + lt))
    }
}

/// Only one download at a time for each server.
struct PullGuard(String);

impl PullGuard {
    fn take(provider: &str) -> Option<PullGuard> {
        let mut all = PULLING.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_with(HashSet::new).insert(provider.to_string()).then(|| PullGuard(provider.to_string()))
    }
}

impl Drop for PullGuard {
    fn drop(&mut self) {
        if let Some(all) = PULLING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.remove(&self.0);
        }
    }
}

/// Downloads `model` to `provider`, telling Settings how far it is
/// (`local-pull` events). Returns once it is there.
pub async fn pull(app: &AppHandle, provider: &str, model: &str) -> Result<(), String> {
    let model = safe_name(model).ok_or_else(|| t("Type the model's name as the server writes it, such as llama3.2 or openai/gpt-oss-20b."))?.to_string();
    let (server, base) = server_for(provider)?;
    if server.id != "ollama" && server.id != "lmstudio" {
        return Err(tf("{name}: {error}", &[("name", server.name), ("error", "download is not offered by this server")]));
    }
    let _guard = PullGuard::take(provider).ok_or_else(|| t("A download is already running."))?;
    let mut last = std::time::Instant::now() - PROGRESS_INTERVAL;
    let mut tell = |completed: u64, total: u64, force: bool| {
        if force || last.elapsed() >= PROGRESS_INTERVAL {
            last = std::time::Instant::now();
            let _ = app.emit("local-pull", Progress { provider: provider.to_string(), model: model.clone(), completed, total });
        }
    };
    tell(0, 0, true);
    if server.id == "ollama" {
        let mut response = net::streaming_client(&base, PULL_IDLE)?
            .post(net::join(&base, "api/pull"))
            .json(&json!({ "model": model, "name": model, "stream": true }))
            .send()
            .await
            .map_err(|_| local_chat::unreachable(&base))?;
        if !response.status().is_success() {
            let bytes = net::read_capped(response, net::MAX_BODY).await.unwrap_or_default();
            return Err(tf("{name}: {error}", &[("name", server.name), ("error", &net::error_detail(&bytes))]));
        }
        let mut state = OllamaPull::default();
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| tf("Network error: {error}", &[("error", &e.to_string())]))? {
            buf.extend_from_slice(&chunk);
            while let Some(end) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=end).collect();
                state.feed(&line);
            }
            if buf.len() > MAX_LINE {
                buf.clear();
            }
            if let Some(e) = state.error.take() {
                return Err(tf("{name}: {error}", &[("name", server.name), ("error", &e)]));
            }
            let (c, t) = state.sums();
            tell(c, t, false);
        }
        state.feed(&buf);
        if let Some(e) = state.error {
            return Err(tf("{name}: {error}", &[("name", server.name), ("error", &e)]));
        }
        if !state.success {
            return Err(t("The download stopped before it was done."));
        }
        let (_, t) = state.sums();
        tell(t, t, true);
        return Ok(());
    }

    // LM Studio: the download is a job of its own, asked about once a second.
    let started = post_json(&server, &base, "api/v1/models/download", json!({ "model": model }), QUICK).await?;
    let mut status = started.clone();
    let job = started["job_id"].as_str().filter(|j| !j.is_empty() && j.len() <= 100 && j.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).map(str::to_string);
    let mut silent = std::time::Instant::now();
    let mut seen = 0u64;
    loop {
        let total = status["total_size_bytes"].as_u64().unwrap_or(0);
        let done = status["downloaded_bytes"].as_u64().unwrap_or(0);
        let done = if total > 0 { done.min(total) } else { done };
        match status["status"].as_str().unwrap_or("") {
            "completed" | "already_downloaded" => {
                tell(total, total, true);
                return Ok(());
            }
            "failed" => return Err(t("LM Studio could not download the model.")),
            "paused" => return Err(t("The download is paused in LM Studio.")),
            _ => {}
        }
        tell(done, total, false);
        if done != seen {
            seen = done;
            silent = std::time::Instant::now();
        }
        if silent.elapsed() > PULL_IDLE {
            return Err(t("The download stopped before it was done."));
        }
        let Some(job) = &job else { return Err(t("The download stopped before it was done.")) };
        tokio::time::sleep(POLL).await;
        status = get_json(&server, &base, &format!("api/v1/models/download/status/{job}")).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maya_says_its_context_its_pictures_and_inkling_s_levels() {
        let body = json!({ "object": "list", "data": [{ "id": "inkling-2-mini", "object": "model", "status": { "value": "loaded" },
            "meta": { "n_ctx": 32768 }, "context_length": 32768,
            "architecture": { "input_modalities": ["text", "image"], "output_modalities": ["text"] } }] });
        let caps = parse_maya_caps("inkling-2-mini", &body);
        assert_eq!((caps.vision, caps.tools, caps.max_context, caps.loaded_context, caps.loaded), (Some(true), Some(true), 32768, 32768, Some(true)));
        assert_eq!(reasoning_effort(&caps, "off"), Some("none"));
        assert_eq!(reasoning_effort(&caps, "max"), Some("max"));
        assert_eq!(reasoning_effort(&caps, "xhigh"), None);
        let text = json!({ "data": [{ "id": "inkling-2-mini", "context_length": 16384, "architecture": { "input_modalities": ["text"] } }] });
        assert_eq!(parse_maya_caps("inkling-2-mini", &text).vision, Some(false));
        assert_eq!(parse_maya_caps("inkling-2-mini", &json!({})), Caps::default());
    }

    #[test]
    fn llama_server_is_known_by_its_props() {
        assert!(is_llama_props(&json!({ "total_slots": 1, "default_generation_settings": { "n_ctx": 8192 }, "build_info": "b6000" })));
        assert!(!is_llama_props(&json!({ "total_slots": 1 })));
        assert!(!is_llama_props(&json!({ "error": "not found" })));
    }

    #[test]
    fn llama_cpp_says_its_slots_and_which_are_busy() {
        let props = json!({ "total_slots": 4, "default_generation_settings": { "n_ctx": 8192 } });
        assert_eq!(parse_total_slots(&props), Some(4));
        assert_eq!(parse_total_slots(&json!({ "total_slots": 0 })), None);
        assert_eq!(parse_total_slots(&json!({ "model_path": "x.gguf" })), None);
        let slots = json!([
            { "id": 0, "is_processing": true },
            { "id": 1, "is_processing": false },
            { "id": 2, "is_processing": true },
            { "id": 3 }
        ]);
        assert_eq!(parse_busy_slots(&slots), 2);
        assert_eq!(parse_busy_slots(&json!({ "error": "not enabled" })), 0);
        assert_eq!(parse_unsloth_parallel(&json!({ "parallel_slots": 2 })), Some(2));
        assert_eq!(parse_unsloth_parallel(&json!({ "parallel_slots": null })), None);
    }

    #[test]
    fn lm_studio_says_max_concurrent_predictions_of_the_loaded_instance() {
        let body = json!({ "models": [
            { "key": "google/gemma-3-12b", "loaded_instances": [] },
            { "key": "unsloth/gemma-4-26b", "loaded_instances": [
                { "id": "unsloth/gemma-4-26b", "config": { "context_length": 32768, "parallel": 4 } }
            ] },
            { "key": "qwen3-8b", "loaded_instances": [
                { "id": "qwen3-8b", "config": { "context_length": 4096 } }
            ] }
        ] });
        assert_eq!(parse_lmstudio_parallel("unsloth/gemma-4-26b", &body), Some(4));
        // Not in memory, or an older LM Studio that doesn't say: unknown.
        assert_eq!(parse_lmstudio_parallel("google/gemma-3-12b", &body), None);
        assert_eq!(parse_lmstudio_parallel("qwen3-8b", &body), None);
        assert_eq!(parse_lmstudio_parallel("other", &body), None);
    }

    #[test]
    fn ollama_parallel_is_read_only_for_a_server_on_this_computer() {
        assert_eq!(ollama_parallel(Some("3"), true), Some(3));
        assert_eq!(ollama_parallel(Some("3"), false), None);
        assert_eq!(ollama_parallel(Some("0"), true), None);
        assert_eq!(ollama_parallel(Some("four"), true), None);
        assert_eq!(ollama_parallel(None, true), None);
    }

    #[test]
    fn agents_start_together_as_many_as_the_free_slots() {
        assert_eq!(Slots { total: 4, busy: 0 }.room(6), 4);
        // One slot already writes for another chat: one fewer.
        assert_eq!(Slots { total: 4, busy: 1 }.room(6), 3);
        // All busy, or none said: still one (the server queues it).
        assert_eq!(Slots { total: 2, busy: 2 }.room(6), 1);
        assert_eq!(Slots { total: 0, busy: 0 }.room(6), 1);
        // Never more than run_agents takes.
        assert_eq!(Slots { total: 16, busy: 0 }.room(6), 6);
    }

    #[test]
    fn the_model_goes_along_for_llama_servers_router_mode() {
        let base = Url::parse("http://127.0.0.1:8080").unwrap();
        let url = with_model(&base, "props", "unsloth/gemma-4-26B-A4B-it-qat-GGUF:Q4_K_M").unwrap();
        assert_eq!(url.as_str(), "http://127.0.0.1:8080/props?model=unsloth%2Fgemma-4-26B-A4B-it-qat-GGUF%3AQ4_K_M");
    }

    #[test]
    fn a_question_waits_for_the_pickers_load_with_its_percent() {
        let server = Server { id: "lmstudio", name: "LM Studio", url: "http://127.0.0.1:1234".into(), key: None };
        let other = Server { id: "ollama", name: "Ollama", url: "http://127.0.0.1:11434".into(), key: None };
        assert!(picker_load(&server, "qwen3-8b").is_none());
        let load = PickerLoad::start(picker_key(&server, "qwen3-8b").unwrap());
        // Only that model on that server is being loaded.
        assert!(picker_load(&server, "gemma-3-12b").is_none());
        assert!(picker_load(&other, "qwen3-8b").is_none());
        let waiting = picker_load(&server, "qwen3-8b").expect("listed while it runs");
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let heard = seen.clone();
        let waiter = rt.spawn(wait_for_picker(waiting, move |p| heard.lock().unwrap().push(p)));
        rt.block_on(async {
            tokio::task::yield_now().await;
            load.progress(40);
            tokio::task::yield_now().await;
            load.progress(90);
            tokio::task::yield_now().await;
            drop(load);
            waiter.await.unwrap();
        });
        assert_eq!(*seen.lock().unwrap(), vec![40, 90]);
        // Done: no longer listed, so the next question goes straight on.
        assert!(picker_load(&server, "qwen3-8b").is_none());
    }

    #[test]
    fn ollama_says_what_a_model_can_do_and_the_context_it_runs_with() {
        let show = json!({
            "capabilities": ["completion", "vision", "tools", "thinking"],
            "details": { "family": "qwen3" },
            "model_info": { "general.architecture": "qwen3", "qwen3.context_length": 262144 },
        });
        let ps = json!({ "models": [{ "name": "qwen3-vl:8b", "model": "qwen3-vl:8b", "context_length": 65536 }] });
        let caps = parse_ollama_caps("qwen3-vl:8b", &show, Some(&ps));
        assert_eq!(caps, Caps { vision: Some(true), tools: Some(true), reasoning: vec!["off".into(), "on".into()], max_context: 262144, loaded_context: 65536, loaded: Some(true) });

        // gpt-oss takes levels; ":latest" is the same model; not loaded, no context.
        let show = json!({ "capabilities": ["completion", "tools", "thinking"], "details": { "family": "gptoss" } });
        let ps = json!({ "models": [{ "name": "llama3.2:latest", "context_length": 4096 }] });
        let caps = parse_ollama_caps("gpt-oss:20b", &show, Some(&ps));
        assert_eq!((caps.vision, caps.reasoning.len(), caps.loaded_context, caps.loaded), (Some(false), 3, 0, Some(false)));
        let caps = parse_ollama_caps("llama3.2", &json!({ "capabilities": ["completion"] }), Some(&ps));
        assert_eq!((caps.tools, caps.loaded_context), (Some(false), 4096));

        // An Ollama too old to say: nothing known.
        assert_eq!(parse_ollama_caps("m", &json!({}), None), Caps::default());
    }

    #[test]
    fn lm_studio_says_what_a_model_can_do_and_the_context_it_was_loaded_with() {
        let body = json!({ "models": [
            { "key": "google/gemma-4-26b-a4b", "max_context_length": 262144,
              "capabilities": { "vision": true, "trained_for_tool_use": true, "reasoning": { "allowed_options": ["off", "on"], "default": "on" } },
              "loaded_instances": [{ "id": "google/gemma-4-26b-a4b", "config": { "context_length": 65536 } }] },
            { "key": "deepseek/r1", "max_context_length": 131072,
              "capabilities": { "vision": false, "trained_for_tool_use": true, "reasoning": { "allowed_options": ["on"], "default": "on" } },
              "loaded_instances": [{ "id": "deepseek/r1:2", "config": { "context_length": 8192 } }] },
            { "key": "nomic-embed", "type": "embedding", "loaded_instances": [] },
        ] });
        let caps = parse_lmstudio_caps("google/gemma-4-26b-a4b", &body);
        assert_eq!(caps, Caps { vision: Some(true), tools: Some(true), reasoning: vec!["off".into(), "on".into()], max_context: 262144, loaded_context: 65536, loaded: Some(true) });
        // A second copy by its instance id; "on" alone is nothing to pick.
        let caps = parse_lmstudio_caps("deepseek/r1:2", &body);
        assert_eq!((caps.vision, caps.reasoning.is_empty(), caps.loaded_context), (Some(false), true, 8192));
        let embed = parse_lmstudio_caps("nomic-embed", &body);
        assert_eq!((embed.vision, embed.loaded), (None, Some(false)));
        assert_eq!(parse_lmstudio_caps("unknown", &body), Caps::default());
    }

    #[test]
    fn lm_studio_says_how_far_the_model_is_loaded_and_when_it_is_in() {
        assert_eq!(load_event(r#"data: {"type":"chat.start","model_instance_id":"m"}"#), None);
        assert_eq!(load_event(r#"data: {"type":"model_load.start","model_instance_id":"m"}"#), None);
        assert_eq!(load_event(r#"data: {"type":"model_load.progress","progress":0.424}"#), Some(LoadEvent::Progress(42)));
        assert_eq!(load_event(r#"data: {"type":"model_load.progress","progress":1.5}"#), Some(LoadEvent::Progress(100)));
        assert_eq!(load_event(r#"data: {"type":"model_load.end","load_time_seconds":3.1}"#), Some(LoadEvent::Loaded));
        // Already in memory: the prompt comes at once.
        assert_eq!(load_event(r#"data: {"type":"prompt_processing.start"}"#), Some(LoadEvent::Loaded));
        assert_eq!(load_event("event: model_load.progress"), None);
        assert_eq!(load_event("data: nope"), None);
        // A failure is no model in memory.
        assert_eq!(
            load_event(r#"data: {"type":"error","error":{"type":"model_load_failed","message":"Not enough memory"}}"#),
            Some(LoadEvent::Failed("Not enough memory".into()))
        );
    }

    #[test]
    fn the_level_picked_goes_as_reasoning_effort_only_when_the_model_takes_it() {
        let on_off = Caps { reasoning: vec!["off".into(), "on".into()], ..Caps::default() };
        assert_eq!(reasoning_effort(&on_off, "off"), Some("none"));
        assert_eq!(reasoning_effort(&on_off, "on"), Some("medium"));
        assert_eq!(reasoning_effort(&on_off, "high"), None);
        assert_eq!(reasoning_effort(&on_off, ""), None);
        let levels = Caps { reasoning: vec!["low".into(), "medium".into(), "high".into()], ..Caps::default() };
        assert_eq!(reasoning_effort(&levels, "low"), Some("low"));
        assert_eq!(reasoning_effort(&levels, "max"), None, "a level the model doesn't take");
        assert_eq!(reasoning_effort(&Caps::default(), "low"), None);
        // Every level of a template that has them all (Unsloth Studio's reasoning_effort).
        let all: Vec<String> = LEVELS.iter().filter(|l| **l != "on").map(|l| l.to_string()).collect();
        let extended = Caps { reasoning: all, ..Caps::default() };
        let sent: Vec<_> = ["off", "minimal", "low", "medium", "high", "xhigh", "max"].iter().map(|l| reasoning_effort(&extended, l)).collect();
        assert_eq!(sent, [Some("none"), Some("minimal"), Some("low"), Some("medium"), Some("high"), Some("xhigh"), Some("max")]);
        assert_eq!(reasoning_effort(&extended, "on"), None);
        assert_eq!(reasoning_effort(&extended, "ultra"), None);
    }

    #[test]
    fn ollamas_models_in_memory_are_read_off_api_ps() {
        let body = json!({ "models": [
            { "name": "llama3.2:3b", "model": "llama3.2:3b", "size": 3_400_000_000u64, "size_vram": 3_000_000_000u64, "expires_at": "2026-10-22T15:00:00Z" },
            { "model": "qwen3:8b", "size": 6_000_000_000u64 },
        ] });
        let loaded = parse_ollama_ps(&body);
        assert_eq!(loaded.len(), 2);
        assert_eq!((loaded[0].name.as_str(), loaded[0].size, loaded[0].vram), ("llama3.2:3b", 3_400_000_000, 3_000_000_000));
        assert_eq!((loaded[1].name.as_str(), loaded[1].handle.as_str()), ("qwen3:8b", "qwen3:8b"));
        assert!(parse_ollama_ps(&json!({ "models": [] })).is_empty());
        assert!(parse_ollama_ps(&json!({})).is_empty());
    }

    #[test]
    fn lm_studios_loaded_instances_are_what_is_in_memory() {
        let body = json!({ "models": [
            { "type": "llm", "key": "openai/gpt-oss-20b", "display_name": "GPT-OSS 20B", "size_bytes": 12_000_000_000u64,
              "loaded_instances": [{ "id": "openai/gpt-oss-20b", "config": { "context_length": 4096 } }] },
            { "type": "llm", "key": "qwen/qwen3-8b", "size_bytes": 5_000_000_000u64, "loaded_instances": [] },
            { "type": "embedding", "key": "nomic-embed", "loaded_instances": [{ "id": "nomic-embed:2" }] },
        ] });
        let loaded = parse_lmstudio_models(&body);
        assert_eq!(loaded.len(), 2);
        assert_eq!((loaded[0].name.as_str(), loaded[0].handle.as_str(), loaded[0].size), ("GPT-OSS 20B", "openai/gpt-oss-20b", 12_000_000_000));
        assert_eq!((loaded[1].name.as_str(), loaded[1].handle.as_str()), ("nomic-embed", "nomic-embed:2"));
    }

    #[test]
    fn ollamas_progress_is_summed_over_its_layers() {
        let mut pull = OllamaPull::default();
        for line in [
            r#"{"status":"pulling manifest"}"#,
            r#"{"status":"pulling a1","digest":"sha256:a1","total":1000,"completed":100}"#,
            r#"{"status":"pulling b2","digest":"sha256:b2","total":50,"completed":50}"#,
            r#"{"status":"pulling a1","digest":"sha256:a1","total":1000,"completed":600}"#,
            "not json",
        ] {
            pull.feed(line.as_bytes());
        }
        assert_eq!(pull.sums(), (650, 1050));
        assert!(!pull.success);
        pull.feed(br#"{"status":"success"}"#);
        assert!(pull.success);
        pull.feed(br#"{"error":"pull model manifest: file does not exist"}"#);
        assert_eq!(pull.error.as_deref(), Some("pull model manifest: file does not exist"));
    }

    #[test]
    fn only_a_model_name_is_sent() {
        for ok in ["llama3.2", "llama3.2:3b", "hf.co/bartowski/Llama-3.2-1B-Instruct-GGUF:Q4_K_M", "openai/gpt-oss-20b", "https://huggingface.co/lmstudio-community/gpt-oss-20b-GGUF"] {
            assert_eq!(safe_name(ok), Some(ok), "{ok}");
        }
        assert_eq!(safe_name("  qwen3:8b \n"), Some("qwen3:8b"));
        for bad in ["", "-rf", "llama 3", "a\"b", "x;y", &"a".repeat(MAX_NAME + 1)] {
            assert_eq!(safe_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn one_download_at_a_time_for_each_server() {
        let first = PullGuard::take("test-server").unwrap();
        assert!(PullGuard::take("test-server").is_none());
        assert!(PullGuard::take("test-other").is_some());
        drop(first);
        assert!(PullGuard::take("test-server").is_some());
    }
    #[test]
    fn unsloth_studio_says_what_is_loaded_and_how() {
        let models = json!({ "object": "list", "data": [
            { "id": "unsloth/gemma-4-26b-GGUF", "loaded": true, "status": { "value": "loaded" }, "context_length": 65536, "max_context_length": 262144 },
            { "id": "unsloth/Qwen3-8B-GGUF", "loaded": false, "status": { "value": "unloaded" } },
            { "id": "kokoro", "task": "text-to-speech", "loaded": true }
        ] });
        let status = json!({
            "active_model": "unsloth/gemma-4-26b-GGUF",
            "loaded": ["unsloth/gemma-4-26b-GGUF"],
            "is_vision": true,
            "supports_tools": true,
            "supports_reasoning": true,
            "reasoning_style": "enable_thinking",
            "context_length": 65536
        });
        let caps = parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&status));
        assert_eq!(caps, Caps { vision: Some(true), tools: Some(true), reasoning: vec!["off".into(), "on".into()], max_context: 262144, loaded_context: 65536, loaded: Some(true) });
        // A pinned quant is the same model.
        assert_eq!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF:Q4_K_M", &models, Some(&status)).loaded, Some(true));
        // The status is the loaded model's, not another's.
        let other = parse_unsloth_caps("unsloth/Qwen3-8B-GGUF", &models, Some(&status));
        assert_eq!(other, Caps { loaded: Some(false), ..Caps::default() });
        assert_eq!(parse_unsloth_caps("gone", &json!({}), None), Caps::default());
        // Efforts, as the template offers them.
        let effort = json!({ "active_model": "unsloth/gemma-4-26b-GGUF", "supports_reasoning": true, "reasoning_style": "enable_thinking_effort", "reasoning_effort_levels": ["low", "high", "max"] });
        assert_eq!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&effort)).reasoning, vec!["off", "low", "high", "max"]);
        // reasoning_effort with every level (Inkling 2 Mini): "none" is Off, first.
        let level = |levels: Value| json!({ "active_model": "unsloth/gemma-4-26b-GGUF", "supports_reasoning": true, "reasoning_style": "reasoning_effort", "reasoning_effort_levels": levels });
        let inkling = level(json!(["none", "minimal", "low", "medium", "high", "xhigh", "max"]));
        assert_eq!(
            parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&inkling)).reasoning,
            vec!["off", "minimal", "low", "medium", "high", "xhigh", "max"]
        );
        // "off" said as such, in any order: Lumo's order.
        let off = level(json!(["max", "low", "off"]));
        assert_eq!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&off)).reasoning, vec!["off", "low", "max"]);
        // Without "none" it always thinks: no Off.
        let thinks = level(json!(["low", "medium", "high", "xhigh"]));
        assert_eq!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&thinks)).reasoning, vec!["low", "medium", "high", "xhigh"]);
        // Nothing named: low, medium, high.
        let unnamed = level(json!([]));
        assert_eq!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&unnamed)).reasoning, vec!["low", "medium", "high"]);
        let always = json!({ "active_model": "unsloth/gemma-4-26b-GGUF", "supports_reasoning": true, "reasoning_always_on": true });
        assert!(parse_unsloth_caps("unsloth/gemma-4-26b-GGUF", &models, Some(&always)).reasoning.is_empty());
        assert_eq!(unsloth_loaded(&models), vec!["unsloth/gemma-4-26b-GGUF"]);
        assert_eq!(unsloth_load_body("unsloth/Qwen3-8B-GGUF:Q4_K_M", None), json!({ "model_path": "unsloth/Qwen3-8B-GGUF", "gguf_variant": "Q4_K_M", "max_seq_length": 0 }));
        assert_eq!(unsloth_load_body("unsloth/Qwen3-8B-GGUF", None), json!({ "model_path": "unsloth/Qwen3-8B-GGUF", "max_seq_length": 0 }));
        let with_quant = json!({ "object": "list", "data": [{ "id": "unsloth/Qwen3-8B-GGUF", "quant": "UD-Q4_K_XL" }] });
        assert_eq!(unsloth_load_body("unsloth/Qwen3-8B-GGUF", Some(&with_quant)), json!({ "model_path": "unsloth/Qwen3-8B-GGUF", "gguf_variant": "UD-Q4_K_XL", "max_seq_length": 0 }));
        assert_eq!(unsloth_progress(&json!({ "phase": "mmap", "fraction": 0.42 })), Some(42));
        // llama-server that didn't start: Studio's words, the cause, the log; not its 25 lines of tensors.
        let failed = "Unsloth Studio: Failed to load model: llama-server failed to start. Check that the GGUF file is valid and you have enough memory.\n\nllama-server output:\nsize =   182.25 MiB\n0.04.404.273 I load_tensors:        CUDA0 model buffer size =  5093.61 MiB\n0.06.750.300 E llama_init_from_model: quantized V cache requires flash_attn to be enabled\n0.06.750.305 E cmn  common_init_: failed to create context with model 'x.gguf'\n\nFull log: C:\\logs\\llama-1-try0.log";
        assert_eq!(
            llama_cause(failed),
            "Unsloth Studio: Failed to load model: llama-server failed to start. Check that the GGUF file is valid and you have enough memory.\nquantized V cache requires flash_attn to be enabled\nFull log: C:\\logs\\llama-1-try0.log"
        );
        assert_eq!(llama_cause("No model loaded"), "No model loaded");
        assert_eq!(unsloth_progress(&json!({ "phase": null, "bytes_loaded": 0 })), None);
    }

}
