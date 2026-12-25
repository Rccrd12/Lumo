//! The page of the other devices, with nothing of Windows: the real server and
//! the built page (`npx vite build` first), over an island made up here. For
//! looking at the page and for tests of it; the app never runs this.
//!
//! `cargo run -p lumo-remote --example page -- [port] [language]` prints the
//! address and the number to type, a new one each time the last is used.

use lumo_remote::devices::Devices;
use lumo_remote::server::{Asked, Bytes, Frame, Shown, Watched};
use lumo_remote::{Refusal, Rights, Server};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::net::TcpListener;

const MODELS: [(&str, &str, &str, &str); 3] =
    [("anthropic", "claude-opus-5-6", "Claude Opus 5.6", "#d97757"), ("anthropic", "claude-sonnet-5-6", "Claude Sonnet 5.6", "#d97757"), ("mantissa", "qwen4-35b", "Qwen4 35B A3B", "#a78bfa")];

const ANSWER: &str = "So far **€636** over five bills. The highest is July and August, **€171**, a third above the average.\n\n\
```lumo-chart bar Electricity, €\nJan-Feb: 142\nMar-Apr: 118\nMay-Jun: 96\nJul-Aug: 171\nSep-Oct: 109\n```\n\n\
| Months | Cost |\n|---|---|\n| January and February | €142 |\n| March and April | €118 |\n\n\
1. The air conditioning explains most of it.\n2. A cheaper plan saves about **€60** a year.\n\nShall I compare it with last year?";

/// The cards an answer can hold, one after the other: long enough to scroll through.
const CARDS: &str = "The capacitance of two plates depends only on how they are made.\n\n\
```lumo-steps Two plates\n## Find the field between the plates\n$$E = \\frac{\\sigma}{2\\varepsilon_0} + \\frac{\\sigma}{2\\varepsilon_0} = \\frac{\\sigma}{\\varepsilon_0}$$\n## Then the voltage\n$$V = E\\,d = \\frac{q\\,d}{\\varepsilon_0 S}$$\n## And the capacitance\n$$C = \\frac{q}{V} = \\frac{\\varepsilon_0 S}{d}$$\n```\n\n\
- **$S$ larger:** the same charge is more spread out, so the field and the voltage are smaller.\n- **$d$ smaller:** the field is the same but over a shorter stretch, so $C$ is larger.\n\n\
```lumo-quiz Chapter 4\n? Where is the excess charge of a conductor in equilibrium?\n- Spread through the whole volume\n+ Only on the surface\n- Gathered in the centre\n> Inside $E = 0$, so by Gauss the charge within is zero.\n= Charge of a conductor\n\n? What happens to $C$ when $d$ doubles?\n- It doubles\n+ It halves\n> $C = \\varepsilon_0 S / d$.\n= $C$ and $d$\n```\n\n\
> [!TIP]\n> The charge cancels out: the capacitance does not depend on it.\n\n\
- [x] Gauss's law\n- [x] Conductors in equilibrium\n- [ ] Capacitors in series\n\n\
```lumo-timeline Electrostatics\n1785: Coulomb measures the force\n1813: Gauss's law\n1837: Faraday and dielectrics\n```";

/// The efforts of Claude's models here; Mantissa's are said model by model.
const LEVELS: [(&str, &str); 6] = [("", "Auto"), ("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra high"), ("max", "Max")];

fn levels() -> Value {
    LEVELS.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect()
}

fn model(at: usize) -> Value {
    with_effort(at, if MODELS[at].0 == "anthropic" { "high" } else { "" })
}

fn with_effort(at: usize, effort: &str) -> Value {
    let (provider, model, name, color) = MODELS[at];
    let words = LEVELS.iter().find(|l| l.0 == effort && !effort.is_empty()).map(|l| l.1);
    json!({ "provider": provider, "model": model, "name": name, "color": color, "effort": effort, "effortName": words })
}

/// What the one at work on the made-up screen (`desktop`) says it will do, `STEP` for each.
const STEPS: [&str; 5] = ["Open the bills folder", "Read the amounts of this year", "Write them in the sheet", "Add the total and the average", "Save the sheet in Documents"];
const STEP: Duration = Duration::from_secs(4);

/// The made-up screen, and how often it changes.
const SCREEN: (usize, usize) = (960, 540);
const TICK_MS: u64 = 66;
/// A line comes up in its window every this many ticks, up to `LINES`.
const TICKS_PER_LINE: u64 = 14;
const LINES: u64 = 22;

/// The line `i`: where it is in the screen, as (x, y, width, height).
fn line(i: u64) -> (usize, usize, usize, usize) {
    (300, 96 + i as usize * 16, 120 + (i as usize * 97) % 300, 8)
}

/// The made-up screen at a tick, the part `at` of it, as a picture a browser
/// draws without being told how it is packed (a BMP: there is no JPEG here).
fn desktop(tick: u64, at: (usize, usize, usize, usize)) -> Vec<u8> {
    let (left, top, w, h) = at;
    let lines = (tick / TICKS_PER_LINE).min(LINES);
    let color = |x: usize, y: usize| -> [u8; 3] {
        let within = |(l, t, w, h): (usize, usize, usize, usize)| x >= l && x < l + w && y >= t && y < t + h;
        match () {
            () if y >= 510 => [40, 32, 28],
            () if within((250, 40, 620, 26)) => [214, 206, 200],
            () if within((250, 66, 620, 410)) => match (0..lines).any(|i| within(line(i))) {
                true => [96, 84, 78],
                false => [252, 251, 250],
            },
            () if within((40, 40, 170, 300)) => [70, 58, 52],
            () => [(150 - y / 6) as u8, (70 + x / 16) as u8, (40 + y / 8) as u8],
        }
    };
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut bmp = Vec::with_capacity(size);
    bmp.extend(b"BM");
    for n in [size as u32, 0, 54, 40, w as u32, h as u32, 1 | (24 << 16), 0, 0, 0, 0, 0, 0] {
        bmp.extend(n.to_le_bytes());
    }
    // From the bottom up.
    for y in (top..top + h).rev() {
        for x in left..left + w {
            bmp.extend(color(x, y));
        }
        bmp.resize(bmp.len() + row - w * 3, 0);
    }
    bmp
}

/// Another text once the chat is another.
fn was(row: &Value, open: &Value) -> String {
    let chat = &open[row["id"].as_str().unwrap_or_default()];
    json!([row["at"], row["title"], chat["turns"].as_array().map(Vec::len), chat["model"]]).to_string()
}

struct Island {
    lang: String,
    rights: Rights,
    state: Mutex<Value>,
    /// The files that came, by name: what is in them is not kept.
    files: Mutex<Vec<String>>,
    server: OnceLock<std::sync::Weak<Server<Island>>>,
}

impl Island {
    fn new(lang: String) -> Self {
        let now = lumo_remote::now_ms();
        let hour = 3_600_000;
        let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
        let state = json!({
            "requests": [
                { "id": "run", "name": "lumo", "aside": "Claude Code", "color": "#f5f6f8", "chat": "", "title": "Can I run this?", "folder": "C:\\dev\\lumo",
                  "changes": [{ "name": "general.ts", "added": 12, "removed": 3 }, { "name": "store.ts", "added": 4, "removed": 1, "created": true }],
                  "tool": "Bash", "command": "npm test", "tail": "", "about": "Run the whole test suite", "warning": "", "edit": null, "plan": [], "questions": [],
                  "allow": true, "always": "Allow for this session", "edits": false, "onlyHere": false },
                { "id": "pick", "name": "Portfolio site", "aside": "Codex", "color": "#2dd4bf", "chat": "", "title": "Which look for the home page?", "folder": "C:\\dev\\site",
                  "changes": [], "tool": "", "command": "", "tail": "", "about": "", "warning": "", "edit": null, "plan": [],
                  "questions": [{ "question": "Which look for the home page?", "options": [{ "label": "One big photo", "description": "The last project, full width." }, { "label": "A grid", "description": "Six projects at once." }] },
                                { "question": "Which pages go in the menu?", "multiSelect": true, "options": [{ "label": "Projects" }, { "label": "About" }, { "label": "Contact" }] }],
                  "allow": false, "always": "", "edits": false, "onlyHere": false },
                { "id": "plan", "name": "api-server", "aside": "Claude Code", "color": "#f5f6f8", "chat": "", "title": "Can I start this plan?", "folder": "C:\\dev\\api-server", "changes": [],
                  "tool": "", "command": "", "tail": "", "about": "", "warning": "", "edit": null, "plan": ["Move the routes into their own file", "Write a test for each one", "Update the README"], "questions": [],
                  "allow": true, "always": "", "edits": true, "onlyHere": false },
                { "id": "mail", "name": "A present for Marta", "aside": "Lumo", "color": "#f4505e", "chat": "c4", "title": "Can I send this email?", "folder": "", "changes": [],
                  "tool": "", "command": "Saturday's dinner", "tail": "", "about": "", "warning": "", "edit": null, "plan": [], "questions": [],
                  "email": { "from": "ada@example.com", "to": ["marta@example.com", "luca@example.com"], "cc": ["nina@example.com"], "subject": "Saturday's dinner",
                             "body": "Hi both,\n\nthe table is booked for Saturday at 20:30, at the place by the river. Here is the menu, so you can tell me what to order ahead.\n\nSee you there,\nAda",
                             "files": [{ "name": "menu.pdf", "size": "182 KB" }] },
                  "allow": true, "always": "", "edits": false, "onlyHere": false }],
            "working": [{ "id": "w1", "name": "api-server", "aside": "Claude Code", "color": "#f5f6f8", "line": "Edits · routes.ts", "count": "4/5" }],
            "chats": [
                { "id": "c1", "title": "Electricity bills", "at": now - 60_000, "color": "#d97757", "line": "Claude Opus 5.6", "dot": null },
                { "id": "c2", "title": "Lisbon in four days", "at": now - 3 * hour, "color": "#d97757", "line": "New answer", "dot": "unread" },
                { "id": "c3", "title": "Calculus review", "at": now - 26 * hour, "color": "#a78bfa", "line": "Qwen4 35B A3B", "dot": null },
                { "id": "c5", "title": "Electrostatics review", "at": now - 30 * hour, "color": "#d97757", "line": "Claude Opus 5.6", "dot": null },
                { "id": "c4", "title": "A present for Marta", "at": now - 80 * hour, "color": "#4285f4", "line": "Gemini", "dot": null }],
            "model": model(0),
            "open": {
                "c1": { "id": "c1", "title": "Electricity bills", "model": model(0), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "How much did we spend on electricity this year? The sheet is in Documents", "files": [{ "name": "bills.csv" }] },
                    { "role": "assistant", "text": ANSWER }] },
                "c2": { "id": "c2", "title": "Lisbon in four days", "model": model(0), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "Plan four days in Lisbon" },
                    { "role": "assistant", "text": "## Day 1\nAlfama on foot, then the **Miradouro da Graça** at sunset.\n\n## Day 2\n- Belém and its tower\n- Pastéis, still warm\n\n> Book the tower early.\n\n`tram 28` crosses all of it.", "warning": "One search didn't answer." }] },
                "c3": { "id": "c3", "title": "Calculus review", "model": model(2), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "What is the integral of a Gaussian?" },
                    { "role": "assistant", "text": "It has no elementary primitive, but over the whole line:\n\n$$\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}$$\n\n```python\nimport math\nprint(math.sqrt(math.pi))\n```", "stopped": true },
                    { "role": "user", "text": "And in two dimensions?" },
                    { "role": "assistant", "text": "The model is not running.", "failed": true }] },
                "c5": { "id": "c5", "title": "Electrostatics review", "model": model(0), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "Go over capacitors with me" }, { "role": "assistant", "text": CARDS },
                    { "role": "user", "text": "Once more" }, { "role": "assistant", "text": CARDS }] },
                "c4": { "id": "c4", "title": "A present for Marta", "model": model(0), "live": null, "queued": [], "turns": [] }
            }
        });
        Self { lang, rights: Rights { answer: !on("LUMO_NO_ANSWERS"), confirm: on("LUMO_CONFIRM"), alone: on("LUMO_ALONE") }, state: Mutex::new(state), files: Mutex::default(), server: OnceLock::new() }
    }

    fn home(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({ "requests": s["requests"], "working": s["working"], "chats": s["chats"], "model": s["model"] })
    }

    fn chat(&self, id: &str) -> Value {
        self.state.lock().unwrap()["open"][id].clone()
    }

    fn tell(&self, name: &str, data: &Value, chat: Option<&str>) {
        if let Some(server) = self.server.get().and_then(|s| s.upgrade()) {
            server.publish(name, &data.to_string(), chat);
        }
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Value)) {
        change(&mut self.state.lock().unwrap()["open"][id]);
        self.tell("chat", &self.chat(id), Some(id));
    }

    fn row(&self, id: &str, color: &str, line: &str, dot: Value) {
        if let Some(row) = self.state.lock().unwrap()["chats"].as_array_mut().and_then(|c| c.iter_mut().find(|c| c["id"] == id)) {
            row["color"] = json!(color);
            row["line"] = json!(line);
            row["dot"] = dot;
            row["at"] = json!(lumo_remote::now_ms());
        }
        self.tell("home", &self.home(), None);
    }

    /// The computer used for a chat, step by step, until it ends or is stopped. What is written meanwhile
    /// is read at the next step; "pause" stops the mouse for as long as a step.
    async fn work(&self, id: String) {
        let steps = |now: usize| -> Value { STEPS.iter().enumerate().map(|(i, text)| json!({ "text": text, "status": if i < now { "done" } else if i == now { "active" } else { "pending" } })).collect() };
        self.row(&id, "#3b9eff", "Using the computer", json!("working"));
        for (at, step) in STEPS.iter().enumerate() {
            self.change(&id, |c| {
                let mut said = c["live"]["text"].as_str().unwrap_or_default().to_string();
                let read: Vec<Value> = std::mem::take(c["queued"].as_array_mut().unwrap());
                let pause = read.iter().any(|q| q["text"] == "pause");
                for q in read {
                    said += &format!("Got it, “{}”: I change it now.\n\n", q["text"].as_str().unwrap_or_default());
                    c["turns"].as_array_mut().unwrap().push(json!({ "role": "user", "text": q["text"] }));
                }
                said += &format!("{step}.\n\n");
                c["live"] = json!({ "text": said, "label": "Using the computer", "stopping": false });
                c["computer"] = json!({ "agent": "Claude Opus 5.6", "color": "#d97757", "paused": pause, "steps": steps(at), "says": "I copy the amounts from the bills into one sheet, then add them up." });
            });
            tokio::time::sleep(STEP).await;
            if self.chat(&id)["live"].is_null() {
                break;
            }
        }
        self.change(&id, |c| {
            let stopped = c["live"].is_null();
            c["live"] = Value::Null;
            c.as_object_mut().unwrap().remove("computer");
            c["turns"].as_array_mut().unwrap().push(json!({ "role": "assistant", "text": if stopped { "" } else { "The sheet is in Documents: **€636** in all, €127 a bill." }, "stopped": stopped }));
        });
        self.row(&id, "#d97757", "Claude Opus 5.6", Value::Null);
    }

    /// An answer written a few words at a time, until it ends or is stopped.
    async fn write(&self, id: String) {
        self.row(&id, "#3b9eff", "Answering", json!("working"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        let mut at = 0;
        let mut text = String::new();
        for piece in ANSWER.split_inclusive(' ') {
            if self.chat(&id)["live"].is_null() {
                break;
            }
            text.push_str(piece);
            let label = "Writing…";
            self.state.lock().unwrap()["open"][&id]["live"] = json!({ "text": text, "label": label, "stopping": false });
            self.tell("live", &json!({ "chat": id, "at": at, "add": piece, "label": label, "stopping": false }), Some(&id));
            at = text.encode_utf16().count();
            tokio::time::sleep(Duration::from_millis(45)).await;
        }
        self.change(&id, |c| {
            let stopped = c["live"].is_null();
            c["live"] = Value::Null;
            c["turns"].as_array_mut().unwrap().push(json!({ "role": "assistant", "text": text, "stopped": stopped }));
        });
        self.row(&id, "#d97757", "Claude Opus 5.6", Value::Null);
    }
}

impl lumo_remote::App for Island {
    fn asset(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist").join(path)).ok()
    }

    fn ask<'a>(&'a self, what: &'static str, body: Value) -> Asked<'a> {
        Box::pin(async move {
            let id = body["chat"].as_str().unwrap_or_default().to_string();
            match what {
                "snapshot" => Ok(json!({ "home": self.home(), "chat": if id.is_empty() { Value::Null } else { self.chat(&id) } })),
                "send" => {
                    let id = if id.is_empty() { format!("n{}", lumo_remote::now_ms()) } else { id };
                    let text = body["text"].as_str().unwrap_or_default().to_string();
                    let names = self.files.lock().unwrap().clone();
                    let files: Vec<Value> = body["files"].as_array().into_iter().flatten()
                        .filter_map(|f| names.get(f.as_str()?.parse::<usize>().ok()?)).map(|name| json!({ "name": name })).collect();
                    if self.chat(&id).is_null() {
                        let title: String = text.chars().take(40).collect();
                        let mut s = self.state.lock().unwrap();
                        s["open"][&id] = json!({ "id": id, "title": title, "model": model(0), "live": null, "queued": [], "turns": [] });
                        s["chats"].as_array_mut().unwrap().insert(0, json!({ "id": id, "title": title, "at": lumo_remote::now_ms(), "color": "#d97757", "line": "", "dot": null }));
                    }
                    if self.chat(&id)["computer"].is_object() {
                        self.change(&id, |c| c["queued"].as_array_mut().unwrap().push(json!({ "text": text, "files": files, "next": true })));
                        return Ok(json!({ "chat": id }));
                    }
                    let works = text.to_lowercase().contains("computer");
                    self.change(&id, |c| {
                        c["turns"].as_array_mut().unwrap().push(json!({ "role": "user", "text": text, "files": files }));
                        c["live"] = json!({ "text": "", "label": "Thinking…", "stopping": false });
                    });
                    if let Some(server) = self.server.get().and_then(|s| s.upgrade()) {
                        let to = id.clone();
                        tokio::spawn(async move { if works { server.app.work(to).await } else { server.app.write(to).await } });
                    }
                    Ok(json!({ "chat": id }))
                }
                "discard" => Ok(json!({})),
                "keep" if id.is_empty() => {
                    let s = self.state.lock().unwrap();
                    let chats: Vec<Value> = s["chats"].as_array().into_iter().flatten()
                        .map(|c| json!({ "id": c["id"], "was": if s["open"][c["id"].as_str().unwrap_or_default()]["live"].is_null() { was(c, &s["open"]) } else { String::new() } })).collect();
                    let list = |of: &str| MODELS.iter().filter(|m| m.0 == of).map(|m| json!({ "id": m.1, "name": m.2, "levels": levels() })).collect::<Vec<_>>();
                    Ok(json!({ "chats": chats, "providers": [
                        { "id": "anthropic", "name": "Claude", "color": "#d97757", "first": MODELS[0].1, "models": list("anthropic") },
                        { "id": "google", "name": "Gemini", "color": "#4285f4", "first": "gemini-4-argon", "models": [{ "id": "gemini-4-argon", "name": "Gemini 4 Argon" }] }] }))
                }
                "keep" => {
                    let s = self.state.lock().unwrap();
                    let mut whole = s["open"][&id].clone();
                    if whole.is_null() {
                        return Err(Refusal::Said("This chat is no longer there.".into()));
                    }
                    whole["at"] = s["chats"].as_array().into_iter().flatten().find(|c| c["id"] == id.as_str()).map(|c| c["at"].clone()).unwrap_or_default();
                    for (turn, said) in whole["turns"].as_array_mut().into_iter().flatten().enumerate() {
                        for (at, file) in said.get_mut("files").and_then(Value::as_array_mut).into_iter().flatten().enumerate() {
                            file["id"] = json!(format!("{turn}.{at}"));
                        }
                    }
                    Ok(whole)
                }
                "merge" => {
                    println!("merge {body}");
                    let mut s = self.state.lock().unwrap();
                    let turns: Vec<Value> = body["turns"].as_array().into_iter().flatten().map(|t| json!({ "role": t["role"], "text": t["text"], "stopped": t["stopped"] == true })).collect();
                    let there = s["open"][&id]["turns"].as_array().map(Vec::len);
                    let at = lumo_remote::now_ms();
                    // The same rules as the island's (src/core/chat-merge.ts), without their fine print.
                    let same = there.is_some() && there.map(|n| json!(n)) == body["from"].get("turns").cloned();
                    let to = if same || (there.is_none() && body["from"].is_null()) { id.clone() } else { body["as"].as_str().unwrap_or_default().to_string() };
                    if same {
                        s["open"][&id]["turns"].as_array_mut().unwrap().extend(turns);
                    } else {
                        let title = turns[0]["text"].clone();
                        s["open"][&to] = json!({ "id": to, "title": title, "model": model(0), "live": null, "queued": [], "turns": turns });
                        s["chats"].as_array_mut().unwrap().insert(0, json!({ "id": to, "title": title, "at": at, "color": "#d97757", "line": "Claude Opus 5.6", "dot": null }));
                    }
                    drop(s);
                    self.tell("home", &self.home(), None);
                    self.tell("chat", &self.chat(&to), Some(&to));
                    Ok(json!({ "chat": to }))
                }
                "stop" => {
                    self.state.lock().unwrap()["open"][&id]["live"] = Value::Null;
                    Ok(json!({}))
                }
                "models" => Ok(match body["provider"].as_str() {
                    Some(_) if body["model"].is_string() => json!({ "levels": [{ "id": "", "name": "Auto" }, { "id": "off", "name": "Off" }, { "id": "on", "name": "On" }] }),
                    Some(p) => json!({ "models": MODELS.iter().filter(|m| m.0 == p).map(|m| match p {
                        "anthropic" => json!({ "id": m.1, "name": m.2, "levels": levels() }),
                        _ => json!({ "id": m.1, "name": m.2 }),
                    }).collect::<Vec<_>>() }),
                    None => json!({ "providers": [{ "id": "anthropic", "name": "Claude", "color": "#d97757" }, { "id": "mantissa", "name": "Mantissa", "color": "#a78bfa" }] }),
                }),
                "model" => {
                    let at = MODELS.iter().position(|m| body["model"] == m.1).unwrap_or(0);
                    let effort = body["effort"].as_str().unwrap_or_default().to_string();
                    println!("model {} {effort}", MODELS[at].1);
                    self.change(&id, |c| c["model"] = with_effort(at, &effort));
                    Ok(json!({}))
                }
                "rename" | "delete" => {
                    let mut s = self.state.lock().unwrap();
                    let chats = s["chats"].as_array_mut().unwrap();
                    let Some(at) = chats.iter().position(|c| c["id"] == id.as_str()) else { return Err(Refusal::Said("This chat is no longer there.".into())) };
                    if what == "delete" {
                        chats.remove(at);
                        s["open"].as_object_mut().unwrap().remove(&id);
                    } else {
                        chats[at]["title"] = body["title"].clone();
                        s["open"][&id]["title"] = body["title"].clone();
                    }
                    drop(s);
                    println!("{what} {id} {}", body["title"]);
                    self.tell("home", &self.home(), None);
                    self.tell("chat", &self.chat(&id), Some(&id));
                    Ok(json!({}))
                }
                "decide" => {
                    let mut s = self.state.lock().unwrap();
                    let all = s["requests"].as_array_mut().unwrap();
                    let Some(at) = all.iter().position(|r| r["id"] == body["request"]) else { return Err(Refusal::Said("Already answered.".into())) };
                    all.remove(at);
                    drop(s);
                    println!("decided {}", json!({ "request": body["request"], "decision": body["decision"], "answers": body["answers"] }));
                    self.tell("home", &self.home(), None);
                    Ok(json!({}))
                }
                _ => Err(Refusal::Said("Not here.".into())),
            }
        })
    }

    fn file<'a>(&'a self, name: String, bytes: Vec<u8>) -> Asked<'a> {
        Box::pin(async move {
            println!("file {name} {}", bytes.len());
            let mut files = self.files.lock().unwrap();
            files.push(name.clone());
            Ok(json!({ "file": (files.len() - 1).to_string(), "name": name }))
        })
    }
    fn screen<'a>(&'a self, chat: String, after: u64) -> Shown<'a> {
        Box::pin(async move {
            let word = |word: &str| Frame { about: json!({ "state": word }), picture: Vec::new() };
            loop {
                let now = self.chat(&chat);
                if !now["computer"].is_object() {
                    return word("off");
                }
                if now["computer"]["paused"] == true {
                    return word("paused");
                }
                let n = lumo_remote::now_ms() / TICK_MS;
                if n <= after {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
                // Its lines come up again and again, a little after the last one.
                let every = TICKS_PER_LINE * (LINES + 4);
                let (tick, lines) = (n % every, n % every / TICKS_PER_LINE);
                let whole = n > after + TICKS_PER_LINE || tick < TICKS_PER_LINE;
                let at = match lines.min(LINES) {
                    _ if whole => Some((0, 0, SCREEN.0, SCREEN.1)),
                    0 => None,
                    i => Some(line(i - 1)),
                };
                // The mouse goes round where the lines are.
                let round = n as f64 / 18.0;
                let pointer = [(480.0 + 330.0 * round.cos()) as u64, (270.0 + 190.0 * (round * 1.7).sin()) as u64];
                return Frame {
                    about: json!({ "n": n, "w": SCREEN.0, "h": SCREEN.1, "at": at, "pointer": pointer, "clicks": n / 40 }),
                    picture: at.map_or_else(Vec::new, |at| desktop(tick, at)),
                };
            }
        })
    }
    fn kept<'a>(&'a self, chat: String, file: String) -> Bytes<'a> {
        Box::pin(async move {
            println!("kept {chat} {file}");
            Ok(b"Months;Cost\nJanuary;71\nFebruary;71\n".to_vec())
        })
    }
    /// The keys are nobody's: the AIs refuse them, or the test answers in their place.
    fn alone(&self) -> Value {
        json!({ "keys": { "anthropic": "sk-ant-example", "google": "example" }, "system": "You are Lumo.", "confirm": std::env::var("LUMO_ALONE_CONFIRM").is_ok_and(|v| v == "1") })
    }
    fn rights(&self) -> Rights {
        self.rights
    }
    fn about(&self) -> Value {
        json!({ "pc": "HOME-PC", "user": "Ada", "lang": self.lang, "version": env!("CARGO_PKG_VERSION") })
    }
    fn push_key(&self) -> Option<String> {
        None
    }
    fn watched(&self, _: Watched) {}
    fn devices_changed(&self) {}
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(4870);
    let lang = args.next().unwrap_or_else(|| "en".into());
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
        let listener = TcpListener::bind(("0.0.0.0", port)).await.expect("the port is taken");
        let server = Arc::new(Server::new(Island::new(lang), Devices::default()));
        let _ = server.app.server.set(Arc::downgrade(&server));
        tokio::spawn(server.clone().run(listener));
        println!("http://localhost:{port}");
        let mut last = String::new();
        loop {
            if let (Some((digits, _)), _) = server.number(false) {
                if digits != last {
                    println!("number {digits}");
                    last = digits;
                }
            } else {
                server.number(true);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
}
