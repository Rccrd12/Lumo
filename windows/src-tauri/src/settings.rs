// Preferences, stored as plain JSON in settings.json under platform::config_dir().
// No secret ever lands here — API keys live in the OS keychain (see secrets.rs).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The right-click menu's items out of the box (src/core/context-menu.ts).
pub const DEFAULT_CONTEXT_MENU: &[&str] = &["newChat", "pin", "sound", "activities", "center", "settings"];

/// A size a view's grips were dragged to: its width, and its height (0 = the
/// view's own), in page pixels (see `Settings::island_sizes`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewSize {
    pub width: f64,
    pub height: f64,
}

/// A field the file lacks takes its value from `Default`, so a settings.json
/// written by an older build still loads, whatever has been added since.
/// A Live model newer than Gemini 3.8 that Google lists for the user's key
/// (live.rs live_models): its id, as the call's setup names it, and its name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveModel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub sound_enabled: bool,
    pub sound_volume: f64,
    pub auto_close_interval: f64,
    pub active_integrations: Vec<String>,
    /// The always-on workspace pill (src/core/pills.ts checks it is one).
    pub main_pill: String,
    /// "primary" = the main display, "cursor" = whichever display the mouse is on.
    pub screen: String,
    /// How big the island is drawn: 1 is its design size, up to 1.6.
    pub island_zoom: f64,
    /// How far the island sits from the edge of the screen it is docked to:
    /// "none", "light" (the usual 10 px), "medium" or "wide" (island.rs edge_gap_of).
    pub island_edge_gap: String,
    /// How wide the closed island is: "normal", "narrower", "narrow" or
    /// "lumo" (island.rs compact_width_of). The rest of the island keeps its size.
    pub island_compact_width: String,
    /// The display edge the island hangs from ("top", "bottom", "left",
    /// "right") and how far from its middle, in logical pixels. Owned by the
    /// Rust side (island.rs) — what a webview sends back is ignored.
    pub island_dock: String,
    pub island_offset: f64,
    /// Let go away from every edge, the island floats: how far its window is
    /// from the top or bottom edge it grows from, in logical pixels (0 = against it).
    pub island_float: f64,
    /// How wide the open island is, and how tall (0 = each view's own), in
    /// page pixels. Dragged from the island's grips, so owned by Rust too.
    pub island_width: f64,
    pub island_height: f64,
    /// The size each view was dragged to, by its slot (island.rs size_slot):
    /// resizing the chat leaves the home as it was. A view with none here
    /// takes `island_width` and `island_height`, the size every view shared
    /// before. Owned by Rust like them.
    pub island_sizes: BTreeMap<String, ViewSize>,
    /// How big the icons are drawn, against their design size.
    pub icon_scale: f64,
    /// When the open island closes on its own: "timer" (`auto_close_interval`
    /// seconds after the mouse leaves), "leave" (as soon as it leaves),
    /// "click" (a click outside it) or "never" (only Esc or a shortcut).
    pub island_close: String,
    /// The closed island opens as soon as the mouse rests on it.
    pub island_hover_open: bool,
    /// The closed island goes away a minute after the mouse left it.
    pub island_auto_hide: bool,
    /// The closed island says what the AI is doing and what just happened.
    pub compact_activity: bool,
    /// The closed island shows the music playing, with its buttons (media.rs).
    pub compact_media: bool,
    // The live activities' panel beside the island and the Plan island, with
    // their windows of their own and their switches in Settings → Island,
    // are gone: their keys in a file from before are left out
    // (`a_file_from_before_the_windows_went_still_loads`).
    pub autostart: bool,
    pub hooks_installed: bool,
    /// Claude model used by the chat. Changeable in the settings window.
    pub model: String,
    /// Show the Claude plan pill (5 h and weekly limits) in the island's header.
    /// Off until the user turns it on, so the header stays as it shipped.
    pub show_plan_in_notch: bool,
    /// Lumo's status line relay is the one in Claude Code's settings.json.
    /// Like `hooks_installed`, the real state wins at launch over what was stored.
    pub plan_relay_installed: bool,
    /// Show the Codex plan pill (5 h / weekly limits from `codex app-server`).
    /// Off by default; nothing is installed for it.
    pub show_codex_plan_in_notch: bool,
    /// Show the Antigravity CLI pill (quotas from `agy -p /usage`).
    /// Off by default; nothing is installed for it.
    pub show_antigravity_plan_in_notch: bool,
    /// Lumo's relay is agy's status line (agy_status_line.rs), which brings
    /// its quotas. The real state wins at launch over what was stored.
    pub agy_plan_relay_installed: bool,
    /// Lumo opens agy in a hidden console now and then for its quotas
    /// (agy_status_line.rs open_hidden). Off by default: the user's choice.
    pub agy_quota_background: bool,
    /// The plan pills turned off in Settings ("codex", "antigravity"). Without
    /// that, an agent whose hooks are in shows its pill on its own.
    pub hidden_plan_pills: Vec<String>,
    /// Ask Anthropic for the Claude plan's usage with Claude Code's sign-in
    /// (plan_usage.rs). Off unless turned on.
    pub plan_usage_online: bool,
    /// Simple permission requests (reads, commands that only look) are
    /// answered on the closed island, without opening it (src/core/approvals.ts).
    pub quick_approvals: bool,
    /// The Email pill leaves out the promotional emails (mail.rs): Gmail's
    /// Promotions category, elsewhere the emails with an unsubscribe link.
    /// Off until the user turns it on.
    pub mail_hide_promotions: bool,
    /// The Email pill's sources (Settings → Pills → Email): the server over
    /// IMAP (mail.rs), on as before; the classic Outlook on this PC
    /// (outlook.rs), off until the user turns it on. Both can be on.
    pub mail_imap: bool,
    pub mail_outlook: bool,
    /// Settings → Security → "Open Outlook if it's closed": Lumo starts
    /// Outlook in the background once, when it starts (outlook.rs). On at
    /// the first start; shown in Security only while Outlook is connected.
    pub outlook_start: bool,
    /// Settings → Pills → Email → IMAP: the accounts the user paused with
    /// their switch, by address (mail.rs): kept, not read. None until then.
    pub mail_paused: Vec<String>,
    /// Settings → Chat: the CLIs the user took out of the chat's provider
    /// list with "Show in the chat" (src/core/providers.ts). None until then.
    pub hidden_chat_providers: Vec<String>,
    /// Settings → General → Energy (energy.rs): "none" (near real time),
    /// "light" (as Lumo always was), "auto" (saving on battery) or "saver".
    pub energy_mode: String,
    /// With "auto" on mains power: "none" or "light".
    pub energy_on_power: String,
    /// What the right-click menu offers besides Refresh and the text actions,
    /// in its order (src/core/context-menu.ts MENU_ITEMS).
    pub context_menu: Vec<String>,
    /// Who the chat talks to: "anthropic", a cloud provider of
    /// openai_compat.rs ("openai", "google", "openrouter"), or a model server
    /// of local_chat.rs ("ollama", "lmstudio", "custom"). Picked in the chat view.
    pub chat_provider: String,
    /// The model picked for each provider other than Anthropic (whose model is
    /// `model`), by provider id.
    pub chat_models: BTreeMap<String, String>,
    /// Claude Code's effort level for the chat ("low" … "max"); empty: Claude
    /// Code's own default. Only the Claude Code provider uses it.
    pub chat_effort: String,
    /// The chat view shows the projects (orchestra.rs) instead of a chat:
    /// entered from the Projects card of the empty chat.
    pub orchestra_mode: bool,
    /// The provider, model and effort of the last project's coordinator, and
    /// of its threads, for the next New project; empty ones are the chat's own.
    pub orchestra_coordinator: crate::orchestra::Pick,
    pub orchestra_thread: crate::orchestra::Pick,
    /// The projects in the order the user dragged them to in their list, by
    /// id; one not in it (new since) comes first, the newest on top.
    pub orchestra_order: Vec<String>,
    /// What the chat's CLIs (Claude Code, Antigravity CLI) may do without a
    /// card: "default" (ask for everything), "auto" (the CLI decides what is
    /// safe; "acceptEdits", from before, reads as it) or "plan" (plan only,
    /// change nothing). Picked from the chat's field; anything else reads as
    /// "default".
    pub chat_permission_mode: String,
    /// Antigravity CLI's own mode, kept apart: its Auto is Antigravity's Turbo,
    /// where every command runs, not the AI deciding what is safe as with the
    /// others. "" until it is picked: then it asks, unless "turbo" was picked
    /// before (when one mode served every provider). See `permission_mode_for`.
    pub chat_permission_mode_agy: String,
    /// How the local chat's Run automatically and the user's tools are held
    /// (the shield's Sandbox): "high" also runs a tool in the Windows sandbox
    /// when it can (sandbox.rs), "low" under Lumo's guard only. Anything else
    /// reads as "high".
    pub local_sandbox: String,
    /// A quiet line next to the chat's model picker with what the provider has
    /// left (chat_usage.rs): the Claude plan for Claude Code, the rate limits
    /// Anthropic and OpenAI answer with, OpenRouter's key credits. Off until
    /// the user turns it on, so the chat stays as it shipped.
    pub chat_show_usage: bool,
    /// Every chat message carries the folder open in File Explorer (its path
    /// and listing, explorer.rs), as if picked from the screen button. Off
    /// until the user turns it on in Settings → Chat.
    pub chat_share_explorer: bool,
    /// Every chat message carries the open windows and the documents they
    /// show, found on disk (desk.rs). Off until the user turns it on.
    pub chat_share_open: bool,
    /// Every chat message carries the browsers' open tabs (Settings → General →
    /// Security; the chat view reads it, src/core/screen.ts autoShare). Off
    /// until the user turns it on.
    pub chat_share_tabs: bool,
    /// Settings → Security → "Other chats' files": the CLIs a chat runs
    /// (Claude Code, Antigravity CLI) may read the files and screenshots
    /// given to any chat, the whole inbox. Off, each chat's CLI gets only its
    /// own (files.rs `for_cli`). Off until the user turns it on.
    pub chat_other_files: bool,
    /// The chat's Claude Code may see the screen, click and type (computer.rs,
    /// lumo-hook --mcp), Windows only. Off until the user turns it on.
    pub chat_computer_use: bool,
    /// Settings → Security, under computer use: the model the chat's Claude
    /// Code hands the work on the screen to, which plans it and checks the
    /// result, and the one that does its steps (claude_code.rs
    /// `computer_agents`). An empty model: the chat's own does it.
    pub computer_planner: crate::orchestra::Pick,
    pub computer_executor: crate::orchestra::Pick,
    /// Settings → Security → "Let agents browse the web": the chat's Claude
    /// Code and its agents open the sites they choose in hidden tabs of their
    /// own (browser.rs, lumo-hook --mcp --tools=browser), apart from the
    /// user's browser. Off until the user turns it on.
    pub chat_browser: bool,
    /// Lumo's own web search (web_search.rs) for the chat's providers that
    /// have none of their own: Bing, else Wikipedia, and the pages read from
    /// this computer. Off until the user turns it on.
    pub chat_web_search: bool,
    /// Settings → Security → "Search service": the service with the user's
    /// own key that the web search always asks first ("tavily", "brave",
    /// "exa"; web_search.rs Service), the free search only when it gives
    /// nothing. Empty: the free search alone.
    pub web_search_service: String,
    /// Settings → Security → "Let local models use a terminal": a local
    /// model's chat may run commands in its folder of copies, in the Windows
    /// sandbox (terminal.rs). Off until the user turns it on.
    pub local_terminal: bool,
    /// Whether one of those commands may ask for the internet on its card:
    /// "ask", or "never". Anything else reads as "ask".
    pub local_terminal_network: String,
    /// The most a command may take, in seconds: 30, 120 or 600 (anything
    /// else reads as 120, terminal.rs timeout_of).
    pub local_terminal_timeout: u64,
    /// Settings → Other devices: a phone, a tablet or another computer opens
    /// Lumo's page on this PC (remote.rs). Off until the user turns it on.
    pub remote_on: bool,
    /// The port that page is on; 4870 unless something else on this PC has it.
    pub remote_port: u16,
    /// The devices may answer permission requests and questions, each with its own tap.
    pub remote_answer: bool,
    /// Allow only after the device's own Face ID, fingerprint or Windows
    /// Hello (lumo-remote passkey.rs). Off until the user turns it on.
    pub remote_confirm: bool,
    /// A message sent from a device may use the computer. Off until the user turns it on.
    pub remote_computer: bool,
    /// While the devices may come in, this PC on mains doesn't go to sleep.
    pub remote_awake: bool,
    /// The devices keep the chats and, while this PC is off, ask Claude or
    /// Google by themselves, with the keys made for them (remote.rs AI_KEYS).
    /// Off until the user turns it on.
    pub remote_alone: bool,
    /// The providers ("anthropic", "google") they ask with this PC's own key
    /// instead: the user picks it there, one by one.
    pub remote_alone_pc_keys: Vec<String>,
    /// Those keys open on a device only after its Face ID, fingerprint or Windows Hello.
    pub remote_alone_confirm: bool,
    /// A local model's chat is compacted by itself before a question, once
    /// its context is over 80 % full (the ring's last numbers). On by default.
    pub chat_auto_compact: bool,
    /// A local model's answer shows how many tokens it made and how many a
    /// second, on a line under its text (views/chat.ts). On by default.
    pub chat_token_speed: bool,
    /// Settings → Local models: the rounds of tools one answer of a local
    /// model may take before it must answer: 25, 50, 100, 200 or 500
    /// (anything else reads as 100, local_chat.rs tool_rounds).
    pub local_tool_rounds: u64,
    /// Settings → Chat → Chat names: once its first answer is in, the chat's
    /// own provider names the chat in a few words (chat_title.rs). Off, a
    /// chat's name is the start of its first question. On by default.
    pub chat_ai_titles: bool,
    /// The model that names the chats: "light", the provider's lightest
    /// (chat_title.rs), or "chat", the chat's own.
    pub chat_title_model: String,
    /// Settings → Chat → Chat files: each chat, its conversation and its
    /// files, is saved as it goes in a folder of its own (backup.rs). On by default.
    pub chat_backup: bool,
    /// Where the backups go; empty, `backup` in Lumo's own folder.
    pub chat_backup_dir: String,
    /// How many days a deleted chat's backup is kept before it goes to the
    /// Recycle Bin: 7, 30 or 90, or 0 for always.
    pub chat_backup_keep_days: u32,
    /// A deleted chat's folder (and one that left Past chats) goes to the
    /// Recycle Bin rather than being deleted for good (files.rs). On by default.
    pub chat_trash_folders: bool,
    /// Whether an image line in the chat's answers (`![alt](https://…)`) is
    /// downloaded and shown at once (web_image.rs, with its checks). Off, the
    /// card shows only the site and a way to open it in the browser, and
    /// nothing is downloaded. Off at the first start (Settings → Security); a
    /// file from before it was a setting keeps it on (`LEGACY_DEFAULTS`). A
    /// file from before keeps its old `webImageSites` list unread: it no longer matters.
    pub web_images: bool,
    /// Whether an email in the island's Email view shows its images at once,
    /// with no click on Load images (views/mail-view.ts; the tracking pixels
    /// it recognises are never loaded). Off by default (Settings → Security),
    /// and only with `web_images` on.
    pub mail_images_always: bool,
    /// What the AI may do with the user's email (Settings → General →
    /// Security): "manage" (read, send and manage: each change is a card the
    /// user clicks), "send", "read" (the chat and Gemini Live read it, Lumo's
    /// email tools for Antigravity CLI) or "none" (nothing of the mailbox
    /// reaches any AI). "manage" at the first start. Kept as it comes; mail.rs
    /// reads anything else as "read".
    pub ai_mail_access: String,
    /// The same for the calendar's events: "read" or "none".
    pub ai_calendar_access: String,
    /// The same for the GitHub account set in Lumo (github_tools.rs): "read"
    /// (the chat's providers get the read-only GitHub tools) or "none". "read"
    /// at the first start; Security shows it only once a GitHub token is saved.
    pub ai_github_access: String,
    /// Gemini Live, the voice conversation (live.rs, src/live): the model,
    /// "gemini-3.8-live", "gemini-3.8-live-extended-thinking" or a newer Live
    /// model of `live_models`. Kept as it comes; src/live/protocol.ts reads
    /// anything that is not a Live model's id as "gemini-3.8-live".
    pub live_model: String,
    /// The Live models newer than Gemini 3.8 that Google lists for the
    /// user's key (live.rs live_models), as last asked when Settings → Voice
    /// opened: Settings → Voice offers them, the call view names them.
    pub live_models: Vec<LiveModel>,
    /// How much the Extended Thinking model reasons in the background:
    /// "low", "medium" or "high". The other model takes none.
    pub live_thinking: String,
    /// One of Gemini's prebuilt voices ("Kore", "Puck"…); empty: the model's own.
    pub live_voice: String,
    /// Who Gemini asks when it cannot do something itself: "claude-code" or
    /// "antigravity-cli". Anything else reads as "claude-code".
    pub live_helper: String,
    /// The helper's model: "default" (whatever the user set in Claude Code or
    /// agy), else an id the chat's picker offers for that helper
    /// (claude_code::MODELS, or what `agy models` lists). Checked before it
    /// reaches a command line.
    pub live_helper_model: String,
    /// Claude Code's effort for the helper ("low" … "max"); empty: its own
    /// default. Antigravity CLI has none (its models carry it in their name).
    pub live_helper_effort: String,
    /// Gemini may take a screenshot when it needs to see the screen, without
    /// asking first (the island says when it looks). On until turned off.
    pub live_screen: bool,
    /// Addresses of the model servers once connected; empty means not connected.
    pub ollama_url: String,
    pub lmstudio_url: String,
    /// Any other OpenAI-compatible server; its key, if any, is in the keychain.
    pub custom_url: String,
    /// Unsloth Studio's address once connected (local_chat.rs), "" before.
    pub unsloth_url: String,
    /// Lumo starts Unsloth Studio when the chat needs it and it is installed
    /// on this computer, and stops it again (unsloth_studio.rs). On by default:
    /// it does nothing until Unsloth Studio is connected at a loopback address.
    pub unsloth_auto_start: bool,
    /// When the Unsloth Studio Lumo started stops: after that many minutes
    /// with no question ("5", "15", "60"), when Lumo quits ("exit"), or
    /// "never". One the user opened is never stopped.
    pub unsloth_stop_after: String,
    /// Mantissa's folder (a clone set up by START-MANTISSA.bat, or its
    /// Windows release; mantissa.rs) once connected, "" before. Which of its
    /// models runs is the chat's pick (`chat_models["mantissa"]`).
    pub mantissa_dir: String,
    /// The address Lumo's Mantissa answers at once connected (mantissa.rs PORT), "" before.
    pub mantissa_url: String,
    /// Lumo starts Mantissa when the chat needs it, and stops it again (mantissa.rs).
    pub mantissa_auto_start: bool,
    /// When the Mantissa Lumo started stops, as `unsloth_stop_after`.
    pub mantissa_stop_after: String,
    /// The graphics card's memory in GB, which picks Inkling's longest context
    /// and its drafter: "" (Automatic: this PC's card, read with nvidia-smi),
    /// "24" (or more: every expert on the card), "16", "12" or "8" (the experts
    /// in the computer's memory, a cache of them on the card).
    pub mantissa_vram: String,
    /// The context Inkling starts with, in tokens; 0 for the most the card takes.
    /// (Qwen4's is its setup's.)
    pub mantissa_context: u64,
    /// Inkling reads pictures (its image encoder, when it is built).
    pub mantissa_vision: bool,
    /// Inkling drafts with Thinking Machines' drafter (mtp.safetensors, when it is there).
    pub mantissa_drafter: bool,
    /// Mantissa keeps Chinese, Japanese and Korean characters out of its
    /// answers (the request's `block_cjk`, as its Chat settings' switch).
    pub mantissa_block_cjk: bool,
    /// Sessions another program starts on its own (hook/src/background.rs):
    /// "grouped" (one pill per program, src/core/background.ts), "single"
    /// (each its own, as any session) or "hidden".
    pub background_sessions: String,
    /// Global shortcuts the user changed, by action id; the others keep their
    /// default (see shortcuts.rs).
    pub shortcuts: crate::shortcuts::Bindings,
    /// How much Lumo moves on his own: "still", "calm" or "lively". Kept as
    /// it comes; src/core/state.ts reads anything else as "calm".
    pub lumo_motion: String,
    /// The mouse Claude wears while it uses the computer, picked in the
    /// wardrobe: "direct" (a dark arrow with a white edge) or "lucciola" (a
    /// butter one with a light in its tail). Kept as it comes; computer.rs
    /// reads anything else as "direct".
    pub computer_cursor: String,
    /// Corners close in on where Claude is about to click (the overlay,
    /// src/computer). Turned off in the wardrobe; on by default.
    pub computer_aim: bool,
    /// A colour of the user's own for a pill's Lumo, by pill ID ("#RRGGBB"),
    /// picked in Settings → Active pills. Empty means the catalog's colours.
    /// Kept as it comes, like `lumo_motion`: src/core/pill-colors.ts reads
    /// whatever is not a colour as "no choice".
    pub pill_colors: BTreeMap<String, String>,
    /// Interface language: "" follows the system, else one of i18n::LANGUAGES
    /// ("fr", "pt-BR", "zh-Hans"…). Kept as it comes, like `lumo_motion`: a
    /// code this build doesn't know reads as "".
    pub language: String,
    /// When Lumo opens, ask GitHub once whether a newer Windows release is out
    /// (updater.rs) and say so on the island. Settings → Updates turns it off.
    pub update_check_on_open: bool,
    /// Settings → Updates → Beta versions: the check also looks at the beta
    /// channel's build (updater.rs), main with every open pull request. Off
    /// unless turned on.
    pub update_beta: bool,
    /// Lumo's light along the island's edge, picked in the wardrobe:
    /// "full", "soft", "line" or "glow" (src/look-new.css). Anything else is "full".
    pub island_edge_light: String,
    /// The home shows the live activities as tiles; its "⋯" menu and the
    /// right-click menu's Live Activities put them away.
    pub home_activities: bool,
    /// Settings → Island → Google Calendar: the calendars of the user's Google
    /// account turned on (true) or off (false) for the island, by calendar ID.
    /// One not in it follows what Google Calendar itself shows
    /// (src/core/google-calendar.ts).
    pub google_calendars: BTreeMap<String, bool>,
    /// Settings → Agents → Progress summaries: the island chat's Claude Code
    /// asks every agent of its for a line on what it is doing now
    /// (`agentProgressSummaries`, claude_code.rs), shown on its row. Costs a
    /// few tokens of the user's plan; on unless turned off.
    pub agent_progress_summaries: bool,
}

/// A little bigger than their design size, since a PC's screen sits further away.
pub const DEFAULT_ICON_SCALE: f64 = 1.25;

fn default_model() -> String {
    crate::claude::DEFAULT_MODEL.to_string()
}

impl Settings {
    /// The permission mode the chat's `provider` runs with: Antigravity CLI's
    /// own (its Auto lets every command run), the shared one for the others.
    pub fn permission_mode_for(&self, provider: &str) -> String {
        if provider != crate::antigravity_cli::PROVIDER {
            return self.chat_permission_mode.clone();
        }
        match self.chat_permission_mode_agy.trim() {
            "" if self.chat_permission_mode.trim() == "turbo" => "auto".into(),
            "" => "default".into(),
            mode => mode.to_string(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sound_enabled: true,
            sound_volume: 0.12,
            auto_close_interval: 15.0,
            active_integrations: vec![
                "integration_resend".into(),
                "integration_n8n".into(),
                "integration_vercel".into(),
                "integration_github".into(),
            ],
            main_pill: "integration_claude".into(),
            screen: "primary".into(),
            island_zoom: crate::island::DEFAULT_ZOOM,
            island_edge_gap: "light".into(),
            island_compact_width: "narrower".into(),
            island_dock: "top".into(),
            island_offset: 0.0,
            island_float: 0.0,
            island_width: crate::island::DEFAULT_WIDTH,
            island_height: 0.0,
            island_sizes: BTreeMap::new(),
            icon_scale: DEFAULT_ICON_SCALE,
            island_close: "leave".into(),
            island_hover_open: true,
            island_auto_hide: false,
            compact_activity: true,
            compact_media: true,
            autostart: false,
            hooks_installed: false,
            model: default_model(),
            show_plan_in_notch: false,
            plan_relay_installed: false,
            show_codex_plan_in_notch: false,
            show_antigravity_plan_in_notch: false,
            agy_plan_relay_installed: false,
            agy_quota_background: false,
            hidden_plan_pills: Vec::new(),
            plan_usage_online: false,
            quick_approvals: true,
            mail_hide_promotions: false,
            mail_imap: true,
            mail_outlook: false,
            outlook_start: true,
            mail_paused: Vec::new(),
            hidden_chat_providers: Vec::new(),
            energy_mode: "auto".into(),
            energy_on_power: "light".into(),
            context_menu: DEFAULT_CONTEXT_MENU.iter().map(|s| s.to_string()).collect(),
            chat_provider: crate::chat::ANTHROPIC.into(),
            chat_models: BTreeMap::new(),
            chat_effort: String::new(),
            orchestra_mode: false,
            orchestra_coordinator: Default::default(),
            orchestra_thread: Default::default(),
            orchestra_order: Vec::new(),
            chat_permission_mode: "default".into(),
            chat_permission_mode_agy: String::new(),
            local_sandbox: "high".into(),
            chat_show_usage: false,
            chat_share_explorer: false,
            chat_share_open: false,
            chat_share_tabs: false,
            chat_other_files: false,
            chat_computer_use: false,
            computer_planner: Default::default(),
            computer_executor: Default::default(),
            chat_browser: false,
            chat_web_search: false,
            web_search_service: String::new(),
            local_terminal: false,
            local_terminal_network: "ask".into(),
            local_terminal_timeout: 120,
            remote_on: false,
            remote_port: 4870,
            remote_answer: true,
            remote_confirm: false,
            remote_computer: false,
            remote_awake: true,
            remote_alone: false,
            remote_alone_pc_keys: Vec::new(),
            remote_alone_confirm: false,
            chat_auto_compact: true,
            chat_token_speed: true,
            local_tool_rounds: 100,
            chat_ai_titles: true,
            chat_title_model: "light".into(),
            chat_backup: true,
            chat_backup_dir: String::new(),
            chat_backup_keep_days: 30,
            chat_trash_folders: true,
            web_images: false,
            mail_images_always: false,
            ai_mail_access: "manage".into(),
            ai_calendar_access: "read".into(),
            ai_github_access: "read".into(),
            live_model: "gemini-3.8-live".into(),
            live_models: Vec::new(),
            live_thinking: "medium".into(),
            live_voice: String::new(),
            live_helper: "claude-code".into(),
            live_helper_model: "default".into(),
            live_helper_effort: String::new(),
            live_screen: true,
            ollama_url: String::new(),
            lmstudio_url: String::new(),
            custom_url: String::new(),
            unsloth_url: String::new(),
            unsloth_auto_start: true,
            unsloth_stop_after: "15".into(),
            mantissa_dir: String::new(),
            mantissa_url: String::new(),
            mantissa_auto_start: true,
            mantissa_stop_after: "15".into(),
            mantissa_vram: String::new(),
            mantissa_context: 0,
            mantissa_vision: true,
            mantissa_drafter: true,
            mantissa_block_cjk: false,
            background_sessions: "grouped".into(),
            shortcuts: Default::default(),
            lumo_motion: "calm".into(),
            computer_cursor: "direct".into(),
            computer_aim: true,
            pill_colors: BTreeMap::new(),
            language: String::new(),
            update_check_on_open: true,
            update_beta: false,
            island_edge_light: "glow".into(),
            home_activities: true,
            google_calendars: BTreeMap::new(),
            agent_progress_summaries: true,
        }
    }
}

pub use crate::platform::{config_dir, local_dir};

pub fn hook_exe_path() -> PathBuf {
    local_dir().join("bin").join(crate::platform::HOOK_EXE)
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// The settings last read from settings.json or saved to it. Many modules read
/// the file again for a setting (web_image.rs, web_search.rs…): when it can't be
/// read for a moment (an antivirus holding it, a sync tool), they get these
/// rather than the defaults, which would turn back on what the user turned off.
static LAST_GOOD: Mutex<Option<Settings>> = Mutex::new(None);

pub fn load() -> Settings {
    load_keeping(&settings_path(), &LAST_GOOD)
}

/// `load`, remembering in `last` what was read, and falling back on it.
fn load_keeping(path: &Path, last: &Mutex<Option<Settings>>) -> Settings {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    match read_from(path) {
        Some(settings) => {
            *last = Some(settings.clone());
            settings
        }
        None => last.clone().unwrap_or_default(),
    }
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    let dir = config_dir();
    crate::platform::ensure_private_dir(&dir)?;
    save_to(&settings_path(), settings)?;
    *LAST_GOOD.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings.clone());
    Ok(())
}

/// How many copies `set_aside` can make within one second before it gives up.
const MAX_COPIES_PER_SECOND: u32 = 100;

/// settings.json files that are there but whose contents never made it into
/// memory: they could not be read, or could not be used and could not be copied
/// aside either. What is in memory for them is the defaults, so the next save
/// must not quietly replace them — see `keep_what_was_not_loaded`.
static NOT_LOADED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn not_loaded() -> MutexGuard<'static, Vec<PathBuf>> {
    NOT_LOADED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One line in lumo.log. Tests must never write to the real one.
fn note(message: String) {
    #[cfg(not(test))]
    crate::log::line(message);
    #[cfg(test)]
    eprintln!("{message}");
}

/// The settings held in the bytes of a settings.json, or `None` when there is
/// nothing usable in them. Split from `load_from` so it can be tested without a
/// file.
fn parse(bytes: &[u8]) -> Option<Settings> {
    // PowerShell 5 and Notepad write a UTF-8 BOM, and serde_json refuses it.
    let text = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if text.iter().all(u8::is_ascii_whitespace) {
        return Some(Settings::default());
    }
    let Value::Object(mut fields) = serde_json::from_slice(text).ok()? else {
        return None;
    };
    // The local engine's settings and ids by their names before (migrate.rs).
    crate::migrate::engine_settings(&mut fields);
    // A file that is there was written by a Lumo that had other defaults:
    // what it lacks takes the value that Lumo used, not the first start's.
    for (key, value) in LEGACY_DEFAULTS {
        if !fields.contains_key(*key) {
            fields.insert(key.to_string(), value());
        }
    }
    let whole = serde_json::from_value(Value::Object(fields.clone()));
    Some(whole.unwrap_or_else(|_| salvage(fields)))
}

/// A setting's name in settings.json, and the value Lumo had for it before.
type LegacyDefault = (&'static str, fn() -> Value);

/// The defaults Lumo had before the first start's became more private
/// (Settings → Security) and its island narrower when closed, with the glow
/// alone along its edge: a settings.json from before lacks a key only when
/// it was written before the setting existed, and what the user had then was
/// this, so it stays. Only a Lumo starting with no settings.json at all gets
/// `Settings::default()`.
const LEGACY_DEFAULTS: &[LegacyDefault] = &[
    ("webImages", || Value::Bool(true)),
    ("chatShareOpen", || Value::Bool(true)),
    ("outlookStart", || Value::Bool(false)),
    ("aiMailAccess", || Value::String("read".into())),
    ("aiGithubAccess", || Value::String("none".into())),
    ("islandCompactWidth", || Value::String("normal".into())),
    ("islandEdgeLight", || Value::String("full".into())),
];

/// Settings from the fields of a settings.json that does not load as a whole.
/// Each field is taken on its own: one that is not the kind of value expected
/// falls back to its default instead of costing every other setting.
fn salvage(fields: Map<String, Value>) -> Settings {
    let Ok(Value::Object(mut kept)) = serde_json::to_value(Settings::default()) else {
        return Settings::default();
    };
    for (key, value) in fields {
        let mut candidate = kept.clone();
        candidate.insert(key.clone(), value);
        if serde_json::from_value::<Settings>(Value::Object(candidate.clone())).is_ok() {
            kept = candidate;
        } else {
            note(unusable_field(&key));
            // What the AI may reach: what the user had can't be read, so it
            // gets nothing rather than the first start's access.
            if AI_ACCESS.contains(&key.as_str()) {
                kept.insert(key, Value::String("none".into()));
            }
        }
    }
    serde_json::from_value(Value::Object(kept)).unwrap_or_default()
}

/// The settings that say what of the user's accounts reaches an AI, where
/// "none" is the most private value.
const AI_ACCESS: &[&str] = &["aiMailAccess", "aiCalendarAccess", "aiGithubAccess"];

/// The log line for a field `salvage` had to drop. The name comes straight from
/// the file, so it is written escaped: a line break in it must not be able to
/// start what looks like another line of lumo.log.
fn unusable_field(key: &str) -> String {
    format!("settings.json: {key:?} is not usable — its default is used instead")
}

/// `load`, for the file at `path`: tests point it at a temporary directory.
///
/// Only a file that is not there means "start from the defaults" with nothing
/// more to do. One that cannot be read, or cannot be used, also gives the
/// defaults, but it still holds what the user had: it is kept, not written over.
#[cfg(test)]
fn load_from(path: &Path) -> Settings {
    read_from(path).unwrap_or_default()
}

/// `load_from`, with `None` for a file that is there but could not be read or
/// used (the defaults, unless `load` read it fine before).
fn read_from(path: &Path) -> Option<Settings> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Some(Settings::default()),
        Err(err) => {
            note(format!("can't read {}: {err} — using the defaults or the last settings read", path.display()));
            protect(path);
            return None;
        }
    };
    parse(&bytes).or_else(|| {
        match set_aside(path, "corrupt", &bytes) {
            Ok(copy) => note(format!(
                "{} is not usable — kept as {}, using the defaults or the last settings read",
                path.display(),
                copy.display()
            )),
            Err(err) => {
                note(format!("{} is not usable and could not be copied: {err}", path.display()));
                protect(path);
            }
        }
        None
    })
}

/// Marks `path` as holding something the next save must not write over.
fn protect(path: &Path) {
    let mut pending = not_loaded();
    if !pending.iter().any(|p| p == path) {
        pending.push(path.to_path_buf());
    }
}

/// Before the first save over a file `load_from` could not load: copies it
/// aside if it can be read by now, and refuses the save if it still cannot.
fn keep_what_was_not_loaded(path: &Path) -> std::io::Result<()> {
    let mut pending = not_loaded();
    let Some(index) = pending.iter().position(|p| p == path) else {
        return Ok(());
    };
    match std::fs::read(path) {
        Ok(bytes) => {
            let copy = set_aside(path, "unread", &bytes)?;
            note(format!("{} was never loaded — kept as {}", path.display(), copy.display()));
        }
        // Gone since: nothing is left to protect.
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(std::io::Error::new(
                err.kind(),
                format!("{} still can't be read, so it is left as it is: {err}", path.display()),
            ));
        }
    }
    pending.swap_remove(index);
    Ok(())
}

/// Keeps `bytes`, the contents of `path`, in a file beside it named after it
/// with `.<kind>-YYYYMMDD-HHMMSS` appended. Contents an earlier copy of that
/// kind already holds are not copied again: a file nobody repairs would
/// otherwise leave one more copy behind at every launch.
fn set_aside(path: &Path, kind: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    if let Some(copy) = same_copy(path, kind, bytes) {
        return Ok(copy);
    }
    let t = crate::platform::local_time();
    let stamp = format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    set_aside_as(path, kind, &stamp, bytes, write_whole)
}

/// The copy of `path` of this `kind` that already holds exactly `bytes`.
fn same_copy(path: &Path, kind: &str, bytes: &[u8]) -> Option<PathBuf> {
    let prefix = format!("{}.{kind}-", path.file_name()?.to_string_lossy());
    std::fs::read_dir(path.parent()?)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .filter(|entry| entry.metadata().is_ok_and(|m| m.len() == bytes.len() as u64))
        .map(|entry| entry.path())
        .find(|copy| std::fs::read(copy).is_ok_and(|held| held == bytes))
}

/// `set_aside` for a given time stamp, writing through `write`. `-1`, `-2`… are
/// appended while the name is taken, so a copy that is already there is never
/// written over; and a copy that could not be written whole is removed, never
/// left looking like a faithful one.
fn set_aside_as(
    path: &Path,
    kind: &str,
    stamp: &str,
    bytes: &[u8],
    write: fn(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let base = format!("{name}.{kind}-{stamp}");
    for attempt in 0..MAX_COPIES_PER_SECOND {
        let copy = match attempt {
            0 => path.with_file_name(&base),
            n => path.with_file_name(format!("{base}-{n}")),
        };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&copy) {
            Ok(mut file) => {
                let written = write(&mut file, bytes);
                drop(file);
                if written.is_err() {
                    let _ = std::fs::remove_file(&copy);
                }
                return written.map(|()| copy);
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(ErrorKind::AlreadyExists, format!("too many copies named {base}")))
}

/// Writes `bytes` to `file` and waits until they are on the disk.
fn write_whole(file: &mut std::fs::File, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `save`, for the file at `path`, whose directory already exists.
/// One save at a time: Settings, a drag of the island and the hook installer
/// can save together, and two writes into the same temporary file would mix.
static SAVING: Mutex<()> = Mutex::new(());

fn save_to(path: &Path, settings: &Settings) -> std::io::Result<()> {
    let _one = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    keep_what_was_not_loaded(path)?;
    let json = serde_json::to_vec_pretty(settings)
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;

    // Write beside the target and rename over it: a crash, a full disk or a
    // power cut leaves the previous settings.json intact rather than half a file.
    let temp = path.with_extension(format!("json.lumo-{}", std::process::id()));
    let written = std::fs::File::create(&temp)
        .and_then(|mut file| write_whole(&mut file, &json))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn antigravity_keeps_a_mode_of_its_own() {
        let mut s = Settings { chat_permission_mode: "auto".into(), ..Settings::default() };
        // Claude Code's Auto (the AI decides) is never Antigravity's Turbo.
        assert_eq!(s.permission_mode_for("claude-code"), "auto");
        assert_eq!(s.permission_mode_for(crate::antigravity_cli::PROVIDER), "default");
        // Turbo picked before the two were apart stays Turbo.
        s.chat_permission_mode = "turbo".into();
        assert_eq!(s.permission_mode_for(crate::antigravity_cli::PROVIDER), "auto");
        s.chat_permission_mode_agy = "plan".into();
        assert_eq!(s.permission_mode_for(crate::antigravity_cli::PROVIDER), "plan");
        assert_eq!(s.permission_mode_for("codex"), "turbo");
    }

    /// A settings.json in which no value is the default one.
    // Two #: the colours in it are written "#RRGGBB".
    const CUSTOM: &str = r##"{
  "soundEnabled": false,
  "soundVolume": 0.5,
  "autoCloseInterval": 30.0,
  "activeIntegrations": ["integration_notion"],
  "mainPill": "agent_cursor",
  "screen": "cursor",
  "islandZoom": 1.3,
  "islandEdgeGap": "wide",
  "islandCompactWidth": "narrow",
  "islandDock": "left",
  "islandOffset": -200.5,
  "islandFloat": 240.0,
  "islandWidth": 900.0,
  "islandHeight": 420.0,
  "islandSizes": { "chat": { "width": 1000.0, "height": 560.0 }, "home": { "width": 460.0, "height": 0.0 } },
  "iconScale": 1.5,
  "islandClose": "click",
  "islandHoverOpen": false,
  "islandAutoHide": true,
  "compactActivity": false,
  "compactMedia": false,
  "autostart": true,
  "hooksInstalled": true,
  "model": "some-model",
  "showPlanInNotch": true,
  "planRelayInstalled": true,
  "showCodexPlanInNotch": true,
  "showAntigravityPlanInNotch": true,
  "agyPlanRelayInstalled": true,
  "agyQuotaBackground": true,
  "hiddenPlanPills": ["codex"],
  "planUsageOnline": true,
  "quickApprovals": false,
  "mailHidePromotions": true,
  "mailImap": false,
  "mailOutlook": true,
  "outlookStart": false,
  "mailPaused": ["old@icloud.com"],
  "hiddenChatProviders": ["copilot-cli"],
  "energyMode": "saver",
  "energyOnPower": "none",
  "contextMenu": ["settings"],
  "chatProvider": "ollama",
  "chatModels": { "ollama": "llama3.2", "openai": "gpt-x" },
  "chatEffort": "high",
  "orchestraMode": true,
  "orchestraCoordinator": { "provider": "anthropic", "model": "claude-opus-5-5", "effort": "high" },
  "orchestraThread": { "provider": "lmstudio", "model": "gemma-4-26b-a4b", "effort": "medium" },
  "orchestraOrder": ["b2", "a1"],
  "chatPermissionMode": "plan",
  "chatPermissionModeAgy": "auto",
  "localSandbox": "low",
  "chatShowUsage": true,
  "chatShareExplorer": true,
  "chatShareOpen": true,
  "chatShareTabs": true,
  "chatOtherFiles": true,
  "chatComputerUse": true,
  "computerPlanner": { "provider": "claude-code", "model": "claude-opus-5-5", "effort": "high" },
  "computerExecutor": { "provider": "claude-code", "model": "claude-haiku-5-5", "effort": "low" },
  "chatBrowser": true,
  "chatWebSearch": true,
  "webSearchService": "brave",
  "localTerminal": true,
  "localTerminalNetwork": "never",
  "localTerminalTimeout": 600,
  "remoteOn": true,
  "remotePort": 4871,
  "remoteAnswer": false,
  "remoteConfirm": true,
  "remoteComputer": true,
  "remoteAwake": false,
  "remoteAlone": true,
  "remoteAlonePcKeys": ["anthropic"],
  "remoteAloneConfirm": true,
  "chatAutoCompact": false,
  "chatTokenSpeed": false,
  "localToolRounds": 200,
  "chatAiTitles": false,
  "chatTitleModel": "chat",
  "chatBackup": false,
  "chatBackupDir": "D:\\Backup\\Lumo backup",
  "chatBackupKeepDays": 90,
  "chatTrashFolders": false,
  "webImages": true,
  "mailImagesAlways": true,
  "aiMailAccess": "none",
  "aiCalendarAccess": "none",
  "aiGithubAccess": "none",
  "liveModel": "gemini-3.8-live-extended-thinking",
  "liveModels": [{ "id": "gemini-4-live", "name": "Gemini 4 Live" }],
  "liveThinking": "high",
  "liveVoice": "Kore",
  "liveHelper": "antigravity-cli",
  "liveHelperModel": "gemini-3.8-flash-high",
  "liveHelperEffort": "max",
  "liveScreen": false,
  "ollamaUrl": "http://127.0.0.1:11434",
  "lmstudioUrl": "http://127.0.0.1:1234",
  "customUrl": "https://llm.example.com",
  "unslothUrl": "http://127.0.0.1:8888",
  "unslothAutoStart": false,
  "unslothStopAfter": "exit",
  "mantissaDir": "C:\\mantissa",
  "mantissaUrl": "http://127.0.0.1:18000",
  "mantissaAutoStart": false,
  "mantissaStopAfter": "exit",
  "mantissaVram": "12",
  "mantissaContext": 32768,
  "mantissaVision": false,
  "mantissaDrafter": false,
  "mantissaBlockCjk": true,
  "backgroundSessions": "hidden",
  "shortcuts": { "openChat": { "keys": "Ctrl+Shift+K", "enabled": false } },
  "lumoMotion": "lively",
  "computerCursor": "lucciola",
  "computerAim": false,
  "pillColors": { "integration_claude": "#2DD4BF" },
  "language": "pt-BR",
  "updateCheckOnOpen": false,
  "updateBeta": true,
  "islandEdgeLight": "soft",
  "homeActivities": false,
  "googleCalendars": { "en.italian#holiday@group.v.calendar.google.com": false, "a@gmail.com": true },
  "agentProgressSummaries": false
}"##;

    fn custom() -> Value {
        serde_json::from_str(CUSTOM).unwrap()
    }

    /// `CUSTOM` with one key replaced, or removed when `value` is `None`.
    fn custom_with(key: &str, value: Option<Value>) -> Vec<u8> {
        let mut object = custom().as_object().unwrap().clone();
        match value {
            Some(value) => object.insert(key.to_string(), value),
            None => object.remove(key),
        };
        serde_json::to_vec(&object).unwrap()
    }

    /// Settings compare through their JSON: the struct has no `PartialEq`.
    fn shown(settings: &Settings) -> Value {
        serde_json::to_value(settings).unwrap()
    }

    fn defaults() -> Value {
        shown(&Settings::default())
    }

    /// A fresh directory of our own, and the settings.json it will hold.
    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir()
            .join(format!("lumo-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        (dir, file)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    /// What was set aside under `settings.json.<kind>-…`.
    fn kept(dir: &Path, kind: &str) -> Vec<Vec<u8>> {
        let prefix = format!("settings.json.{kind}-");
        names(dir)
            .iter()
            .filter(|name| name.starts_with(&prefix))
            .map(|name| std::fs::read(dir.join(name)).unwrap())
            .collect()
    }

    // ── Reading ───────────────────────────────────────────────────────────────

    #[test]
    fn a_missing_file_is_the_defaults_and_is_not_created() {
        let (dir, file) = scratch("missing");
        assert_eq!(shown(&load_from(&file)), defaults());
        assert!(names(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_file_is_the_defaults_and_nothing_is_set_aside() {
        let (dir, file) = scratch("empty");
        for nothing in [&b""[..], &b" \r\n\t "[..]] {
            std::fs::write(&file, nothing).unwrap();
            assert_eq!(shown(&load_from(&file)), defaults());
        }
        assert_eq!(names(&dir), ["settings.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_fields_are_ignored_and_the_known_ones_kept() {
        let bytes = custom_with("somethingFromALaterVersion", Some(json!({ "a": [1, 2] })));
        assert_eq!(shown(&parse(&bytes).unwrap()), custom());
    }

    #[test]
    fn a_file_from_before_the_model_setting_keeps_everything_else() {
        let loaded = shown(&parse(&custom_with("model", None)).unwrap());
        let mut expected = custom();
        expected["model"] = json!(crate::claude::DEFAULT_MODEL);
        assert_eq!(loaded, expected);
    }

    #[test]
    fn a_file_from_before_the_explorer_setting_shares_nothing_by_itself() {
        let loaded = parse(&custom_with("chatShareExplorer", None)).unwrap();
        assert!(!loaded.chat_share_explorer);
        assert_eq!(loaded.chat_effort, "high");
        assert!(parse(CUSTOM.as_bytes()).unwrap().chat_share_explorer);
    }

    #[test]
    fn a_file_from_before_the_colours_paints_every_pill_as_the_catalog_says() {
        let loaded = parse(&custom_with("pillColors", None)).unwrap();
        assert!(loaded.pill_colors.is_empty());
        assert_eq!(loaded.lumo_motion, "lively");
    }

    #[test]
    fn pill_colours_are_kept_as_written_and_cost_nothing_else_when_unusable() {
        // A pill a newer build added keeps its colour through a save by this one.
        let loaded = parse(&custom_with("pillColors", Some(json!({ "agent_new": "#abcdef" })))).unwrap();
        assert_eq!(loaded.pill_colors.get("agent_new").map(String::as_str), Some("#abcdef"));
        // Not a map of strings: the colours fall back, and nothing else does.
        let loaded = parse(&custom_with("pillColors", Some(json!(["#2DD4BF"])))).unwrap();
        assert!(loaded.pill_colors.is_empty());
        assert_eq!(loaded.model, "some-model");
    }

    #[test]
    fn an_unusable_ai_access_gives_the_ai_nothing_and_costs_nothing_else() {
        for key in AI_ACCESS {
            let loaded = parse(&custom_with(key, Some(json!(1)))).unwrap();
            let access = match *key {
                "aiMailAccess" => &loaded.ai_mail_access,
                "aiCalendarAccess" => &loaded.ai_calendar_access,
                _ => &loaded.ai_github_access,
            };
            assert_eq!(access, "none", "{key}");
            assert_eq!(loaded.model, "some-model");
        }
        // A file from before them, broken elsewhere, keeps what Lumo did then.
        let mut object = custom().as_object().unwrap().clone();
        object.remove("aiGithubAccess");
        object.insert("pillColors".into(), json!(["#2DD4BF"]));
        assert_eq!(parse(&serde_json::to_vec(&object).unwrap()).unwrap().ai_github_access, "none");
    }

    #[test]
    fn a_file_from_before_the_computer_cursors_wears_the_dark_arrow_and_aims() {
        let s: Settings = serde_json::from_str(r#"{"chatComputerUse":true}"#).unwrap();
        assert_eq!(s.computer_cursor, "direct");
        assert!(s.computer_aim);
        let loaded = parse(CUSTOM.as_bytes()).unwrap();
        assert_eq!(loaded.computer_cursor, "lucciola");
        assert!(!loaded.computer_aim);
    }

    #[test]
    fn a_language_this_build_does_not_know_is_kept_as_written() {
        // "" (follow the system) when absent, as it comes otherwise.
        assert_eq!(parse(&custom_with("language", None)).unwrap().language, "");
        assert_eq!(parse(&custom_with("language", Some(json!("xx")))).unwrap().language, "xx");
    }

    #[test]
    fn a_missing_field_takes_its_default_and_the_rest_are_kept() {
        for key in custom().as_object().unwrap().keys() {
            let loaded = parse(&custom_with(key, None))
                .unwrap_or_else(|| panic!("a file without {key} was thrown away"));
            let mut expected = custom();
            // A file from before lacks the newer ones: they take what Lumo had then.
            expected[key] = match LEGACY_DEFAULTS.iter().find(|(k, _)| k == key) {
                Some((_, before)) => before(),
                None => defaults()[key].clone(),
            };
            assert_eq!(shown(&loaded), expected, "without {key}");
        }
    }

    #[test]
    fn a_file_from_before_the_update_check_checks_when_lumo_opens() {
        assert!(parse(&custom_with("updateCheckOnOpen", None)).unwrap().update_check_on_open);
        assert!(!parse(CUSTOM.as_bytes()).unwrap().update_check_on_open);
        assert!(Settings::default().update_check_on_open);
        assert!(!parse(&custom_with("updateBeta", None)).unwrap().update_beta, "beta versions stay off");
        assert!(parse(CUSTOM.as_bytes()).unwrap().update_beta);
    }

    #[test]
    fn a_file_from_before_progress_summaries_asks_for_them() {
        assert!(parse(&custom_with("agentProgressSummaries", None)).unwrap().agent_progress_summaries);
        assert!(!parse(CUSTOM.as_bytes()).unwrap().agent_progress_summaries);
        assert!(Settings::default().agent_progress_summaries);
    }

    #[test]
    fn a_file_that_picked_the_previous_look_still_loads() {
        // Settings → Island → Previous look is gone (0.21.0): its key is left
        // over in a file from before, and the rest of that file is kept.
        let s = parse(&custom_with("islandNewLook", Some(json!(false)))).unwrap();
        assert_eq!(s.island_edge_light, "soft");
        assert!(!s.home_activities);
    }

    #[test]
    fn a_file_from_before_the_windows_went_still_loads() {
        // A settings.json from 0.17: the live activities and the Plan island
        // moved into windows of their own, folded, put on the right and
        // resized, and their switches in Settings → Island off. Those windows
        // and switches are gone: the file loads without an error, everything
        // else in it is kept, and its next save leaves the old keys out, so
        // nothing can bring a window back.
        let mut object = custom().as_object().unwrap().clone();
        for (key, value) in [
            ("activitiesPanel", json!(false)),
            ("activitiesFollowIsland", json!(false)),
            ("activitiesDetached", json!(true)),
            ("activitiesX", json!(120.0)),
            ("activitiesY", json!(80.0)),
            ("activitiesFolded", json!(true)),
            ("activitiesSide", json!("right")),
            ("activitiesWidth", json!(300.0)),
            ("activitiesHeight", json!(360.0)),
            ("agentPlanMoved", json!(true)),
            ("agentPlanX", json!(300.0)),
            ("agentPlanY", json!(60.0)),
            ("agentPlanWidth", json!(320.0)),
            ("agentPlanHeight", json!(380.0)),
        ] {
            object.insert(key.to_string(), value);
        }
        let s = parse(&serde_json::to_vec(&object).unwrap()).unwrap();
        assert_eq!(shown(&s), custom());
        assert!(!s.home_activities);
        assert_eq!(s.island_width, 900.0);
        let saved = shown(&s);
        for key in ["activitiesDetached", "activitiesX", "agentPlanMoved", "agentPlanY", "activitiesFolded", "agentPlanWidth", "activitiesPanel", "activitiesFollowIsland"] {
            assert!(saved.get(key).is_none(), "{key} is not written again");
        }
        // The window keeps the same room beside the island it had by default.
        assert_eq!(crate::island::Placement::of(&s).beside, crate::island::Placement::of(&Settings::default()).beside);
    }

    #[test]
    fn a_file_that_dressed_lumo_or_picked_his_look_still_loads() {
        // The wardrobe's outfits and Lumo's looks are gone (0.21.0): their keys
        // are left over in a file from before, and the rest of that file is kept.
        for (key, value) in [("lumoOutfit", "scarf"), ("lumoCharacter", "goccia")] {
            let s = parse(&custom_with(key, Some(json!(value)))).unwrap();
            assert_eq!(s.lumo_motion, "lively", "{key}");
            assert_eq!(s.computer_cursor, "lucciola", "{key}");
        }
    }

    #[test]
    fn the_first_start_has_the_glow_alone_and_a_file_from_before_keeps_the_full_light() {
        assert_eq!(Settings::default().island_edge_light, "glow");
        assert_eq!(parse(&custom_with("islandEdgeLight", None)).unwrap().island_edge_light, "full");
        assert_eq!(parse(CUSTOM.as_bytes()).unwrap().island_edge_light, "soft");
        // A Lumo already installed has the old default written in its file: it stays.
        assert_eq!(parse(&custom_with("islandEdgeLight", Some(json!("full")))).unwrap().island_edge_light, "full");
    }

    #[test]
    fn the_first_start_has_a_mid_width_closed_island_and_a_file_from_before_keeps_the_wide_one() {
        assert_eq!(Settings::default().island_compact_width, "narrower");
        assert_eq!(parse(&custom_with("islandCompactWidth", None)).unwrap().island_compact_width, "normal");
        assert_eq!(parse(CUSTOM.as_bytes()).unwrap().island_compact_width, "narrow");
        assert_eq!(parse(&custom_with("islandCompactWidth", Some(json!("normal")))).unwrap().island_compact_width, "normal");
    }

    #[test]
    fn the_home_shows_the_live_activities_until_they_are_put_away() {
        assert!(parse(&custom_with("homeActivities", None)).unwrap().home_activities);
        assert!(Settings::default().home_activities);
        assert!(!parse(CUSTOM.as_bytes()).unwrap().home_activities);
    }

    #[test]
    fn images_from_the_web_are_off_at_the_first_start_and_stay_on_for_a_file_from_before() {
        assert!(parse(&custom_with("webImages", None)).unwrap().web_images);
        assert!(!Settings::default().web_images);
        assert!(parse(CUSTOM.as_bytes()).unwrap().web_images);
        assert!(!parse(&custom_with("webImages", Some(json!(false)))).unwrap().web_images);
    }

    #[test]
    fn the_first_start_has_the_security_defaults_and_a_file_from_before_keeps_its_own() {
        let first = Settings::default();
        assert!(!first.chat_share_open);
        assert!(!first.chat_other_files);
        assert!(first.outlook_start);
        assert_eq!(first.ai_mail_access, "manage");
        assert_eq!(first.ai_calendar_access, "read");
        assert_eq!(first.ai_github_access, "read");
        assert_eq!(first.chat_permission_mode, "default");
        // No agent browses the web before the user says so (browser.rs).
        assert!(!first.chat_browser);
        // A settings.json written before these were settings: what Lumo did then.
        let mut object = custom().as_object().unwrap().clone();
        for key in ["chatShareOpen", "outlookStart", "aiMailAccess", "aiGithubAccess", "chatOtherFiles"] {
            object.remove(key);
        }
        let old = parse(&serde_json::to_vec(&object).unwrap()).unwrap();
        assert!(old.chat_share_open);
        assert!(!old.outlook_start);
        assert_eq!(old.ai_mail_access, "read");
        assert_eq!(old.ai_github_access, "none");
        assert!(!old.chat_other_files);
        // What the user chose is kept, whatever the defaults.
        let chosen = parse(&custom_with("chatShareOpen", Some(json!(false)))).unwrap();
        assert!(!chosen.chat_share_open);
        // An empty file is a first start.
        assert!(!parse(b"  ").unwrap().chat_share_open);
    }

    #[test]
    fn a_file_with_the_old_list_of_image_sites_still_loads_whole() {
        // Before images loaded by themselves, each site was let in by hand.
        let mut object = custom().as_object().unwrap().clone();
        object.remove("webImages");
        object.insert("webImageSites".into(), json!(["upload.wikimedia.org"]));
        let s = parse(&serde_json::to_vec(&object).unwrap()).unwrap();
        // The old list is dropped, the new switch takes what Lumo did then
        // (on), and every other setting is the file's own.
        assert!(s.web_images);
        assert_eq!(shown(&s).get("webImageSites"), None);
        assert_eq!(shown(&s), shown(&parse(CUSTOM.as_bytes()).unwrap()));
    }

    #[test]
    fn a_field_of_the_wrong_type_takes_its_default_and_the_rest_are_kept() {
        for (key, wrong) in [
            ("soundVolume", json!("loud")),
            ("soundEnabled", json!(1)),
            ("activeIntegrations", json!("integration_n8n")),
            ("mainPill", json!(["agent_cursor"])),
            ("screen", Value::Null),
            ("shortcuts", json!("Ctrl+Alt+A")),
            ("islandSizes", json!({ "chat": 900 })),
        ] {
            let loaded = parse(&custom_with(key, Some(wrong)))
                .unwrap_or_else(|| panic!("a file with a bad {key} was thrown away"));
            let mut expected = custom();
            expected[key] = defaults()[key].clone();
            assert_eq!(shown(&loaded), expected, "bad {key}");
        }
    }

    #[test]
    fn a_utf8_bom_is_not_corruption() {
        // What PowerShell 5's `Set-Content -Encoding utf8` and Notepad write.
        let (dir, file) = scratch("bom");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(CUSTOM.as_bytes());
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(shown(&load_from(&file)), custom());
        assert_eq!(names(&dir), ["settings.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unusable_file_is_the_defaults_and_is_set_aside_byte_for_byte() {
        for (name, bad) in [
            ("invalid", &b"{ \"soundVolume\": 0.5, \xff oops"[..]),
            ("not-an-object", &b"[1, 2, 3]"[..]),
        ] {
            let (dir, file) = scratch(name);
            std::fs::write(&file, bad).unwrap();
            assert_eq!(shown(&load_from(&file)), defaults());
            assert_eq!(kept(&dir, "corrupt"), [bad.to_vec()], "{name}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_second_unusable_file_never_replaces_the_copy_of_the_first() {
        // Both within the same second: the names must still differ.
        let (dir, file) = scratch("twice");
        let (first, second) = (&b"{ first"[..], &b"{ second"[..]);
        std::fs::write(&file, first).unwrap();
        load_from(&file);
        std::fs::write(&file, second).unwrap();
        load_from(&file);
        let mut copies = kept(&dir, "corrupt");
        copies.sort();
        assert_eq!(copies, [first.to_vec(), second.to_vec()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cant_be_read_for_a_moment_gives_the_last_settings_read() {
        let (dir, file) = scratch("last-good");
        let last = Mutex::new(None);
        // Nothing read yet: the defaults.
        std::fs::write(&file, b"{ half").unwrap();
        assert_eq!(shown(&load_keeping(&file, &last)), defaults());
        std::fs::write(&file, CUSTOM).unwrap();
        assert_eq!(shown(&load_keeping(&file, &last)), custom());
        // Unusable, then unreadable: what was read before, not the defaults.
        std::fs::write(&file, b"{ half").unwrap();
        assert_eq!(shown(&load_keeping(&file, &last)), custom());
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert_eq!(shown(&load_keeping(&file, &last)), custom());
        // Gone for good: the defaults, as for a first launch.
        std::fs::remove_dir(&file).unwrap();
        assert_eq!(shown(&load_keeping(&file, &last)), defaults());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn something_that_is_not_a_readable_file_is_the_defaults_and_is_left_alone() {
        // A directory in the file's place: a read error that is not "not found".
        let (dir, file) = scratch("unreadable");
        std::fs::create_dir(&file).unwrap();
        assert_eq!(shown(&load_from(&file)), defaults());
        assert_eq!(names(&dir), ["settings.json"]);
        assert!(file.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Opens `path` the way a process that shares nothing does: nobody else can
    /// read or write it until the handle is dropped.
    fn locked(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    #[test]
    fn a_file_that_could_not_be_read_is_set_aside_before_it_is_saved_over() {
        let (dir, file) = scratch("locked-then-free");
        std::fs::write(&file, CUSTOM).unwrap();
        let lock = locked(&file);
        let loaded = load_from(&file);
        assert_eq!(shown(&loaded), defaults());
        drop(lock);

        save_to(&file, &loaded).unwrap();
        assert_eq!(kept(&dir, "unread"), [CUSTOM.as_bytes().to_vec()]);
        assert_eq!(shown(&load_from(&file)), defaults());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_still_cannot_be_read_is_not_saved_over() {
        let (dir, file) = scratch("locked");
        std::fs::write(&file, CUSTOM).unwrap();
        let lock = locked(&file);
        let loaded = load_from(&file);
        assert!(save_to(&file, &loaded).is_err());
        drop(lock);
        assert_eq!(std::fs::read(&file).unwrap(), CUSTOM.as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_could_not_be_read_is_never_saved_over_unseen() {
        // The same as the two locked-file tests above, on every platform: a
        // directory in the file's place cannot be read either.
        let (dir, file) = scratch("unread");
        std::fs::create_dir(&file).unwrap();
        let loaded = load_from(&file);

        // Still unreadable: the save is refused and nothing is touched.
        assert!(save_to(&file, &loaded).is_err());
        assert!(file.is_dir());
        assert_eq!(names(&dir), ["settings.json"]);

        // Readable by now: kept aside first, and only then saved over.
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, CUSTOM).unwrap();
        save_to(&file, &loaded).unwrap();
        assert_eq!(kept(&dir, "unread"), [CUSTOM.as_bytes().to_vec()]);
        assert_eq!(shown(&load_from(&file)), defaults());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Copies set aside ──────────────────────────────────────────────────────

    #[test]
    fn an_unusable_file_is_set_aside_once_however_often_it_is_loaded() {
        let (dir, file) = scratch("once");
        std::fs::write(&file, b"{ broken").unwrap();
        for _ in 0..3 {
            load_from(&file);
        }
        assert_eq!(kept(&dir, "corrupt"), [b"{ broken".to_vec()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_made_within_the_same_second_are_numbered_and_none_is_written_over() {
        let (dir, file) = scratch("numbered");
        let stamp = "20260102-030405";
        let contents = [&b"one"[..], &b"two"[..], &b"three"[..]];
        let copies: Vec<PathBuf> = contents
            .iter()
            .map(|bytes| set_aside_as(&file, "corrupt", stamp, bytes, write_whole).unwrap())
            .collect();

        let named = |suffix: &str| dir.join(format!("settings.json.corrupt-{stamp}{suffix}"));
        assert_eq!(copies, [named(""), named("-1"), named("-2")]);
        for (copy, bytes) in copies.iter().zip(contents) {
            assert_eq!(std::fs::read(copy).unwrap(), bytes);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_that_could_not_be_written_whole_is_removed() {
        fn half_then_fail(file: &mut std::fs::File, bytes: &[u8]) -> std::io::Result<()> {
            use std::io::Write;
            file.write_all(&bytes[..bytes.len() / 2])?;
            Err(std::io::Error::other("the disk is full"))
        }
        let (dir, file) = scratch("half");
        let copy = set_aside_as(&file, "corrupt", "20260102-030405", b"all of it", half_then_fail);
        assert!(copy.is_err());
        assert!(names(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_field_name_cannot_start_a_line_of_its_own_in_the_log() {
        let forged = "volume\r\n2026-01-02 03:04:05 hook id=1 answered allow";
        let line = unusable_field(forged);
        assert!(!line.contains(['\r', '\n']));
        assert!(line.contains(r"volume\r\n2026-01-02"));
    }

    // ── Writing ───────────────────────────────────────────────────────────────

    #[test]
    fn every_field_survives_a_save_and_a_load() {
        let (dir, file) = scratch("round-trip");
        let settings: Settings = serde_json::from_str(CUSTOM).unwrap();
        save_to(&file, &settings).unwrap();
        assert_eq!(shown(&load_from(&file)), custom());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_holds_the_camel_case_keys_the_front_end_uses() {
        let (dir, file) = scratch("keys");
        save_to(&file, &Settings::default()).unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let keys: Vec<&str> = written.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "soundEnabled",
                "soundVolume",
                "autoCloseInterval",
                "activeIntegrations",
                "mainPill",
                "screen",
                "islandZoom",
                "islandEdgeGap",
                "islandCompactWidth",
                "islandDock",
                "islandOffset",
                "islandFloat",
                "islandWidth",
                "islandHeight",
                "islandSizes",
                "iconScale",
                "islandClose",
                "islandHoverOpen",
                "islandAutoHide",
                "compactActivity",
                "compactMedia",
                "autostart",
                "hooksInstalled",
                "model",
                "showPlanInNotch",
                "planRelayInstalled",
                "showCodexPlanInNotch",
                "showAntigravityPlanInNotch",
                "agyPlanRelayInstalled",
                "agyQuotaBackground",
                "hiddenPlanPills",
                "planUsageOnline",
                "quickApprovals",
                "mailHidePromotions",
                "mailImap",
                "mailOutlook",
                "outlookStart",
                "mailPaused",
                "hiddenChatProviders",
                "energyMode",
                "energyOnPower",
                "contextMenu",
                "chatProvider",
                "chatModels",
                "chatEffort",
                "orchestraMode",
                "orchestraCoordinator",
                "orchestraThread",
                "orchestraOrder",
                "chatPermissionMode",
                "chatPermissionModeAgy",
                "localSandbox",
                "chatShowUsage",
                "chatShareExplorer",
                "chatShareOpen",
                "chatShareTabs",
                "chatOtherFiles",
                "chatComputerUse",
                "computerPlanner",
                "computerExecutor",
                "chatBrowser",
                "chatWebSearch",
                "webSearchService",
                "localTerminal",
                "localTerminalNetwork",
                "localTerminalTimeout",
                "remoteOn",
                "remotePort",
                "remoteAnswer",
                "remoteConfirm",
                "remoteComputer",
                "remoteAwake",
                "remoteAlone",
                "remoteAlonePcKeys",
                "remoteAloneConfirm",
                "chatAutoCompact",
                "chatTokenSpeed",
                "localToolRounds",
                "chatAiTitles",
                "chatTitleModel",
                "chatBackup",
                "chatBackupDir",
                "chatBackupKeepDays",
                "chatTrashFolders",
                "webImages",
                "mailImagesAlways",
                "aiMailAccess",
                "aiCalendarAccess",
                "aiGithubAccess",
                "liveModel",
                "liveModels",
                "liveThinking",
                "liveVoice",
                "liveHelper",
                "liveHelperModel",
                "liveHelperEffort",
                "liveScreen",
                "ollamaUrl",
                "lmstudioUrl",
                "customUrl",
                "unslothUrl",
                "unslothAutoStart",
                "unslothStopAfter",
                "mantissaDir",
                "mantissaUrl",
                "mantissaAutoStart",
                "mantissaStopAfter",
                "mantissaVram",
                "mantissaContext",
                "mantissaVision",
                "mantissaDrafter",
                "mantissaBlockCjk",
                "backgroundSessions",
                "shortcuts",
                "lumoMotion",
                "computerCursor",
                "computerAim",
                "pillColors",
                "language",
                "updateCheckOnOpen",
                "updateBeta",
                "islandEdgeLight",
                "homeActivities",
                "googleCalendars",
                "agentProgressSummaries",
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_from_before_unsloth_studio_started_by_lumo_starts_it() {
        let s: Settings = serde_json::from_str(r#"{"unslothUrl":"http://127.0.0.1:8888"}"#).unwrap();
        assert!(s.unsloth_auto_start);
        assert_eq!(s.unsloth_stop_after, "15");
        let custom = parse(CUSTOM.as_bytes()).unwrap();
        assert!(!custom.unsloth_auto_start);
        assert_eq!(custom.unsloth_stop_after, "exit");
    }

    #[test]
    fn a_file_from_before_background_sessions_groups_them() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.background_sessions, "grouped");
        assert_eq!(parse(CUSTOM.as_bytes()).unwrap().background_sessions, "hidden");
    }

    #[test]
    fn a_file_from_before_gemini_live_gets_its_defaults() {
        let s: Settings = serde_json::from_str(r#"{"chatProvider":"google","language":"fr"}"#).unwrap();
        assert_eq!(s.chat_provider, "google");
        assert_eq!(s.live_model, "gemini-3.8-live");
        assert!(s.live_models.is_empty());
        assert_eq!(s.live_thinking, "medium");
        assert_eq!(s.live_voice, "");
        assert_eq!(s.live_helper, "claude-code");
        assert_eq!(s.live_helper_model, "default");
        assert_eq!(s.live_helper_effort, "");
        assert!(s.live_screen);
    }

    #[test]
    fn a_save_replaces_the_file_that_was_there() {
        let (dir, file) = scratch("replace");
        std::fs::write(&file, CUSTOM).unwrap();
        save_to(&file, &Settings::default()).unwrap();
        assert_eq!(shown(&load_from(&file)), defaults());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_leaves_nothing_but_settings_json_behind() {
        let (dir, file) = scratch("tidy");
        save_to(&file, &Settings::default()).unwrap();
        save_to(&file, &Settings::default()).unwrap();
        assert_eq!(names(&dir), ["settings.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_temporary_file_that_cannot_be_written_leaves_the_original_alone() {
        // The new contents go to a file beside the target first. With a
        // directory squatting on that name, the write cannot even start.
        let (dir, file) = scratch("blocked");
        std::fs::write(&file, CUSTOM).unwrap();
        let temp = dir.join(format!("settings.json.lumo-{}", std::process::id()));
        std::fs::create_dir(&temp).unwrap();

        assert!(save_to(&file, &Settings::default()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), CUSTOM.as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
