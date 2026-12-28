// Lumo for Windows — app wiring and the commands the island calls.

/// Lumo's browser tools as lumo-hook lists them: the same file, for the chat's API providers and local models (tools.rs).
#[path = "../../hook/src/browser_tools.rs"]
#[allow(dead_code)]
mod browser_tool_defs;
/// Lumo's computer tools as lumo-hook lists them: the same file, for the chat's API providers and local models (tools.rs).
#[path = "../../hook/src/computer_tools.rs"]
#[allow(dead_code)]
mod computer_tool_defs;
/// Lumo's email tools as lumo-hook lists them: the same file, for the chat's API providers (tools.rs).
#[path = "../../hook/src/mail_tools.rs"]
#[allow(dead_code)]
mod mail_tool_defs;
/// The orchestra's tools as lumo-hook lists them: the same file, for its API and local members (orchestra.rs).
#[path = "../../hook/src/orchestra_tools.rs"]
#[allow(dead_code)]
mod orchestra_tool_defs;
/// Lumo's timer and listening tools as lumo-hook lists them: the same file, for the chat's API providers (island_tools.rs).
#[path = "../../hook/src/island_tools.rs"]
#[allow(dead_code)]
mod island_tool_defs;
mod agent_hooks;
mod agents;
mod agy_project;
mod agy_status_line;
mod antigravity_cli;
mod antigravity_plan;
mod autostart;
mod backup;
mod browser;
mod calendar;
mod chat;
mod chat_agents;
mod chat_files;
mod chat_title;
mod chat_usage;
mod claude;
mod claude_code;
mod claude_usage;
mod cli_setup;
mod click_hold;
mod clipboard;
mod acp_chat;
mod api_agents;
mod codex_chat;
mod codex_plan;
mod act_stream;
mod computer;
mod computer_elements;
mod computer_frames;
mod computer_handoff;
mod computer_live;
mod computer_turns;
mod config_file;
mod confirmed;
mod desk;
mod energy;
mod explorer;
mod file_moves;
mod files;
mod github;
mod github_tools;
mod google_calendar;
mod hooks;
mod i18n;
mod integrations;
mod island;
mod island_tools;
mod listen;
mod listen_events;
mod listen_github;
mod listen_local;
mod live;
mod local_chat;
mod local_models;
mod local_profile;
mod mantissa;
mod log;
mod mail;
mod mail_agents;
mod mail_imap;
mod mail_parse;
mod mail_send;
mod media;
mod migrate;
mod net;
mod notepad;
mod notifications;
mod openai_compat;
mod orchestra;
mod orchestra_reads;
mod outside;
mod outlook;
mod outlook_mapi;
mod pc_status;
mod pc_tools;
mod pdf_pages;
mod pdf_text;
mod photos_ahead;
mod pipe;
mod plan_usage;
mod platform;
mod recap;
mod reminders;
mod remote;
mod sandbox;
mod screen;
mod screen_follow;
mod screen_shrink;
mod secrets;
mod selection;
mod session_rules;
mod session_window;
mod settings;
mod share;
mod shortcuts;
mod smtp;
mod system_control;
mod terminal;
mod tool_review;
mod tools;
mod tray;
mod typing;
mod unsloth_studio;
mod updater;
mod web_image;
mod web_search;
mod webview_drop;
mod webview_memory;
mod webview_runtime;
mod window_control;
mod workspace;

use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_autostart::{ManagerExt, MacosLauncher};

use chat::{ChatContext, ChatReply, Chats, ModelInfo};
use files::DroppedFile;
use hooks::{HookPreview, HookStatus};
use island::PollGate;
use pipe::Pending;
use settings::Settings;

pub struct Shared {
    pub settings: Mutex<Settings>,
    pub gate: Arc<PollGate>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootInfo {
    settings: Settings,
    version: String,
    /// Where the island is drawn in its window (island::shift).
    shift: island::ShiftPayload,
    /// The power source (energy.rs), for Settings → General → Energy.
    power: energy::Power,
}

#[tauri::command]
fn boot(app: AppHandle, shared: State<Shared>) -> BootInfo {
    let mut settings = shared.settings.lock().unwrap().clone();
    // The real state of ~/.claude/settings.json wins over whatever we stored.
    let hooks_status = hooks::status();
    settings.hooks_installed = hooks_status.installed;
    settings.plan_relay_installed = hooks_status.plan_relay_installed;
    settings.agy_plan_relay_installed = agy_status_line::installed();
    let shift = island::current_shift(&app, &settings.screen, island::Placement::of(&settings));
    BootInfo {
        settings,
        version: env!("CARGO_PKG_VERSION").to_string(),
        shift,
        power: energy::power(),
    }
}

#[tauri::command]
fn save_settings(app: AppHandle, shared: State<Shared>, settings: Settings) {
    let (settings, screen_changed, autostart_changed, shortcuts_changed, mail_changed, browser_off) = {
        let mut current = shared.settings.lock().unwrap();
        let screen_changed = current.screen != settings.screen
            || current.island_zoom != settings.island_zoom
            || current.island_edge_gap != settings.island_edge_gap
            || current.island_compact_width != settings.island_compact_width
            // The window keeps room for the agents' browser view while browsing is on (island.rs BROWSER_H).
            || current.chat_browser != settings.chat_browser;
        let autostart_changed = current.autostart != settings.autostart;
        let shortcuts_changed = current.shortcuts != settings.shortcuts;
        let mail_changed = mail::concerned(&current, &settings);
        // Browsing turned off: every agent's tab closes (browser.rs).
        let browser_off = current.chat_browser && !settings.chat_browser;
        // Where the island was dragged is island.rs's to say, not a webview's.
        let mut settings = settings;
        settings.island_dock = current.island_dock.clone();
        settings.island_offset = current.island_offset;
        settings.island_float = current.island_float;
        settings.island_width = current.island_width;
        settings.island_height = current.island_height;
        settings.island_sizes = current.island_sizes.clone();
        *current = settings;
        // Saved before the lock goes: another save (a drag of the island)
        // can't reach the disk first with what was there before this one.
        if let Err(err) = settings::save(&current) {
            log::line(format!("could not save settings: {err}"));
        }
        (current.clone(), screen_changed, autostart_changed, shortcuts_changed, mail_changed, browser_off)
    };
    if browser_off {
        browser::close_all(&app);
    }
    if autostart_changed && autostart::writable() {
        let manager = app.autolaunch();
        let result = if settings.autostart { manager.enable() } else { manager.disable() };
        if let Err(err) = result {
            eprintln!("[lumo] autostart: {err}");
        }
    }
    if screen_changed {
        let collapsed = shared.gate.collapsed.load(Ordering::Relaxed);
        island::apply_geometry(&app, &settings.screen, island::Placement::of(&settings), collapsed);
    }
    if mail_changed {
        mail::wake();
    }
    integrations::settings_saved(&app, &settings.active_integrations);
    energy::refresh(&app);
    remote::refresh(&app);
    if shortcuts_changed {
        shortcuts::apply(&app, &settings.shortcuts);
    }
    if i18n::set_picked(&settings.language) {
        language_changed(&app);
    }
    // Keep the other window in step (island ⇄ settings window).
    let _ = app.emit("settings-changed", settings);
}

/// The island reports the system's languages at launch, for "System" in
/// Settings → Language (WebView2 knows them best).
#[tauri::command]
fn set_system_languages(app: AppHandle, languages: Vec<String>) {
    if i18n::set_system(languages) {
        language_changed(&app);
    }
}

/// What Rust labels itself follows the new language: the tray menu and the
/// settings window's title. The webviews switch on their own.
fn language_changed(app: &AppHandle) {
    tray::retitle(app);
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.set_title(&i18n::t("Settings — Lumo"));
    }
}

/// Hidden island → shrink the window to the invisible wake strip and park the
/// cursor poll; anything else → full panel and 60 Hz polling.
#[tauri::command]
fn set_collapsed(app: AppHandle, shared: State<Shared>, collapsed: bool) {
    let (pref, placement) = placement(&shared);
    shared.gate.collapsed.store(collapsed, Ordering::Relaxed);
    // The cursor poll stops before the wake strip is told to take the mouse,
    // or its last tick could make the strip click-through and the hidden
    // island would never come back (island.rs while_active).
    if collapsed {
        shared.gate.set_active(false);
    }
    island::apply_geometry(&app, &pref, placement, collapsed);
    // The wake strip must always take the mouse, and a resize invalidates the flag.
    island::refresh_click_through(&app, &shared.gate);
    if !collapsed {
        shared.gate.set_active(true);
    }
}

/// The front end pushes the island shape; Rust decides click-through from it.
#[tauri::command]
fn set_island_rect(shared: State<Shared>, x: f64, y: f64, width: f64, height: f64) {
    shared.gate.set_rect(island::IslandRect { x, y, w: width, h: height });
}

#[tauri::command]
fn focus_window(app: AppHandle, focused: bool) {
    let Some(win) = island::window(&app) else { return };
    platform::set_activating(&win, focused);
    if focused {
        // Given the keyboard on purpose: its clicks are its own again.
        click_hold::set(&app, false);
        let _ = win.set_focus();
    }
}

/// While the computer is in use, a click on the island leaves the front to the
/// window the agent works in (click_hold.rs; core/computer.ts islandHoldsClicks
/// says when).
#[tauri::command]
fn hold_clicks(app: AppHandle, hold: bool) {
    click_hold::set(&app, hold);
}

#[tauri::command]
fn reposition(app: AppHandle, shared: State<Shared>) {
    let (pref, placement) = placement(&shared);
    let collapsed = shared.gate.collapsed.load(Ordering::Relaxed);
    island::apply_geometry(&app, &pref, placement, collapsed);
}

/// The island's display preference and placement, as the settings say.
fn placement(shared: &Shared) -> (String, island::Placement) {
    let s = shared.settings.lock().unwrap();
    (s.screen.clone(), island::Placement::of(&s))
}

/// Saves what `change` does to the settings, places the island for them and
/// tells both windows.
pub(crate) fn update_island(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    let settings = save_island(app, change);
    let collapsed = app.state::<Shared>().gate.collapsed.load(Ordering::Relaxed);
    island::apply_geometry(app, &settings.screen, island::Placement::of(&settings), collapsed);
    let _ = app.emit("settings-changed", settings);
}

/// Changes and saves the island's settings, leaving the window as it is.
fn save_island(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> Settings {
    let shared = app.state::<Shared>();
    let mut s = shared.settings.lock().unwrap();
    change(&mut s);
    // Saved under the lock, as save_settings does: the saves reach the
    // disk in the order the changes were made.
    if let Err(err) = settings::save(&s) {
        log::line(format!("could not save settings: {err}"));
    }
    s.clone()
}

/// A drag from the island's top (or Alt + drag): it follows the mouse until
/// the button is let go, then goes to the nearest edge.
#[tauri::command]
fn island_drag(app: AppHandle, island: Option<(f64, f64, f64, f64)>) {
    std::thread::spawn(move || {
        let shared = app.state::<Shared>();
        let (pref, start) = placement(&shared);
        // The island itself, as the page drew it: the rect that takes the
        // mouse also holds the right-click menu, and its centre is not the
        // island's.
        let rect = match island {
            Some((x, y, w, h)) if w > 0.0 && h > 0.0 && [x, y, w, h].iter().all(|v| v.is_finite()) => {
                island::IslandRect { x, y, w, h }
            }
            _ => *shared.gate.rect.lock().unwrap(),
        };
        let Some(dropped) = island::drag(&app, &pref, start, rect) else { return };
        let p = dropped.placement;
        update_island(&app, |s| {
            s.island_dock = p.dock.name().to_string();
            s.island_offset = p.offset;
            s.island_float = p.float;
            if let Some(screen) = dropped.screen {
                s.screen = screen;
            }
        });
    });
}

/// A drag on one of the island's grips: it follows the mouse until the button
/// is let go. `fx`/`fy` say how the grip changes the width and height (see
/// island::resized); `height` is the island's height as drawn. `min_width`:
/// a view that may go narrower than the others (the new look's home), else none.
#[tauri::command]
fn island_resize(app: AppHandle, fx: f64, fy: f64, height: f64, min_width: Option<f64>, view: Option<String>) {
    std::thread::spawn(move || {
        let slot = island::size_slot(view.as_deref());
        let (pref, window_now, (width, height_kept)) = {
            let s = app.state::<Shared>().settings.lock().unwrap().clone();
            (s.screen.clone(), island::Placement::of(&s), island::size_of(&s, slot))
        };
        // The drag starts from the size of the view being resized, not the
        // largest one the window keeps room for.
        let start = island::Placement { width, height: height_kept, ..window_now };
        let min = island::min_width_of(min_width);
        let Some(p) = island::resize(&app, &pref, start, window_now, min, (fx, fy), height, slot) else { return };
        // Unchanged (a click, or the first half of a double click): nothing to
        // save, and nothing to undo a reset with. The window only grows when
        // the size does.
        if p == start {
            return;
        }
        let size = (island::clamp_width_to(p.width, min), island::clamp_height(p.height));
        // The window keeps the room the drag gave it (island::resize): fitted
        // to the new size now, it would move under the island.
        let settings = save_island(&app, |s| keep_size(s, slot, size));
        let _ = app.emit("settings-changed", settings);
    });
}

/// Keeps `size` (width, height) for a view's slot, or as the shared size
/// when there is none (a page from before the sizes were per view).
fn keep_size(s: &mut Settings, slot: Option<&str>, (width, height): (f64, f64)) {
    match slot {
        Some(slot) => {
            s.island_sizes.insert(slot.to_string(), settings::ViewSize { width, height });
        }
        None => {
            s.island_width = width;
            s.island_height = height;
        }
    }
}

/// A double click on a grip: the view being shown goes back to the usual
/// width, height, or both. The other views keep theirs.
#[tauri::command]
fn island_reset_size(app: AppHandle, width: bool, height: bool, view: Option<String>) {
    let slot = island::size_slot(view.as_deref());
    let settings = save_island(&app, |s| {
        let (w, h) = island::size_of(s, slot);
        let size = (if width { island::DEFAULT_WIDTH } else { w }, if height { 0.0 } else { h });
        keep_size(s, slot, size);
    });
    // As after a drag (island_resize), the window is not fitted under the
    // island while it shows: only when it lacks the room.
    let collapsed = app.state::<Shared>().gate.collapsed.load(Ordering::Relaxed);
    let placement = island::Placement::of(&settings);
    if collapsed || !island::window_holds(&app, &settings.screen, placement) {
        island::apply_geometry(&app, &settings.screen, placement, collapsed);
    }
    let _ = app.emit("settings-changed", settings);
}

/// Puts the island back at the top centre of its display.
#[tauri::command]
fn island_recenter(app: AppHandle) {
    recenter_island(&app);
}

pub(crate) fn recenter_island(app: &AppHandle) {
    update_island(app, |s| {
        s.island_dock = "top".into();
        s.island_offset = 0.0;
        s.island_float = 0.0;
    });
}

/// The displays the island can be pinned to, for Settings.
#[tauri::command]
fn list_monitors(app: AppHandle) -> Vec<island::MonitorChoice> {
    island::monitor_choices(&app)
}

#[tauri::command]
fn open_url(url: String) {
    // An Outlook email on the island, or its inbox: shown in Outlook (outlook.rs).
    if url.starts_with(outlook::LINK_PREFIX) {
        outlook::open(&url);
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://") || plain_mailto(&url)) {
        return;
    }
    platform::open_url(&url);
}

/// A mailto: link the mail program may be handed: an address and nothing
/// else (no `?subject=`, no `?attach=` a mail program could read a file
/// with). The island's Email view sends these (views/mail-view.ts).
fn plain_mailto(url: &str) -> bool {
    let Some(address) = url.strip_prefix("mailto:") else { return false };
    let Some((user, domain)) = address.split_once('@') else { return false };
    !user.is_empty()
        && user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'))
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// "Open terminal" opens the working folder in VS Code when `code` is on PATH,
/// and falls back to the file manager otherwise.
#[tauri::command(async)]
fn open_in_vscode(path: Option<String>) -> bool {
    // No shell anywhere near this. The path is a project folder chosen by
    // whoever is using Claude Code, and a shell would happily read `&`, `^`, `%`
    // or `$` in a folder name as syntax. Finding the launcher ourselves and
    // handing the path over as a separate argument keeps it a path.
    let path = path.filter(|p| !p.is_empty());
    // It arrives in a hook payload: only an existing folder, given by its full
    // path, goes any further. `code` would read `--something` as an option, and
    // Explorer would launch a file with whatever handles its type.
    if let Some(p) = path.as_deref() {
        let p = std::path::Path::new(p);
        if !(p.is_absolute() && p.is_dir()) {
            return false;
        }
    }
    if let Some(code) = platform::find_on_path("code") {
        let mut cmd = Command::new(code);
        if let Some(p) = path.as_deref() {
            cmd.arg(p);
        }
        if platform::no_console(&mut cmd).spawn().is_ok() {
            return true;
        }
    }
    if let Some(p) = path.as_deref() {
        platform::reveal_folder(p);
    }
    false
}

/// "Open terminal": brings forward the terminal or editor window the session
/// runs in, when it was found (Windows, see session_window.rs); otherwise opens
/// the folder in VS Code, as before.
#[tauri::command]
fn open_session(session_id: Option<String>, path: Option<String>) -> bool {
    if let Some(owner) = session_id.as_deref().and_then(session_window::lookup) {
        let folder = path.as_deref().map(session_window::folder_name).unwrap_or_default();
        if platform::focus_process_window(owner, folder) {
            return true;
        }
    }
    open_in_vscode(path)
}

/// The Claude Desktop pill's target: the Claude app.
#[tauri::command]
fn open_claude_desktop() -> bool {
    platform::open_claude_desktop()
}

/// Settings → Agents: whether Claude Code or the Antigravity CLI is
/// installed, where, and which version.
#[tauri::command]
async fn cli_info(provider: String) -> Option<cli_setup::CliInfo> {
    tauri::async_runtime::spawn_blocking(move || cli_setup::info(&provider)).await.ok().flatten()
}

/// The sign-in card and Settings → Agents: opens the CLI in a window of its
/// own, where it asks the user to sign in.
#[tauri::command]
fn cli_sign_in(provider: String) -> Result<(), String> {
    cli_setup::sign_in(&provider)
}

/// The file behind a live diff, if it may be handed to the editor: an existing
/// regular file given by its full path. Anything else — a relative path, a
/// folder, a path `code` could read as an option — goes no further.
fn diff_file(path: &str) -> Option<&std::path::Path> {
    let p = std::path::Path::new(path);
    (p.is_absolute() && p.is_file()).then_some(p)
}

/// The diff card's ↗: opens the edited file in VS Code when `code` is on PATH,
/// otherwise shows its folder. The file itself is never opened by its type —
/// Explorer would run a script that Claude just wrote.
#[tauri::command(async)]
fn open_file_in_vscode(path: String) -> bool {
    let Some(file) = diff_file(&path) else { return false };
    if let Some(code) = platform::find_on_path("code") {
        let mut cmd = Command::new(code);
        cmd.arg(file);
        if platform::no_console(&mut cmd).spawn().is_ok() {
            return true;
        }
    }
    if let Some(folder) = file.parent().filter(|d| d.is_dir()) {
        platform::reveal_folder(&folder.to_string_lossy());
    }
    false
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

/// Tray → Pause. Paused means paused: the pollers stop talking to the network,
/// not just the island stopping showing things.
#[tauri::command]
fn set_paused(app: AppHandle, paused: bool) {
    integrations::set_paused(paused);
    tray::set_paused(&app, paused);
}

// ── Claude Code hooks ─────────────────────────────────────────────────────────

// Commands marked `async` read or write files, the registry or the Credential
// Manager: they run off the main thread, so the island never stutters on them.

#[tauri::command(async)]
fn hooks_status() -> HookStatus {
    hooks::status()
}

/// Pill ID → whether that agent's hooks reach Lumo. Read-only.
#[tauri::command(async)]
fn agent_hooks_status() -> std::collections::HashMap<String, bool> {
    agent_hooks::status()
}

/// Returns the diff the user has to look at before anything is written.
/// Shown in Settings, it is the one its write may take (confirmed.rs).
#[tauri::command(async)]
fn hooks_preview(window: tauri::WebviewWindow, install: bool) -> Result<HookPreview, String> {
    let preview = hooks::preview(install)?;
    if confirmed::may_show(window.label()) {
        confirmed::shown(&format!("hooks:{install}"), &preview.fingerprint);
    }
    Ok(preview)
}

/// The write of a change shown in Settings may go (confirmed.rs by_hand). Off
/// the async threads: from the island, Windows' Yes / No box may stay up a while.
async fn confirm_write(app: &AppHandle, window: &tauri::WebviewWindow, what: String, fingerprint: &str, asked: confirmed::Asked) -> Result<(), String> {
    let (app, label, fingerprint) = (app.clone(), window.label().to_string(), fingerprint.to_string());
    tauri::async_runtime::spawn_blocking(move || confirmed::by_hand(&app, &label, &what, &fingerprint, &asked))
        .await
        .map_err(|e| e.to_string())?
}

/// The question of Windows' box for a hooks write: what it does, and to which agent.
fn hooks_title(install: bool, agent: &str) -> String {
    if install {
        i18n::tf("Install Lumo's hooks in {agent}?", &[("agent", agent)])
    } else {
        i18n::tf("Remove Lumo's hooks from {agent}?", &[("agent", agent)])
    }
}

/// Only ever called from an explicit click in Settings (confirmed.rs): refused
/// from any other window, and without the preview Settings showed just before.
#[tauri::command]
async fn hooks_apply(
    app: AppHandle,
    window: tauri::WebviewWindow,
    shared: State<'_, Shared>,
    install: bool,
    fingerprint: String,
) -> Result<String, String> {
    let asked = confirmed::Asked {
        title: hooks_title(install, "Claude Code"),
        files: vec![hooks::settings_path().display().to_string()],
    };
    confirm_write(&app, &window, format!("hooks:{install}"), &fingerprint, asked).await?;
    // The fingerprint comes from the preview the user actually looked at, so a
    // settings.json that changed in between is refused rather than overwritten.
    let backup = hooks::write(install, &fingerprint)?;
    let updated = {
        let mut current = shared.settings.lock().unwrap();
        current.hooks_installed = install;
        if let Err(err) = settings::save(&current) {
            log::line(format!("could not save settings: {err}"));
        }
        current.clone()
    };
    let _ = app.emit("settings-changed", updated);
    Ok(backup)
}

// ── Other agents' hooks and plugins ──────────────────────────────────────────

#[tauri::command(async)]
fn agent_hooks_list() -> Vec<agents::AgentStatus> {
    agents::list()
}

/// The diff the user has to look at before anything is written.
#[tauri::command(async)]
fn agent_hooks_preview(window: tauri::WebviewWindow, agent: String, install: bool) -> Result<config_file::Plan, String> {
    let plan = agents::preview(&agent, install)?;
    if confirmed::may_show(window.label()) {
        confirmed::shown(&format!("agent:{agent}:{install}"), &plan.fingerprint);
    }
    Ok(plan)
}

/// Only ever called from an explicit click in Settings, with the fingerprint
/// of the preview the user looked at (confirmed.rs).
#[tauri::command]
async fn agent_hooks_apply(app: AppHandle, window: tauri::WebviewWindow, agent: String, install: bool, fingerprint: String) -> Result<String, String> {
    let known = agents::Agent::from_id(&agent).ok_or_else(|| format!("Unknown agent: {agent}"))?;
    let asked = confirmed::Asked {
        title: hooks_title(install, known.name()),
        files: known.paths().iter().map(|p| p.display().to_string()).collect(),
    };
    confirm_write(&app, &window, format!("agent:{agent}:{install}"), &fingerprint, asked).await?;
    let backups = agents::apply(&agent, install, &fingerprint)?;
    let done = if install { "installed" } else { "removed" };
    log::line(format!("agent hooks {done} for {agent}"));
    Ok(backups)
}

// ── Plan usage ────────────────────────────────────────────────────────────────

/// The diff of putting the plan usage relay into (or taking it out of) the
/// status line, before anything is written.
#[tauri::command(async)]
fn status_line_preview(window: tauri::WebviewWindow, install: bool) -> Result<HookPreview, String> {
    let preview = hooks::status_line_preview(install)?;
    if confirmed::may_show(window.label()) {
        confirmed::shown(&format!("statusline:{install}"), &preview.fingerprint);
    }
    Ok(preview)
}

/// Only ever called from an explicit click in Settings (confirmed.rs).
#[tauri::command]
async fn status_line_apply(
    app: AppHandle,
    window: tauri::WebviewWindow,
    shared: State<'_, Shared>,
    install: bool,
    fingerprint: String,
) -> Result<String, String> {
    let asked = confirmed::Asked {
        title: if install {
            i18n::t("Install Lumo's status line in Claude Code?")
        } else {
            i18n::t("Remove Lumo's status line from Claude Code?")
        },
        files: vec![hooks::settings_path().display().to_string()],
    };
    confirm_write(&app, &window, format!("statusline:{install}"), &fingerprint, asked).await?;
    let backup = hooks::status_line_write(install, &fingerprint)?;
    let updated = {
        let mut current = shared.settings.lock().unwrap();
        current.plan_relay_installed = install;
        // Taking the relay out turns the pill off with it.
        if !install {
            current.show_plan_in_notch = false;
        }
        if let Err(err) = settings::save(&current) {
            log::line(format!("could not save settings: {err}"));
        }
        current.clone()
    };
    let _ = app.emit("settings-changed", updated);
    Ok(backup)
}

/// The diff of putting the relay into (or taking it out of) agy's status line
/// (agy_status_line.rs), before anything is written.
#[tauri::command(async)]
fn agy_status_line_preview(window: tauri::WebviewWindow, install: bool) -> Result<HookPreview, String> {
    let preview = agy_status_line::preview(install)?;
    if confirmed::may_show(window.label()) {
        confirmed::shown(&format!("agy-statusline:{install}"), &preview.fingerprint);
    }
    Ok(preview)
}

/// Only ever called from an explicit click in Settings (confirmed.rs).
#[tauri::command]
async fn agy_status_line_apply(
    app: AppHandle,
    window: tauri::WebviewWindow,
    shared: State<'_, Shared>,
    install: bool,
    fingerprint: String,
) -> Result<String, String> {
    let asked = confirmed::Asked {
        title: if install {
            i18n::t("Install Lumo's status line in Antigravity CLI?")
        } else {
            i18n::t("Remove Lumo's status line from Antigravity CLI?")
        },
        files: vec![agy_status_line::settings_path().display().to_string()],
    };
    confirm_write(&app, &window, format!("agy-statusline:{install}"), &fingerprint, asked).await?;
    let backup = agy_status_line::write(install, &fingerprint)?;
    let updated = {
        let mut current = shared.settings.lock().unwrap();
        current.agy_plan_relay_installed = install;
        if let Err(err) = settings::save(&current) {
            log::line(format!("could not save settings: {err}"));
        }
        current.clone()
    };
    let _ = app.emit("settings-changed", updated);
    Ok(backup)
}

/// Opens agy in a hidden console for its quotas (agy_status_line.rs): only
/// with Settings → Agents → Antigravity → Refresh by opening agy in the
/// background on. True when they came. Off the main thread.
#[tauri::command]
async fn agy_quota_open(shared: State<'_, Shared>) -> Result<bool, ()> {
    if !shared.settings.lock().unwrap().agy_quota_background {
        return Ok(false);
    }
    Ok(tauri::async_runtime::spawn_blocking(agy_status_line::open_hidden).await.unwrap_or(false))
}

/// Codex plan usage, asked of the Codex CLI (`codex app-server`) when its pill
/// shows. Off the main thread: it can take a few seconds.
#[tauri::command]
async fn codex_plan_usage() -> Option<serde_json::Value> {
    tauri::async_runtime::spawn_blocking(codex_plan::read).await.ok().flatten()
}

/// The Claude plan's usage as Claude Code's own /usage says it (`claude -p
/// /usage`, no model turn): its text, read by core/plan.ts. While the island
/// is open, and from the Claude card's Refresh. Off the main thread.
#[tauri::command]
async fn claude_usage_text() -> Option<String> {
    tauri::async_runtime::spawn_blocking(claude_usage::read).await.ok().flatten()
}

/// Antigravity CLI quotas, asked of agy (`agy -p /usage`) when its pill
/// shows. Off the main thread: it can take a few seconds. None while Lumo
/// may not run agy headless (antigravity_cli.rs HEADLESS_WITH_ACCOUNT).
#[tauri::command]
async fn antigravity_plan_usage() -> Option<serde_json::Value> {
    tauri::async_runtime::spawn_blocking(antigravity_plan::read).await.ok().flatten()
}

/// Lumo runs agy headless with the user's Google sign-in (the chat names,
/// the plan's usage, the voice's helper): false while Google's terms don't
/// allow it, and the page hides what needs it (src/core/terms.ts).
#[tauri::command]
fn antigravity_headless() -> bool {
    antigravity_cli::headless()
}

/// The chat's name Antigravity CLI gave with the answer just come (over ACP:
/// acp_chat.rs), once; None when it gave none.
#[tauri::command]
fn chat_given_title(chat: String) -> Option<String> {
    acp_chat::take_given_title(&chat)
}

/// Lumo may read Claude Code's sign-in to ask Anthropic for the plan's
/// usage (plan_usage.rs READ_CLAUDE_TOKEN): the page hides Ask Anthropic otherwise.
#[tauri::command]
fn claude_token_allowed() -> bool {
    plan_usage::READ_CLAUDE_TOKEN
}

/// The Claude plan's usage asked of Anthropic with Claude Code's sign-in
/// (plan_usage.rs). Only when turned on in Settings; never on its own.
#[tauri::command]
async fn plan_usage_fetch(shared: State<'_, Shared>) -> Result<serde_json::Value, String> {
    if !plan_usage::READ_CLAUDE_TOKEN || !shared.settings.lock().unwrap().plan_usage_online {
        return Err("off".into());
    }
    plan_usage::fetch().await
}

#[tauri::command]
fn approval_decision(app: AppHandle, request_id: String, decision: String) {
    recap::record_decision(&app, &request_id, &decision);
    pipe::answer(&app, &request_id, &decision);
}

/// Send on an email's card the user changed: the email as it is now on the
/// card (mail_send.rs deliver checks it all again before sending).
#[tauri::command]
fn approval_mail_send(app: AppHandle, request_id: String, revised: serde_json::Value) {
    recap::record_decision(&app, &request_id, "allow");
    pipe::answer_mail(&app, &request_id, revised);
}

/// An option picked on the island for a question Claude Code asked.
#[tauri::command]
fn approval_answer(
    app: AppHandle,
    request_id: String,
    answers: std::collections::HashMap<String, serde_json::Value>,
) {
    // An answered question is not an Allow / Deny: nothing for the recap.
    recap::forget_request(&app, &request_id);
    pipe::answer_question(&app, &request_id, &answers);
}

/// The island has the card on screen, so the long wait for a human may begin.
/// Until this arrives the relay only waits a few hundred milliseconds, which is
/// what stops a paused or unresponsive island from freezing Claude Code.
#[tauri::command]
fn approval_ack(app: AppHandle, request_id: String) {
    pipe::acknowledge(&app, &request_id);
}

/// The chat's Antigravity CLI run in Auto, agy's own Turbo preset: its
/// requests go through without a card (src/island/hooks.ts). Nobody clicked,
/// so it is not a decision for the recap.
#[tauri::command]
fn approval_auto_allow(app: AppHandle, request_id: String) {
    recap::forget_request(&app, &request_id);
    pipe::auto_allow(&app, &request_id);
}

/// Nobody can act on this request — the island is paused, or another card is
/// already up. Claude Code falls back to asking in the terminal immediately.
#[tauri::command]
fn approval_decline(app: AppHandle, request_id: String) {
    recap::forget_request(&app, &request_id);
    pipe::decline(&app, &request_id);
}

// ── Chat, files and secrets ───────────────────────────────────────────────────

/// One chat turn with the provider picked in the chat view. API keys and any
/// file bytes stay on the Rust side.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn chat_send(
    app: AppHandle,
    shared: State<'_, Shared>,
    chats: State<'_, Chats>,
    chat_id: String,
    query: String,
    context: Option<ChatContext>,
    screen: Option<screen::ScreenContext>,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    permission_mode: Option<String>,
    permission_mode_agy: Option<String>,
    from_device: Option<bool>,
) -> Result<ChatReply, String> {
    // Asked from a phone, a tablet or another computer: computer use has its own switch then (remote.rs).
    remote::note_question(&chat_id, from_device == Some(true));
    // Held until the answer is done: the user can move to another chat, and
    // this one keeps being answered in the background.
    let chat = chats.get(&chat_id);
    // A chat loaded off screen (chat_load): this answer holds it from now on.
    chats.unpin(&chat_id);
    // The settings as they are now: a model, effort or permission picked
    // while this answer is written goes with the next message. The chat's own
    // provider and model, when the page names them, answer it; so do its own
    // permissions, kept for its computer use turns too (computer.rs); so does
    // its own effort.
    let permissions = chat::permissions_of(permission_mode.as_deref(), permission_mode_agy.as_deref());
    if permissions.is_some() {
        chat::set_chat_permissions(&chat_id, permissions.clone());
    }
    let settings = chat::with_pick(shared.settings.lock().unwrap().clone(), provider.as_deref(), model.as_deref(), effort.as_deref());
    let settings = chat::with_permissions(settings, permissions.as_ref());
    // The screenshots stay in the inbox with the chat that sent them, like its
    // dropped files: its question shows them, and editing it sends them again.
    // They go when the chat is deleted (files.rs release), or with the inbox's
    // tidying once no chat names them.
    chat::send(&app, &chat, &settings, query, context, screen).await
}

/// The models a provider offers, for the picker in the chat view. Only asked
/// once the user picked that provider, and only with its key or address.
#[tauri::command]
async fn chat_models(app: AppHandle, shared: State<'_, Shared>, provider: String) -> Result<Vec<ModelInfo>, String> {
    let settings = shared.settings.lock().unwrap().clone();
    // Unsloth Studio picked while it is off: started first, when Lumo may.
    if provider == "unsloth" {
        unsloth_studio::ensure(&app, &settings, |_| {}).await?;
    }
    // Lumo's own Mantissa: the models ready in its folder, named without
    // starting it. A look at the picker (a chat restored when Lumo opens)
    // started an engine that holds ~23 GB of RAM and the card's memory; the
    // first message starts the one picked (chat.rs), or Start Mantissa under
    // it (mantissa_start). Off with "Start and stop it by itself" off too:
    // the models are there, and Start Mantissa under them.
    if provider == mantissa::PROVIDER && !settings.mantissa_url.trim().is_empty() {
        return Ok(mantissa::models(&settings));
    }
    chat::models(&settings, &provider).await
}

/// The OpenRouter key's credits, for the line next to the chat's model picker.
/// Asked only while "Show remaining usage in the chat" is on, OpenRouter is
/// the chat's provider and has a key; the island asks when the chat opens and
/// after an answer. Anthropic and OpenAI need no call: their numbers come with
/// each answer (`chat-usage`).
#[tauri::command]
async fn chat_usage(shared: State<'_, Shared>) -> Result<Option<chat_usage::ChatUsage>, String> {
    let settings = shared.settings.lock().unwrap().clone();
    if !settings.chat_show_usage || settings.chat_provider != "openrouter" {
        return Ok(None);
    }
    chat_usage::openrouter().await
}

/// Settings → Local models → Connect: does the server answer, and with which models?
#[tauri::command]
async fn local_connect(provider: String, url: String) -> Result<local_chat::Connected, String> {
    // Mantissa is given its folder, not an address: Lumo starts it there (mantissa.rs).
    if provider == mantissa::PROVIDER {
        return mantissa::connect(&url);
    }
    local_chat::connect(&provider, &url).await
}

/// Settings → Local models: the models Ollama or LM Studio holds in memory now.
#[tauri::command]
async fn local_loaded(provider: String) -> Result<Vec<local_models::Loaded>, String> {
    local_models::loaded(&provider).await
}

/// What the chat's local model can do (pictures, tools, reasoning, its
/// context), as its server says, for the model picker. Nothing is known of a
/// server that isn't Ollama or LM Studio, or isn't connected.
#[tauri::command]
async fn local_caps(shared: State<'_, Shared>, provider: String, model: String) -> Result<local_models::Caps, String> {
    let settings = shared.settings.lock().unwrap().clone();
    Ok(match local_chat::server(&settings, &provider) {
        Some(server) => local_models::caps(&server, &model).await,
        None => local_models::Caps::default(),
    })
}

/// The chat picker: which of `models` the local server holds in memory now.
#[tauri::command]
async fn local_loaded_of(provider: String, models: Vec<String>) -> Result<Vec<String>, String> {
    local_models::loaded_of(&provider, &models).await
}

/// The chat picker's +: loads a local model, how far told as `local-load` events.
#[tauri::command]
async fn local_load(app: AppHandle, provider: String, model: String) -> Result<(), String> {
    local_models::load_for_picker(&app, &provider, &model).await
}

/// The chat picker's −: a local model leaves the server's memory.
#[tauri::command]
async fn local_unload_model(provider: String, model: String) -> Result<(), String> {
    local_models::unload(&provider, &model).await
}

/// Settings → Local models → Free memory: every model the server holds is unloaded.
#[tauri::command]
async fn local_unload(provider: String) -> Result<usize, String> {
    local_models::unload_all(&provider).await
}

/// Settings → Local models → Download: the model is downloaded to the server,
/// its progress told as `local-pull` events; returns once it is there.
#[tauri::command]
async fn local_pull(app: AppHandle, provider: String, model: String) -> Result<(), String> {
    local_models::pull(&app, &provider, &model).await
}

/// Settings → Local models → Unsloth Studio: installed, off, starting or on, and who started it.
#[tauri::command]
async fn unsloth_studio_status(shared: State<'_, Shared>) -> Result<unsloth_studio::Status, String> {
    let settings = shared.settings.lock().unwrap().clone();
    Ok(unsloth_studio::status(&settings).await)
}

/// Settings → Local models → Start now: Unsloth Studio started in the background.
#[tauri::command]
async fn unsloth_studio_start(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    let settings = shared.settings.lock().unwrap().clone();
    unsloth_studio::start_now(&app, &settings).await
}

/// Settings → Local models → Stop now: the Unsloth Studio Lumo started stops.
#[tauri::command]
async fn unsloth_studio_stop(app: AppHandle) -> Result<bool, String> {
    Ok(unsloth_studio::stop_owned(&app).await)
}

/// Settings → Local models → Mantissa: what its folder holds (`dir`, the
/// connected one when empty), for the lines under it and the switches it offers.
#[tauri::command]
fn mantissa_install(shared: State<'_, Shared>, dir: String) -> mantissa::Install {
    let dir = if dir.trim().is_empty() { shared.settings.lock().unwrap().mantissa_dir.clone() } else { dir };
    mantissa::install_for_settings(&dir)
}

/// Settings → Local models → Mantissa, before a folder is named: one in the usual places, if any.
#[tauri::command(async)]
fn mantissa_find() -> Option<String> {
    mantissa::find()
}

/// `settings` with the model the picker shows, when it names one.
fn with_mantissa_model(mut settings: settings::Settings, model: Option<String>) -> settings::Settings {
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
        settings.chat_models.insert(mantissa::PROVIDER.to_string(), model);
    }
    settings
}

/// Settings → Local models → Mantissa, and the picker: off, starting or on,
/// who started it, and whether it runs `model` (the one picked when none).
#[tauri::command]
async fn mantissa_status(shared: State<'_, Shared>, model: Option<String>) -> Result<mantissa::Status, String> {
    let settings = with_mantissa_model(shared.settings.lock().unwrap().clone(), model);
    Ok(mantissa::status(&settings).await)
}

/// The pictures waiting in the chat's attachments, for Mantissa to read before
/// they are sent (photos_ahead.rs). Not async: said in the order they changed.
#[tauri::command]
fn mantissa_pictures(app: AppHandle, paths: Vec<String>, sent: bool) {
    photos_ahead::set(&app, paths, sent);
}

/// Settings → Local models → Mantissa → Start now (or Restart, with the
/// settings of now), and Start Mantissa under `model` in the picker.
#[tauri::command]
async fn mantissa_start(app: AppHandle, shared: State<'_, Shared>, model: Option<String>) -> Result<(), String> {
    let settings = with_mantissa_model(shared.settings.lock().unwrap().clone(), model);
    mantissa::start_now(&app, &settings).await
}

/// Settings → Local models → Mantissa → Stop now: the Mantissa Lumo started stops.
#[tauri::command]
async fn mantissa_stop(app: AppHandle) -> Result<bool, String> {
    Ok(mantissa::stop_owned(&app).await)
}

/// Settings → Local models → Mantissa → Qwen4's Context: the one it runs with
/// (else its config's), and whether a change reloads it now.
#[tauri::command]
async fn mantissa_qwen_context(shared: State<'_, Shared>) -> Result<mantissa::QwenContext, String> {
    let settings = shared.settings.lock().unwrap().clone();
    Ok(mantissa::qwen_context(&settings).await)
}

/// Settings → Local models → Mantissa → Qwen4's Context changed: a Qwen4 that
/// runs reloads with it (progress: `mantissa-server` events), else its config
/// takes it for the next start. Whether it reloads now.
#[tauri::command]
async fn mantissa_set_qwen_context(app: AppHandle, shared: State<'_, Shared>, context: u64) -> Result<bool, String> {
    let settings = shared.settings.lock().unwrap().clone();
    mantissa::set_qwen_context(&app, &settings, context).await
}

/// Settings → Local models → Mantissa → Set up (Qwen4, with its files and
/// context) or Download (Inkling): Mantissa's own tools in a window of their own.
#[tauri::command]
async fn mantissa_setup(app: AppHandle, shared: State<'_, Shared>, model: String, quant: Option<String>, context: Option<u64>) -> Result<(), String> {
    let settings = shared.settings.lock().unwrap().clone();
    mantissa::setup(&app, &settings, &model, quant.as_deref(), context).await
}

/// Settings → Local models → Mantissa → Qwen4 → Drafting: "dflash2", "auto",
/// "mtp" or "none", written into Mantissa's own config (mantissa.rs set_drafting).
#[tauri::command(async)]
fn mantissa_drafting(shared: State<'_, Shared>, draft: String) -> Result<(), String> {
    let settings = shared.settings.lock().unwrap().clone();
    mantissa::set_drafting(&settings, &draft)
}

/// Settings → Local models → Mantissa → Qwen4 → Drafting → Download: DFlash 2, in a window of its own.
#[tauri::command(async)]
fn mantissa_dflash2_download(shared: State<'_, Shared>) -> Result<(), String> {
    let settings = shared.settings.lock().unwrap().clone();
    mantissa::download_dflash2(&settings)
}

/// Stores the custom server's key for the address typed next to it; it is only
/// ever sent to that address.
#[tauri::command(async)]
fn local_set_key(url: String, key: String, provider: Option<String>) -> Result<(), String> {
    local_chat::set_key(provider.as_deref().unwrap_or("custom"), &url, &key)
}

/// A new chat on screen, `chat_id`. An answer still being written in the
/// one before goes on in the background.
#[tauri::command]
fn chat_reset(chats: State<Chats>, chat_id: String) {
    chats.focus(&chat_id).reset();
    // Its Claude Code, waiting for a message of the conversation before, goes.
    claude_code::close(&chat_id);
    codex_chat::close(&chat_id);
    acp_chat::close(&chat_id);
    antigravity_cli::close(&chat_id);
}

/// A deleted chat: its CLI, waiting for its next message, ends, and the
/// agents it started with it (each provider tells the island they ended).
#[tauri::command]
fn chat_close(chat_id: String) {
    chat::clear_mid_turn(&chat_id);
    chat::set_chat_permissions(&chat_id, None);
    claude_code::close(&chat_id);
    codex_chat::close(&chat_id);
    acp_chat::close(&chat_id);
    antigravity_cli::close(&chat_id);
}

/// The shield picked another mode in chat `chat_id`: from now on its turns go
/// by it, and so does the answer being written, from its next step (tools.rs
/// `asking_now`, claude_code.rs `follow`, computer.rs `asks_now`). The other
/// CLIs take it with the next message.
#[tauri::command]
fn chat_permissions(chat_id: String, permission_mode: Option<String>, permission_mode_agy: Option<String>) {
    chat::set_chat_permissions(&chat_id, chat::permissions_of(permission_mode.as_deref(), permission_mode_agy.as_deref()));
    claude_code::shield_changed(chat_id);
}

/// The chat's Stop button: ends the answer being written. `chat_send` then
/// returns what was written so far, marked stopped.
#[tauri::command]
fn chat_stop(chats: State<Chats>, chat_id: String) {
    chat::clear_mid_turn(&chat_id);
    chats.stop(&chat_id);
}

/// Queues a user message typed while `chat_id` is answering, to be delivered
/// at its next step/tool (or as the next turn if no more steps run).
#[tauri::command]
fn chat_queue_add(chat_id: String, id: String, text: String) -> bool {
    chat::queue_mid_turn(&chat_id, &id, &text)
}

/// Removes a queued mid-turn message of `chat_id` (Edit / Cancel) if it has
/// not been delivered yet.
#[tauri::command]
fn chat_queue_take(chat_id: String, id: String) -> bool {
    chat::unqueue_mid_turn(&chat_id, &id)
}

/// "Stop this agent" on the chat's Agents card: stops that one agent the
/// chat's CLI started (Claude Code's `stop_task`), the others go on.
#[tauri::command]
fn chat_stop_agent(chat_id: String, agent_id: String, source: Option<String>) -> Result<(), String> {
    chat_agents::stop(&chat_id, &agent_id, source.as_deref())
}

/// Ask on a row of agy's subagents over ACP (`askDirect`): the user's text,
/// as typed, to that one agent. Waits a moment for agy to refuse it.
#[tauri::command]
async fn chat_write_agent(chat_id: String, agent_id: String, text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || chat_agents::write(&chat_id, &agent_id, &text)).await.map_err(|e| e.to_string())?
}

/// "Give it the turn" on an agent waiting for the computer: first in line
/// (computer_turns.rs); it gets the computer once the holder lets it go.
#[tauri::command]
fn chat_computer_first(app: AppHandle, chat_id: String, agent_id: String) {
    computer_turns::put_first(&app, &chat_id, &agent_id);
}

/// Watch on an agent's row (views/browser-watch.ts): a picture of its
/// browser tab, asked again and again only while it is on screen in the
/// island (browser.rs frame). Async: the DevTools calls are answered on the
/// main thread, which a synchronous command would hold.
#[tauri::command]
async fn chat_browser_frame(app: AppHandle, chat_id: String, agent_id: String) -> Result<serde_json::Value, String> {
    browser::frame(&app, &chat_id, &agent_id).await
}

/// Lumo's commands, for its own pages only: whatever page or frame of an
/// agent's browser tab (browser.rs) calls one is refused. Lumo has no app ACL
/// manifest, so Tauri lets any page served from a local address (Lumo's own,
/// even framed in a web page) call the app's commands, whatever its window;
/// the tabs' blocked addresses are the first wall, this the second.
fn own_pages_only<R: tauri::Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let webview = invoke.message.webview_ref();
        if browser::from_tab(webview.label()) || browser::from_tab(webview.window_ref().label()) {
            invoke.resolver.reject("Lumo's commands can't be called from a browser tab.");
            return true;
        }
        handler(invoke)
    }
}

/// "Send now and stop them": the chat's next message may start its CLI again
/// with other settings, ending the agents still at work (chat_agents.rs WOULD_STOP).
#[tauri::command]
fn chat_allow_restart(chat_id: String) {
    chat_agents::allow_restart(&chat_id);
}

/// An edited message: the conversation goes back to its first `keep` turns
/// (as `chat_send` counted them) before the edited one is sent.
#[tauri::command]
fn chat_rewind(chats: State<Chats>, chat_id: String, keep: usize) {
    chats.get(&chat_id).rewind(keep);
    // Its CLI is in the session the edit leaves: what it would still write by
    // itself, and the agents it started, belong to the answers dropped
    // (as chat_reset and chat_close, for each CLI kept between two turns).
    claude_code::close(&chat_id);
    codex_chat::close(&chat_id);
    acp_chat::close(&chat_id);
    antigravity_cli::close(&chat_id);
}

/// The × of one of the chat's files: out of the chat's context from the next
/// question on (chat.rs `forget_file`), and out of its folder when it is
/// there (files.rs `forget_files`); one read where it is stays.
#[tauri::command]
fn chat_forget_file(chats: State<Chats>, chat_id: String, name: String, path: String) {
    // A project member's chat is the project's (orchestra.rs), not one of the chats.
    match orchestra::held_chat(&chat_id) {
        Some(chat) => chat.forget_file(&name, &path),
        None => chats.get(&chat_id).forget_file(&name, &path),
    }
    files::forget_files(&chat_id, &[path]);
}

/// The files a question takes leave the inbox for its chat's folder (files.rs
/// `adopt`); each one's path from then on, in order.
#[tauri::command]
async fn chat_files_adopt(items: Vec<files::Adopt>) -> Vec<String> {
    let asked: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
    tauri::async_runtime::spawn_blocking(move || files::adopt(&items)).await.unwrap_or(asked)
}

/// An edited question went without some of the files the turns it replaced
/// had: they leave the chat's folder (files.rs `forget_files`).
#[tauri::command]
async fn chat_files_forget(chat: String, paths: Vec<String>) -> usize {
    tauri::async_runtime::spawn_blocking(move || files::forget_files(&chat, &paths)).await.unwrap_or(0)
}

/// The commands Claude Code's last chat turn said it has, for the "/" menu; None before one.
#[tauri::command]
fn chat_commands() -> Option<Vec<String>> {
    claude_code::commands()
}

/// The chat's /context, asked of its Claude Code without a line in the chat
/// (the usage menu opening): None when it has none waiting between two turns.
#[tauri::command]
async fn chat_context_report(app: tauri::AppHandle, chat: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || claude_code::context_report(&app, &chat)).await.ok().flatten()
}

/// One turn of a chat from the history, as the island keeps it.
#[derive(serde::Deserialize)]
struct SavedTurn {
    role: String,
    content: String,
}

/// Opens a chat from the history: what was said, and the Claude Code session
/// or Antigravity CLI conversation that answered it, if any, so the next
/// question continues it.
#[tauri::command]
fn chat_restore(chats: State<Chats>, chat_id: String, turns: Vec<SavedTurn>, session: Option<String>, cli: Option<String>, compact: Option<SavedCompact>) {
    let chat = chats.focus(&chat_id);
    let turns: Vec<(String, String)> = turns.into_iter().map(|t| (t.role, t.content)).collect();
    let compact = compact.map(|c| (c.upto, c.summary));
    // Back to a chat Rust still holds as it was left: its conversation stays,
    // with what a local model read and ran, rather than its text only.
    if !chat.holds(&turns, &compact) {
        chat.restore(turns, session, cli, compact);
    }
}

/// chat_restore for a chat that is not on screen: the Listening events use it
/// to answer in the chat that asked while the user is in another one. Unlike
/// chat_restore it leaves the chat on screen alone (focus would forget its
/// conversation, which Rust holds, once it is idle). The saved turns are only
/// taken when Rust holds no conversation for the chat: when it does (the
/// chat on screen, or an answer to an earlier event still being written) its
/// own is the newer one, and restoring would drop that answer.
#[tauri::command]
fn chat_load(chats: State<Chats>, chat_id: String, turns: Vec<SavedTurn>, session: Option<String>, cli: Option<String>, compact: Option<SavedCompact>) {
    // Held only because it was on screen a moment ago (Chats::focus keeps a
    // few): no answer of its own runs, and the saved turns win unless they
    // are its own.
    let idle = chats.find(&chat_id).is_some_and(|held| Arc::strong_count(&held) == 2);
    let (chat, fresh) = chats.load(&chat_id);
    let turns: Vec<(String, String)> = turns.into_iter().map(|t| (t.role, t.content)).collect();
    let compact = compact.map(|c| (c.upto, c.summary));
    if fresh || (idle && !chat.holds(&turns, &compact)) {
        chat.restore(turns, session, cli, compact);
    }
}

/// A chat's /compact, as its saved file keeps it: the summary of its first `upto` turns.
#[derive(serde::Deserialize, serde::Serialize)]
struct SavedCompact {
    upto: usize,
    summary: String,
}

/// /compact with a provider called by its API: the chat's model sums the
/// conversation up, and the summary stands for its turns from then on (chat.rs
/// `compact`). None: nothing new to sum up.
#[tauri::command]
async fn chat_compact(shared: State<'_, Shared>, chats: State<'_, Chats>, chat_id: String) -> Result<Option<chat::Compacted>, String> {
    let chat = chats.get(&chat_id);
    let settings = shared.settings.lock().unwrap().clone();
    chat::compact(&chat, &settings).await
}

/// "Attach a file" in the chat: the system's file picker, then the same copy
/// into the inbox as a drop. Only a file the user picked there can be added.
/// The picker belongs to the island (`window`), so it shows over it.
#[tauri::command]
async fn pick_file(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<DroppedFile>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tauri::async_runtime::spawn_blocking(move || app.dialog().file().set_parent(&window).blocking_pick_file())
        .await
        .map_err(|e| e.to_string())?;
    let Some(picked) = picked else { return Ok(None) };
    let path = picked.into_path().map_err(|e| e.to_string())?.to_string_lossy().to_string();
    files::allow_dropped([path.clone()]);
    files::ingest(&path, &mut |_, _| {}).map(Some)
}

/// "Choose…" in the Listening panel's form: the system's folder picker. Only
/// the path is handed back; nothing is read until the user starts listening.
/// The picker belongs to the island (`window`): the island is always on top,
/// and a window of no one's would open under it.
#[tauri::command]
async fn pick_folder(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tauri::async_runtime::spawn_blocking(move || app.dialog().file().set_parent(&window).blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    let Some(picked) = picked else { return Ok(None) };
    Ok(Some(picked.into_path().map_err(|e| e.to_string())?.to_string_lossy().to_string()))
}

// ── The chat's screen button ──────────────────────────────────────────────────
//
// Each of these runs only when the user clicks its entry in the menu
// (screen.rs): nothing is listed or captured in the background.

/// The displays, for the menu's "Screen 1", "Screen 2"… entries. Captures nothing.
#[tauri::command]
async fn screen_displays() -> Result<Vec<screen::Display>, String> {
    tauri::async_runtime::spawn_blocking(screen::displays).await.map_err(|e| e.to_string())?
}

/// "Open windows": titles and app names of the visible windows, for the menu
/// to list (and for `screen_window_share` to pick from).
#[tauri::command]
async fn screen_windows() -> Result<Vec<screen::WindowInfo>, String> {
    tauri::async_runtime::spawn_blocking(share::windows).await.map_err(|e| e.to_string())?
}

/// The windows picked in the menu (all of them when `ids` is empty), each
/// with what it shows: its text and the document it has open.
#[tauri::command]
async fn screen_window_share(ids: Vec<i64>) -> Result<Vec<share::SharedWindow>, String> {
    tauri::async_runtime::spawn_blocking(move || share::read_windows(&ids)).await.map_err(|e| e.to_string())?
}

/// A screenshot of one picked window, for the providers that see images.
#[tauri::command]
async fn screen_window_shot(id: i64) -> Result<screen::Shot, String> {
    tauri::async_runtime::spawn_blocking(move || share::window_shot(id)).await.map_err(|e| e.to_string())?
}

/// "Browser tabs": the tabs open in Edge and Chrome, titles and addresses.
#[tauri::command]
async fn screen_tabs() -> Result<Vec<share::BrowserTab>, String> {
    tauri::async_runtime::spawn_blocking(share::tabs).await.map_err(|e| e.to_string())?
}

/// The tabs picked in the menu (all of them when `ids` is empty), each with
/// its page's text.
#[tauri::command]
async fn screen_tab_share(ids: Vec<String>) -> Result<Vec<share::BrowserTab>, String> {
    share::read_tabs(ids).await
}

/// A screenshot of one display (`display`, from 0) or all of them, into the
/// inbox, with a preview for the island to show before anything is sent. The
/// island keeps itself out of the picture meanwhile (Windows 10 2004 and later:
/// content protection, which Lumo never uses otherwise).
#[tauri::command]
async fn screen_capture(app: AppHandle, display: Option<usize>) -> Result<Vec<screen::Shot>, String> {
    tauri::async_runtime::spawn_blocking(move || screen::capture_unseen(&app, display))
        .await
        .map_err(|e| e.to_string())?
}

/// Cancel in the preview: the screenshots are deleted from the inbox.
#[tauri::command(async)]
fn screen_discard(paths: Vec<String>) {
    screen::discard(&paths);
}

/// "Folder open in File Explorer": that folder and what is in it (names,
/// sizes, dates), now shared with the chat.
#[tauri::command]
async fn screen_explorer() -> Result<Option<explorer::ExplorerFolder>, String> {
    tauri::async_runtime::spawn_blocking(explorer::share).await.map_err(|e| e.to_string())?
}

/// Every folder open in File Explorer, names only, the front window's first:
/// the menu's list. Lists nothing; remembers nothing.
#[tauri::command]
async fn screen_explorer_peek_all() -> Result<Vec<explorer::ExplorerFolder>, String> {
    tauri::async_runtime::spawn_blocking(explorer::peek_all).await.map_err(|e| e.to_string())?
}

/// The folders open in File Explorer that the user picked (every open one
/// for none), each with what is in it, now shared with the chat.
#[tauri::command]
async fn screen_explorer_share(paths: Vec<String>) -> Result<Vec<explorer::ExplorerFolder>, String> {
    tauri::async_runtime::spawn_blocking(move || explorer::share_all(&paths)).await.map_err(|e| e.to_string())?
}

/// A question sent with a shared folder: the file of it that the question
/// names, copied into the inbox like a picked file, or nothing.
#[tauri::command]
async fn explorer_attach(folder: String, query: String) -> Result<Option<DroppedFile>, String> {
    tauri::async_runtime::spawn_blocking(move || explorer::attach(&folder, &query)).await.map_err(|e| e.to_string())?
}

/// The chat's preview of an attached picture: a data URL, or nothing for a
/// file that isn't a picture in the inbox.
#[tauri::command]
async fn file_preview(path: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || files::preview(&path)).await.ok().flatten()
}

/// Copies a dropped file into the inbox and reports its name back. Off the
/// main thread: a big file takes a while to copy, and the island keeps moving.
#[tauri::command]
async fn ingest_file(app: AppHandle, path: String) -> Result<DroppedFile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // The upload bar follows these: the bytes that landed in the inbox.
        let mut progress = |done: u64, total: u64| {
            let _ = app.emit("ingest-progress", serde_json::json!({ "source": path, "done": done, "total": total }));
        };
        files::ingest(&path, &mut progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Files waiting in the field taken out (their ×), or a deleted chat's
/// copies a Lumo before this one left in the inbox: they go, but for those
/// `keep` (a field, another chat) still names. Only files directly in the
/// inbox are touched.
#[tauri::command]
async fn inbox_release(paths: Vec<String>, keep: Vec<String>) -> usize {
    tauri::async_runtime::spawn_blocking(move || files::release(&paths, &keep)).await.unwrap_or(0)
}

/// When Lumo starts: the inbox's files no field and no chat names in `keep` go.
#[tauri::command]
async fn inbox_tidy(keep: Vec<String>) -> usize {
    tauri::async_runtime::spawn_blocking(move || files::tidy(&keep)).await.unwrap_or(0)
}

/// Ctrl+V in the chat with an image (or a file the page can read): its bytes,
/// sent raw, written into the inbox like a dropped file. The name rides in the
/// `x-lumo-name` header, percent-encoded.
#[tauri::command]
async fn paste_file(request: tauri::ipc::Request<'_>) -> Result<DroppedFile, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(i18n::t("Couldn't paste this."));
    };
    if bytes.len() > files::MAX_PASTE {
        return Err(i18n::t("This file is too big to paste. Attach it with the paperclip instead."));
    }
    let name = request
        .headers()
        .get("x-lumo-name")
        .and_then(|v| v.to_str().ok())
        .and_then(explorer::percent_decode_text)
        .unwrap_or_default();
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || files::write_in(&name, &bytes)).await.map_err(|e| e.to_string())?
}

/// Ctrl+V in the chat found no text and no image: the file copied in File
/// Explorer (CF_HDROP), copied into the inbox; nothing when there is none.
#[tauri::command]
async fn paste_copied_file() -> Result<Option<DroppedFile>, String> {
    tauri::async_runtime::spawn_blocking(clipboard::paste_copied_file).await.map_err(|e| e.to_string())?
}

/// The text on the clipboard, for the right-click menu's Paste.
#[tauri::command]
async fn clipboard_text() -> Option<String> {
    tauri::async_runtime::spawn_blocking(clipboard::text).await.ok().flatten()
}

/// The chat providers that are set up, for the model picker: a key in the
/// credential store, or the CLI on this computer with Lumo's hooks in place
/// (Claude Code, Antigravity CLI), or the CLI on this computer (Codex). The
/// model servers are the page's to judge (their address in the settings).
/// Async: the credential store and the disk may take a moment, and the main
/// thread is not kept waiting.
#[tauri::command]
async fn chat_providers() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut ready = Vec::new();
        for (id, key) in [
            ("anthropic", "anthropic-api-key"),
            ("google", "google-api-key"),
            ("openai", "openai-api-key"),
            ("openrouter", "openrouter-api-key"),
        ] {
            if secrets::present(key) {
                ready.push(id.to_string());
            }
        }
        if claude_code::ready() {
            ready.push("claude-code".to_string());
        }
        // Over ACP agy asks for its commands itself: its hooks aren't needed.
        let antigravity_hooks = !antigravity_cli::headless() || agents::list().iter().any(|a| a.id == "antigravity" && a.installed);
        if !platform::agy_candidates().is_empty() && antigravity_hooks {
            ready.push("antigravity-cli".to_string());
        }
        if codex_chat::ready() {
            ready.push("codex".to_string());
        }
        for provider in [acp_chat::COPILOT, acp_chat::CURSOR] {
            if acp_chat::ready(provider) {
                ready.push(provider.to_string());
            }
        }
        ready
    })
    .await
    .unwrap_or_default()
}

/// The island may only ask whether a key exists — never read it.
#[tauri::command(async)]
fn secret_present(key: String) -> bool {
    secrets::present(&key)
}

#[tauri::command(async)]
fn secret_set(app: AppHandle, key: String, value: String) -> Result<(), String> {
    // Bound to its server's address: only local_set_key may store it.
    if key == local_chat::CUSTOM_KEY || key == local_chat::UNSLOTH_KEY {
        return Err("use local_set_key".into());
    }
    // The webhooks' secrets are Lumo's own (listen_events.rs), not a key the user types.
    if key == listen_events::SECRETS_KEY {
        return Err("unknown key".into());
    }
    // Google's permission comes only from a sign-in (google_calendar.rs).
    if key == google_calendar::REFRESH_KEY {
        return Err("unknown key".into());
    }
    let before = (key == "github-token").then(|| secrets::get(&key));
    secrets::set(&key, &value)?;
    secret_changed(&app, &key);
    if let Some(before) = before {
        if secrets::get(&key) != before {
            integrations::github_token_changed(&app);
        }
    }
    Ok(())
}

#[tauri::command(async)]
fn secret_clear(app: AppHandle, key: String) -> Result<(), String> {
    // Google's permission leaves only through google_calendar_sign_out, which tells Google too.
    if key == google_calendar::REFRESH_KEY {
        return Err("use google_calendar_sign_out".into());
    }
    let had = key == "github-token" && secrets::present(&key);
    secrets::clear(&key)?;
    secret_changed(&app, &key);
    if had {
        integrations::github_token_changed(&app);
    }
    Ok(())
}

/// What follows a key at once: the inbox reconnects, the home's live
/// activities fetch the calendar again.
fn secret_changed(app: &AppHandle, key: &str) {
    if key.starts_with("mail-") {
        mail::keys_changed();
    }
    if key == calendar::URL_KEY {
        calendar::address_changed();
        let _ = app.emit_to(island::WINDOW_LABEL, "calendar-changed", ());
    }
    if key == google_calendar::CLIENT_ID_KEY || key == google_calendar::CLIENT_SECRET_KEY {
        google_calendar::client_changed();
        let _ = app.emit_to(island::WINDOW_LABEL, google_calendar::CHANGED_EVENT, ());
    }
}

/// Opens the configured n8n instance — the URL lives in the Credential Manager.
#[tauri::command(async)]
fn open_n8n() {
    if let Some(url) = secrets::get("n8n-url") {
        open_url(url);
    }
}

/// Refresh buttons in the integration cards.
#[tauri::command]
async fn refresh_integration(app: AppHandle, id: String) {
    integrations::poll_once(app, &id).await;
}

/// The GitHub card was opened: refetch its `section` ("pulse" or "activity")
/// if it is stale. The pollers still decline while the pill is off or paused.
#[tauri::command]
fn github_refresh(section: String) {
    integrations::github_refresh_if_stale(&section);
}

/// Lets the island write to the same log as the Rust side.
#[tauri::command]
fn log_line(message: String) {
    log::line(format!("ui  {message}"));
}

// ── Global shortcuts ──────────────────────────────────────────────────────────

/// How each global shortcut went: registered, taken by another app, and so on.
#[tauri::command]
fn shortcuts_status(app: AppHandle) -> shortcuts::Report {
    shortcuts::status(&app)
}

/// Settings is recording a new combination: let go of ours meanwhile, so the
/// keys reach the recorder instead of running an action. `false` takes them back.
#[tauri::command]
fn shortcuts_suspend(app: AppHandle, shared: State<Shared>, suspended: bool) {
    if suspended {
        shortcuts::release(&app);
    } else {
        let stored = shared.settings.lock().unwrap().shortcuts.clone();
        shortcuts::apply(&app, &stored);
    }
}

// ── Settings window ───────────────────────────────────────────────────────────

/// WebView2 allows exactly one browser environment per app, and its options are
/// fixed by whichever webview is created first. Every window must therefore ask
/// for the *same* arguments as the island (see `additionalBrowserArgs` in
/// tauri.conf.json) — a mismatch makes the second window come up blank, with no
/// error anywhere.
#[cfg(not(feature = "e2e"))]
pub(crate) const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";
/// The end-to-end tests' build only (`--features e2e`, never a release): the
/// same arguments plus the DevTools port msedgedriver attaches to on this
/// machine. The island's own copy is in tauri.e2e.conf.json.
#[cfg(feature = "e2e")]
pub(crate) const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --remote-debugging-port=9222";

/// In a dev build the pages are served by Vite, so the second window needs the
/// absolute dev URL; a bundled build resolves it inside the app bundle.
fn settings_page_url(app: &AppHandle) -> WebviewUrl {
    #[cfg(dev)]
    if let Some(mut base) = app.config().build.dev_url.clone() {
        base.set_path("/settings.html");
        return WebviewUrl::External(base);
    }
    let _ = app;
    WebviewUrl::App("settings.html".into())
}

/// The settings window is created the first time it is asked for ("Open in a
/// window"), not at launch: most launches never show it, and a webview made
/// at launch is one more process starting with Lumo and staying for nothing.
/// Afterwards it is only ever shown and hidden. It must ask for BROWSER_ARGS,
/// as the computer overlay (computer.rs), also made later, does: a window
/// asking for other arguments comes up blank.
fn create_settings_window(app: &AppHandle) -> Option<WebviewWindow> {
    let url = settings_page_url(app);
    match WebviewWindowBuilder::new(app, confirmed::SETTINGS_WINDOW, url)
        .additional_browser_args(BROWSER_ARGS)
        .title(i18n::t("Settings — Lumo"))
        // Room for the section list on the left and the section beside it.
        .inner_size(780.0, 680.0)
        .min_inner_size(600.0, 480.0)
        .resizable(true)
        .visible(false)
        .center()
        .build()
    {
        Ok(win) => {
            // Closing it must only hide it, or it could never be reopened.
            let hidden = win.clone();
            win.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = hidden.hide();
                    // Hidden, it keeps only what it needs to come back (webview_memory.rs).
                    webview_memory::set_low(&hidden, true);
                }
            });
            Some(win)
        }
        Err(err) => {
            log::line(format!("settings window failed: {err}"));
            None
        }
    }
}

fn show_settings_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window(confirmed::SETTINGS_WINDOW).or_else(|| create_settings_window(app)) else {
        return;
    };
    webview_memory::set_low(&win, false);
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
}

/// Async: a window made from a command that runs on the main thread (a
/// synchronous one) would wait on that same thread, and never come.
#[tauri::command]
async fn open_settings_window(app: AppHandle) {
    show_settings_window(&app);
}

/// The app identifier (tauri.conf.json): the keychain service, and the folder
/// of Lumo's data and of its WebView's.
pub const IDENTIFIER: &str = "com.rccrd12.lumo";

pub fn run() {
    // Before anything opens a folder or a WebView starts.
    migrate::folders();
    migrate::engine();
    migrate::keys();
    migrate::registry();
    webview_runtime::ensure();
    let mut loaded = settings::load();
    // Mantissa where it is installed now, so nobody points Lumo there by hand.
    if mantissa::follow_install(&mut loaded) {
        let _ = settings::save(&loaded);
    }
    i18n::set_picked(&loaded.language);
    let gate = Arc::new(PollGate::new());

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            let _ = app.emit_to(island::WINDOW_LABEL, "tray", "open".to_string());
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_dialog::init());
    builder = builder.plugin(shortcuts::plugin());

    builder
        .manage(Shared {
            settings: Mutex::new(loaded.clone()),
            gate: gate.clone(),
        })
        .manage(Pending::default())
        .manage(Chats::default())
        .manage(shortcuts::Registry::default())
        .manage(recap::load())
        .invoke_handler(own_pages_only(tauri::generate_handler![
            boot,
            orchestra::orchestra_list,
            orchestra::orchestra_create,
            orchestra::orchestra_open,
            orchestra::orchestra_send,
            orchestra::orchestra_answer,
            orchestra::orchestra_stop,
            orchestra::orchestra_update,
            orchestra::orchestra_rename,
            orchestra::orchestra_set_pick,
            orchestra::orchestra_keep_answer,
            orchestra::orchestra_keep_context,
            orchestra::orchestra_compact,
            orchestra::orchestra_retry,
            orchestra::orchestra_unqueue,
            orchestra::orchestra_heard,
            orchestra::orchestra_forget,
            github_tools::github_repo_names,
            orchestra::orchestra_delete,
            orchestra::orchestra_resolve,
            orchestra::orchestra_delete_thread,
            orchestra::orchestra_read_file,
            save_settings,
            set_system_languages,
            set_collapsed,
            set_island_rect,
            focus_window,
            hold_clicks,
            reposition,
            list_monitors,
            open_url,
            outlook::outlook_status,
            mail::mail_accounts,
            mail::mail_view,
            mail::mail_html,
            mail::mail_server_for,
            mail::mail_account_add,
            mail::mail_account_remove,
            open_in_vscode,
            open_session,
            open_claude_desktop,
            cli_info,
            cli_sign_in,
            open_file_in_vscode,
            quit_app,
            hooks_status,
            agent_hooks_status,
            hooks_preview,
            hooks_apply,
            agent_hooks_list,
            agent_hooks_preview,
            agent_hooks_apply,
            status_line_preview,
            status_line_apply,
            agy_status_line_preview,
            agy_status_line_apply,
            agy_quota_open,
            codex_plan_usage,
            antigravity_plan_usage,
            claude_usage_text,
            antigravity_headless,
            chat_given_title,
            claude_token_allowed,
            plan_usage_fetch,
            approval_decision,
            approval_answer,
            approval_mail_send,
            mail_send::pick_attachments,
            approval_ack,
            approval_auto_allow,
            approval_decline,
            log_line,
            chat_send,
            chat_models,
            chat_usage,
            local_connect,
            local_loaded,
            local_caps,
            local_loaded_of,
            local_load,
            local_unload_model,
            local_unload,
            local_pull,
            local_set_key,
            unsloth_studio_status,
            unsloth_studio_start,
            unsloth_studio_stop,
            mantissa_install,
            mantissa_find,
            mantissa_status,
            mantissa_pictures,
            mantissa_start,
            mantissa_stop,
            mantissa_drafting,
            mantissa_dflash2_download,
            mantissa_setup,
            mantissa_qwen_context,
            mantissa_set_qwen_context,
            chat_reset,
            chat_close,
            chat_permissions,
            chat_restore,
            chat_load,
            chat_compact,
            chat_title::chat_title,
            chat_commands,
            chat_context_report,
            chat_stop,
            chat_queue_add,
            chat_queue_take,
            chat_stop_agent,
            chat_write_agent,
            chat_computer_first,
            chat_browser_frame,
            chat_allow_restart,
            chat_rewind,
            chat_forget_file,
            chat_files_adopt,
            chat_files_forget,
            island_drag,
            island_resize,
            island_reset_size,
            island_recenter,
            pick_file,
            pick_folder,
            screen_displays,
            screen_windows,
            screen_window_share,
            screen_window_shot,
            screen_tabs,
            screen_tab_share,
            screen_capture,
            screen_discard,
            screen_explorer,
            screen_explorer_peek_all,
            screen_explorer_share,
            explorer_attach,
            listen::listen_add,
            listen::listen_cancel,
            listen::listen_add_local,
            listen::listen_cancel_local,
            listen_events::listen_fire,
            listen_events::listen_webhook_url,
            listen::listen_list,
            listen_github::listen_github_names,
            listen::listen_stop,
            listen::listen_move,
            listen::listen_pause,
            listen::listen_history,
            listen::listen_history_clear,
            live::live_token,
            live::live_models,
            live::live_read,
            live::live_find,
            live::live_document,
            live::live_open,
            live::live_open_app,
            live::live_help,
            live::live_help_stop,
            live::live_computer,
            computer::computer_resume,
            computer::computer_stop,
            computer::computer_ask,
            computer::computer_peek,
            computer::computer_element,
            live::live_computer_ready,
            live::live_microphone,
            typing::live_type,
            system_control::pc_control,
            pc_status::pc_status,
            window_control::pc_window,
            file_moves::pc_files_plan,
            file_moves::pc_files_apply,
            file_moves::pc_files_undo,
            notifications::pc_notifications,
            remote::remote_ready,
            remote::remote_reply,
            remote::remote_publish,
            remote::remote_notify,
            remote::remote_settled,
            remote::remote_status,
            remote::remote_number,
            remote::remote_models,
            remote::remote_disconnect,
            remote::remote_tailscale,
            remote::remote_tailscale_set,
            reminders::reminders_add,
            reminders::reminders_list,
            reminders::reminders_cancel,
            media::media_now,
            calendar::calendar_fetch,
            calendar::calendar_google_id,
            google_calendar::google_calendar_status,
            google_calendar::google_calendar_sign_in,
            google_calendar::google_calendar_cancel,
            google_calendar::google_calendar_sign_out,
            google_calendar::google_calendar_get,
            media::media_control,
            media::music_apps,
            media::music_open,
            ingest_file,
            inbox_release,
            inbox_tidy,
            file_preview,
            chat_files::chat_file_open,
            workspace::workspace_diff,
            workspace::workspace_put_back,
            workspace::workspace_delete,
            backup::backup_chat,
            backup::backup_list,
            backup::backup_on_disk,
            backup::backup_restore,
            backup::backup_reveal,
            backup::backup_move,
            chat_files::chat_file_reveal,
            chat_files::chat_file_preview,
            chat_files::chat_files_present,
            chat_files::chat_file_sizes,
            chat_files::chat_file_find,
            chat_files::chat_file_open_with,
            chat_files::chat_file_copy,
            paste_file,
            paste_copied_file,
            clipboard_text,
            secret_present,
            chat_providers,
            secret_set,
            secret_clear,
            refresh_integration,
            github_refresh,
            open_n8n,
            open_settings_window,
            set_paused,
            shortcuts_status,
            shortcuts_suspend,
            recap::recap_history,
            recap::recap_prefs,
            recap::recap_set_enabled,
            recap::recap_set_hide_projects,
            recap::recap_mark_shown,
            recap::recap_clear,
            recap::recap_save_png,
            recap::recap_reveal_saved,
            updater::update_check,
            web_image::web_image,
            updater::update_install,
            tools::tools_list,
            tools::tools_save,
            tools::tools_set_enabled,
            tools::tools_delete,
            tools::tools_try,
            tools::tools_files,
            tools::tools_reveal,
            tools::tools_set_trust,
            tools::tools_set_command,
            tools::tools_terminal_has,
            tools::tools_terminal_set,
            tool_review::tools_review,
            tool_review::tools_reviewing,
        ]))
        .setup(move |app| {
            let handle = app.handle().clone();
            tray::build(&handle)?;
            // The settings window is made when first asked for: see create_settings_window.

            if let Some(win) = island::window(&handle) {
                platform::make_non_activating(&win);
                platform::watch_foreground(&handle);
                webview_drop::install(&handle);
                live::install(&handle);
                island::apply_geometry(&handle, &loaded.screen, island::Placement::of(&loaded), false);
                let _ = win.show();
            }
            gate.collapsed.store(false, Ordering::Relaxed);
            gate.set_active(true);
            island::spawn_cursor_poll(handle.clone(), gate.clone());

            log::line(format!("--- Lumo {} started ---", env!("CARGO_PKG_VERSION")));
            hooks::ensure_hook_exe(&handle);
            // Closed while Claude used the computer: the system's own arrow again.
            computer::recover();
            // Antigravity CLI's plan tool, its email tools following the Email pill
            // and the user's tools while any is on (set again before each run).
            computer::agy_workspace(&claude_code::work_dir(), mail::ai_tools(&handle), crate::tools::any_enabled(), false, false);
            autostart::refresh(&handle, loaded.autostart);
            pipe::start(handle.clone());
            energy::start(handle.clone());
            integrations::start(handle.clone());
            listen::start(handle.clone());
            reminders::start(handle.clone());
            // Lumo from other devices, when it is on (Settings → Other devices).
            remote::refresh(&handle);
            // Each chat's files copied as they come or change (backup.rs).
            backup::start();
            shortcuts::apply(&handle, &loaded.shortcuts);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Lumo")
        .run(|app, event| {
            // Quit while Claude used the computer: the system's own arrow again.
            if let tauri::RunEvent::Exit = event {
                computer::recover();
                // The Unsloth Studio Lumo started goes with it (unless "Stop after" is Never).
                let settings = app.state::<Shared>().settings.lock().map(|s| s.clone()).unwrap_or_default();
                unsloth_studio::on_exit(&settings);
                mantissa::on_exit(&settings);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{diff_file, keep_size, plain_mailto};
    use crate::settings::{Settings, ViewSize};

    #[test]
    fn only_a_plain_mailto_address_goes_to_the_mail_program() {
        assert!(plain_mailto("mailto:ada@example.com"));
        assert!(plain_mailto("mailto:ada.l+news@mail.example.co.uk"));
        assert!(!plain_mailto("mailto:ada@example.com?attach=C:\\Users\\a\\secret.txt"));
        assert!(!plain_mailto("mailto:ada@example.com?subject=hi"));
        assert!(!plain_mailto("mailto:ada@localhost"));
        assert!(!plain_mailto("mailto:@example.com"));
        assert!(!plain_mailto("mailto:a b@example.com"));
        assert!(!plain_mailto("mailto:ada@example..com"));
        assert!(!plain_mailto("file:///C:/Windows"));
        assert!(!plain_mailto("mailto:ada@example.com\" & calc"));
    }

    #[test]
    fn a_resized_view_keeps_its_size_and_leaves_the_others_alone() {
        let mut s = Settings { island_width: 640.0, island_height: 0.0, ..Settings::default() };
        keep_size(&mut s, Some("chat"), (1000.0, 520.0));
        assert_eq!(s.island_sizes.get("chat"), Some(&ViewSize { width: 1000.0, height: 520.0 }));
        assert_eq!(s.island_sizes.get("home"), None);
        assert_eq!((s.island_width, s.island_height), (640.0, 0.0));
        keep_size(&mut s, Some("home"), (440.0, 0.0));
        assert_eq!(s.island_sizes.get("chat"), Some(&ViewSize { width: 1000.0, height: 520.0 }));
        // Without a view (an older page), the shared size, as before.
        keep_size(&mut s, None, (800.0, 300.0));
        assert_eq!((s.island_width, s.island_height), (800.0, 300.0));
        assert_eq!(s.island_sizes.len(), 2);
    }

    #[test]
    fn only_an_existing_file_by_its_full_path_reaches_the_editor() {
        let dir = std::env::temp_dir().join(format!("lumo-diff-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("edited.ts");
        std::fs::write(&file, "x").unwrap();

        assert!(diff_file(&file.to_string_lossy()).is_some());
        // A folder, a missing file, a relative path or an option never pass.
        assert!(diff_file(&dir.to_string_lossy()).is_none());
        assert!(diff_file(&dir.join("missing.ts").to_string_lossy()).is_none());
        assert!(diff_file("edited.ts").is_none());
        assert!(diff_file("--help").is_none());
        assert!(diff_file("").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
