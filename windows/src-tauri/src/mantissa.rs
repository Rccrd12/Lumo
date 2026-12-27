// Mantissa (github.com/Rccrd12/mantissa), the engine Lumo starts and stops
// itself, like Unsloth Studio (unsloth_studio.rs): one folder, two models.
//
// * Inkling 2 Mini runs on `mantissa-ik2`. Lumo writes its config from what
//   Settings → Chat → Local models says (the graphics card, the context,
//   vision, the drafter), in Lumo's own data folder: the model file and the
//   context, the rest picked by the engine itself when it starts (plug and
//   play, `IK2_AUTO`).
// * Qwen4-35B-A3B runs on `mantissa` from the config Mantissa's own setup
//   wrote in the folder (`mantissa-qwen4-35b.json`, whichever of unsloth's
//   quants it was set up with): Lumo starts that config as it is. Its
//   context changes from Settings without the setup: Mantissa reloads a
//   running Qwen4 in place (`set_qwen_context`), else Lumo writes it there.
//   Its Drafting (DFlash 2 by default, Auto, MTP or off) is changed in that
//   config by Mantissa's own code, as its Models page does (`set_drafting`).
//
// The folder is a clone of the repository set up with START-MANTISSA.bat, or
// its Windows release: Mantissa-Setup.exe's folder, which Lumo finds and
// follows by itself (`find`, `follow_install`). Lumo never builds anything:
// the setup (and Inkling's download) run in a window of their own,
// Mantissa's own tools, only from a click in Settings (`setup`).
//
// The server runs as `python -X utf8 serve/server.py --engine mantissa
// --config <config> --host 127.0.0.1 --port 18000 --fit-max-tokens`, with no
// window, from the folder's own Python (.venv, or the release's python\),
// else the Python on PATH. `--fit-max-tokens`: an answer longer than the
// context leaves is cut to fit rather than refused. Its output goes to a log
// in Lumo's data folder, which an error points to.
//
// Lumo only ever stops a server it started itself, as with Unsloth Studio:
// one the user opened stays as it is, and the one Lumo started is in Lumo's
// job, so it ends with Lumo even after a crash, unless "Stop after" is Never.
// Nothing runs while Mantissa isn't wanted.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::i18n::{t, tf};
use crate::settings::Settings;
use crate::unsloth_studio::{ticking, waiting};
use crate::{net, platform};

/// The chat provider's id (src/core/providers.ts), and its key in `chat_models`.
pub const PROVIDER: &str = "mantissa";

/// The island and Settings follow Mantissa's state through this event.
pub const EVENT: &str = "mantissa-server";

/// The port Lumo's Mantissa listens on (the Inkling guide's; Mantissa's own dashboard takes 8080).
pub const PORT: u16 = 18000;
/// Inkling 2 Mini, as Mantissa serves it.
pub const INKLING: &str = "inkling-2-mini";
/// Qwen4-35B-A3B, as Mantissa serves it (whichever quant).
pub const QWEN4: &str = "qwen4-35b-a3b";

/// The longest a start may take: the first one reads 17.6 GB (Inkling) or 23 GB (Qwen4) from the disk.
const START_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How often a start looks whether the server answers yet.
const START_POLL: Duration = Duration::from_millis(500);
/// How often the idle watcher looks, while Lumo's Mantissa runs.
const IDLE_POLL: Duration = Duration::from_secs(30);

/// What a Mantissa folder holds, relative to it.
const SERVER: &str = "serve/server.py";
/// Beside the server: the setup (a clone) or the release's starter.
const MARKERS: [&str; 2] = ["mantissa.py", "mantissa_start.py"];
/// Qwen4's setup, in a clone.
const SETUP: &str = "START-MANTISSA.bat";
/// Qwen4's files the setup offers: one manifest each.
const QWEN_MANIFESTS: &str = "tools/qwen";
/// The config the setup writes for Qwen4, whichever quant.
const QWEN_CONFIG: &str = "mantissa-qwen4-35b.json";
/// Inkling's tokenizer files, written from its model file: in the folder
/// (Lumo's Download into its models\\), or beside the model file in
/// Mantissa's own models folder (`INKLING_DIR`), as Mantissa's setup writes them.
const TOKENIZER: &str = "ik2/tokenizer";
/// Inkling's own folder in Mantissa's models folder (Mantissa-data\\models), as its setup names it.
const INKLING_DIR: &str = "Inkling-2-Mini";
/// The config Mantissa's own setup writes for Inkling (its Models page, `--setup --model inkling-2-mini`).
const INKLING_CONFIG: &str = "mantissa-inkling-2-mini.json";
const TOKENIZER_TOOL: &str = "tools/strata_tokenizer.py";
const CHAT_TEMPLATE: &str = "tools/ik2/chat_template.jinja";
/// Inkling's files, in the models folder.
const WEIGHTS: &str = "Inkling-2-Mini-UD-Q4_K_XL.gguf";
const DRAFTER: &str = "mtp.safetensors";
const MMPROJ: &str = "mmproj-BF16.gguf";
/// Where they are downloaded from (the Inkling guide's).
const WEIGHTS_REPO: &str = "unsloth/Inkling-2-Mini-GGUF";
const DRAFTER_REPO: &str = "thinkingmachines/Inkling-2-Mini";

/// The contexts a card of 24 GB or more holds for Inkling: with the drafter, and without.
const FULL_CONTEXT_DRAFTER: u64 = 262_144;
const FULL_CONTEXT: u64 = 344_064;
/// The most a smaller card holds (the Inkling guide: up to 131072 on 8 GB):
/// the context grows with the chat (`IK2_KV_GROW`), so a short chat is as fast at 128K as at 16K.
const SMALL_CONTEXT: u64 = 131_072;
/// The longest context Lumo asks for, as Mantissa's setup offers Inkling on
/// every card (INKLING_CONTEXTS): the KV rows grow with the chat, so a context
/// past what the card holds costs nothing until a chat gets that long, and
/// then the engine stops. Unpicked, Inkling takes what the card holds.
const MAX_CONTEXT: u64 = 1_048_576;
/// The least context Lumo asks for.
const MIN_CONTEXT: u64 = 4_096;
/// The drafter's global layer sees at most this much (the guide's IK2_DRAFT_CTX).
const DRAFT_CTX: u64 = 65_536;

/// The server Lumo started.
struct Owned {
    child: Child,
    started: Instant,
    ready: bool,
    last_used: Instant,
    busy: usize,
    /// The model it runs.
    model: String,
    /// What it was started with: another config in Settings (or another model picked) starts it again.
    config: String,
}

static OWNED: Mutex<Option<Owned>> = Mutex::new(None);

/// A Mantissa the user started themselves (START-MANTISSA.bat, a shortcut of
/// theirs) answering on another port than Lumo's: the chat talks to it there.
/// Its address, and the model it serves.
static ELSEWHERE: Mutex<Option<(String, String)>> = Mutex::new(None);
/// One start at a time: a second caller waits for the first one's server.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What Settings and the chat's picker show.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The folder holds everything the model picked needs.
    pub installed: bool,
    /// "off", "starting" or "on".
    pub state: &'static str,
    /// Lumo started it, so Lumo stops it.
    pub owned: bool,
    /// How long the start has taken so far.
    pub seconds: u64,
    /// Started with other settings, or another model, than picked now: they apply once it starts again.
    pub outdated: bool,
    /// The model it runs (Lumo's own), else the one picked.
    pub model: String,
    /// "reloading": the context Qwen4 is reloaded with (`set_qwen_context`); 0 otherwise.
    pub reload_to: u64,
    /// Why the last reload of the context failed, said until the next change; "" when none did.
    pub error: String,
}

// ── The folder ────────────────────────────────────────────────────────────────

/// One of the folder's models, as Settings shows it.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// `INKLING` or `QWEN4`.
    pub id: String,
    /// Its name as people read it, with its files for Qwen4 ("Qwen4-35B-A3B · UD-Q4_K_S").
    pub label: String,
    /// Everything it needs is there.
    pub ready: bool,
    /// What is missing, in a sentence; "" when nothing is.
    pub missing: String,
    /// Qwen4: unsloth's quant it was set up with ("UD-Q4_K_S"); "" for Inkling or before the setup.
    pub quant: String,
    /// Qwen4: the context its setup picked; 0 for Inkling (Settings picks it).
    pub context: u64,
}

/// One of Qwen4's files the setup offers (tools/qwen/download_qwen4_35b*.json).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Quant {
    /// The setup's `--qwen-quant` ("qwen4-35b", "qwen4-35b-iq4_xs").
    pub key: String,
    /// unsloth's name for it ("UD-Q4_K_S").
    pub quant: String,
    /// Its download, in GB.
    pub gb: f64,
    /// Its experts, which live in the computer's memory, in GiB.
    pub experts_gib: f64,
}

/// What a Mantissa folder holds.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    /// A Mantissa folder Lumo can start a model from: the server and a Python are there.
    pub ready: bool,
    /// What is missing, in a sentence; "" when nothing is.
    pub missing: String,
    /// Inkling 2 Mini, then Qwen4-35B-A3B.
    pub models: Vec<Model>,
    /// Inkling's drafter weights are there (`mtp.safetensors`).
    pub drafter: bool,
    /// Inkling's image encoder is built and its weights are there.
    pub vision: bool,
    /// Inkling's image encoder was built for the graphics card (`vision_card_build`).
    pub vision_card: bool,
    /// This PC's graphics card's memory in GB (`card_gb`), for Automatic.
    pub card_gb: Option<u32>,
    /// Inkling's files are being looked for on every drive (`search_pc`): Settings asks again soon.
    pub searching: bool,
    /// Qwen4's files the setup offers, smallest first.
    pub quants: Vec<Quant>,
    /// Qwen4's setup can run from Lumo (START-MANTISSA.bat, a clone).
    pub setup: bool,
    /// Inkling's files can be downloaded from Lumo (the folder's Python and its tokenizer tool).
    pub download: bool,
    /// Qwen4's Drafting, once it is set up (`qwen_drafting`).
    pub drafting: Option<Drafting>,
}

/// A program of the folder: `stem.exe` in the first of `dirs` that has it
/// (a folder built before Mantissa's rename has it by its name before).
fn exe_in(dir: &Path, dirs: &[&str], stem: &str) -> Option<PathBuf> {
    let names: Vec<String> = std::iter::once(stem.to_string()).chain(crate::migrate::old_engine_exe(stem).map(String::from)).collect();
    for d in dirs {
        for name in &names {
            for file in [format!("{name}.exe"), name.clone()] {
                let p = dir.join(d).join(file);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Inkling's engine as the build leaves it (Ninja: build/, Visual Studio: build/Release/), or the release's bin/.
fn engine_in(dir: &Path) -> Option<PathBuf> {
    exe_in(dir, &["build", "build/Release", "bin"], "mantissa-ik2")
}

/// The folders Inkling's image encoder is built in, its own first (Qwen4's setup builds one in build-vision too).
const VISION_BUILDS: [&str; 2] = ["build-vision-ik2", "build-vision"];

/// Inkling's image encoder (tools/vision), with the build folder it is in.
fn vision_in(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    for build in VISION_BUILDS {
        if let Some(exe) = exe_in(dir, &[&format!("{build}/bin"), &format!("{build}/bin/Release"), &format!("{build}/Release")], "mantissa-vision") {
            return Some((exe, dir.join(build)));
        }
    }
    exe_in(dir, &["bin"], "mantissa-vision").map(|exe| (exe, dir.join("bin")))
}

/// The Python that runs the server: the folder's own environment (START-MANTISSA.bat
/// makes `.venv`, the release has `python\`), else the one on PATH, never the Microsoft Store's stub.
fn python_in(dir: &Path) -> Option<PathBuf> {
    [".venv/Scripts/python.exe", "venv/Scripts/python.exe", "python/python.exe"]
        .into_iter()
        .map(|p| dir.join(p))
        .find(|p| p.is_file())
        .or_else(|| platform::find_on_path("python").filter(|p| !p.to_string_lossy().contains("WindowsApps")))
}

/// Mantissa's own models folder beside its folder (Mantissa-Setup.exe's Mantissa-data\\models).
fn data_models(dir: &Path) -> Option<PathBuf> {
    dir.parent().map(|parent| parent.join("Mantissa-data").join("models"))
}

/// Where Inkling's files may be: the folder's models\, where Mantissa's own
/// setup put them (its Inkling config's model file, the models folder its
/// configs name), or Mantissa's own models folder beside it.
fn models_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.join("models")];
    if let Some(model) = read_json(&dir.join(INKLING_CONFIG)).and_then(|cfg| arg_of(&cfg, "--model").map(PathBuf::from)) {
        out.extend(model.parent().map(Path::to_path_buf));
    }
    for cfg in [Some(dir.join(INKLING_CONFIG)), qwen_config_in(dir)].into_iter().flatten().filter_map(|p| read_json(&p)) {
        if let Some(models) = cfg["installer"]["models_dir"].as_str().filter(|m| !m.is_empty()) {
            out.push(Path::new(models).join(INKLING_DIR));
        }
    }
    if let Some(data) = data_models(dir) {
        out.push(data.join(INKLING_DIR));
        out.push(data);
    }
    out.dedup();
    out
}

/// Inkling's tokenizer files: in the folder (`TOKENIZER`), where Mantissa's
/// own Inkling config says, or beside the model file (`ik2\\tokenizer`, as
/// Mantissa's setup writes them). None until they are made.
fn tokenizer_in(dir: &Path) -> Option<PathBuf> {
    let mut places = vec![dir.join(TOKENIZER)];
    if let Some(cfg) = read_json(&dir.join(INKLING_CONFIG)) {
        places.extend(cfg["tokenizer"].as_str().filter(|t| !t.is_empty()).map(PathBuf::from));
    }
    if let Some(model_dir) = find_model_file(dir, WEIGHTS).and_then(|w| w.parent().map(Path::to_path_buf)) {
        places.push(model_dir.join(TOKENIZER));
    }
    places.into_iter().find(|p| p.is_dir())
}

/// Where a download writes Inkling's tokenizer files: beside the model file
/// when it is in Mantissa's own models folder (`INKLING_DIR`), where Mantissa
/// looks for them too; else the folder's ik2\\ as before.
fn tokenizer_out(dir: &Path, weights: &Path) -> PathBuf {
    match weights.parent() {
        Some(d) if d.file_name().is_some_and(|n| n == INKLING_DIR) => d.join("ik2"),
        _ => dir.join("ik2"),
    }
}

/// Where `file` is: Mantissa's models folders, else where other apps keep
/// the same file (the Hugging Face cache, Unsloth Studio's; LM Studio's
/// models), else where the search of the PC found it before (`search_pc`).
fn find_model_file(dir: &Path, file: &str) -> Option<PathBuf> {
    models_dirs(dir)
        .into_iter()
        .map(|d| d.join(file))
        .find(|p| p.is_file())
        .or_else(|| elsewhere(file))
        .or_else(|| remembered(file))
}

/// The Hugging Face repository a model file comes from.
fn repo_of(file: &str) -> Option<&'static str> {
    match file {
        WEIGHTS | MMPROJ => Some(WEIGHTS_REPO),
        DRAFTER => Some(DRAFTER_REPO),
        _ => None,
    }
}

/// The same file where other apps keep it: the Hugging Face cache
/// (`HF_HUB_CACHE`, `HF_HOME`\\hub, `.cache\\huggingface\\hub`: Unsloth Studio's,
/// huggingface_hub's), its snapshots by the file's name; LM Studio's models
/// folders, by publisher and repository.
fn elsewhere(file: &str) -> Option<PathBuf> {
    let repo = repo_of(file)?;
    let home = platform::home_dir();
    let mut hubs: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::env::var_os("HF_HUB_CACHE") {
        hubs.push(PathBuf::from(v));
    }
    if let Some(v) = std::env::var_os("HF_HOME") {
        hubs.push(PathBuf::from(v).join("hub"));
    }
    hubs.push(home.join(".cache").join("huggingface").join("hub"));
    let mut places: Vec<PathBuf> = Vec::new();
    for hub in hubs {
        let snapshots = hub.join(format!("models--{}", repo.replace('/', "--"))).join("snapshots");
        if let Ok(read) = std::fs::read_dir(snapshots) {
            places.extend(read.flatten().map(|e| e.path().join(file)));
        }
    }
    for lm in [home.join(".lmstudio").join("models"), home.join(".cache").join("lm-studio").join("models"), home.join("lm-studio").join("models")] {
        places.push(lm.join(repo).join(file));
        places.push(lm.join("lmstudio-community").join(repo.rsplit('/').next().unwrap_or(repo)).join(file));
    }
    places.into_iter().find(|p| whole(p, file))
}

/// A model file there whole: a download cut short is smaller.
fn whole(p: &Path, file: &str) -> bool {
    let least = if file == WEIGHTS { 10_000_000_000 } else { 100_000_000 };
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() >= least)
}

/// Where Lumo found Inkling's files on this PC, by their names: `{file name: path}`.
/// Mantissa's START-MANTISSA-IK2.bat reads it too (`LUMO_FOUND` in its
/// `packaging/windows/mantissa_start.py`): change its place or shape there as well.
fn found_path() -> PathBuf {
    data_dir().join("model-files.json")
}

fn remembered(file: &str) -> Option<PathBuf> {
    let found = read_json(&found_path())?;
    let p = PathBuf::from(found.get(file)?.as_str()?);
    whole(&p, file).then_some(p)
}

/// The search of the PC: one at a time, once a run of Lumo unless asked again.
static SEARCH: Mutex<Search> = Mutex::new(Search { running: false, done: false });

struct Search {
    running: bool,
    done: bool,
}

/// Whether the search of the PC is on now.
fn searching() -> bool {
    SEARCH.lock().map(|s| s.running).unwrap_or(false)
}

/// Inkling's files not in the usual places: every drive is searched for them
/// in the background (as Windows' own search would, by name), once while
/// Lumo runs, and what is found is remembered in `model-files.json`.
/// Settings asks, only when a file is missing; nothing runs otherwise.
fn search_pc(missing: Vec<&'static str>) {
    if missing.is_empty() {
        return;
    }
    {
        let Ok(mut s) = SEARCH.lock() else { return };
        if s.running || s.done {
            return;
        }
        s.running = true;
    }
    std::thread::spawn(move || {
        let found = scan_drives(&missing, Duration::from_secs(300));
        if !found.is_empty() {
            let mut all = read_json(&found_path()).unwrap_or_else(|| json!({}));
            for (file, path) in found {
                all[file] = json!(path_str(&path));
            }
            let _ = std::fs::create_dir_all(data_dir());
            let _ = std::fs::write(found_path(), serde_json::to_string_pretty(&all).unwrap_or_default());
        }
        if let Ok(mut s) = SEARCH.lock() {
            s.running = false;
            s.done = true;
        }
    });
}

/// Folders never searched: Windows' own, programs', the bin's, caches of code.
const SKIP: [&str; 12] = [
    "windows", "program files", "program files (x86)", "$recycle.bin", "system volume information", "recovery",
    "$windows.~bt", "$windows.~ws", "node_modules", ".git", "winsxs", "temp",
];

/// Every fixed drive's folders, for the files by name, within `budget`.
fn scan_drives(files: &[&'static str], budget: Duration) -> Vec<(&'static str, PathBuf)> {
    let roots: Vec<PathBuf> = (b'C'..=b'Z').map(|d| PathBuf::from(format!("{}:\\", d as char))).filter(|p| p.is_dir()).collect();
    scan(roots, files, budget)
}

fn scan(roots: Vec<PathBuf>, files: &[&'static str], budget: Duration) -> Vec<(&'static str, PathBuf)> {
    let started = Instant::now();
    let mut found: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().rev().map(|r| (r, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if started.elapsed() > budget || found.len() == files.len() {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                // (links and junctions are left: they lead to folders searched anyway, or in circles)
                if depth < 14 && !SKIP.contains(&name.to_ascii_lowercase().as_str()) {
                    stack.push((entry.path(), depth + 1));
                }
            } else if let Some(file) = files.iter().find(|f| f.eq_ignore_ascii_case(&name)) {
                let path = entry.path();
                if !found.iter().any(|(f, _)| f == file) && whole(&path, file) {
                    found.push((file, path));
                }
            }
        }
    }
    found
}

/// Where a download puts Inkling's files: beside its weights when they are
/// in one of Mantissa's models folders; else Mantissa's own models folder
/// when it has one (Mantissa-Setup.exe's, where Mantissa finds them too),
/// else the folder's own models\\.
fn downloads_dir(dir: &Path) -> PathBuf {
    models_dirs(dir)
        .into_iter()
        .find(|d| d.join(WEIGHTS).is_file())
        .or_else(|| data_models(dir).filter(|d| d.is_dir()).map(|d| d.join(INKLING_DIR)))
        .unwrap_or_else(|| dir.join("models"))
}

/// Inkling's weights: where they are, else where a download puts them.
fn weights_path(dir: &Path) -> PathBuf {
    find_model_file(dir, WEIGHTS).unwrap_or_else(|| downloads_dir(dir).join(WEIGHTS))
}

/// A Mantissa folder: its server, and its setup or the release's starter beside it.
pub(crate) fn is_mantissa(dir: &Path) -> bool {
    dir.join(SERVER).is_file() && MARKERS.iter().any(|m| dir.join(m).is_file())
}

/// A server with no Mantissa beside it: the engine's folder from before,
/// which ran Inkling alone (migrate.rs lets it go).
pub(crate) fn is_old_engine(dir: &Path) -> bool {
    dir.join(SERVER).is_file() && !is_mantissa(dir)
}

/// A JSON file, a BOM (Notepad's) allowed; None when it can't be read.
fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The config Mantissa's setup wrote for Qwen4, by its name of now or before.
fn qwen_config_in(dir: &Path) -> Option<PathBuf> {
    std::iter::once(QWEN_CONFIG).chain(crate::migrate::OLD_QWEN_CONFIG).map(|n| dir.join(n)).find(|p| p.is_file())
}

/// An argument's value in a config's "args" (`--pack`, `--max-context`).
fn arg_of<'a>(cfg: &'a Value, name: &str) -> Option<&'a str> {
    let args = cfg["args"].as_array()?;
    let at = args.iter().position(|a| a.as_str() == Some(name))?;
    args.get(at + 1)?.as_str()
}

/// A program a config names, or the same one renamed beside it (Mantissa's server runs either).
fn program_there(exe: &str) -> bool {
    let p = Path::new(exe);
    if p.is_file() {
        return true;
    }
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let renamed = crate::migrate::new_engine_exe(stem).map(|new| p.with_file_name(format!("{new}{}", p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default())));
    renamed.is_some_and(|r| r.is_file())
}

/// Qwen4 as the setup left it: its config, what is missing from it, its quant and its context.
fn qwen(dir: &Path) -> Model {
    let mut model = Model { id: QWEN4.into(), label: "Qwen4-35B-A3B".into(), ..Default::default() };
    let Some(path) = qwen_config_in(dir) else {
        model.missing = t("Not set up yet: Set up downloads it (about 30 GB) and prepares it.");
        return model;
    };
    let Some(cfg) = read_json(&path) else {
        model.missing = tf("{file} can't be read: set it up again.", &[("file", &path_str(&path))]);
        return model;
    };
    let installer = &cfg["installer"];
    let quant = installer["quant"].as_str().unwrap_or_default();
    model.quant = quant.strip_prefix("Qwen4-35B-A3B-").unwrap_or(quant).to_string();
    if !model.quant.is_empty() {
        model.label = format!("Qwen4-35B-A3B · {}", model.quant);
    }
    model.context = arg_of(&cfg, "--max-context").and_then(|c| c.parse().ok()).unwrap_or(0);
    let pack = arg_of(&cfg, "--pack").map(PathBuf::from);
    let tokenizer = cfg["tokenizer"].as_str().map(|t| Path::new(t).join("vocab.json"));
    model.missing = if !cfg["exe"].as_str().is_some_and(program_there) {
        t("The engine isn't built: set it up again.")
    } else if !pack.is_some_and(|p| p.is_dir()) || !tokenizer.is_some_and(|t| t.is_file()) {
        t("Its files aren't all there: set it up again.")
    } else if python_in(dir).is_none() {
        t("Python isn't found: neither the folder's .venv nor a Python on PATH.")
    } else {
        String::new()
    };
    model.ready = model.missing.is_empty();
    model
}

/// Inkling 2 Mini: what is missing for Lumo to start it.
fn inkling(dir: &Path) -> Model {
    let missing = if engine_in(dir).is_none() {
        t("The engine isn't built: build mantissa-ik2 as Mantissa's Inkling guide says, or use its Windows release.")
    } else if find_model_file(dir, WEIGHTS).is_none() && searching() {
        t("Looking for its model file on this PC…")
    } else if find_model_file(dir, WEIGHTS).is_none() {
        tf("The model isn't downloaded yet: {file} goes in the models folder.", &[("file", WEIGHTS)])
    } else if tokenizer_in(dir).is_none() {
        t("The tokenizer isn't made yet: Download makes it from the model file.")
    } else if python_in(dir).is_none() {
        t("Python isn't found: neither the folder's .venv nor a Python on PATH.")
    } else {
        String::new()
    };
    Model { id: INKLING.into(), label: "Inkling 2 Mini".into(), ready: missing.is_empty(), missing, ..Default::default() }
}

/// Qwen4's files the setup offers, smallest first: one manifest each in tools/qwen.
fn quants_in(dir: &Path) -> Vec<Quant> {
    let Ok(read) = std::fs::read_dir(dir.join(QWEN_MANIFESTS)) else { return Vec::new() };
    let mut out: Vec<Quant> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let rest = name.strip_prefix("download_qwen4_35b")?.strip_suffix(".json")?;
            let key = match rest.strip_prefix('_') {
                Some(q) if !q.is_empty() => format!("qwen4-35b-{q}"),
                None if rest.is_empty() => "qwen4-35b".to_string(),
                _ => return None,
            };
            let m = read_json(&e.path())?;
            // A model's files name their quant; a drafter's manifest beside
            // them (download_qwen4_35b_dflash2.json, DFlash 2) names none, and
            // the setup's --qwen-quant doesn't take it.
            let quant = m["quant"].as_str().map(str::trim).filter(|q| !q.is_empty())?;
            Some(Quant {
                key,
                quant: quant.to_string(),
                gb: m["files"].as_object().map(|f| f.values().filter_map(|v| v[0].as_f64()).sum::<f64>() / 1e9).unwrap_or(0.0),
                experts_gib: m["experts_gib"].as_f64().unwrap_or(0.0),
            })
        })
        .collect();
    out.sort_by(|a, b| a.gb.total_cmp(&b.gb));
    out
}

// ── Qwen4's drafter ───────────────────────────────────────────────────────────
//
// Qwen4's Drafting is Mantissa's own setting, kept in the config its setup
// wrote: Lumo reads it from there as Mantissa's Models page does
// (serve/models.py `settings_of`, `choices`), and changes it only through
// Mantissa's own code (`mantissa_drafting.py`, which calls serve/models.py's
// `save`), so Lumo and Mantissa always show the same drafter.
//
// DFlash 2 drafts by default, as Mantissa's setup has it since 2.0.2: a config
// a setup before that left on Auto (both drafters taking turns) drafts with
// DFlash 2 alone from Lumo's next start, once (`dflash2_by_default`); Auto, MTP
// and Off stay a click away. Where DFlash 2 isn't on the PC, Download fetches
// it in a window of its own that asks first.

/// DFlash 2's folder in Mantissa's models folder, as its setup names it (mantissa.py QWEN4_DFLASH2_DIR).
const DFLASH2_DIR: &str = "Qwen4-35B-A3B-Dflash2";
/// Its manifest in the folder: the repository, the revision, each file's size and sha256.
const DFLASH2_MANIFEST: &str = "tools/qwen/download_qwen4_35b_dflash2.json";
/// Where it comes from, for the Hugging Face cache (the manifest's "repo").
const DFLASH2_REPO: &str = "RadixArk/Qwen4-35B-A3B-Dflash2";
/// Its files, with the least a whole one weighs when the manifest doesn't say.
const DFLASH2_FILES: [(&str, u64); 2] = [("config.json", 100), ("model.safetensors", 100_000_000)];
/// The flags that keep DFlash 2 (serve/models.py DFLASH2_FLAGS) and the one that makes Auto (DRAFT_SWITCH).
const DFLASH2_FLAG: &str = "--dflash2";
const DRAFT_SWITCH: &str = "--draft-switch";
/// The drafters, as Mantissa names them.
const DRAFTS: [&str; 4] = ["auto", "dflash2", "mtp", "none"];
/// The tool that changes Drafting, run with Mantissa's Python (written into Lumo's folder first).
const DRAFTING_TOOL: &str = include_str!("mantissa_drafting.py");

/// Qwen4's Drafting, as Settings shows it.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Drafting {
    /// What Qwen4 drafts with at its next start: "dflash2", "auto", "mtp" or "none".
    pub draft: String,
    /// What it can draft with on this PC, in `DRAFTS`' order.
    pub choices: Vec<String>,
    /// DFlash 2 isn't on this PC and Lumo can download it.
    pub download: bool,
}

/// Qwen4's config, read: its path and what it holds.
fn qwen_cfg(dir: &Path) -> Option<(PathBuf, Value)> {
    let path = qwen_config_in(dir)?;
    let cfg = read_json(&path)?;
    Some((path, cfg))
}

fn cfg_args(cfg: &Value) -> Vec<&str> {
    cfg["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// What a config drafts with (serve/models.py `settings_of`): Off is the MTP's windows of 1.
fn config_draft(cfg: &Value) -> &'static str {
    let args = cfg_args(cfg);
    if arg_of(cfg, "--mtp-max-t") == Some("1") {
        "none"
    } else if args.contains(&DRAFT_SWITCH) && arg_of(cfg, DFLASH2_FLAG).is_some() {
        "auto"
    } else if arg_of(cfg, DFLASH2_FLAG).is_some() {
        "dflash2"
    } else if arg_of(cfg, "--mtp").is_some() {
        "mtp"
    } else {
        "none"
    }
}

/// The DFlash 2 folder a config drafts with or keeps switched off ("dflash2_off"), when it is on this PC.
fn dflash2_named(cfg: &Value) -> Option<PathBuf> {
    let off = json!({ "args": cfg["dflash2_off"].clone() });
    let named = [arg_of(cfg, DFLASH2_FLAG), arg_of(&off, DFLASH2_FLAG)].into_iter().flatten().map(PathBuf::from).find(|p| p.is_dir());
    named
}

/// Qwen's MTP drafter, the config's own or the one its setup built in the pack (serve/models.py `qwen_mtp`).
fn mtp_there(cfg: &Value) -> bool {
    let pack = arg_of(cfg, "--pack").map(|p| Path::new(p).join("mtp"));
    arg_of(cfg, "--mtp").map(PathBuf::from).into_iter().chain(pack).any(|d| d.join("dense.txt").is_file())
}

/// The sizes DFlash 2's manifest gives its files.
fn dflash2_sizes(dir: &Path) -> Vec<(String, u64)> {
    let from_manifest: Vec<(String, u64)> = read_json(&dir.join(DFLASH2_MANIFEST))
        .and_then(|m| m["files"].as_object().map(|f| f.iter().filter_map(|(name, v)| Some((name.clone(), v[0].as_u64()?))).collect()))
        .unwrap_or_default();
    if from_manifest.is_empty() {
        DFLASH2_FILES.iter().map(|(n, s)| (n.to_string(), *s)).collect()
    } else {
        from_manifest
    }
}

/// DFlash 2's files whole in `folder`: as big as the manifest says (a download cut short is smaller).
fn dflash2_whole(folder: &Path, sizes: &[(String, u64)]) -> bool {
    let exact = sizes.iter().any(|(_, s)| *s > 100_000_000);
    sizes.iter().all(|(name, size)| std::fs::metadata(folder.join(name)).is_ok_and(|m| m.is_file() && if exact { m.len() == *size } else { m.len() >= *size }))
}

/// Where Mantissa keeps its models for this config: its setup's models folder,
/// else Mantissa's own beside the folder, else the folder's models\\.
fn qwen_models_dir(dir: &Path, cfg: &Value) -> PathBuf {
    cfg["installer"]["models_dir"]
        .as_str()
        .filter(|m| !m.is_empty())
        .map(PathBuf::from)
        .or_else(|| data_models(dir).filter(|d| d.is_dir()))
        .unwrap_or_else(|| dir.join("models"))
}

/// DFlash 2 on this PC: the folder the config names, else one whole in
/// Mantissa's models folders or the Hugging Face cache (used where it is, as Mantissa's setup does).
fn dflash2_found(dir: &Path, cfg: &Value) -> Option<PathBuf> {
    if let Some(named) = dflash2_named(cfg) {
        return Some(named);
    }
    let sizes = dflash2_sizes(dir);
    let mut places = vec![qwen_models_dir(dir, cfg).join(DFLASH2_DIR), dir.join("models").join(DFLASH2_DIR)];
    places.extend(data_models(dir).map(|d| d.join(DFLASH2_DIR)));
    let home = platform::home_dir();
    let hubs = [std::env::var_os("HF_HUB_CACHE").map(PathBuf::from), std::env::var_os("HF_HOME").map(|h| PathBuf::from(h).join("hub")), Some(home.join(".cache").join("huggingface").join("hub"))];
    for hub in hubs.into_iter().flatten() {
        let snapshots = hub.join(format!("models--{}", DFLASH2_REPO.replace('/', "--"))).join("snapshots");
        if let Ok(read) = std::fs::read_dir(snapshots) {
            places.extend(read.flatten().map(|e| e.path()));
        }
    }
    places.into_iter().find(|p| dflash2_whole(p, &sizes))
}

/// DFlash 2 drafts on one graphics card only: a config that splits the model's layers over more has none.
fn one_card(cfg: &Value) -> bool {
    cfg["gpu"].as_array().is_none_or(|g| g.len() <= 1)
}

/// Lumo's record of the configs it has given DFlash 2 by default, or seen
/// changed from Settings: each only once, so Auto picked afterwards stays.
fn drafting_record() -> PathBuf {
    data_dir().join("drafting.json")
}

fn defaulted(cfg_path: &Path) -> bool {
    let key = path_str(cfg_path);
    read_json(&drafting_record()).is_some_and(|r| r["dflash2_default"].as_array().into_iter().flatten().any(|p| p.as_str() == Some(key.as_str())))
}

fn mark_defaulted(cfg_path: &Path) {
    if defaulted(cfg_path) {
        return;
    }
    let mut record = read_json(&drafting_record()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut list: Vec<Value> = record["dflash2_default"].as_array().cloned().unwrap_or_default();
    list.push(json!(path_str(cfg_path)));
    record["dflash2_default"] = json!(list);
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(drafting_record(), serde_json::to_string_pretty(&record).unwrap_or_default());
}

/// A config a setup before 2.0.2 left on Auto, with both drafters there and
/// never changed from Lumo: DFlash 2 alone drafts at its next start.
fn dflash2_due(cfg_path: &Path, cfg: &Value) -> bool {
    config_draft(cfg) == "auto" && dflash2_named(cfg).is_some() && mtp_there(cfg) && !defaulted(cfg_path)
}

/// Qwen4's Drafting: what it drafts with, what it can draft with, and whether DFlash 2 can be downloaded.
fn qwen_drafting(dir: &Path) -> Option<Drafting> {
    let (path, cfg) = qwen_cfg(dir)?;
    let df = dflash2_found(dir, &cfg).is_some() && one_card(&cfg);
    let mtp = mtp_there(&cfg);
    let choices = DRAFTS
        .iter()
        .filter(|d| match **d {
            "auto" => df && mtp,
            "dflash2" => df,
            "mtp" => mtp,
            _ => true,
        })
        .map(|d| d.to_string())
        .collect();
    let draft = if dflash2_due(&path, &cfg) { "dflash2" } else { config_draft(&cfg) };
    let download = !df && one_card(&cfg) && dir.join(DFLASH2_MANIFEST).is_file() && python_in(dir).is_some();
    Some(Drafting { draft: draft.to_string(), choices, download })
}

/// `mantissa_drafting.py` with `args`, from Mantissa's folder with its
/// Python: what it printed, or the last thing it said when it failed.
fn drafting_tool(dir: &Path, args: &[String]) -> Result<String, String> {
    let python = python_in(dir).ok_or_else(|| t("Python isn't found: neither the folder's .venv nor a Python on PATH."))?;
    let tool = write_drafting_tool()?;
    let mut cmd = Command::new(python);
    cmd.args(["-X", "utf8"]).arg(tool).args(args).current_dir(dir).env("PYTHONUTF8", "1").stdin(Stdio::null());
    platform::no_console(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let said = last_words(&String::from_utf8_lossy(&out.stderr));
    Err(if said.is_empty() { t("Mantissa's Drafting couldn't be changed.") } else { said })
}

fn write_drafting_tool() -> Result<PathBuf, String> {
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let tool = data_dir().join("qwen-drafting.py");
    std::fs::write(&tool, DRAFTING_TOOL).map_err(|e| e.to_string())?;
    Ok(tool)
}

/// Settings → Qwen4 → Drafting: written into Mantissa's config by Mantissa's
/// own code. A DFlash 2 found on the PC that the config doesn't name yet is
/// named first. Lumo's server takes it at its next start, as any setting.
pub fn set_drafting(settings: &Settings, draft: &str) -> Result<(), String> {
    let dir = PathBuf::from(settings.mantissa_dir.trim());
    let (path, cfg) = qwen_cfg(&dir).ok_or_else(|| t("Qwen4 isn't set up yet."))?;
    let drafting = qwen_drafting(&dir).unwrap_or_default();
    if !drafting.choices.iter().any(|c| c == draft) {
        return Err(t("This drafter isn't on this PC."));
    }
    let mut args = vec!["set".to_string(), path_str(&path), draft.to_string()];
    if matches!(draft, "dflash2" | "auto") && dflash2_named(&cfg).is_none() {
        args.extend(dflash2_found(&dir, &cfg).map(|d| path_str(&d)));
    }
    drafting_tool(&dir, &args)?;
    mark_defaulted(&path);
    crate::log::line(format!("[mantissa] Qwen4's Drafting: {draft}"));
    Ok(())
}

/// One change of Drafting at a time.
static DEFAULTING: Mutex<()> = Mutex::new(());

/// Before Qwen4 starts, and when Settings first shows it: DFlash 2 alone in
/// place of a setup's Auto, once (`dflash2_due`).
fn dflash2_by_default(dir: &Path) {
    let _one = DEFAULTING.lock().unwrap_or_else(|e| e.into_inner());
    let Some((path, cfg)) = qwen_cfg(dir) else { return };
    if !dflash2_due(&path, &cfg) {
        return;
    }
    match drafting_tool(dir, &["set".to_string(), path_str(&path), "dflash2".to_string()]) {
        Ok(_) => crate::log::line("[mantissa] Qwen4 drafts with DFlash 2 alone, as Mantissa's setup has it since 2.0.2"),
        Err(e) => crate::log::line(format!("[mantissa] Qwen4's Drafting stays Auto: {e}")),
    }
    mark_defaulted(&path);
}

/// Settings → Qwen4 → Drafting → Download: DFlash 2's files into Mantissa's
/// models folder, in a window of its own that says what it downloads and asks
/// first, then Drafting DFlash 2. Settings looks at the folder again when it is done.
pub fn download_dflash2(settings: &Settings) -> Result<(), String> {
    let dir = PathBuf::from(settings.mantissa_dir.trim());
    let (path, cfg) = qwen_cfg(&dir).ok_or_else(|| t("Qwen4 isn't set up yet."))?;
    if !qwen_drafting(&dir).is_some_and(|d| d.download) {
        return Err(t("DFlash 2 can't be downloaded here: Mantissa's setup adds it."));
    }
    let python = python_in(&dir).unwrap_or_default();
    let tool = write_drafting_tool()?;
    let folder = qwen_models_dir(&dir, &cfg).join(DFLASH2_DIR);
    let mut cmd = Command::new(python);
    cmd.args(["-X", "utf8"]).arg(tool).arg("download").arg(&path).arg(dir.join(DFLASH2_MANIFEST)).arg(&folder).current_dir(&dir).env("PYTHONUTF8", "1");
    platform::new_console(&mut cmd);
    crate::log::line(format!("[mantissa] downloading DFlash 2 into {} in a window of its own", path_str(&folder)));
    cmd.spawn().map(|_| mark_defaulted(&path)).map_err(|e| tf("Lumo couldn't start Mantissa: {error}", &[("error", &e.to_string())]))
}

/// What `dir` holds, checked as Settings shows it.
/// What Settings shows: the folder looked at, and, when Inkling's model file
/// is nowhere usual, the PC searched for its files in the background (once
/// while Lumo runs: Settings asks again while it goes on).
pub fn install_for_settings(dir: &str) -> Install {
    let path = Path::new(dir.trim());
    if is_mantissa(path) && find_model_file(path, WEIGHTS).is_none() {
        search_pc([WEIGHTS, DRAFTER, MMPROJ].into_iter().filter(|f| find_model_file(path, f).is_none()).collect());
    }
    // (in the background: Mantissa's Python takes a moment, and Settings shows DFlash 2 meanwhile)
    if qwen_cfg(path).is_some_and(|(p, cfg)| dflash2_due(&p, &cfg)) {
        let path = path.to_path_buf();
        std::thread::spawn(move || dflash2_by_default(&path));
    }
    install(dir)
}

pub fn install(dir: &str) -> Install {
    let dir = Path::new(dir.trim());
    if dir.as_os_str().is_empty() || !dir.is_dir() {
        return Install { missing: t("This folder doesn't exist."), ..Default::default() };
    }
    if !is_mantissa(dir) {
        return Install { missing: t("This isn't a Mantissa folder: serve/server.py and mantissa.py aren't in it."), ..Default::default() };
    }
    let python = python_in(dir);
    let missing = if python.is_none() { t("Python isn't found: neither the folder's .venv nor a Python on PATH.") } else { String::new() };
    let drafter = find_model_file(dir, DRAFTER).is_some();
    let vision = vision_in(dir).is_some() && find_model_file(dir, MMPROJ).is_some();
    let vision_card = vision && vision_in(dir).is_some_and(|(_, build)| vision_card_build(&build));
    Install {
        ready: missing.is_empty(),
        missing,
        models: vec![inkling(dir), qwen(dir)],
        drafter,
        vision,
        vision_card,
        card_gb: card_gb(),
        searching: searching(),
        quants: quants_in(dir),
        setup: dir.join(SETUP).is_file(),
        download: python.is_some() && dir.join(TOKENIZER_TOOL).is_file(),
        drafting: qwen_drafting(dir),
    }
}

/// Whether the image encoder was built for the graphics card, as the guide's
/// GPU section builds it (`-DSTRATA_VISION_CUDA=ON`): its build's
/// CMakeCache.txt says so. The guide's usual build runs on the processor only.
fn vision_card_build(build: &Path) -> bool {
    let Ok(cache) = std::fs::read_to_string(build.join("CMakeCache.txt")) else { return false };
    cache.lines().any(|line| {
        let Some((key, value)) = line.trim().split_once('=') else { return false };
        let name = key.split(':').next().unwrap_or_default().trim();
        ["GGML_CUDA", "STRATA_VISION_CUDA"].contains(&name) && ["ON", "1", "TRUE", "YES", "Y"].contains(&value.trim().to_ascii_uppercase().as_str())
    })
}

/// The image encoder on the graphics card: only when it was built for it and
/// the card has room for its 1.3 GB beside the model, as the guide's
/// ik2-mini-gpu-vision.json has it (a 24 GB card, no drafter, 256K at most).
/// Anywhere else it would push the model's experts out of the card's memory,
/// and every answer would be slower than a picture is faster: the processor then.
fn vision_on_card(settings: &Settings, found: &Install, drafter: bool, ctx: u64) -> bool {
    found.vision_card && full_card(settings) && !drafter && ctx <= FULL_CONTEXT_DRAFTER
}

/// Mantissa-Setup.exe's uninstall key (its Inno Setup AppId, in Mantissa's
/// packaging/windows/mantissa.iss): its `InstallLocation` is the folder picked.
const UNINSTALL_KEY: &str = "{CAEEE227-95B2-4F46-AF6C-7F436D86E9A8}_is1";

/// Where to look for Mantissa before the user names a folder, or once the one
/// named is gone: where Mantissa-Setup.exe installed it (Windows' installed
/// apps say where, else its usual folder), then the usual places of a clone
/// and of Inkling's release before. The first that is one.
pub fn find() -> Option<String> {
    let home = platform::home_dir();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let mut places: Vec<PathBuf> = platform::installed_at(UNINSTALL_KEY).into_iter().collect();
    places.extend(local.iter().map(|l| l.join("Programs").join("Mantissa")));
    places.extend([home.join("mantissa"), home.join("Mantissa"), home.join("Downloads").join("mantissa"), home.join("Documents").join("mantissa")]);
    places.extend(local.iter().map(|l| l.join("Programs").join("Inkling 2 Mini")));
    places.into_iter().find(|p| is_mantissa(p)).map(|p| path_str(&p))
}

/// At launch: Lumo follows Mantissa where it is installed, so nobody points
/// it there by hand. When the folder named is no Mantissa any more (moved,
/// deleted, a clone the installer replaced), or none is named, the one found
/// takes its place and is connected, as Connect would, if it can run. A
/// folder named that is still a Mantissa stays as it is, connected or not;
/// nothing found, nothing changes. Whether `settings` changed (and so is to
/// be saved).
pub fn follow_install(settings: &mut Settings) -> bool {
    let named = settings.mantissa_dir.trim();
    if !named.is_empty() && is_mantissa(Path::new(named)) {
        return false;
    }
    let Some(found) = find() else { return false };
    follow(settings, &found)
}

/// `follow_install`, Mantissa found in `found`.
fn follow(settings: &mut Settings, found: &str) -> bool {
    if settings.mantissa_dir.trim() == found {
        return false;
    }
    settings.mantissa_dir = found.to_string();
    // Connected already: the same address. Else connected now, if it can run.
    let connected = if settings.mantissa_url.trim().is_empty() { connect(found).ok() } else { None };
    if let Some(connected) = connected {
        settings.mantissa_url = connected.url;
        if !settings.chat_models.get(PROVIDER).is_some_and(|m| m == INKLING || m == QWEN4) {
            let first = connected.models.first().cloned().unwrap_or_else(|| INKLING.to_string());
            settings.chat_models.insert(PROVIDER.to_string(), first);
        }
    }
    true
}

/// Settings → Local models → Mantissa → Connect: the folder is a Mantissa
/// that runs, so it is kept, with the address Lumo will start it at and the
/// models ready in it.
pub fn connect(dir: &str) -> Result<crate::local_chat::Connected, String> {
    let found = install(dir);
    if !found.ready {
        return Err(found.missing);
    }
    let models = found.models.iter().filter(|m| m.ready).map(|m| m.id.clone()).collect();
    Ok(crate::local_chat::Connected { url: address(), models, loopback: true })
}

/// Where Lumo's Mantissa answers.
pub fn address() -> String {
    format!("http://127.0.0.1:{PORT}")
}

fn base() -> Url {
    Url::parse(&address()).expect("a loopback address")
}

/// The chat picker's models: the ones ready in the folder, named as Settings
/// names them; none ready, the one picked (Start Mantissa under it then says
/// what it lacks).
pub fn models(settings: &Settings) -> Vec<crate::chat::ModelInfo> {
    let found = install(&settings.mantissa_dir);
    // Every model of the folder: one not ready yet greyed in the picker, with where to get it ready.
    let info = |m: &Model| crate::chat::ModelInfo {
        id: m.id.clone(),
        label: m.label.clone(),
        context: m.context,
        missing: if m.ready {
            String::new()
        } else if m.id == INKLING && find_model_file(Path::new(settings.mantissa_dir.trim()), WEIGHTS).is_none() {
            // Not downloaded: Mantissa's Models page downloads it too.
            t("Not downloaded yet: download it in Mantissa or in Settings → Local models.")
        } else {
            t("Not ready yet: get it ready in Settings → Local models.")
        },
        ..Default::default()
    };
    if found.models.iter().any(|m| m.ready) {
        // (the ready ones first: a list's first model is the one taken when none is picked)
        let (ready, not): (Vec<&Model>, Vec<&Model>) = found.models.iter().partition(|m| m.ready);
        return ready.into_iter().chain(not).map(info).collect();
    }
    let id = picked(settings, &found);
    let label = found.models.iter().find(|m| m.id == id).map_or_else(|| "Inkling 2 Mini".to_string(), |m| m.label.clone());
    vec![crate::chat::ModelInfo { id, label, ..Default::default() }]
}

/// The model the chat picked (`chat_models`), else the first one ready, else Inkling.
pub fn picked(settings: &Settings, found: &Install) -> String {
    let chosen = settings.chat_models.get(PROVIDER).map(|m| m.trim().to_string()).unwrap_or_default();
    if chosen == INKLING || chosen == QWEN4 {
        return chosen;
    }
    found.models.iter().find(|m| m.ready).map_or_else(|| INKLING.to_string(), |m| m.id.clone())
}

// ── Its config ────────────────────────────────────────────────────────────────

/// A card of 24 GB or more holds every expert of Inkling; a smaller one ("8", "12", "16")
/// keeps them in the computer's memory with a cache on the card.
/// The memory a card needs for every expert of Inkling's on it, and the
/// drafter beside them (a 24 GB card reports about 24,560 MiB).
const FULL_CARD_GB: u32 = 23;

/// Whether Inkling has the card to itself: 24 GB or more as picked, or on
/// Automatic ("", the default) as this PC's card is. Below that the engine's
/// plug and play fits it to the card, and the drafter stays off: with it the
/// engine skips plug and play, and checking its guesses runs more experts on
/// the processor.
fn full_card(settings: &Settings) -> bool {
    full_card_of(&settings.mantissa_vram, card_gb())
}

fn full_card_of(vram: &str, card: Option<u32>) -> bool {
    match vram {
        "8" | "12" | "16" => false,
        "24" => true,
        _ => card.is_some_and(|gb| gb >= FULL_CARD_GB),
    }
}

/// The largest graphics card's memory in GB, read once with nvidia-smi as
/// Mantissa's own starter reads it; None without an NVIDIA card or its driver.
pub fn card_gb() -> Option<u32> {
    static CARD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *CARD.get_or_init(|| {
        let mut cmd = Command::new("nvidia-smi");
        cmd.args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"]).stdin(Stdio::null());
        platform::no_console(&mut cmd);
        let out = cmd.output().ok().filter(|o| o.status.success())?;
        card_gb_in(&String::from_utf8_lossy(&out.stdout))
    })
}

/// nvidia-smi's MiB, one card a line, as GB: the largest card's.
fn card_gb_in(text: &str) -> Option<u32> {
    let mib = text.lines().filter_map(|l| l.trim().parse::<u64>().ok()).max()?;
    u32::try_from((mib + 512) / 1024).ok()
}

/// The longest context the card holds for Inkling: the one it starts with when none is picked.
pub fn fits_context(settings: &Settings) -> u64 {
    if !full_card(settings) {
        SMALL_CONTEXT
    } else if settings.mantissa_drafter {
        FULL_CONTEXT_DRAFTER
    } else {
        FULL_CONTEXT
    }
}

/// The context Inkling starts with: the one picked, up to 1M (0: the most the card holds).
pub fn context(settings: &Settings) -> u64 {
    let picked = if settings.mantissa_context == 0 { fits_context(settings) } else { settings.mantissa_context };
    picked.clamp(MIN_CONTEXT, MAX_CONTEXT)
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Inkling's config for `dir` with what Settings says, as Mantissa's
/// ik2-mini-auto.json writes it (the model and the context, the engine picks
/// the rest), every path whole.
fn inkling_config(settings: &Settings, dir: &Path, found: &Install) -> Value {
    let engine = engine_in(dir).unwrap_or_else(|| dir.join("build/mantissa-ik2"));
    let weights = path_str(&weights_path(dir));
    let ctx = context(settings);
    // On a smaller card the drafter slows Inkling down (the guide's 8 GB config has none):
    // checking two tokens at once runs about twice the experts on the processor.
    let drafter = settings.mantissa_drafter && found.drafter && full_card(settings);
    let vision = settings.mantissa_vision && found.vision;
    let mut args = vec!["--model".to_string(), weights.clone(), "--max-context".into(), ctx.to_string()];
    let mut env = serde_json::Map::new();
    if drafter {
        let file = find_model_file(dir, DRAFTER).unwrap_or_else(|| dir.join("models").join(DRAFTER));
        args.extend(["--draft".to_string(), path_str(&file)]);
        env.insert("IK2_DRAFT_CTX".into(), json!(ctx.min(DRAFT_CTX).to_string()));
    }
    let mut cfg = json!({
        "exe": path_str(&engine),
        "args": args,
        "env": env,
        "cwd": path_str(dir),
        "tokenizer": path_str(&tokenizer_in(dir).unwrap_or_else(|| dir.join(TOKENIZER))),
        "model_name": INKLING,
        // The engine's own lines (its errors, what plug and play picked) go
        // to this file, the server's too: without it the server drops them.
        "log": path_str(&engine_log_path()),
    });
    if vision {
        // On the processor, as the guide's default config has it, it takes
        // nothing from the card; on the card when it was built for it and fits (`vision_on_card`).
        let mmproj = find_model_file(dir, MMPROJ).unwrap_or_else(|| dir.join("models").join(MMPROJ));
        cfg["vision"] = json!({
            "exe": path_str(&vision_in(dir).map(|(exe, _)| exe).unwrap_or_default()),
            "mmproj": path_str(&mmproj),
            "model": weights,
            "gpu": vision_on_card(settings, found, drafter, ctx),
            "resident": true,
        });
    }
    cfg
}

/// What Lumo starts for the model picked: its config file, what it holds
/// (compared with the running one's), and whether Lumo writes it.
struct Plan {
    model: String,
    path: PathBuf,
    text: String,
    write: bool,
}

impl Plan {
    /// What a running server is compared with: its model and its config.
    fn wanted(&self) -> String {
        format!("{}\n{}", self.model, self.text)
    }
}

fn plan(settings: &Settings, found: &Install) -> Plan {
    let dir = Path::new(settings.mantissa_dir.trim());
    let model = picked(settings, found);
    if model == QWEN4 {
        // The setup's own config, as it is: its dashboard (Models, settings) keeps working.
        let path = qwen_config_in(dir).unwrap_or_else(|| dir.join(QWEN_CONFIG));
        let text = comparable(&std::fs::read_to_string(&path).unwrap_or_default());
        return Plan { model, path, text, write: false };
    }
    let text = serde_json::to_string_pretty(&inkling_config(settings, dir, found)).unwrap_or_default();
    Plan { model, path: data_dir().join("inkling-2-mini.json"), text, write: true }
}

/// The key the chat sends: the one Qwen4's config asks for, when the user gave
/// it one (Lumo starts that config as it is), else none.
/// (Asked with each request: the folder is looked at only when no model is picked yet.)
pub fn key(settings: &Settings) -> Option<String> {
    let chosen = settings.chat_models.get(PROVIDER).map(|m| m.trim()).unwrap_or_default();
    let qwen = chosen == QWEN4 || (chosen != INKLING && picked(settings, &install(&settings.mantissa_dir)) == QWEN4);
    if !qwen {
        return None;
    }
    let cfg = read_json(&qwen_config_in(Path::new(settings.mantissa_dir.trim()))?)?;
    cfg["api_key"].as_str().and_then(|k| k.split(',').next()).map(str::trim).filter(|k| !k.is_empty()).map(String::from)
}

/// Lumo's own folder for Mantissa: Inkling's config and the logs.
fn data_dir() -> PathBuf {
    crate::settings::local_dir().join("mantissa")
}

pub fn log_path() -> PathBuf {
    data_dir().join("server.log")
}

/// Inkling's engine log (the config's "log"): started anew with each server.
fn engine_log_path() -> PathBuf {
    data_dir().join("engine.log")
}

// ── Its state ─────────────────────────────────────────────────────────────────

fn owned<R>(f: impl FnOnce(&mut Option<Owned>) -> R) -> R {
    f(&mut OWNED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether the server Lumo started has ended by itself (closed, crashed); it is forgotten then.
fn owned_ended() -> bool {
    owned(|o| {
        let ended = o.as_mut().is_some_and(|own| !matches!(own.child.try_wait(), Ok(None)));
        if ended {
            *o = None;
        }
        ended
    })
}

fn emit(app: &AppHandle, status: Status) {
    if status.state == "on" {
        // A photo attached while it started, or loaded its model again, is read now.
        crate::photos_ahead::again(app);
    }
    let _ = app.emit(EVENT, status);
}

fn status_of(state: &'static str, owned: bool, seconds: u64, model: &str) -> Status {
    Status { installed: true, state, owned, seconds, outdated: false, model: model.to_string(), reload_to: 0, error: reload_failed() }
}

/// Whether a server answers on Lumo's port with the model loaded: Mantissa
/// opens its port once the engine is up, and says its context then.
async fn answers() -> bool {
    let base = base();
    let Ok(client) = net::client(&base, Duration::from_secs(2)) else { return false };
    let Ok(reply) = client.get(net::join(&base, "v1/models")).send().await else { return false };
    // A key the user gave their own Mantissa: it answers, so it is on.
    if reply.status() == reqwest::StatusCode::UNAUTHORIZED {
        return true;
    }
    let Ok(body) = reply.json::<Value>().await else { return false };
    body["data"].as_array().into_iter().flatten().any(|m| m["context_length"].as_u64().unwrap_or(1) > 0)
}

/// The ports a Mantissa the user started may listen on, besides Lumo's: the
/// one Qwen4's config saved (Mantissa's dashboard can change it), then
/// Mantissa's own 8080.
fn their_ports(settings: &Settings) -> Vec<u16> {
    let saved = qwen_config_in(Path::new(settings.mantissa_dir.trim()))
        .and_then(|p| read_json(&p))
        .and_then(|cfg| cfg["port"].as_u64())
        .and_then(|p| u16::try_from(p).ok());
    let mut ports: Vec<u16> = saved.into_iter().chain([MANTISSA_PORT]).filter(|p| *p != PORT && *p != 0).collect();
    ports.dedup();
    ports
}

/// Mantissa's own port when it is started without Lumo (mantissa.py's default).
const MANTISSA_PORT: u16 = 8080;

/// Whether `/health` there is Mantissa's with a model loaded: its model and
/// context say so (another server on the port, llama.cpp's say, has neither).
/// Its model then.
fn mantissa_health(body: &Value) -> Option<String> {
    let model = body["model"].as_str().map(str::trim).filter(|m| !m.is_empty())?;
    (body["max_context"].as_u64().unwrap_or(0) > 0).then(|| model.to_string())
}

async fn mantissa_at(address: &str) -> Option<String> {
    mantissa_health(&health_at(address).await?)
}

/// What `/health` says there.
async fn health_at(address: &str) -> Option<Value> {
    let base = Url::parse(address).ok()?;
    let client = net::client(&base, Duration::from_secs(2)).ok()?;
    let reply = client.get(net::join(&base, "health")).send().await.ok()?;
    reply.json::<Value>().await.ok()
}

/// Whether a Mantissa answers: Lumo's, or one the user started themselves on
/// its own port (never started a second time then, which the card's memory
/// couldn't hold). Where it was found is where the chat talks to it.
async fn serving(settings: &Settings) -> bool {
    let mut found = None;
    let up = if answers().await {
        true
    } else if starting_now() {
        false
    } else {
        for port in their_ports(settings) {
            let address = format!("http://127.0.0.1:{port}");
            if let Some(model) = mantissa_at(&address).await {
                found = Some((address, model));
                break;
            }
        }
        found.is_some()
    };
    let changed = {
        let mut at = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *at != found;
        if changed {
            if let Some((address, model)) = &found {
                crate::log::line(format!("[mantissa] one the user started answers at {address} with {model}: the chat talks to it there"));
            }
            *at = found;
        }
        changed
    };
    if changed {
        // Another server: what it can do is asked again.
        crate::local_models::forget_provider(PROVIDER);
    }
    up
}

/// Where the chat talks to Mantissa: Lumo's address, or the one the user's
/// own Mantissa was last found at.
pub fn url(settings: &Settings) -> String {
    if settings.mantissa_url.trim().is_empty() {
        return settings.mantissa_url.clone();
    }
    theirs().map(|(address, _)| address).unwrap_or_else(|| settings.mantissa_url.clone())
}

fn theirs() -> Option<(String, String)> {
    ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Where Mantissa answers, when it is on this computer and reads the photos of
/// a chat ahead (its image encoder is on the processor); never started for it.
pub async fn reads_ahead(settings: &Settings) -> Option<Url> {
    if settings.mantissa_url.trim().is_empty() || starting_now() || !serving(settings).await {
        return None;
    }
    let base = Url::parse(&url(settings)).ok().filter(net::is_loopback_url)?;
    let health = health_at(base.as_str()).await?;
    (health["read_ahead"] == true).then_some(base)
}

/// Mantissa as it is now, for Settings and the picker.
pub async fn status(settings: &Settings) -> Status {
    let found = install(&settings.mantissa_dir);
    let plan = plan(settings, &found);
    let installed = found.models.iter().any(|m| m.id == plan.model && m.ready);
    owned_ended();
    if let Some(r) = reload_now() {
        return Status { installed, state: "reloading", owned: r.owned, seconds: r.started.elapsed().as_secs(), outdated: false, model: QWEN4.into(), reload_to: r.to, error: String::new() };
    }
    let (mine, ready, seconds, config, model) = owned(|o| match o {
        Some(own) => (true, own.ready, own.started.elapsed().as_secs(), own.config.clone(), own.model.clone()),
        None => (false, false, 0, String::new(), String::new()),
    });
    let error = reload_failed();
    if mine && !ready {
        return Status { installed, state: "starting", owned: true, seconds, outdated: false, model, reload_to: 0, error };
    }
    let on = !settings.mantissa_url.trim().is_empty() && serving(settings).await;
    let mut outdated = on && mine && config != plan.wanted();
    if on && mine && !outdated && model == QWEN4 {
        // (the context isn't in what is compared: Mantissa reloads it in place, `set_qwen_context`)
        // A context in Qwen4's config that the running one doesn't have applies once it starts again.
        let saved = qwen_config_in(Path::new(settings.mantissa_dir.trim())).and_then(|p| read_json(&p)).and_then(|cfg| context_of(&cfg));
        let live = health_at(&address()).await.and_then(|h| h["max_context"].as_u64()).filter(|c| *c > 0);
        outdated = matches!((saved, live), (Some(s), Some(l)) if s != l);
    }
    // One the user started: the model it serves, which Settings names.
    let theirs = if on && !mine { theirs().map(|(_, model)| model) } else { None };
    let model = if on && mine { model } else { theirs.unwrap_or(plan.model) };
    Status { installed, state: if on { "on" } else { "off" }, owned: on && mine, seconds: 0, outdated, model, reload_to: 0, error }
}

/// Used now: Lumo doesn't stop it as idle yet.
pub fn touch() {
    owned(|o| {
        if let Some(own) = o {
            own.last_used = Instant::now();
        }
    });
}

/// Held while an answer is written with Mantissa: Lumo doesn't stop it under one.
pub struct Busy(bool);

pub fn busy() -> Busy {
    let held = owned(|o| match o {
        Some(own) => {
            own.busy += 1;
            own.last_used = Instant::now();
            true
        }
        None => false,
    });
    Busy(held)
}

impl Drop for Busy {
    fn drop(&mut self) {
        if !self.0 {
            return;
        }
        owned(|o| {
            if let Some(own) = o {
                own.busy = own.busy.saturating_sub(1);
                own.last_used = Instant::now();
            }
        });
    }
}

// ── Qwen4's context ───────────────────────────────────────────────────────────

/// The longest context Settings offers Qwen4 (mantissa.py QWEN4_CONTEXTS, the 1M it was trained for):
/// Mantissa's own Context size takes it up to there too (serve/models.py QWEN_TRAINED_CONTEXT).
const QWEN4_MAX_CONTEXT: u64 = 1_048_576;

/// Whether Qwen4 takes `context`: what Settings offers it, 4K to 1M.
fn qwen_takes(context: u64) -> bool {
    (MIN_CONTEXT..=QWEN4_MAX_CONTEXT).contains(&context)
}
/// How often Lumo asks how a reload goes, and how long it goes on asking a Mantissa that doesn't answer.
const RELOAD_POLL: Duration = Duration::from_secs(1);
const RELOAD_SILENCE: Duration = Duration::from_secs(60);

/// A reload of Qwen4 with another context that Mantissa runs now (`set_qwen_context`).
#[derive(Debug, Clone)]
struct Reload {
    /// Where that Mantissa answers.
    address: String,
    /// Lumo started it.
    owned: bool,
    /// The context it loads.
    to: u64,
    started: Instant,
}

static RELOAD: Mutex<Option<Reload>> = Mutex::new(None);
/// Why the last reload failed: Settings says it until the next change.
static RELOAD_FAILED: Mutex<String> = Mutex::new(String::new());

fn reload_now() -> Option<Reload> {
    RELOAD.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn reload_failed() -> String {
    RELOAD_FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_reload_failed(why: String) {
    *RELOAD_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = why;
}

/// "64K", "256K": a context as people say it (Settings' `size`).
fn size(tokens: u64) -> String {
    format!("{}K", (tokens + 512) / 1024)
}

/// A config's `--max-context`.
fn context_of(cfg: &Value) -> Option<u64> {
    arg_of(cfg, "--max-context").and_then(|c| c.trim().parse().ok())
}

/// Qwen4's config as Lumo compares it with the running one's: without its
/// context, which Mantissa changes in place (its dashboard's Context size, or
/// Settings here), nor what Mantissa notes of the setup's first settings then.
fn comparable(text: &str) -> String {
    let Ok(mut cfg) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { return text.to_string() };
    if let Some(args) = cfg["args"].as_array_mut() {
        if let Some(at) = args.iter().position(|a| a.as_str() == Some("--max-context")) {
            let end = (at + 2).min(args.len());
            args.drain(at..end);
        }
    }
    if let Some(installer) = cfg["installer"].as_object_mut() {
        installer.remove("as_set_up");
    }
    cfg.to_string()
}

/// `--max-context` in Qwen4's config, its other keys as they are, as Mantissa's own `_save_context` writes it.
fn write_context(path: &Path, context: u64) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut cfg: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let args = cfg["args"].as_array_mut().ok_or_else(|| t("Qwen4's config has no arguments: set it up again."))?;
    match args.iter().position(|a| a.as_str() == Some("--max-context")) {
        Some(at) if at + 1 < args.len() => args[at + 1] = json!(context.to_string()),
        _ => args.extend([json!("--max-context"), json!(context.to_string())]),
    }
    let mut out = Vec::new();
    let mut writer = serde_json::Serializer::with_formatter(&mut out, serde_json::ser::PrettyFormatter::with_indent(b" "));
    serde::Serialize::serialize(&cfg, &mut writer).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Where a Qwen4 that answers runs: Lumo's own (not while it starts), or one the user started. Whether Lumo started it.
async fn qwen_running(settings: &Settings) -> Option<(String, bool)> {
    if let Some((ready, model)) = owned(|o| o.as_ref().map(|own| (own.ready, own.model.clone()))) {
        return (ready && model == QWEN4).then(address).map(|a| (a, true));
    }
    if settings.mantissa_url.trim().is_empty() || !serving(settings).await {
        return None;
    }
    let at = theirs().map(|(address, _)| address).unwrap_or_else(address);
    let model = mantissa_at(&at).await?;
    model.eq_ignore_ascii_case(QWEN4).then_some((at, false))
}

/// Qwen4's context for Settings: the one it runs with, else the one its config starts it with.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QwenContext {
    /// A Qwen4 answers now, so a change reloads it.
    pub running: bool,
    /// Its context now (0: not known).
    pub context: u64,
    /// How long its last load took, in seconds, as Mantissa measured it (0: not known).
    pub load_seconds: u64,
}

pub async fn qwen_context(settings: &Settings) -> QwenContext {
    let saved = qwen_config_in(Path::new(settings.mantissa_dir.trim())).and_then(|p| read_json(&p)).and_then(|cfg| context_of(&cfg)).unwrap_or(0);
    if reload_now().is_some() {
        return QwenContext { running: true, context: saved, load_seconds: 0 };
    }
    let Some((at, _)) = qwen_running(settings).await else {
        return QwenContext { running: false, context: saved, load_seconds: 0 };
    };
    let info = context_info(&at, settings).await;
    let live = info.as_ref().and_then(|i| i["context"].as_u64()).filter(|c| *c > 0);
    let load = info.as_ref().and_then(|i| i["load_s"].as_f64()).map_or(0, |s| s.round().max(0.0) as u64);
    QwenContext { running: true, context: live.unwrap_or(saved), load_seconds: load }
}

/// A request to that Mantissa, with the key Qwen4's config asks for.
fn to_mantissa(client: reqwest::RequestBuilder, settings: &Settings) -> reqwest::RequestBuilder {
    match key(settings) {
        Some(k) => client.bearer_auth(k),
        None => client,
    }
}

/// `GET /api/context` there: the context, the last load's seconds, a reload's state.
async fn context_info(address: &str, settings: &Settings) -> Option<Value> {
    let base = Url::parse(address).ok()?;
    let client = net::client(&base, Duration::from_secs(3)).ok()?;
    let reply = to_mantissa(client.get(net::join(&base, "api/context")), settings).send().await.ok()?;
    if !reply.status().is_success() {
        return None;
    }
    reply.json::<Value>().await.ok()
}

/// Settings → Local models → Mantissa → Qwen4's Context. A Qwen4 that runs
/// (Lumo's or the user's own) is reloaded in place with `context`, as
/// Mantissa's own Context size does it (`POST /api/context`): after the answer
/// it writes, its requests waiting meanwhile, and saved into its config once it
/// is up, so the next start keeps it; Lumo follows it (`follow_reload`). Off,
/// or running Inkling, Lumo writes it into Qwen4's config, which its next start
/// reads. Whether it reloads now.
pub async fn set_qwen_context(app: &AppHandle, settings: &Settings, context: u64) -> Result<bool, String> {
    let dir = Path::new(settings.mantissa_dir.trim());
    let path = qwen_config_in(dir).ok_or_else(|| t("Qwen4 isn't set up yet: Set up prepares it."))?;
    if !qwen_takes(context) {
        return Err(t("Mantissa doesn't take this context."));
    }
    if reload_now().is_some() {
        return Err(t("Mantissa is already reloading the model."));
    }
    if starting_now() {
        return Err(t("Mantissa is starting: change it once it's on."));
    }
    set_reload_failed(String::new());
    let Some((at, mine)) = qwen_running(settings).await else {
        write_context(&path, context)?;
        crate::log::line(format!("[mantissa] Qwen4's context is {context} from its next start"));
        return Ok(false);
    };
    let base = Url::parse(&at).map_err(|e| e.to_string())?;
    let client = net::client(&base, Duration::from_secs(10))?;
    let reply = to_mantissa(client.post(net::join(&base, "api/context")), settings)
        .json(&json!({ "max_context": context }))
        .send()
        .await
        .map_err(|e| tf("Mantissa didn't answer: {error}", &[("error", &e.to_string())]))?;
    let code = reply.status();
    if code == reqwest::StatusCode::NOT_FOUND {
        // A Mantissa from before its Context size: Lumo's own takes it from its config when it starts again.
        if mine {
            write_context(&path, context)?;
            return Ok(false);
        }
        return Err(t("This Mantissa can't reload the model by itself: update it, or start it again."));
    }
    if !code.is_success() {
        let body = reply.json::<Value>().await.unwrap_or_default();
        let why = body["error"]["message"].as_str().map(str::to_string).unwrap_or_else(|| code.to_string());
        return Err(tf("Mantissa didn't reload the model: {error}", &[("error", &why)]));
    }
    crate::log::line(format!("[mantissa] reloading Qwen4 with a {context}-token context at {at}"));
    touch();
    *RELOAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Reload { address: at, owned: mine, to: context, started: Instant::now() });
    follow_reload(app.clone());
    Ok(true)
}

/// Follows the reload until Mantissa says it is done or failed: its seconds to
/// Settings and the picker, then what the model can do asked again.
fn follow_reload(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut silent_since: Option<Instant> = None;
        loop {
            let Some(r) = reload_now() else { return };
            emit(&app, Status { installed: true, state: "reloading", owned: r.owned, seconds: r.started.elapsed().as_secs(), outdated: false, model: QWEN4.into(), reload_to: r.to, error: String::new() });
            tokio::time::sleep(RELOAD_POLL).await;
            touch();
            let settings = crate::settings::load();
            let ended = r.owned && owned(|o| o.is_none());
            let info = if ended { None } else { context_info(&r.address, &settings).await };
            let reload = info.as_ref().map(|i| i["reload"].clone()).unwrap_or(Value::Null);
            let failed = match reload["state"].as_str() {
                Some("done") => Some(String::new()),
                Some("failed") => {
                    // (Mantissa's own words, for the log; Settings says what the user sees of it)
                    crate::log::line(format!("[mantissa] {}", reload["error"].as_str().unwrap_or_default()));
                    let back = reload["context"].as_u64().or(reload["from"].as_u64()).unwrap_or(0);
                    Some(tf("Qwen4 didn't start with {size} of context, so it's back at {old}.", &[("size", &size(r.to)), ("old", &size(back))]))
                }
                _ if ended => Some(t("Mantissa stopped while it reloaded the model.")),
                Some(_) => {
                    silent_since = None;
                    None
                }
                None => {
                    let since = *silent_since.get_or_insert_with(Instant::now);
                    (since.elapsed() > RELOAD_SILENCE || r.started.elapsed() > START_LIMIT).then(|| t("Mantissa stopped answering while it reloaded the model."))
                }
            };
            let Some(why) = failed else { continue };
            *RELOAD.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if why.is_empty() {
                crate::log::line(format!("[mantissa] Qwen4 runs with a {}-token context now, after {} s", r.to, r.started.elapsed().as_secs()));
            } else {
                crate::log::line(format!("[mantissa] the reload with a {}-token context failed: {why}", r.to));
                set_reload_failed(why);
            }
            // Another context: what the model can do (its context) is asked again.
            crate::local_models::forget_provider(PROVIDER);
            emit(&app, status(&settings).await);
            return;
        }
    });
}

// ── Starting it ───────────────────────────────────────────────────────────────

/// Before the chat talks to Mantissa: started when "Start and stop it by
/// itself" is on and it doesn't answer, and started again when Settings or
/// the model picked changed since (not under an answer). `tick` hears each
/// second of a start ("starting") or of a reload of the context ("reloading").
pub async fn ensure(app: &AppHandle, settings: &Settings, mut tick: impl FnMut(&'static str, u64)) -> Result<(), String> {
    if settings.mantissa_url.trim().is_empty() {
        return Ok(());
    }
    touch();
    // Qwen4 reloading with another context: the question waits for it, its seconds said.
    while let Some(r) = reload_now() {
        tick("reloading", r.started.elapsed().as_secs());
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let tick = move |seconds| tick("starting", seconds);
    if !settings.mantissa_auto_start {
        // Not started by Lumo: one the user started may answer on its own port.
        serving(settings).await;
        return Ok(());
    }
    start(app, settings, false, tick).await
}

/// Settings → "Start now", or "Restart" with the settings of now.
pub async fn start_now(app: &AppHandle, settings: &Settings) -> Result<(), String> {
    if settings.mantissa_url.trim().is_empty() {
        return Err(t("Connect Mantissa in Settings → Local models first."));
    }
    start(app, settings, true, |_| {}).await
}

/// Lumo's server was started and doesn't answer yet.
fn starting_now() -> bool {
    owned(|o| o.as_ref().is_some_and(|own| !own.ready))
}

/// Lumo's server runs with another config than `wanted`, and writes no answer now.
fn idle_and_outdated(wanted: &str) -> bool {
    owned(|o| o.as_ref().is_some_and(|own| own.ready && own.busy == 0 && own.config != wanted))
}

async fn start(app: &AppHandle, settings: &Settings, asked: bool, mut tick: impl FnMut(u64)) -> Result<(), String> {
    let found = install(&settings.mantissa_dir);
    if picked(settings, &found) == QWEN4 {
        let dir = PathBuf::from(settings.mantissa_dir.trim());
        let _ = tauri::async_runtime::spawn_blocking(move || dflash2_by_default(&dir)).await;
    }
    let plan = plan(settings, &found);
    let wanted = plan.wanted();
    if idle_and_outdated(&wanted) {
        crate::log::line(format!("[mantissa] the settings or the model changed: starting it again with {}", plan.model));
        stop_owned(app).await;
    }
    if !starting_now() && serving(settings).await {
        return Ok(());
    }
    let _one = if let Ok(one) = STARTING.try_lock() {
        one
    } else {
        let began = owned(|o| o.as_ref().map(|own| own.started)).unwrap_or_else(Instant::now);
        waiting(STARTING.lock(), began, &mut tick).await
    };
    if serving(settings).await {
        return Ok(());
    }
    owned_ended();
    let dir = PathBuf::from(settings.mantissa_dir.trim());
    let not_ready = if !found.ready {
        Some(found.missing.clone())
    } else {
        found.models.iter().find(|m| m.id == plan.model).filter(|m| !m.ready).map(|m| format!("{}: {}", m.label, m.missing))
    };
    if let Some(missing) = not_ready {
        // Not ready, and not asked from Settings: the chat says what it always says of a server that doesn't answer.
        return if asked { Err(missing) } else { Ok(()) };
    }
    if owned(|o| o.is_none()) {
        let child = spawn(&dir, &plan).map_err(|e| {
            crate::log::line(format!("[mantissa] start: {e}"));
            tf("Lumo couldn't start Mantissa: {error}", &[("error", &e.to_string())])
        })?;
        crate::log::line(format!("[mantissa] {} started on port {PORT} (pid {})", plan.model, child.id()));
        let model = plan.model.clone();
        owned(|o| *o = Some(Owned { child, started: Instant::now(), ready: false, last_used: Instant::now(), busy: 0, model, config: wanted }));
    }
    // Left before it answers (Stop on the question that asked for it), the server goes on starting: it is followed all the same.
    let _left = Left { app: app.clone(), model: plan.model.clone() };
    until_up(app, &plan.model, tick).await
}

/// Held by whoever waits for the server Lumo is starting. Dropped before it
/// answers, the wait goes on by itself: the server would never be said on,
/// nor be stopped once idle, with nobody left to see it up.
struct Left {
    app: AppHandle,
    model: String,
}

impl Drop for Left {
    fn drop(&mut self) {
        // Up, ended or stopped: the wait came to its end.
        if !starting_now() {
            return;
        }
        let (app, model) = (self.app.clone(), self.model.clone());
        tauri::async_runtime::spawn(async move {
            let _one = STARTING.lock().await;
            // Another question may have waited for it meanwhile.
            if starting_now() {
                let _ = until_up(&app, &model, |_| {}).await;
            }
        });
    }
}

/// Waits for Lumo's server to answer, with `model` when it doesn't say which
/// it runs. `tick` hears each second of the start.
async fn until_up(app: &AppHandle, model: &str, mut tick: impl FnMut(u64)) -> Result<(), String> {
    let model = owned(|o| o.as_ref().map(|own| own.model.clone())).unwrap_or_else(|| model.to_string());
    let began = owned(|o| o.as_ref().map(|own| own.started)).unwrap_or_else(Instant::now);
    let mut said = began.elapsed().as_secs();
    tick(said);
    emit(app, status_of("starting", true, said, &model));
    loop {
        let up = ticking(
            async move {
                tokio::time::sleep(START_POLL).await;
                answers().await
            },
            began,
            &mut said,
            |seconds| {
                tick(seconds);
                emit(app, status_of("starting", true, seconds, &model));
            },
        )
        .await;
        if !up && owned_ended() {
            crate::log::line("[mantissa] ended while starting");
            emit(app, status_of("off", false, 0, &model));
            return Err(ended_why());
        }
        if up {
            owned(|o| {
                if let Some(own) = o {
                    own.ready = true;
                    own.last_used = Instant::now();
                }
            });
            crate::log::line(format!("[mantissa] answering after {} s", began.elapsed().as_secs()));
            // Asked while it was starting, Mantissa said nothing of its model: asked again now.
            crate::local_models::forget_provider(PROVIDER);
            // Started without a console, Mantissa's processes are background work to
            // Windows, throttled onto the slow cores: full speed for all of them
            // (the engine and the image encoder are up by now).
            let mut at_full = 0;
            if let Some(pid) = owned(|o| o.as_ref().map(|own| own.child.id())) {
                at_full = crate::platform::full_speed_tree(pid);
                crate::log::line(format!("[mantissa] {at_full} processes at full speed"));
            }
            emit(app, status_of("on", true, 0, &model));
            watch_idle(app.clone(), at_full);
            return Ok(());
        }
        if began.elapsed() > START_LIMIT {
            crate::log::line("[mantissa] gave up starting");
            stop_owned(app).await;
            return Err(tf("Mantissa didn't start within 10 minutes. Its log says why: {path}", &[("path", &path_str(&log_path()))]));
        }
    }
}

/// Why the server ended while starting: the last lines of its log that say something.
fn ended_why() -> String {
    let log = std::fs::read_to_string(log_path()).unwrap_or_default();
    let last = last_words(&log);
    let path = path_str(&log_path());
    if last.is_empty() {
        tf("Mantissa stopped while starting. Its log is in {path}", &[("path", &path)])
    } else {
        tf("Mantissa stopped while starting: {why}. The whole log is in {path}", &[("why", &last), ("path", &path)])
    }
}

/// The last line of a log that says something, as an error, short.
fn last_words(log: &str) -> String {
    let line = log
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("Traceback") && !l.starts_with("File \"") && !l.starts_with("^"))
        .unwrap_or_default();
    let line = line.trim_end_matches('.');
    if line.chars().count() > 240 {
        format!("{}…", line.chars().take(240).collect::<String>())
    } else {
        line.to_string()
    }
}

/// Mantissa's logs in Lumo's folder, each emptied when Lumo starts it: the
/// server's and Inkling's engine's own ("log" in its config).
const LOGS: [&str; 2] = ["server.log", "engine.log"];

/// Before a start: each log of the run before is kept as
/// `<name>.previous.log`, so what slowed or stopped Mantissa last time is
/// still there after the restart that followed (one run back, no more).
fn keep_last_logs(dir: &Path) {
    for name in LOGS {
        let log = dir.join(name);
        if !std::fs::metadata(&log).is_ok_and(|m| m.is_file() && m.len() > 0) {
            continue;
        }
        let previous = dir.join(name.replace(".log", ".previous.log"));
        let _ = std::fs::remove_file(&previous);
        if let Err(e) = std::fs::rename(&log, &previous) {
            crate::log::line(format!("[mantissa] keeping the last {name}: {e}"));
        }
    }
}

/// `serve/server.py` with the model's config, on this computer only, with no window.
fn spawn(dir: &Path, plan: &Plan) -> std::io::Result<Child> {
    let python = python_in(dir).ok_or_else(|| std::io::Error::other(t("Python isn't found: neither the folder's .venv nor a Python on PATH.")))?;
    std::fs::create_dir_all(data_dir())?;
    keep_last_logs(&data_dir());
    if plan.write {
        std::fs::write(&plan.path, &plan.text)?;
    }
    let log = std::fs::File::create(log_path())?;
    // (the server appends to it: emptied here, it holds this run only)
    std::fs::File::create(engine_log_path())?;
    let mut cmd = Command::new(python);
    cmd.args(["-X", "utf8"])
        .arg(dir.join(SERVER))
        .args(["--engine", "mantissa", "--config"])
        .arg(&plan.path)
        .args(["--host", "127.0.0.1", "--port", &PORT.to_string(), "--fit-max-tokens"])
        .current_dir(dir)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        // A key in the user's environment would lock Lumo out of its own
        // server (`--api-key` defaults to it): Lumo's Mantissa, on this
        // computer only, takes none (a key in Qwen4's config is sent: `key`).
        .env_remove("MANTISSA_API_KEY")
        .env_remove(crate::migrate::OLD_ENGINE_KEY_VAR)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    platform::no_console(&mut cmd);
    let child = cmd.spawn()?;
    // Ends with Lumo even when Lumo itself doesn't get to stop it: no server
    // left holding the card's memory that no Lumo knows.
    if !platform::end_with_lumo(&child) {
        crate::log::line("[mantissa] not in Lumo's job: a crash of Lumo would leave it running");
    }
    Ok(child)
}

// ── Setting a model up ────────────────────────────────────────────────────────

/// Settings → Local models → Mantissa → Set up (Qwen4) or Download (Inkling):
/// Mantissa's own tools, in a window of their own where they say what they
/// download and ask before they do. Lumo's server stops first: the setup
/// measures the card. Settings looks at the folder again when it is done.
pub async fn setup(app: &AppHandle, settings: &Settings, model: &str, quant: Option<&str>, context: Option<u64>) -> Result<(), String> {
    let dir = PathBuf::from(settings.mantissa_dir.trim());
    let found = install(&settings.mantissa_dir);
    if !found.ready {
        return Err(found.missing);
    }
    let mut cmd = match model {
        QWEN4 => qwen_setup(&found, quant, context)?,
        INKLING => inkling_download(settings, &dir, &found)?,
        _ => return Err(t("Mantissa doesn't run this model.")),
    };
    stop_owned(app).await;
    cmd.current_dir(&dir);
    platform::new_console(&mut cmd);
    crate::log::line(format!("[mantissa] setting {model} up in a window of its own"));
    cmd.spawn().map(|_| ()).map_err(|e| tf("Lumo couldn't start Mantissa: {error}", &[("error", &e.to_string())]))
}

/// Qwen4's setup: START-MANTISSA.bat --setup, with the files and the context
/// picked in Settings, not started at the end (Lumo starts it). The window stays.
fn qwen_setup(found: &Install, quant: Option<&str>, context: Option<u64>) -> Result<Command, String> {
    if !found.setup {
        return Err(t("This folder has no START-MANTISSA.bat: Qwen4's setup runs from a clone of Mantissa."));
    }
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/k", SETUP, "--setup", "--no-start"]);
    if let Some(q) = quant.filter(|q| found.quants.iter().any(|k| k.key == *q)) {
        cmd.args(["--qwen-quant", q]);
    }
    if let Some(c) = context.filter(|c| *c > 0) {
        cmd.args(["--context", &c.to_string()]);
    }
    Ok(cmd)
}

/// Inkling's files that are missing, downloaded by the folder's own Python
/// (huggingface_hub, as Mantissa's starter does), then its tokenizer files:
/// a script in Lumo's folder, which says what it downloads and asks first.
fn inkling_download(settings: &Settings, dir: &Path, found: &Install) -> Result<Command, String> {
    if !found.download {
        return Err(t("This folder can't download Inkling: its Python or tools/strata_tokenizer.py isn't there."));
    }
    let python = python_in(dir).unwrap_or_default();
    let models = downloads_dir(dir);
    let weights = weights_path(dir);
    let mut files: Vec<(&str, &str, &str)> = Vec::new();
    if find_model_file(dir, WEIGHTS).is_none() {
        files.push((WEIGHTS_REPO, WEIGHTS, "17.6 GB"));
    }
    if !found.drafter && settings.mantissa_drafter && full_card(settings) {
        files.push((DRAFTER_REPO, DRAFTER, "0.6 GB"));
    }
    if vision_in(dir).is_some() && find_model_file(dir, MMPROJ).is_none() {
        files.push((WEIGHTS_REPO, MMPROJ, "0.9 GB"));
    }
    let tokenizer = tokenizer_in(dir).is_none().then(|| tokenizer_out(dir, &weights));
    let script = inkling_script(&python, dir, &models, &weights, &files, tokenizer.as_deref())?;
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let path = data_dir().join("inkling-download.cmd");
    std::fs::write(&path, script).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("cmd.exe");
    cmd.arg("/k").arg(&path);
    Ok(cmd)
}

/// The download script: paths go through `set "NAME=…"`, which takes any
/// character a folder may have but `%` and `"`, refused here.
/// `tokenizer`: the folder its tokenizer files are written in (`ik2`), when they are missing.
fn inkling_script(python: &Path, dir: &Path, models: &Path, weights: &Path, files: &[(&str, &str, &str)], tokenizer: Option<&Path>) -> Result<String, String> {
    let paths = [python, dir, models, weights, tokenizer.unwrap_or(dir)];
    if paths.iter().any(|p| p.to_string_lossy().contains(['%', '"', '\r', '\n'])) {
        return Err(t("A folder's name has a % or a quote, which this download can't take: download Inkling as Mantissa's guide says."));
    }
    let mut s = String::from("@echo off\r\ntitle Inkling 2 Mini for Mantissa\r\nsetlocal\r\n");
    s += &format!(
        "set \"PY={}\"\r\nset \"DIR={}\"\r\nset \"MODELS={}\"\r\nset \"WEIGHTS={}\"\r\nset \"TOK={}\"\r\n",
        path_str(python),
        path_str(dir),
        path_str(models),
        path_str(weights),
        path_str(tokenizer.unwrap_or(&dir.join("ik2")))
    );
    s += "cd /d \"%DIR%\"\r\necho.\r\necho  Inkling 2 Mini for Mantissa, in %DIR%\r\necho.\r\n";
    if files.is_empty() && tokenizer.is_none() {
        s += "echo  Everything is already there: go back to Lumo.\r\nexit /b 0\r\n";
        return Ok(s);
    }
    for (repo, file, size) in files {
        s += &format!("echo    {file} ({size}) from huggingface.co/{repo}\r\n");
    }
    if !files.is_empty() {
        s += "echo  into %MODELS%\r\n";
    }
    if tokenizer.is_some() {
        s += "echo  then the tokenizer files, made from the model file into %TOK%\\tokenizer\r\n";
    }
    s += "echo.\r\nset \"OK=\"\r\nset /p \"OK= Go ahead? [y/N] \"\r\n";
    s += "if /i not \"%OK%\"==\"y\" if /i not \"%OK%\"==\"yes\" if /i not \"%OK%\"==\"s\" if /i not \"%OK%\"==\"si\" (\r\n  echo  Nothing downloaded.\r\n  exit /b 1\r\n)\r\n";
    for (repo, file, _) in files {
        s += &format!(
            "echo.\r\necho  {file}...\r\n\"%PY%\" -X utf8 -c \"import os; from huggingface_hub import hf_hub_download; hf_hub_download('{repo}', '{file}', local_dir=os.environ['MODELS'])\" || goto failed\r\n"
        );
    }
    if tokenizer.is_some() {
        s += &format!(
            "echo.\r\necho  The tokenizer files...\r\n\"%PY%\" -X utf8 {} --gguf \"%WEIGHTS%\" --out \"%TOK%\" --chat-template {} --check || goto failed\r\n",
            TOKENIZER_TOOL.replace('/', "\\"),
            CHAT_TEMPLATE.replace('/', "\\")
        );
    }
    s += "echo.\r\necho  Done: go back to Lumo, Inkling 2 Mini is ready.\r\nexit /b 0\r\n:failed\r\necho.\r\necho  It stopped: what it says above is why.\r\nexit /b 1\r\n";
    Ok(s)
}

// ── Stopping it ───────────────────────────────────────────────────────────────

fn idle_limit(stop_after: &str) -> Option<Duration> {
    stop_after.parse::<u64>().ok().filter(|m| *m > 0).map(|m| Duration::from_secs(m * 60))
}

/// While Lumo's Mantissa runs: stopped once idle for "Stop after". Its
/// processes are kept at full speed (`at_full` of them so far): an engine
/// Mantissa starts again after it ended is a new process, background work to
/// Windows again, and would answer at a third of its speed.
fn watch_idle(app: AppHandle, mut at_full: usize) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(IDLE_POLL).await;
            if owned_ended() {
                emit(&app, status_of("off", false, 0, ""));
                return;
            }
            if let Some(pid) = owned(|o| o.as_ref().map(|own| own.child.id())) {
                let now = crate::platform::full_speed_tree(pid);
                if now != at_full {
                    crate::log::line(format!("[mantissa] {now} processes at full speed (were {at_full})"));
                    at_full = now;
                }
            }
            let Some(limit) = idle_limit(&crate::settings::load().mantissa_stop_after) else {
                if owned(|o| o.is_none()) {
                    return;
                }
                continue;
            };
            let idle = owned(|o| o.as_ref().map(|own| own.busy == 0 && own.last_used.elapsed() >= limit));
            match idle {
                None => return,
                Some(true) => {
                    crate::log::line("[mantissa] idle: stopping");
                    stop_owned(&app).await;
                    return;
                }
                Some(false) => {}
            }
        }
    });
}

/// Stops the Mantissa Lumo started, with its engine. One the user opened is left alone.
pub async fn stop_owned(app: &AppHandle) -> bool {
    let Some(mut own) = owned(Option::take) else { return false };
    // A reload of its context ends with it.
    {
        let mut reload = RELOAD.lock().unwrap_or_else(|e| e.into_inner());
        if reload.as_ref().is_some_and(|r| r.owned) {
            *reload = None;
        }
    }
    let model = own.model.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || crate::claude_code::kill_tree(&mut own.child)).await;
    emit(app, status_of("off", false, 0, &model));
    true
}

/// Lumo quits: its Mantissa goes too, unless "Stop after" is Never.
pub fn on_exit(settings: &Settings) {
    let Some(mut own) = owned(Option::take) else { return };
    if settings.mantissa_stop_after == "never" {
        platform::let_job_outlive_lumo();
        crate::log::line("[mantissa] left running (never stopped)");
        return;
    }
    crate::claude_code::kill_tree(&mut own.child);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_finds_a_model_file_by_name_whole_and_skips_windows_folders() {
        let base = std::env::temp_dir().join(format!("lumo-mantissa-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let deep = base.join("Users").join("me").join(".cache").join("huggingface").join("hub").join("snapshots").join("abc");
        let skipped = base.join("Windows").join("models");
        for d in [&deep, &skipped] {
            std::fs::create_dir_all(d).unwrap();
        }
        // (a sparse file: its length, no room taken)
        let big = |p: PathBuf, len: u64| std::fs::File::create(p).unwrap().set_len(len).unwrap();
        big(skipped.join(MMPROJ), 200_000_000);
        big(deep.join(MMPROJ), 200_000_000);
        big(deep.join(DRAFTER), 1_000);
        let found = scan(vec![base.clone()], &[MMPROJ, DRAFTER], Duration::from_secs(30));
        assert_eq!(found, vec![(MMPROJ, deep.join(MMPROJ))], "the drafter cut short isn't whole; Windows' folder is left");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn automatic_follows_the_pc_s_card_and_a_card_picked_wins() {
        assert_eq!(card_gb_in("24564\n"), Some(24));
        assert_eq!(card_gb_in("8188\n16376\n"), Some(16), "the largest card");
        assert_eq!(card_gb_in("[N/A]\n"), None);
        assert!(full_card_of("", Some(24)));
        assert!(!full_card_of("", Some(16)), "below 23 GB plug and play fits Inkling, no drafter");
        assert!(!full_card_of("", None), "no NVIDIA card: as a small one");
        assert!(!full_card_of("8", Some(24)) && full_card_of("24", Some(8)), "a card picked wins");
    }

    fn wanted_for_tests(settings: &Settings) -> String {
        plan(settings, &install(&settings.mantissa_dir)).wanted()
    }

    fn with(vram: &str, ctx: u64, drafter: bool) -> Settings {
        Settings { mantissa_vram: vram.into(), mantissa_context: ctx, mantissa_drafter: drafter, ..Settings::default() }
    }

    #[test]
    fn the_context_is_the_one_picked_up_to_1m_else_what_the_card_holds() {
        assert_eq!(context(&with("24", 0, true)), 262_144, "unpicked: the drafter takes room");
        assert_eq!(context(&with("24", 0, false)), 344_064);
        assert_eq!(context(&with("24", 32_768, true)), 32_768);
        assert_eq!(context(&with("8", 0, false)), 131_072, "unpicked: the most a smaller card holds");
        assert_eq!(context(&with("16", 131_072, false)), 131_072);
        assert_eq!(context(&with("8", 1_048_576, false)), 1_048_576, "1M on any card, as Mantissa offers it");
        assert_eq!(context(&with("24", 2_000_000, true)), 1_048_576, "1M at most");
        assert_eq!(context(&with("12", 1, false)), 4_096);
    }

    #[test]
    fn qwen4_takes_every_context_settings_offers_it_up_to_1m() {
        // (Settings' QWEN4_CONTEXTS: 512K came back as "Mantissa doesn't take this context." at a 256K limit)
        for n in [16_384, 32_768, 65_536, 131_072, 262_144, 524_288, 1_048_576] {
            assert!(qwen_takes(n), "{n}");
        }
        assert!(!qwen_takes(1_048_577), "past the 1M it was trained for");
        assert!(!qwen_takes(1_024), "under the least Lumo asks for");
    }

    fn touch_file(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }

    /// A clone of Mantissa set up for Inkling (and Qwen4 with `qwen`).
    fn fake_mantissa(name: &str, drafter: bool, vision: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumo-mantissa-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in [SERVER, "mantissa.py", SETUP, TOKENIZER_TOOL, "build/mantissa-ik2.exe", ".venv/Scripts/python.exe"] {
            touch_file(&dir.join(f));
        }
        touch_file(&dir.join("models").join(WEIGHTS));
        std::fs::create_dir_all(dir.join(TOKENIZER)).unwrap();
        if drafter {
            touch_file(&dir.join("models").join(DRAFTER));
        }
        if vision {
            touch_file(&dir.join("build-vision-ik2/bin/mantissa-vision.exe"));
            touch_file(&dir.join("models").join(MMPROJ));
        }
        dir
    }

    /// The folder set_up_qwen puts Qwen4's pack in: beside the test's own, so tests run side by side never share it.
    fn qwen_data(dir: &Path) -> PathBuf {
        dir.with_file_name(format!("{}-data", dir.file_name().unwrap().to_string_lossy()))
    }

    /// Qwen4 as Mantissa's setup leaves it: its config, its pack, its tokenizer, its engine.
    fn set_up_qwen(dir: &Path, quant: &str, ctx: u64) {
        let pack = qwen_data(dir).join("models").join(format!("Qwen4-35B-A3B-{quant}")).join("pack");
        std::fs::create_dir_all(pack.join("tokenizer")).unwrap();
        touch_file(&pack.join("tokenizer/vocab.json"));
        touch_file(&dir.join("build/mantissa.exe"));
        let cfg = json!({
            "exe": path_str(&dir.join("build/mantissa.exe")),
            "args": ["--pack", path_str(&pack), "--max-context", ctx.to_string()],
            "tokenizer": path_str(&pack.join("tokenizer")),
            "model_name": QWEN4,
            "installer": { "family": "qwen", "quant": format!("Qwen4-35B-A3B-{quant}"), "qwen_quant": "qwen4-35b" },
            "api_key": "k1,k2",
        });
        std::fs::write(dir.join(QWEN_CONFIG), format!("\u{feff}{cfg}")).unwrap();
    }

    #[test]
    fn lumo_follows_mantissa_where_it_is_installed() {
        let dir = fake_mantissa("follow", false, false);
        let found = path_str(&dir);
        let gone = "C:\\gone\\mantissa".to_string();
        // Connected to a folder that is gone (a clone the installer replaced): the one installed instead, still connected.
        let mut s = Settings { mantissa_dir: gone.clone(), mantissa_url: address(), ..Default::default() };
        assert!(follow(&mut s, &found));
        assert_eq!((s.mantissa_dir.as_str(), s.mantissa_url.as_str()), (found.as_str(), address().as_str()));
        assert!(!follow(&mut s, &found), "already there: nothing to save");
        // Not connected, its folder gone: the one installed, connected, the model picked before kept.
        let mut s = Settings { mantissa_dir: gone, ..Default::default() };
        s.chat_models.insert(PROVIDER.into(), QWEN4.into());
        assert!(follow(&mut s, &found));
        assert_eq!((s.mantissa_dir.as_str(), s.mantissa_url.as_str()), (found.as_str(), address().as_str()));
        assert_eq!(s.chat_models.get(PROVIDER).map(String::as_str), Some(QWEN4));
        // Never named: connected, with a model the chat can run, as Connect does.
        let mut s = Settings::default();
        assert!(follow(&mut s, &found));
        assert_eq!((s.mantissa_dir.as_str(), s.mantissa_url.as_str()), (found.as_str(), address().as_str()));
        assert_eq!(s.chat_models.get(PROVIDER).map(String::as_str), Some(INKLING));
        // A Mantissa that can't run: only its folder, offered by Connect; not connected.
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Settings::default();
        assert!(follow(&mut s, &found));
        assert_eq!(s.mantissa_dir, found);
        assert!(s.mantissa_url.is_empty());
    }

    #[test]
    fn a_folder_says_what_it_lacks_first() {
        assert!(!install("").ready);
        let dir = fake_mantissa("lacks", false, false);
        let found = install(&path_str(&dir));
        assert!(found.ready, "{}", found.missing);
        let ink = &found.models[0];
        assert!(ink.ready, "{}", ink.missing);
        assert!(!found.drafter && !found.vision);
        assert!(found.setup && found.download);
        std::fs::remove_file(dir.join("models").join(WEIGHTS)).unwrap();
        let ink = &install(&path_str(&dir)).models[0];
        assert!(!ink.ready);
        assert!(ink.missing.contains(WEIGHTS), "{}", ink.missing);
        std::fs::remove_file(dir.join("build/mantissa-ik2.exe")).unwrap();
        assert!(install(&path_str(&dir)).models[0].missing.contains("engine"));
        // A folder of another engine: not Mantissa's.
        std::fs::remove_file(dir.join("mantissa.py")).unwrap();
        let other = install(&path_str(&dir));
        assert!(!other.ready && other.missing.contains("Mantissa"), "{}", other.missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_release_s_layout_and_an_engine_built_before_the_rename_are_found() {
        let dir = std::env::temp_dir().join(format!("lumo-mantissa-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in [SERVER, "mantissa_start.py", "bin/mantissa-ik2.exe", "python/python.exe", TOKENIZER_TOOL] {
            touch_file(&dir.join(f));
        }
        touch_file(&dir.join("models").join(WEIGHTS));
        std::fs::create_dir_all(dir.join(TOKENIZER)).unwrap();
        let found = install(&path_str(&dir));
        assert!(found.ready && found.models[0].ready, "{:?}", found);
        assert!(!found.setup, "no START-MANTISSA.bat in the release");
        assert_eq!(python_in(&dir).unwrap(), dir.join("python/python.exe"));
        std::fs::remove_file(dir.join("bin/mantissa-ik2.exe")).unwrap();
        let old = crate::migrate::old_engine_exe("mantissa-ik2").unwrap();
        touch_file(&dir.join(format!("build/{old}.exe")));
        assert!(install(&path_str(&dir)).models[0].ready);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn qwen4_is_ready_once_set_up_with_its_quant_and_context() {
        let dir = fake_mantissa("qwen", false, false);
        let qwen4 = &install(&path_str(&dir)).models[1];
        assert!(!qwen4.ready && qwen4.missing.contains("Set up"), "{}", qwen4.missing);
        set_up_qwen(&dir, "UD-IQ4_XS", 65_536);
        let qwen4 = &install(&path_str(&dir)).models[1];
        assert!(qwen4.ready, "{}", qwen4.missing);
        assert_eq!(qwen4.label, "Qwen4-35B-A3B · UD-IQ4_XS");
        assert_eq!((qwen4.quant.as_str(), qwen4.context), ("UD-IQ4_XS", 65_536));
        // Picked in the chat: Lumo starts the setup's config as it is, and sends its key.
        let mut s = Settings { mantissa_dir: path_str(&dir), ..Settings::default() };
        s.chat_models.insert(PROVIDER.into(), QWEN4.into());
        let plan = plan(&s, &install(&s.mantissa_dir));
        assert!(!plan.write && plan.path == dir.join(QWEN_CONFIG));
        assert_eq!(key(&s).as_deref(), Some("k1"));
        // Another model picked: another server.
        let before = wanted_for_tests(&s);
        s.chat_models.insert(PROVIDER.into(), INKLING.into());
        assert_ne!(wanted_for_tests(&s), before);
        assert_eq!(key(&s), None);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(qwen_data(&dir));
    }

    #[test]
    fn the_setup_offers_the_quants_its_manifests_list() {
        let dir = fake_mantissa("quants", false, false);
        std::fs::create_dir_all(dir.join(QWEN_MANIFESTS)).unwrap();
        let manifest = |quant: &str, a: u64, b: u64| json!({ "quant": quant, "experts_gib": 16.2, "files": { "1.gguf": [a, "x"], "2.gguf": [b, "y"] } }).to_string();
        std::fs::write(dir.join(QWEN_MANIFESTS).join("download_qwen4_35b.json"), manifest("UD-Q4_K_S", 22_700_000_000, 11_500_000_000)).unwrap();
        std::fs::write(dir.join(QWEN_MANIFESTS).join("download_qwen4_35b_iq3_xxs.json"), manifest("UD-IQ3_XXS", 17_200_000_000, 11_500_000_000)).unwrap();
        std::fs::write(dir.join(QWEN_MANIFESTS).join("other.json"), "{}").unwrap();
        // Mantissa 2.0's DFlash 2 drafter has its manifest beside them, with no quant: not one of Qwen4's files.
        std::fs::write(dir.join(QWEN_MANIFESTS).join("download_qwen4_35b_dflash2.json"), json!({ "name": "Qwen4-35B-A3B-Dflash2", "files": { "model.safetensors": [790_326_352u64, "z"] } }).to_string()).unwrap();
        let quants = install(&path_str(&dir)).quants;
        assert_eq!(quants.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), vec!["qwen4-35b-iq3_xxs", "qwen4-35b"], "smallest first");
        assert_eq!(quants[1].quant, "UD-Q4_K_S");
        assert!((quants[1].gb - 34.2).abs() < 0.01);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inkling_s_config_is_plug_and_play_with_the_drafter_and_vision_as_picked() {
        let dir = fake_mantissa("config", true, true);
        let s = Settings { mantissa_dir: path_str(&dir), mantissa_vram: "24".into(), mantissa_drafter: true, mantissa_vision: true, ..Settings::default() };
        let found = install(&s.mantissa_dir);
        let cfg = inkling_config(&s, &dir, &found);
        let args: Vec<&str> = cfg["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert!(args.contains(&"--draft"));
        assert_eq!(args[args.iter().position(|a| *a == "--max-context").unwrap() + 1], "262144");
        assert_eq!(cfg["env"]["IK2_DRAFT_CTX"], "65536");
        // Plug and play: the engine picks the cache, the CPU lane and the KV itself.
        assert!(cfg["env"].get("IK2_CPU").is_none() && cfg["env"].get("IK2_KV").is_none());
        assert!(!args.contains(&"--cache-gb"));
        assert_eq!(cfg["vision"]["gpu"], false);
        assert_eq!(cfg["model_name"], INKLING);
        assert_eq!(cfg["log"], path_str(&engine_log_path()));
        // An 8 GB card leaves the drafter out even when it's on, and takes 128K when none is picked.
        let small = Settings { mantissa_vram: "8".into(), ..s.clone() };
        let cfg = inkling_config(&small, &dir, &found);
        let args: Vec<&str> = cfg["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert!(!args.contains(&"--draft"));
        assert_eq!(args[args.iter().position(|a| *a == "--max-context").unwrap() + 1], "131072");
        let off = Settings { mantissa_vision: false, ..small };
        assert!(inkling_config(&off, &dir, &found).get("vision").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switched_on_without_its_files_the_drafter_and_vision_stay_out() {
        let dir = fake_mantissa("nofiles", false, false);
        let s = Settings { mantissa_dir: path_str(&dir), mantissa_drafter: true, mantissa_vision: true, ..Settings::default() };
        let cfg = inkling_config(&s, &dir, &install(&s.mantissa_dir));
        assert!(!cfg["args"].as_array().unwrap().iter().any(|a| a == "--draft"));
        assert!(cfg.get("vision").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_encoder_goes_on_the_card_only_built_for_it_and_with_room() {
        let dir = fake_mantissa("card", true, true);
        let on_card = |s: &Settings| inkling_config(s, &dir, &install(&s.mantissa_dir))["vision"]["gpu"] == true;
        let s = Settings { mantissa_dir: path_str(&dir), mantissa_vram: "24".into(), mantissa_drafter: false, mantissa_vision: true, mantissa_context: 262_144, ..Settings::default() };
        assert!(!on_card(&s), "the guide's usual build runs on the processor only");
        std::fs::write(dir.join("build-vision-ik2/CMakeCache.txt"), "GGML_CUDA:BOOL=OFF\n").unwrap();
        assert!(!install(&s.mantissa_dir).vision_card);
        std::fs::write(dir.join("build-vision-ik2/CMakeCache.txt"), "STRATA_VISION_CUDA:BOOL=ON\nGGML_CUDA:BOOL=ON\n").unwrap();
        assert!(install(&s.mantissa_dir).vision_card);
        assert!(on_card(&s));
        assert!(!on_card(&Settings { mantissa_drafter: true, ..s.clone() }));
        assert!(!on_card(&Settings { mantissa_context: 344_064, ..s.clone() }));
        assert!(!on_card(&Settings { mantissa_vram: "8".into(), ..s.clone() }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inkling_set_up_by_mantissa_itself_is_ready_in_lumo() {
        // Mantissa-Setup.exe's layout: the folder, and Mantissa-data\models\Inkling-2-Mini beside it with the
        // model file and its tokenizer in ik2\tokenizer, as Mantissa's own setup writes them.
        let root = std::env::temp_dir().join(format!("lumo-mantissa-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("Mantissa");
        for f in [SERVER, "mantissa.py", SETUP, TOKENIZER_TOOL, "build/mantissa-ik2.exe", "python/python.exe"] {
            touch_file(&dir.join(f));
        }
        let own = root.join("Mantissa-data").join("models").join(INKLING_DIR);
        std::fs::create_dir_all(root.join("Mantissa-data").join("models")).unwrap();
        // Not downloaded: it goes where Mantissa looks for it, its tokenizer beside it.
        assert!(!inkling(&dir).ready);
        assert_eq!(downloads_dir(&dir), own);
        assert_eq!(tokenizer_out(&dir, &weights_path(&dir)), own.join("ik2"));
        // Qwen4 ready beside it: Inkling greyed in the picker, which says where to download it.
        set_up_qwen(&dir, "UD-Q4_K_S", 131_072);
        let s = Settings { mantissa_dir: path_str(&dir), ..Default::default() };
        let row = models(&s).into_iter().find(|m| m.id == INKLING).unwrap();
        assert!(row.missing.contains("Mantissa"), "{:?}", row.missing);
        // Downloaded by Mantissa: the model file, then its tokenizer beside it.
        touch_file(&own.join(WEIGHTS));
        let ink = inkling(&dir);
        assert!(!ink.ready && ink.missing.contains("tokenizer"), "{}", ink.missing);
        std::fs::create_dir_all(own.join(TOKENIZER)).unwrap();
        let ink = inkling(&dir);
        assert!(ink.ready, "{}", ink.missing);
        assert_eq!(tokenizer_in(&dir), Some(own.join(TOKENIZER)));
        // Elsewhere, as Mantissa's own Inkling config says (another models folder picked in its setup).
        let other = root.join("big-disk").join(INKLING_DIR);
        touch_file(&other.join(WEIGHTS));
        std::fs::create_dir_all(other.join(TOKENIZER)).unwrap();
        std::fs::remove_dir_all(root.join("Mantissa-data")).unwrap();
        assert!(!inkling(&dir).ready);
        let cfg = json!({ "args": ["--model", path_str(&other.join(WEIGHTS))], "tokenizer": path_str(&other.join(TOKENIZER)) });
        std::fs::write(dir.join(INKLING_CONFIG), cfg.to_string()).unwrap();
        let ink = inkling(&dir);
        assert!(ink.ready, "{}", ink.missing);
        assert_eq!(weights_path(&dir), other.join(WEIGHTS));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn inkling_s_download_asks_first_and_says_what_it_takes() {
        let files = [(WEIGHTS_REPO, WEIGHTS, "17.6 GB")];
        let s = inkling_script(Path::new("C:\\m\\.venv\\Scripts\\python.exe"), Path::new("C:\\R&D\\mantissa"), Path::new("C:\\R&D\\mantissa\\models"), Path::new("C:\\R&D\\mantissa\\models\\Inkling-2-Mini-UD-Q4_K_XL.gguf"), &files, Some(Path::new("C:\\R&D\\mantissa\\ik2"))).unwrap();
        assert!(s.contains("set \"DIR=C:\\R&D\\mantissa\""), "a folder's & stays inside quotes");
        assert!(s.contains("Inkling-2-Mini-UD-Q4_K_XL.gguf (17.6 GB) from huggingface.co/unsloth/Inkling-2-Mini-GGUF"));
        let ask = s.find("set /p").unwrap();
        assert!(ask < s.find("hf_hub_download('").unwrap(), "asked before anything is downloaded");
        assert!(s.contains("set \"TOK=C:\\R&D\\mantissa\\ik2\""));
        assert!(s.contains("--out \"%TOK%\" --chat-template tools\\ik2\\chat_template.jinja --check"));
        assert!(inkling_script(Path::new("C:\\100%\\py.exe"), Path::new("C:\\m"), Path::new("C:\\m\\models"), Path::new("C:\\m\\models\\w.gguf"), &files, Some(Path::new("C:\\m\\ik2"))).is_err());
        let nothing = inkling_script(Path::new("C:\\py.exe"), Path::new("C:\\m"), Path::new("C:\\m\\models"), Path::new("C:\\m\\models\\w.gguf"), &[], None).unwrap();
        assert!(!nothing.contains("set /p"));
    }

    #[test]
    fn the_picker_lists_every_model_the_ready_ones_first_else_the_one_picked() {
        let mut s = Settings { mantissa_dir: "C:\\no-mantissa-here".into(), ..Settings::default() };
        assert_eq!(models(&s).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![INKLING], "a row to start it from, and hear why not");
        s.chat_models.insert(PROVIDER.into(), QWEN4.into());
        assert_eq!(models(&s)[0].id, QWEN4);
        let dir = fake_mantissa("picker", false, false);
        s.mantissa_dir = path_str(&dir);
        let listed = models(&s);
        assert_eq!(listed.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(), vec!["Inkling 2 Mini", "Qwen4-35B-A3B"], "both, the ready one first");
        assert!(listed[0].missing.is_empty());
        assert!(!listed[1].missing.is_empty(), "Qwen4 isn't set up: greyed, with where to set it up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_start_keeps_the_last_run_s_logs() {
        let dir = std::env::temp_dir().join(format!("lumo-mantissa-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.log"), "run 1").unwrap();
        std::fs::write(dir.join("engine.log"), "").unwrap();
        keep_last_logs(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("server.previous.log")).unwrap(), "run 1");
        assert!(!dir.join("server.log").exists());
        // An empty log keeps the one before it: nothing to keep.
        assert!(dir.join("engine.log").exists() && !dir.join("engine.previous.log").exists());
        std::fs::write(dir.join("server.log"), "run 2").unwrap();
        keep_last_logs(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("server.previous.log")).unwrap(), "run 2", "one run back, no more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_s_last_words_are_its_error() {
        let log = "loading\nTraceback (most recent call last):\n  File \"x.py\", line 3\nRuntimeError: CUDA out of memory.\n\n";
        assert_eq!(last_words(log), "RuntimeError: CUDA out of memory");
        assert_eq!(last_words(""), "");
    }

    #[test]
    fn a_mantissa_the_user_started_is_looked_for_on_its_own_port() {
        let none = Settings { mantissa_dir: "C:\\no-mantissa-here".into(), ..Settings::default() };
        assert_eq!(their_ports(&none), vec![MANTISSA_PORT]);
        let dir = fake_mantissa("ports", false, false);
        set_up_qwen(&dir, "UD-IQ4_XS", 32_768);
        let mut cfg = read_json(&dir.join(QWEN_CONFIG)).unwrap();
        cfg["port"] = json!(8091);
        std::fs::write(dir.join(QWEN_CONFIG), cfg.to_string()).unwrap();
        let s = Settings { mantissa_dir: path_str(&dir), ..Settings::default() };
        assert_eq!(their_ports(&s), vec![8091, MANTISSA_PORT], "the port its dashboard saved first");
        cfg["port"] = json!(PORT);
        std::fs::write(dir.join(QWEN_CONFIG), cfg.to_string()).unwrap();
        assert_eq!(their_ports(&s), vec![MANTISSA_PORT], "Lumo's own port is looked at first anyway");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(mantissa_health(&json!({"status": "ok", "max_context": 32768, "model": QWEN4})).as_deref(), Some(QWEN4));
        assert_eq!(mantissa_health(&json!({"status": "ok"})), None, "llama.cpp's server, say");
        assert_eq!(mantissa_health(&json!({"status": "ok", "max_context": 0, "model": QWEN4})), None);

        // Found there, the chat talks to it there; gone, back to Lumo's address.
        let connected = Settings { mantissa_url: address(), ..Settings::default() };
        *ELSEWHERE.lock().unwrap() = Some(("http://127.0.0.1:8080".into(), QWEN4.into()));
        assert_eq!(url(&connected), "http://127.0.0.1:8080");
        assert_eq!(url(&Settings::default()), "", "not connected: nowhere");
        *ELSEWHERE.lock().unwrap() = None;
        assert_eq!(url(&connected), address());
    }

    /// Qwen4's config as a setup leaves it, with its MTP drafter in the pack, and `args` after.
    fn qwen_drafting_config(name: &str, args: &[&str], dflash2_off: Option<&Path>) -> (PathBuf, PathBuf) {
        let dir = fake_mantissa(name, false, false);
        let pack = dir.join("models/pack");
        touch_file(&pack.join("mtp/dense.txt"));
        let mut all = vec!["--pack".to_string(), path_str(&pack), "--spec".into(), "8".into(), "--mtp".into(), path_str(&pack.join("mtp"))];
        all.extend(args.iter().map(|a| a.to_string()));
        let mut cfg = json!({ "exe": "mantissa.exe", "args": all, "gpu": [0], "installer": { "family": "qwen", "models_dir": path_str(&dir.join("models")) } });
        if let Some(off) = dflash2_off {
            cfg["dflash2_off"] = json!(["--dflash2", path_str(off)]);
        }
        std::fs::write(dir.join(QWEN_CONFIG), cfg.to_string()).unwrap();
        (dir, pack)
    }

    #[test]
    fn qwen4_s_drafting_is_read_from_mantissa_s_config_as_its_models_page_reads_it() {
        let dflash = std::env::temp_dir().join(format!("lumo-dflash2-{}", std::process::id()));
        std::fs::create_dir_all(&dflash).unwrap();
        let d = path_str(&dflash);
        let cases: [(&[&str], &str); 5] = [
            (&["--dflash2", &d, "--draft-switch"], "auto"),
            (&["--dflash2", &d], "dflash2"),
            (&[], "mtp"),
            (&["--mtp-max-t", "1"], "none"),
            (&["--dflash2", &d, "--draft-switch", "--mtp-max-t", "1"], "none"),
        ];
        for (args, want) in cases {
            let mut all = vec!["--mtp", "m"];
            all.extend_from_slice(args);
            assert_eq!(config_draft(&json!({ "args": all })), want, "{args:?}");
        }
        assert_eq!(config_draft(&json!({ "args": ["--pack", "p"] })), "none", "no drafter named");
    }

    #[test]
    fn a_setup_s_auto_drafts_with_dflash2_and_every_drafter_on_the_pc_is_offered() {
        let dflash = std::env::temp_dir().join(format!("lumo-dflash2-auto-{}", std::process::id()));
        std::fs::create_dir_all(&dflash).unwrap();
        let (dir, _) = qwen_drafting_config("drafting-auto", &["--dflash2", &path_str(&dflash), "--draft-switch"], None);
        let d = qwen_drafting(&dir).unwrap();
        assert_eq!(d.draft, "dflash2", "2.0.1's Auto: DFlash 2 alone from the next start");
        assert_eq!(d.choices, ["auto", "dflash2", "mtp", "none"]);
        assert!(!d.download, "DFlash 2 is there");
    }

    #[test]
    fn mtp_alone_offers_dflash2_s_download_or_the_copy_found_in_mantissa_s_models() {
        let (dir, _) = qwen_drafting_config("drafting-mtp", &[], None);
        let mut d = qwen_drafting(&dir).unwrap();
        assert_eq!((d.draft.as_str(), d.choices.clone()), ("mtp", vec!["mtp".to_string(), "none".to_string()]));
        assert!(!d.download, "no manifest in the folder: nothing to download from");
        std::fs::create_dir_all(dir.join(QWEN_MANIFESTS)).unwrap();
        std::fs::write(dir.join(DFLASH2_MANIFEST), json!({ "repo": DFLASH2_REPO, "revision": "r", "files": { "config.json": [5, "a"], "model.safetensors": [200_000_000u64, "b"] } }).to_string()).unwrap();
        d = qwen_drafting(&dir).unwrap();
        assert!(d.download, "the manifest there: Download");
        // A copy cut short isn't DFlash 2; a whole one is offered, used where it is.
        let folder = dir.join("models").join(DFLASH2_DIR);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("config.json"), "12345").unwrap();
        std::fs::File::create(folder.join("model.safetensors")).unwrap().set_len(1_000).unwrap();
        assert!(qwen_drafting(&dir).unwrap().download, "cut short");
        std::fs::File::create(folder.join("model.safetensors")).unwrap().set_len(200_000_000).unwrap();
        let (path, cfg) = qwen_cfg(&dir).unwrap();
        assert_eq!(dflash2_found(&dir, &cfg), Some(folder));
        d = qwen_drafting(&dir).unwrap();
        assert_eq!(d.choices, ["auto", "dflash2", "mtp", "none"]);
        assert!(!d.download);
        assert_eq!(d.draft, "mtp", "the config's choice stays until one is picked");
        assert!(!dflash2_due(&path, &cfg));
    }

    #[test]
    fn dflash2_switched_off_is_offered_and_a_layer_split_has_none() {
        let dflash = std::env::temp_dir().join(format!("lumo-dflash2-off-{}", std::process::id()));
        std::fs::create_dir_all(&dflash).unwrap();
        let (dir, _) = qwen_drafting_config("drafting-off", &["--mtp-max-t", "1"], Some(&dflash));
        let d = qwen_drafting(&dir).unwrap();
        assert_eq!((d.draft.as_str(), d.choices.len()), ("none", 4), "kept off as the Models page keeps it");
        let mut cfg = read_json(&dir.join(QWEN_CONFIG)).unwrap();
        cfg["gpu"] = json!([0, 1]);
        std::fs::write(dir.join(QWEN_CONFIG), cfg.to_string()).unwrap();
        assert_eq!(qwen_drafting(&dir).unwrap().choices, ["mtp", "none"], "DFlash 2 drafts on one card only");
        assert!(!qwen_drafting(&dir).unwrap().download);
    }

    #[test]
    fn inkling_alone_has_no_qwen4_drafting() {
        let dir = fake_mantissa("drafting-none", false, false);
        assert_eq!(qwen_drafting(&dir), None);
        assert_eq!(install(&path_str(&dir)).drafting, None);
    }

    #[test]
    fn qwen4_s_context_is_written_into_its_config_and_the_rest_kept() {
        let dir = fake_mantissa("context", false, false);
        set_up_qwen(&dir, "IQ3_XXS", 131_072);
        let path = dir.join(QWEN_CONFIG);
        let settings = Settings { mantissa_dir: path_str(&dir), chat_models: [(PROVIDER.to_string(), QWEN4.to_string())].into(), ..Settings::default() };
        let before = plan(&settings, &install(&settings.mantissa_dir)).wanted();

        write_context(&path, 262_144).unwrap();
        let cfg = read_json(&path).unwrap();
        assert_eq!(context_of(&cfg), Some(262_144));
        assert_eq!(arg_of(&cfg, "--pack").map(str::to_string), Some(path_str(&qwen_data(&dir).join("models").join("Qwen4-35B-A3B-IQ3_XXS").join("pack"))));
        assert_eq!(cfg["api_key"], "k1,k2", "every other key as it was");
        let keys: Vec<&String> = cfg.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["exe", "args", "tokenizer", "model_name", "installer", "api_key"], "in their order");
        assert_eq!(install(&settings.mantissa_dir).models.iter().find(|m| m.id == QWEN4).map(|m| m.context), Some(262_144), "Settings reads it back");
        // Only the context changed: Lumo's own Qwen4 isn't started again for it (Mantissa reloads it in place).
        assert_eq!(plan(&settings, &install(&settings.mantissa_dir)).wanted(), before);

        // No --max-context yet: added at the end.
        let mut cfg = read_json(&path).unwrap();
        cfg["args"] = json!(["--pack", "p"]);
        std::fs::write(&path, cfg.to_string()).unwrap();
        write_context(&path, 65_536).unwrap();
        assert_eq!(read_json(&path).unwrap()["args"], json!(["--pack", "p", "--max-context", "65536"]));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(qwen_data(&dir));
    }

    #[test]
    fn a_context_changed_in_place_isn_t_another_config_but_other_flags_are() {
        let cfg = json!({"exe": "m.exe", "args": ["--pack", "p", "--max-context", "131072", "--kv", "q4_0"], "installer": {"quant": "Q"}});
        let mut reloaded = cfg.clone();
        reloaded["args"][3] = json!("65536");
        // (what Mantissa notes of the setup's settings the first time its page changes one)
        reloaded["installer"]["as_set_up"] = json!({"context": 131072});
        assert_eq!(comparable(&cfg.to_string()), comparable(&reloaded.to_string()));
        let mut other = cfg.clone();
        other["args"][5] = json!("fp16");
        assert_ne!(comparable(&cfg.to_string()), comparable(&other.to_string()), "another KV cache starts it again");
        assert_eq!(comparable("not json"), "not json");
        assert_eq!((size(262_144), size(131_072), size(16_384)), ("256K".to_string(), "128K".to_string(), "16K".to_string()));
    }
}
