//! The page of the other devices, with nothing of Windows: the real server and
//! the built page (`npx vite build` first), over an island made up here. For
//! looking at the page and for tests of it; the app never runs this.
//!
//! `cargo run -p lumo-remote --example page -- [port] [language]` prints the
//! address and the number to type, a new one each time the last is used.

use lumo_remote::devices::Devices;
use lumo_remote::server::{Asked, Frame, Given, Made, Shown, Watched};
use lumo_remote::{Refusal, Rights, Server};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::collections::HashMap;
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

/// The files the chats hold, by the name the page asks for them: (that name, the file's, what is in it).
const FILES: [(&str, &str, &str); 7] = [
    ("sheet", "electricity-2026.csv", "Months,Cost,Usage (kWh),Note\nJan-Feb,€142,512,\nMar-Apr,€118,431,\nMay-Jun,€96,350,\nJul-Aug,€171,640,\"Air conditioning, mostly at night\"\nSep-Oct,€109,398,\n"),
    ("summary", "summary.md", "# Electricity in 2026\n\nFive bills, **€636** in all.\n\n| Months | Cost |\n|---|---|\n| January and February | €142 |\n| July and August | €171 |\n\n## What to do\n\n- [x] Read the bills\n- [ ] Ask for a cheaper plan\n\n> The summer bill is a third above the average.\n"),
    ("chart", "chart.png", ""),
    ("report", "report.pdf", "%PDF-1.4 not a real one"),
    ("script", "read_bills.py", "import csv\nfrom pathlib import Path\n\n\ndef total(sheet: Path) -> float:\n    \"\"\"The sum of the Cost column.\"\"\"\n    with sheet.open(encoding=\"utf-8\") as rows:\n        return sum(float(r[\"Cost\"].lstrip(\"€\")) for r in csv.DictReader(rows))\n\n\nprint(total(Path(\"electricity-2026.csv\")))\n"),
    ("photo", "meter.png", ""),
    ("bills", "bills.xlsx", "PK not a real one"),
];

/// What is in one of `FILES`; a picture is one of the repository's.
fn inside(file: &(&str, &str, &str)) -> Vec<u8> {
    if file.1.ends_with(".png") {
        return picture();
    }
    file.2.as_bytes().to_vec()
}

fn picture() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../screenshots/chat.png")).unwrap_or_default()
}

fn made(id: &str, kind: &str) -> Value {
    let file = FILES.iter().find(|f| f.0 == id).expect("one of FILES");
    json!({ "id": id, "name": file.1, "kind": kind, "size": inside(file).len() })
}

/// What went with a question, small and whole.
fn sent(id: &str) -> Value {
    let file = made(id, "created");
    let thumb = file["name"].as_str().is_some_and(|n| n.ends_with(".png")).then(|| format!("data:image/png;base64,{}", base64(&picture())));
    json!({ "id": id, "name": file["name"], "size": file["size"], "thumb": thumb })
}

fn base64(bytes: &[u8]) -> String {
    let url = lumo_remote::b64::encode(bytes).replace('-', "+").replace('_', "/");
    let pad = (4 - url.len() % 4) % 4;
    url + &"=".repeat(pad)
}

/// What the AI of a chat follows to answer, `done` of its steps behind it.
fn plan(done: usize) -> Value {
    ["Find the sheet in Documents", "Add up the five bills", "Compare the months", "Draw the chart", "Say what to change"].iter().enumerate()
        .map(|(i, text)| json!({ "text": text, "status": if i < done { "done" } else if i == done { "active" } else { "pending" } })).collect()
}

/// The members of the made-up project, and what each one's chat holds.
fn members() -> Value {
    json!([
        { "chat": "orch-site-m-coordinator", "name": "Coordinator", "color": "#d97757", "line": "2 of 4", "state": "waiting" },
        { "chat": "orch-site-m-t1", "name": "Home page", "color": "#d97757", "line": "Edits · index.html", "state": "working" },
        { "chat": "orch-site-m-t2", "name": "Contact form", "color": "#2dd4bf", "line": "Done", "state": "done" },
        { "chat": "orch-site-m-t3", "name": "Photos", "color": "#a78bfa", "line": "Queued", "state": "idle" }])
}

fn project(member: &str) -> Value {
    let step = |text: &str, status: &str| json!({ "text": text, "status": status });
    let plan = match member {
        "coordinator" => json!([step("Choose the look", "done"), step("Contact form", "done"), step("Home page", "active"), step("Photos of the projects", "pending")]),
        "t1" => json!([step("Header and menu", "done"), step("The last project, full width", "active"), step("Footer", "pending")]),
        _ => json!([]),
    };
    json!({ "members": members(), "plan": plan, "locked": "" })
}

fn project_chat(member: &str, turns: Value) -> Value {
    let live = (member == "t1").then(|| json!({ "text": "The header is done. Now the photo of the last project", "label": "", "stopping": false }));
    json!({ "id": format!("orch-site-m-{member}"), "title": "Portfolio site", "model": model(if member == "t3" { 2 } else { 0 }), "live": live, "queued": [], "turns": turns, "project": project(member) })
}

/// The agents' sessions, opened.
fn agents() -> Value {
    let mut all = sessions();
    // Each step came a minute before the next, the last when its session was last heard.
    for agent in all.as_object_mut().unwrap().values_mut() {
        let heard = agent["at"].as_u64().unwrap_or_else(lumo_remote::now_ms);
        let steps = agent["steps"].as_array_mut().unwrap();
        let count = steps.len();
        for (i, step) in steps.iter_mut().enumerate() {
            step["at"] = json!(heard - (count - i) as u64 * 60_000);
        }
    }
    all["w1"]["before"] = json!(0);
    all["e1"]["before"] = json!(12);
    all["e2"]["before"] = json!(0);
    all
}

fn sessions() -> Value {
    let changes = json!([{ "name": "routes.ts", "added": 84, "removed": 12 }, { "name": "users.test.ts", "added": 41, "removed": 0, "created": true }]);
    json!({
        "w1": { "id": "w1", "name": "api-server", "aside": "Claude Code", "color": "#d97757", "line": "Edits · routes.ts", "count": "2/4", "folder": "C:\\dev\\api-server", "state": "working",
            "plan": [{ "text": "Move the routes into their own file", "status": "done" }, { "text": "Write a test for each one", "status": "done" }, { "text": "Split the user routes", "status": "active" }, { "text": "Update the README", "status": "pending" }],
            "steps": [
                { "text": "I start from the routes: they are all in one file.", "more": "I start from the routes: they are all in one file.\n\nI move them out one group at a time, with the tests run after each, so nothing breaks on the way." },
                { "text": "Read server.ts" }, { "text": "Search · app.get(" }, { "text": "routes.ts +61 −0" },
                { "text": "Run · npm test", "code": "npm test -- --run routes\n\n ✓ routes.test.ts (14 tests)\n Tests  14 passed" },
                { "text": "users.test.ts +41 −0" }, { "text": "Edits · routes.ts" }],
            "changes": changes, "says": "" },
        "e1": { "id": "e1", "name": "Portfolio photos", "aside": "Codex", "color": "#2dd4bf", "line": "The photos are lighter: 48 MB down to 6 MB.", "count": "", "at": lumo_remote::now_ms() - 7 * 60_000, "folder": "C:\\dev\\site", "state": "done",
            "plan": [], "steps": [{ "text": "Read photos" }, { "text": "Run · magick mogrify", "code": "magick mogrify -format webp -quality 82 photos/*.jpg" }, { "text": "gallery.ts +18 −9" }],
            "changes": [{ "name": "gallery.ts", "added": 18, "removed": 9 }],
            "says": "The photos are lighter: **48 MB down to 6 MB**.\n\n- 32 photos are now WebP, with the same size on the page\n- `gallery.ts` loads each one only when it comes into view\n\nThe originals are still in `photos/original`." },
        "e2": { "id": "e2", "name": "backup.ps1", "aside": "Gemini CLI", "color": "#4285f4", "line": "The limit of requests was reached.", "count": "", "at": lumo_remote::now_ms() - 52 * 60_000, "failed": true, "folder": "C:\\dev\\tools", "state": "failed",
            "plan": [], "steps": [{ "text": "Read backup.ps1" }], "changes": [], "says": "The limit of requests was reached." }
    })
}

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
const TICK_MS: u64 = 50;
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

/// An agent's row of the home.
fn row_of(id: &str) -> Value {
    let mut row = agents()[id].take();
    for name in ["folder", "state", "plan", "steps", "changes", "says"] {
        row.as_object_mut().unwrap().remove(name);
    }
    row
}

struct Island {
    lang: String,
    rights: Rights,
    state: Mutex<Value>,
    /// The files that came, by name: what is in them is not kept.
    files: Mutex<Vec<(String, Vec<u8>)>>,
    server: OnceLock<std::sync::Weak<Server<Island>>>,
    /// Up to where each page was sent the made-up screen.
    views: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<u64>>>>>,
}

impl Island {
    fn new(lang: String) -> Self {
        let now = lumo_remote::now_ms();
        let hour = 3_600_000;
        let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
        let mut state = json!({
            "requests": [
                { "id": "run", "agent": "w2", "name": "lumo", "aside": "Claude Code", "color": "#f5f6f8", "chat": "", "title": "Can I run this?", "folder": "C:\\dev\\lumo",
                  "changes": [{ "name": "general.ts", "added": 12, "removed": 3 }, { "name": "store.ts", "added": 4, "removed": 1, "created": true }],
                  "tool": "Bash", "command": "npm test", "tail": "", "about": "Run the whole test suite", "warning": "", "edit": null, "plan": [], "questions": [],
                  "allow": true, "always": "Allow for this session", "edits": false, "onlyHere": false },
                { "id": "pick", "agent": "", "name": "Portfolio site", "aside": "Codex", "color": "#2dd4bf", "chat": "", "title": "Which look for the home page?", "folder": "C:\\dev\\site",
                  "changes": [], "tool": "", "command": "", "tail": "", "about": "", "warning": "", "edit": null, "plan": [],
                  "questions": [{ "question": "Which look for the home page?", "options": [{ "label": "One big photo", "description": "The last project, full width." }, { "label": "A grid", "description": "Six projects at once." }] },
                                { "question": "Which pages go in the menu?", "multiSelect": true, "options": [{ "label": "Projects" }, { "label": "About" }, { "label": "Contact" }] }],
                  "allow": false, "always": "", "edits": false, "onlyHere": false },
                { "id": "plan", "agent": "", "name": "api-server", "aside": "Claude Code", "color": "#f5f6f8", "chat": "", "title": "Can I start this plan?", "folder": "C:\\dev\\api-server", "changes": [],
                  "tool": "", "command": "", "tail": "", "about": "", "warning": "", "edit": null, "plan": ["Move the routes into their own file", "Write a test for each one", "Update the README"], "questions": [],
                  "allow": true, "always": "", "edits": true, "onlyHere": false },
                { "id": "mail", "agent": "", "name": "A present for Marta", "aside": "Lumo", "color": "#f4505e", "chat": "c4", "title": "Can I send this email?", "folder": "", "changes": [],
                  "tool": "", "command": "Saturday's dinner", "tail": "", "about": "", "warning": "", "edit": null, "plan": [], "questions": [],
                  "email": { "from": "ada@example.com", "to": ["marta@example.com", "luca@example.com"], "cc": ["nina@example.com"], "subject": "Saturday's dinner",
                             "body": "Hi both,\n\nthe table is booked for Saturday at 20:30, at the place by the river. Here is the menu, so you can tell me what to order ahead.\n\nSee you there,\nAda",
                             "files": [{ "name": "menu.pdf", "size": "182 KB" }] },
                  "allow": true, "always": "", "edits": false, "onlyHere": false }],
            "working": [row_of("w1")],
            "ended": [row_of("e1"), row_of("e2")],
            "projects": [
                { "id": "orch-site-m-coordinator", "title": "Portfolio site", "color": "#f5a524", "line": "Waiting for you", "count": "2/4", "dot": "waiting" },
                { "id": "orch-thesis-m-coordinator", "title": "Thesis on plasma", "color": "#a78bfa", "line": "Finished", "count": "6/6", "dot": null }],
            "chats": [
                { "id": "c1", "title": "Electricity bills", "at": now - 60_000, "color": "#d97757", "line": "Claude Opus 5.6", "dot": null },
                { "id": "c2", "title": "Lisbon in four days", "at": now - 3 * hour, "color": "#d97757", "line": "New answer", "dot": "unread" },
                { "id": "c3", "title": "Calculus review", "at": now - 26 * hour, "color": "#a78bfa", "line": "Qwen4 35B A3B", "dot": null },
                { "id": "c5", "title": "Electrostatics review", "at": now - 30 * hour, "color": "#d97757", "line": "Claude Opus 5.6", "dot": null },
                { "id": "c4", "title": "A present for Marta", "at": now - 80 * hour, "color": "#4285f4", "line": "Gemini", "dot": null }],
            "model": model(0),
            "usage": [
                { "id": "claude", "name": "Claude", "limits": [{ "weekly": false, "usedPct": 42, "resetsAt": now + 2 * hour + 1_860_000 }, { "weekly": true, "usedPct": 78, "resetsAt": now + 74 * hour }], "refresh": {} },
                { "id": "codex", "name": "Codex", "limits": [{ "weekly": false, "usedPct": 12, "resetsAt": now + 4 * hour }, { "weekly": true, "usedPct": 31, "resetsAt": now + 120 * hour }] },
                { "id": "antigravity", "name": "Antigravity", "limits": [
                    { "group": "Gemini", "weekly": false, "usedPct": 8, "resetsAt": now + 3 * hour }, { "group": "Gemini", "weekly": true, "usedPct": 20, "resetsAt": now + 90 * hour },
                    { "group": "Claude and GPT", "weekly": true, "usedPct": 55, "resetsAt": now + 90 * hour }] }],
            "open": {
                "c1": { "id": "c1", "title": "Electricity bills", "model": model(0), "live": null, "queued": [], "plan": plan(5), "turns": [
                    { "role": "user", "text": "How much did we spend on electricity this year? The sheet is in Documents", "files": [sent("bills")], "id": "0" },
                    { "role": "assistant", "text": ANSWER, "made": [made("chart", "created"), made("sheet", "created"), made("summary", "created"), made("script", "edited"), made("report", "created"), { "id": "gone", "name": "draft.txt", "kind": "created", "size": null }] },
                    { "role": "user", "text": "And how much does the meter say now?", "files": [sent("photo")], "id": "2" },
                    { "role": "assistant", "text": "It reads **18,204 kWh**, 398 more than at the last bill.", "id": "2" }] },
                "c2": { "id": "c2", "title": "Lisbon in four days", "model": model(0), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "Plan four days in Lisbon", "id": "0" },
                    { "role": "assistant", "id": "0", "text": "## Day 1\nAlfama on foot, then the **Miradouro da Graça** at sunset.\n\n![Belém Tower](https://upload.wikimedia.org/belem.png)\n\n![A tram](https://example.com/tram.jpg)\n\n## Day 2\n- Belém and its tower\n- Pastéis, still warm\n\n> Book the tower early.\n\n`tram 28` crosses all of it.", "warning": "One search didn't answer." }] },
                "c3": { "id": "c3", "title": "Calculus review", "model": model(2), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "What is the integral of a Gaussian?" },
                    { "role": "assistant", "text": "It has no elementary primitive, but over the whole line:\n\n$$\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}$$\n\n```python\nimport math\nprint(math.sqrt(math.pi))\n```", "stopped": true },
                    { "role": "user", "text": "And in two dimensions?", "id": "2" },
                    { "role": "assistant", "text": "The model is not running.", "failed": true, "id": "2" }] },
                "c5": { "id": "c5", "title": "Electrostatics review", "model": model(0), "live": null, "queued": [], "turns": [
                    { "role": "user", "text": "Go over capacitors with me" }, { "role": "assistant", "text": CARDS },
                    { "role": "user", "text": "Once more" }, { "role": "assistant", "text": CARDS }] },
                "c4": { "id": "c4", "title": "A present for Marta", "model": model(0), "live": null, "queued": [], "turns": [] },
                "orch-site-m-coordinator": project_chat("coordinator", json!([
                    { "role": "user", "text": "A site for my photos, with a page to write to me" },
                    { "role": "assistant", "text": "I split it in three: the home page, the contact form and the photos." },
                    { "role": "note", "text": "Contact form started", "to": "orch-site-m-t2" },
                    { "role": "note", "text": "Home page started", "to": "orch-site-m-t1" },
                    { "role": "relay", "text": "", "who": "From Contact form", "to": "orch-site-m-t2" },
                    { "role": "assistant", "text": "The contact form is ready and tested.", "made": [made("summary", "created")] },
                    { "role": "card", "id": "k1", "who": "Coordinator asks", "text": "Which photo opens the home page?", "card": { "options": [
                        { "label": "The bridge at dawn", "about": "Wide, with room for your name.", "best": true }, { "label": "The market", "about": "More colour, but busy.", "best": false }] } }])),
                "orch-site-m-t1": project_chat("t1", json!([
                    { "role": "relay", "who": "From the coordinator", "text": "Build the home page: a header with the name and three links, the last project as one photo across the whole width, then a grid with the others.\n\n- Plain HTML and CSS, no framework\n- The photos come from another thread: leave room for them, 3:2\n- Dark ground, the name in white\n- Under 100 KB without the photos\n\nWhen it is done, tell me what is missing and share the file." }])),
                "orch-site-m-t2": project_chat("t2", json!([
                    { "role": "relay", "who": "From the coordinator", "text": "Build the contact form." },
                    { "role": "assistant", "text": "Done: the form checks the address before sending.", "made": [made("script", "created")] },
                    { "role": "relay", "who": "To the coordinator", "text": "The contact form is ready and tested." }])),
                "orch-site-m-t3": project_chat("t3", json!([]))
            }
        });
        let modes = json!({ "chatPermissionMode": "default", "chatPermissionModeAgy": "" });
        state["permissions"] = modes.clone();
        for (id, chat) in state["open"].as_object_mut().unwrap() {
            if !id.starts_with("orch-") {
                chat["permissions"] = modes.clone();
            }
        }
        // A request of a chat's own, at its end.
        if on("LUMO_ASKS") {
            let mut one = state["requests"][0].clone();
            for (name, value) in [("id", json!("own")), ("agent", json!("")), ("name", json!("Electricity bills")), ("chat", json!("c1")), ("folder", json!("")), ("changes", json!([])),
                ("command", json!("python bills.py --year 2026 --out summary.md")), ("about", json!("Add up the year's bills and write the summary"))] {
                one[name] = value;
            }
            state["requests"].as_array_mut().unwrap().insert(0, one);
        }
        // Each message came a while after the one before.
        for chat in state["open"].as_object_mut().unwrap().values_mut() {
            for (i, turn) in chat["turns"].as_array_mut().unwrap().iter_mut().rev().enumerate() {
                turn["at"] = json!(now - (3 + 41 * i as u64) * 60_000);
            }
        }
        Self { lang, rights: Rights { answer: !on("LUMO_NO_ANSWERS"), confirm: on("LUMO_CONFIRM"), alone: on("LUMO_ALONE") }, state: Mutex::new(state), files: Mutex::default(), views: Mutex::default(), server: OnceLock::new() }
    }

    fn home(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({ "requests": s["requests"], "working": s["working"], "ended": s["ended"], "projects": s["projects"], "chats": s["chats"], "model": s["model"], "permissions": s["permissions"], "usage": s["usage"] })
    }

    fn agent(&self, id: &str) -> Value {
        let mut agent = agents()[id].take();
        let s = self.state.lock().unwrap();
        if let Some(row) = ["working", "ended"].iter().flat_map(|list| s[list].as_array().unwrap()).find(|r| r["id"] == id && agent.is_object()) {
            agent["muted"] = row["muted"].clone();
        }
        agent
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
            while self.chat(&id)["computer"]["held"] == true && !self.chat(&id)["live"].is_null() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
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
        // LUMO_BEAT: the pieces go only this often, in ms, as from a PC slow to say them; past the answer's end, it comes whole.
        let beat = Duration::from_millis(std::env::var("LUMO_BEAT").ok().and_then(|ms| ms.parse().ok()).unwrap_or(0));
        let mut said = std::time::Instant::now();
        let mut at = 0;
        let mut text = String::new();
        let words = ANSWER.split_inclusive(' ').count();
        for (i, piece) in ANSWER.split_inclusive(' ').enumerate() {
            if self.chat(&id)["live"].is_null() {
                break;
            }
            text.push_str(piece);
            // A step of its plan behind, now and then.
            if i % (words / 5 + 1) == 0 {
                let done = i / (words / 5 + 1);
                self.change(&id, |c| c["plan"] = plan(done));
            }
            tokio::time::sleep(Duration::from_millis(45)).await;
            if said.elapsed() < beat {
                continue;
            }
            said = std::time::Instant::now();
            let whole = self.chat(&id)["live"]["text"].as_str().map(str::len).unwrap_or_default();
            self.state.lock().unwrap()["open"][&id]["live"] = json!({ "text": text, "label": "", "stopping": false });
            self.tell("live", &json!({ "chat": id, "at": at, "add": &text[whole..], "label": "", "stopping": false }), Some(&id));
            at = text.encode_utf16().count();
        }
        self.change(&id, |c| {
            let stopped = c["live"].is_null();
            c["live"] = Value::Null;
            c["plan"] = plan(5);
            c["turns"].as_array_mut().unwrap().push(json!({ "role": "assistant", "text": text, "stopped": stopped, "at": lumo_remote::now_ms() }));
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
                "snapshot" => Ok(match id.strip_prefix("agent:") {
                    Some(agent) => json!({ "home": self.home(), "chat": null, "agent": self.agent(agent) }),
                    None => json!({ "home": self.home(), "chat": if id.is_empty() { Value::Null } else { self.chat(&id) } }),
                }),
                "search" => {
                    let text = body["text"].as_str().unwrap_or_default().to_lowercase();
                    let s = self.state.lock().unwrap();
                    let hits: Vec<Value> = s["chats"].as_array().unwrap().iter().filter_map(|row| {
                        let turns = s["open"][row["id"].as_str()?]["turns"].as_array()?;
                        let words = std::iter::once(&row["title"]).chain(turns.iter().map(|t| &t["text"])).filter_map(Value::as_str);
                        let line = words.flat_map(str::lines).find(|l| l.to_lowercase().contains(&text))?;
                        let from = line[..line.to_lowercase().find(&text)?].encode_utf16().count();
                        Some(json!({ "id": row["id"], "line": line, "match": [from, from + text.encode_utf16().count()] }))
                    }).collect();
                    Ok(json!({ "hits": hits }))
                }
                "again" => {
                    let turn: usize = body["turn"].as_str().and_then(|t| t.parse().ok()).ok_or(Refusal::Said("This chat went on meanwhile. Look at it again.".into()))?;
                    println!("again {id} {turn} {}", body["text"]);
                    self.change(&id, |c| {
                        let turns = c["turns"].as_array_mut().unwrap();
                        turns.truncate(turn + 1);
                        if body["text"].is_string() {
                            turns[turn]["text"] = body["text"].clone();
                        }
                        for turn in turns.iter_mut() {
                            turn.as_object_mut().unwrap().remove("id");
                        }
                        c["live"] = json!({ "text": "", "label": "Thinking…", "stopping": false });
                    });
                    if let Some(server) = self.server.get().and_then(|s| s.upgrade()) {
                        tokio::spawn(async move { server.app.write(id).await });
                    }
                    Ok(json!({}))
                }
                "choose" => {
                    println!("chose {id} {} {}", body["turn"], body["choice"]);
                    self.change(&id, |c| {
                        for turn in c["turns"].as_array_mut().unwrap().iter_mut().filter(|t| t["id"] == body["turn"]) {
                            turn["card"]["chose"] = body["choice"].clone();
                        }
                    });
                    for row in self.state.lock().unwrap()["projects"].as_array_mut().unwrap().iter_mut().filter(|p| p["id"] == id.as_str()) {
                        row["dot"] = json!("working");
                        row["color"] = json!("#3b9eff");
                        row["line"] = json!("Home page");
                    }
                    self.tell("home", &self.home(), None);
                    Ok(json!({}))
                }
                "send" => {
                    let id = if id.is_empty() { format!("n{}", lumo_remote::now_ms()) } else { id };
                    let text = body["text"].as_str().unwrap_or_default().to_string();
                    let names = self.files.lock().unwrap().clone();
                    let files: Vec<Value> = body["files"].as_array().into_iter().flatten()
                        .filter_map(|f| names.get(f.as_str()?.parse::<usize>().ok()?)).map(|(name, _)| json!({ "name": name })).collect();
                    if self.chat(&id).is_null() {
                        let title: String = text.chars().take(40).collect();
                        let mut s = self.state.lock().unwrap();
                        s["open"][&id] = json!({ "id": id, "title": title, "model": model(0), "live": null, "queued": [], "turns": [],
                            "permissions": { "chatPermissionMode": body["mode"].as_str().unwrap_or("default"), "chatPermissionModeAgy": "" } });
                        s["chats"].as_array_mut().unwrap().insert(0, json!({ "id": id, "title": title, "at": lumo_remote::now_ms(), "color": "#d97757", "line": "", "dot": null }));
                    }
                    if self.chat(&id)["computer"].is_object() {
                        self.change(&id, |c| c["queued"].as_array_mut().unwrap().push(json!({ "text": text, "files": files, "next": true })));
                        return Ok(json!({ "chat": id }));
                    }
                    let works = text.to_lowercase().contains("computer");
                    self.change(&id, |c| {
                        c["turns"].as_array_mut().unwrap().push(json!({ "role": "user", "text": text, "files": files, "at": lumo_remote::now_ms() }));
                        c["live"] = json!({ "text": "", "label": "Thinking…", "stopping": false });
                    });
                    if let Some(server) = self.server.get().and_then(|s| s.upgrade()) {
                        let to = id.clone();
                        tokio::spawn(async move { if works { server.app.work(to).await } else { server.app.write(to).await } });
                    }
                    Ok(json!({ "chat": id }))
                }
                "discard" => Ok(json!({})),
                "project" => Ok(json!({ "coordinator": model(0), "thread": model(1), "led": false, "github": true })),
                "repos" => Ok(json!({ "repos": [
                    { "name": "ada/portfolio" }, { "name": "ada/thesis", "private": true }, { "name": "ada/bills-sheet", "private": true }, { "name": "ada/lab-notes" }] })),
                "create" => {
                    println!("create {body}");
                    let chat = format!("orch-p{}-m-coordinator", lumo_remote::now_ms());
                    let color = body["coordinator"]["color"].as_str().unwrap_or("#d97757");
                    {
                        let mut s = self.state.lock().unwrap();
                        let row = json!({ "id": chat, "title": body["title"], "color": "#f2d38e", "line": "Ready", "count": "", "dot": null });
                        s["projects"].as_array_mut().unwrap().insert(0, row);
                        s["open"][&chat] = json!({ "id": chat, "title": body["title"], "model": model(0), "live": null, "queued": [], "turns": [], "project": {
                            "members": [{ "chat": chat, "name": "Coordinator", "color": color, "line": "Ready", "state": "idle" }], "plan": [], "locked": "" } });
                    }
                    self.tell("home", &self.home(), None);
                    Ok(json!({ "chat": chat }))
                }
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
                    // Nothing in it is asked again from there.
                    for said in whole["turns"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
                        said.remove("id");
                    }
                    Ok(whole)
                }
                "merge" => {
                    println!("merge {body}");
                    let mut s = self.state.lock().unwrap();
                    let came = self.files.lock().unwrap();
                    let made = |t: &Value| -> Vec<Value> {
                        t["made"].as_array().into_iter().flatten().filter_map(|f| {
                            let (name, bytes) = came.get(f["file"].as_str()?.parse::<usize>().ok()?)?;
                            Some(json!({ "id": format!("came{}", f["file"].as_str()?), "name": name, "kind": f["kind"], "size": bytes.len() }))
                        }).collect()
                    };
                    let turns: Vec<Value> = body["turns"].as_array().into_iter().flatten().map(|t| json!({ "role": t["role"], "text": t["text"], "stopped": t["stopped"] == true, "made": made(t) })).collect();
                    drop(came);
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
                "pause" | "resume" => {
                    println!("{what} {id}");
                    self.change(&id, |c| {
                        c["computer"]["held"] = json!(what == "pause");
                        c["computer"]["still"] = json!((what == "pause").then(|| lumo_remote::now_ms() / TICK_MS));
                    });
                    Ok(json!({}))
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
                "keys" => {
                    println!("keys {}", body["text"]);
                    Ok(json!({}))
                }
                "mode" => {
                    println!("mode {} {}", body["mode"], body["chat"]);
                    if id.is_empty() {
                        return Ok(json!({ "chat": "begun" }));
                    }
                    self.change(&id, |c| c["permissions"]["chatPermissionMode"] = body["mode"].clone());
                    Ok(json!({ "chat": id }))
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
                // Each plan asked again: a few points more, and one that doesn't answer.
                "usage" => {
                    let set = |at: usize, refresh: Value| self.state.lock().unwrap()["usage"][at]["refresh"] = refresh;
                    for at in 0..3 {
                        set(at, json!({ "busy": true }));
                    }
                    self.tell("home", &self.home(), None);
                    if let Some(server) = self.server.get().and_then(|s| s.upgrade()) {
                        tokio::spawn(async move {
                            let me = &server.app;
                            for at in 0..3 {
                                tokio::time::sleep(Duration::from_millis(900)).await;
                                let mut s = me.state.lock().unwrap();
                                s["usage"][at]["refresh"] = if at == 1 { json!({ "problem": "Codex did not answer" }) } else { json!({}) };
                                if at == 0 {
                                    s["usage"][at]["limits"][0]["usedPct"] = json!(47);
                                }
                                drop(s);
                                me.tell("home", &me.home(), None);
                            }
                        });
                    }
                    Ok(json!({}))
                }
                "mute" => {
                    let id = body["of"].as_str().unwrap_or_default();
                    for list in ["chats", "projects", "working", "ended"] {
                        for row in self.state.lock().unwrap()[list].as_array_mut().unwrap().iter_mut().filter(|r| r["id"] == id) {
                            row["muted"] = body["on"].clone();
                        }
                    }
                    println!("mute {id} {}", body["on"]);
                    self.tell("agent", &self.agent(id), Some(&format!("agent:{id}")));
                    self.tell("home", &self.home(), None);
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
            files.push((name.clone(), bytes));
            Ok(json!({ "file": (files.len() - 1).to_string(), "name": name }))
        })
    }
    fn made<'a>(&'a self, _: String, file: String) -> Given<'a, Made> {
        Box::pin(async move {
            // One made on the device.
            if let Some(n) = file.strip_prefix("came").and_then(|n| n.parse::<usize>().ok()) {
                let (name, bytes) = self.files.lock().unwrap().get(n).cloned().ok_or_else(|| Refusal::Said("This file is no longer on the PC.".into()))?;
                let path = std::env::temp_dir().join(format!("lumo-page-{file}"));
                let open = std::fs::write(&path, &bytes).and_then(|()| std::fs::File::open(&path)).map_err(|_| Refusal::Late)?;
                return Ok(Made { name, size: bytes.len() as u64, file: open });
            }
            let found = FILES.iter().find(|f| f.0 == file).ok_or_else(|| Refusal::Said("This file is no longer on the PC.".into()))?;
            let bytes = inside(found);
            let path = std::env::temp_dir().join(format!("lumo-page-{}", found.1));
            let open = std::fs::write(&path, &bytes).and_then(|()| std::fs::File::open(&path)).map_err(|_| Refusal::Late)?;
            Ok(Made { name: found.1.into(), size: bytes.len() as u64, file: open })
        })
    }
    fn picture<'a>(&'a self, url: String, asked: bool) -> Given<'a, Vec<u8>> {
        Box::pin(async move {
            println!("picture {url} {asked}");
            Ok(picture())
        })
    }
    fn screen<'a>(&'a self, chat: String, view: String, after: u64) -> Shown<'a> {
        Box::pin(async move {
            let word = |word: &str| Frame { about: json!({ "state": word }), picture: Vec::new() };
            // One ask of a page after the other, each from where the last one arrived.
            let place = self.views.lock().unwrap().entry(view).or_default().clone();
            let mut sent = place.lock().await;
            let after = sent.unwrap_or(after);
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
                // Paused, everything stays where it was.
                let seen = now["computer"]["still"].as_u64().unwrap_or(n);
                // Its lines come up again and again, a little after the last one.
                let every = TICKS_PER_LINE * (LINES + 4);
                let (tick, lines) = (seen % every, seen % every / TICKS_PER_LINE);
                let whole = n > after + TICKS_PER_LINE || tick < TICKS_PER_LINE;
                let at = match lines.min(LINES) {
                    _ if whole => Some((0, 0, SCREEN.0, SCREEN.1)),
                    0 => None,
                    i => Some(line(i - 1)),
                };
                // The mouse goes round where the lines are.
                let round = seen as f64 / 18.0;
                let pointer = [(480.0 + 330.0 * round.cos()) as u64, (270.0 + 190.0 * (round * 1.7).sin()) as u64];
                *sent = Some(n);
                return Frame {
                    about: json!({ "n": n, "after": if whole { 0 } else { after }, "t": lumo_remote::now_ms(), "w": SCREEN.0, "h": SCREEN.1, "at": at, "pointer": pointer, "clicks": seen / 40 }),
                    picture: at.map_or_else(Vec::new, |at| desktop(tick, at)),
                };
            }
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
        json!({ "pc": "HOME-PC", "user": "Ada", "lang": self.lang, "version": env!("CARGO_PKG_VERSION"), "images": true })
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
