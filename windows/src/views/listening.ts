// The chat's Listening panel: everything Lumo is listening to (listen.rs),
// opened by the waves beside the folder (views/chat.ts), which stay grey
// while nothing listens and light up, with how many, while something does.
//
// Two lists, like the folder's: what listens now, each with Pause and Stop,
// and the history of what fired. "Listen for something" starts a watch by
// hand, for the chat on screen, as the chat's `[[listen …]]` line would: its
// menu of sources, then what to listen to (a pull request, a file or a folder,
// a program or a port, a page, an email, a service or the calendar, Windows,
// an agent, a webhook, one of the user's tools), the event, once or every
// time, and what Lumo should do then.

import { h, svg, clear } from "./dom";
import { ICONS } from "./icons";
import { Bridge } from "../core/bridge";
import { State } from "../core/state";
import { loadChats } from "../core/chats";
import {
  EVERY_UNTILS, LISTEN_AGENTS, LISTEN_SERVICES, LISTEN_UNTILS, LOCAL_UNTILS, LOCAL_UNTIL_TEXT, SOURCE_COLOR, UNTIL_TEXT,
  activeWatches, amountOf, isGitHubSource, onGitHub, readGitHubTarget, readPullRequest, takesText, untilText, watchLabel,
  type GitHubSource, type ListenMode, type ListenPast, type ListenSource, type ListenUntil, type ListenWatch, type LocalSource, type PrUntil,
} from "../core/listen";
import { pillDefinition } from "../core/pills";
import type { ToolInfo } from "../core/tools";
import { writeClipboard } from "./markdown";
import { timeAgo } from "./integrations";
import { N_, t, tl } from "../i18n/i18n";

export const LISTENING_STRINGS = {
  title: N_("Listening"),
  active: N_("Active"),
  history: N_("History"),
  add: N_("Listen for something"),
  pauseAll: N_("Pause all"),
  resumeAll: N_("Resume all"),
  pause: N_("Pause"),
  resume: N_("Resume"),
  stop: N_("Stop listening"),
  clear: N_("Clear history"),
  once: N_("Once"),
  every: N_("Every time"),
  everyHint: N_("Again for each new commit, until the pull request is merged or closed"),
  paused: N_("Paused"),
  fired: N_("Times so far: {count}"),
  then: N_("Then:"),
  onlyTell: N_("Only tell me"),
  otherChat: N_("Another chat"),
  thisChat: N_("This chat"),
  since: N_("For {time}"),
  met: N_("Happened"),
  notMet: N_("Didn't happen"),
  emptyTitle: N_("Lumo isn't listening to anything"),
  emptyHint: N_("Ask in the chat, e.g. “tell me when pull request #12 is ready and merge it”, or start here."),
  noHistory: N_("Nothing has happened yet"),
  noHistoryHint: N_("What Lumo heard shows here, with what it did then."),
  target: N_("Pull request"),
  targetHint: N_("owner/repository#12 or its link"),
  when: N_("When"),
  how: N_("How often"),
  task: N_("What should Lumo do then?"),
  taskHint: N_("e.g. merge it. Leave it empty to only be told."),
  start: N_("Start listening"),
  cancel: N_("Cancel"),
  close: N_("Close"),
  notPr: N_("That isn't a pull request on GitHub: write owner/repository#number or paste its link."),
  failed: N_("Lumo couldn't start listening to it."),
  button: N_("Listening · {count}"),
  pick: N_("What should Lumo listen to?"),
  edit: N_("Edit"),
  goToChat: N_("Go to the chat"),
  save: N_("Save"),
  everyLocal: N_("Again each time it happens"),
  fsTarget: N_("File or folder"),
  fsHint: N_("e.g. C:\\Users\\you\\Downloads"),
  choose: N_("Choose…"),
  processTarget: N_("Program or port"),
  processHint: N_("e.g. node.exe, or 3000 for a port"),
  webTarget: N_("Page"),
  webHint: N_("https://…"),
  text: N_("Text to wait for"),
  textHint: N_("e.g. In stock"),
  goneText: N_("Text that must go"),
  goneHint: N_("e.g. Sold out"),
  tokenWarn: N_("GitHub doesn't accept the token"),
  tokenFix: N_("Update"),
  tooOften: N_("Paused: it happened too often"),
  notPath: N_("Write the full path of a file or folder, like C:\\Users\\you\\Downloads."),
  notPort: N_("Write the port as a number, like 3000."),
  notProgram: N_("Write the program's name, like node.exe."),
  notLink: N_("Write the page's link, starting with https://."),
  noText: N_("Write the text to wait for."),
  taskHintLocal: N_("e.g. move it to Documents. Leave it empty to only be told."),
  taskHintEmail: N_("e.g. draft a reply. Leave it empty to only be told."),
  taskHintOther: N_("e.g. tell me what changed. Leave it empty to only be told."),
  from: N_("From"),
  fromHint: N_("A name or an address, e.g. marco@example.com"),
  subject: N_("Words in the subject"),
  subjectHint: N_("e.g. invoice"),
  service: N_("Service"),
  app: N_("App"),
  appHint: N_("e.g. WhatsApp. Leave it empty for every app."),
  agent: N_("Agent"),
  webhookName: N_("Name"),
  webhookHint: N_("e.g. deploys"),
  tool: N_("Your tool"),
  noTools: N_("None of your tools can listen yet: Lumo runs by itself only a tool that is on, reviewed and trusted."),
  workshop: N_("Open the tool workshop"),
  titleWords: N_("Words in the title"),
  titleWordsHint: N_("Leave it empty for every event."),
  minutesBefore: N_("Minutes before"),
  batteryAt: N_("At or below, in percent"),
  awayFor: N_("Away for at least, in minutes"),
  runEvery: N_("Run it every, in minutes"),
  copyAddress: N_("Copy address"),
  copied: N_("Copied"),
  noFrom: N_("Write who the email is from."),
  noWords: N_("Write the words to wait for."),
  noTool: N_("Pick the tool to listen to."),
  needMail: N_("Turn on the Email pill first."),
  needCalendar: N_("Add your calendar first, in Settings."),
  needPill: N_("Turn on the {name} pill first."),
  needTool: N_("Lumo runs by itself only a tool that is on, reviewed and trusted."),
  // The rest of GitHub (listen_github.rs).
  ghWhat: N_("What to listen to"),
  ghRepo: N_("Repository"),
  ghRepoHint: N_("owner/repository"),
  ghIssue: N_("Repository or issue"),
  ghIssueHint: N_("owner/repository, or owner/repository#12"),
  ghBranch: N_("Repository and branch"),
  ghBranchHint: N_("owner/repository@branch"),
  ghWorkflowHint: N_("owner/repository, or owner/repository@branch"),
  ghRepos: N_("Which repositories"),
  ghReposHint: N_("All, or owner/repository"),
  ghLabel: N_("With the label"),
  ghEnvironment: N_("Environment"),
  ghCategory: N_("Category"),
  ghAnyHint: N_("Leave it empty for all"),
  ghStars: N_("Number of stars"),
  ghNotRepo: N_("Write the repository as owner/repository."),
  ghNotBranch: N_("Write the branch as owner/repository@branch."),
  ghNotIssue: N_("Write the repository as owner/repository, or one issue as owner/repository#12."),
  ghNotificationsNote: N_("GitHub gives your notifications only to gh, or to a classic token with the notifications permission: Lumo asks gh when the GitHub pill's token can't read them."),
  ghSecurityNote: N_("GitHub shows these alerts only to who manages the repository, and the token must be able to read them."),
  ghAll: N_("All"),
};

/** What can be listened to on GitHub, in the order of the form's chips. */
const GITHUB_KINDS: { kind: "github.pr" | GitHubSource; name: string }[] = [
  { kind: "github.pr", name: N_("Pull request") },
  { kind: "github.issue", name: N_("Issues") },
  { kind: "github.branch", name: N_("Branch") },
  { kind: "github.workflow", name: N_("Workflow") },
  { kind: "github.release", name: N_("Releases and tags") },
  { kind: "github.deploy", name: N_("Deploys") },
  { kind: "github.notifications", name: N_("Notifications") },
  { kind: "github.security", name: N_("Security") },
  { kind: "github.discussion", name: N_("Discussions") },
  { kind: "github.stars", name: N_("Stars and forks") },
];

/** A pull request, or the rest of GitHub. */
function onGitHubKind(kind: ListenSource): boolean {
  return kind === "github.pr" || isGitHubSource(kind);
}

/** A source in the "Listen for something" menu: what it is and what it hears. */
interface Source {
  id: string;
  name: string;
  hint: string;
  icon: string;
  color: string;
  /** Where Lumo listens for it (listen.rs SOURCES). */
  kind: ListenSource;
}

/** Every source the concept names, in its order. */
const SOURCES: Source[] = [
  { id: "github", name: N_("GitHub"), hint: N_("PRs, issues, workflows, releases, notifications and more"), icon: ICONS.pull, color: "#F4505E", kind: "github.pr" },
  { id: "fs", name: N_("Files and folders"), hint: N_("New, changed or deleted files, downloads done"), icon: ICONS.folder, color: SOURCE_COLOR.fs, kind: "fs" },
  { id: "programs", name: N_("Programs and ports"), hint: N_("A program that starts or ends, a port that opens"), icon: ICONS.terminal, color: SOURCE_COLOR.process, kind: "process" },
  { id: "web", name: N_("Web pages"), hint: N_("A page or an API that changes, a site that goes down"), icon: ICONS.globe, color: SOURCE_COLOR.web, kind: "web" },
  { id: "email", name: N_("Email"), hint: N_("A new email, from someone, about something"), icon: ICONS.envelope, color: SOURCE_COLOR.email, kind: "email" },
  { id: "services", name: N_("Calendar and services"), hint: N_("Vercel, Stripe, n8n, Notion, Cal.com, events coming up"), icon: ICONS.calendar, color: SOURCE_COLOR.service, kind: "service" },
  { id: "windows", name: N_("Windows"), hint: N_("An app's notifications, battery, network, USB, when you're back"), icon: ICONS.display, color: SOURCE_COLOR.windows, kind: "windows" },
  { id: "agents", name: N_("Agents"), hint: N_("Claude Code or Codex finish, ask for a permission, fail"), icon: ICONS.code, color: SOURCE_COLOR.agent, kind: "agent" },
  { id: "webhook", name: N_("Webhook"), hint: N_("A local address other programs can write to"), icon: ICONS.waves, color: SOURCE_COLOR.webhook, kind: "webhook" },
  { id: "custom", name: N_("Make a source"), hint: N_("One of your tools, run now and then: what it says"), icon: ICONS.wrench, color: SOURCE_COLOR.tool, kind: "tool" },
];

/** What the form asks for each source (and event): what to listen to, and an example. */
function targetText(kind: ListenSource, until: ListenUntil): { label: string; hint: string } {
  switch (kind) {
    case "github.pr": return { label: LISTENING_STRINGS.target, hint: LISTENING_STRINGS.targetHint };
    case "fs": return { label: LISTENING_STRINGS.fsTarget, hint: LISTENING_STRINGS.fsHint };
    case "process": return { label: LISTENING_STRINGS.processTarget, hint: LISTENING_STRINGS.processHint };
    case "web": return { label: LISTENING_STRINGS.webTarget, hint: LISTENING_STRINGS.webHint };
    case "email": return until === "from"
      ? { label: LISTENING_STRINGS.from, hint: LISTENING_STRINGS.fromHint }
      : { label: LISTENING_STRINGS.subject, hint: LISTENING_STRINGS.subjectHint };
    case "service": return { label: LISTENING_STRINGS.service, hint: "" };
    case "windows": return { label: LISTENING_STRINGS.app, hint: LISTENING_STRINGS.appHint };
    case "agent": return { label: LISTENING_STRINGS.agent, hint: "" };
    case "webhook": return { label: LISTENING_STRINGS.webhookName, hint: LISTENING_STRINGS.webhookHint };
    case "tool": return { label: LISTENING_STRINGS.tool, hint: "" };
    case "github.issue": return { label: LISTENING_STRINGS.ghIssue, hint: LISTENING_STRINGS.ghIssueHint };
    case "github.branch": return { label: LISTENING_STRINGS.ghBranch, hint: LISTENING_STRINGS.ghBranchHint };
    case "github.workflow": return { label: LISTENING_STRINGS.ghBranch, hint: LISTENING_STRINGS.ghWorkflowHint };
    case "github.notifications": return { label: LISTENING_STRINGS.ghRepos, hint: LISTENING_STRINGS.ghReposHint };
    default: return { label: LISTENING_STRINGS.ghRepo, hint: LISTENING_STRINGS.ghRepoHint };
  }
}

/** What a watch on the rest of GitHub calls its text (takesText), and its example. */
function gitHubTextLabel(kind: ListenSource): { label: string; hint: string } {
  if (kind === "github.workflow") return { label: N_("Workflow"), hint: LISTENING_STRINGS.ghAnyHint };
  if (kind === "github.deploy") return { label: LISTENING_STRINGS.ghEnvironment, hint: LISTENING_STRINGS.ghAnyHint };
  if (kind === "github.discussion") return { label: LISTENING_STRINGS.ghCategory, hint: LISTENING_STRINGS.ghAnyHint };
  return { label: LISTENING_STRINGS.ghLabel, hint: LISTENING_STRINGS.ghAnyHint };
}

/** The event a new watch on each source starts with. */
const FIRST_UNTIL: Record<ListenSource, ListenUntil> = {
  "github.pr": "ready", fs: "created", process: "exited", web: "changed", email: "new", service: "soon",
  windows: "notification", agent: "finished", webhook: "called", tool: "changed",
  "github.issue": "opened", "github.branch": "green", "github.workflow": "finished", "github.release": "release",
  "github.deploy": "failed", "github.notifications": "mention", "github.security": "dependabot", "github.discussion": "opened",
  "github.stars": "star",
};

/** What a new watch on each source names first, where it picks from a list. */
const FIRST_TARGET: Partial<Record<ListenSource, string>> = { service: "calendar", agent: "any" };

/** Where the form picks what to listen to from a list rather than writing it. */
const PICKS = new Set<ListenSource>(["service", "agent", "tool"]);

/** What the number a watch takes is called (listen_local.rs amount_of). */
function amountLabel(kind: ListenSource, until: ListenUntil): string {
  if (kind === "service") return LISTENING_STRINGS.minutesBefore;
  if (kind === "tool") return LISTENING_STRINGS.runEvery;
  if (kind === "github.stars") return LISTENING_STRINGS.ghStars;
  return until === "battery_low" ? LISTENING_STRINGS.batteryAt : LISTENING_STRINGS.awayFor;
}

/** A tool Lumo may run by itself to listen to (tools.rs listenable): on, reviewed, trusted, asking for nothing. */
export function listenableTool(tool: ToolInfo): boolean {
  return tool.enabled && !tool.missing && !!tool.reviewed && !!tool.trust && !!tool.mayTrust && !tool.params.some((p) => p.required);
}

/** What Rust's `needs:…` (listen_events.rs available) asks the user to do, in words. */
export function neededText(error: string | undefined): string | null {
  const need = /^needs:(\w+)/.exec(error ?? "")?.[1];
  if (!need) return null;
  if (need === "integration_mail") return t(LISTENING_STRINGS.needMail);
  if (need === "calendar") return t(LISTENING_STRINGS.needCalendar);
  if (need === "trusted_tool") return t(LISTENING_STRINGS.needTool);
  const name = pillDefinition(need)?.name ?? LISTEN_SERVICES.find((s) => s.pill === need)?.name;
  return name ? t(LISTENING_STRINGS.needPill, { name }) : null;
}

export interface ListeningPanel {
  el: HTMLElement;
  /** Draws what listens now (and the history, when on show). */
  draw(): void;
  /** Opening: the list of what listens now, the history asked again. */
  opened(): void;
}

/** The source a watch listens on, as the menu shows it. */
function sourceOf(w: ListenWatch): Source {
  const kind = isGitHubSource(w.source ?? "github.pr") ? "github.pr" : w.source ?? "github.pr";
  return SOURCES.find((s) => s.kind === kind) ?? SOURCES[0];
}

/** How long a watch has listened: "For 42m", or "just now". */
function listenedFor(at: number): string {
  return Date.now() - at < 60_000 ? t("just now") : t(LISTENING_STRINGS.since, { time: timeAgo(at) });
}

/** The chat a watch answers to is still there (on screen, or in Past chats). */
function chatKept(chatId: string): boolean {
  return !!chatId && (chatId === State.chatId || chatId === State.parkedChatId() || loadChats().some((c) => c.id === chatId));
}

/** The source's tile: its icon in its colour (also beside what was heard, in the chat). */
export function watchTile(w: ListenWatch): HTMLElement {
  const source = sourceOf(w);
  const el = h("span", { class: "listen-tile" }, svg(source.icon, 14, { stroke: 1.8 }));
  el.style.setProperty("--tile", source.color);
  return el;
}

/** A path Windows can read from anywhere: `C:\…` or `\\server\…` (`~` is the user's folder). */
const FULL_PATH = /^(?:[a-z]:[\\/]|\\\\|~)/i;

/** "Once" or "Every time", "Happened"…: a small label on the row's right. */
function pill(text: string, kind = ""): HTMLElement {
  return h("span", { class: kind ? `listen-pill ${kind}` : "listen-pill", text });
}

function empty(title: string, hint: string): HTMLElement {
  return h("div", { class: "files-empty" },
    h("span", { class: "files-empty-icon" }, svg(ICONS.waves, 16, { stroke: 1.6 })),
    h("div", { class: "files-empty-title", text: title }),
    h("div", { class: "files-empty-hint", text: hint }));
}

export function buildListeningPanel(opts: {
  activeChat?: () => string;
  goToChat: (chatId: string) => void;
  close: () => void;
  openWorkshop: () => void;
  /** Settings, on the page of the pills (the GitHub token). */
  openPills: () => void;
}): ListeningPanel {
  const currentChat = () => opts.activeChat?.() || State.chatId;
  let tab: "active" | "history" = "active";
  /** The lists, the sources' menu, or the form for a pull request. */
  let view: "list" | "catalog" | "form" = "list";
  /** The watch the form changes; null: a new one. */
  let editing: ListenWatch | null = null;
  /** The row whose Pause, Edit, Go to the chat and Stop are open. */
  let openRow: number | null = null;
  let past: ListenPast[] = [];

  const count = h("span", { class: "files-count" });
  const activeTab = h("button", { class: "listen-seg-btn on", text: tl(LISTENING_STRINGS.active) });
  const historyTab = h("button", { class: "listen-seg-btn", text: tl(LISTENING_STRINGS.history) });
  const pauseAllBtn = h("button", { class: "listen-head-btn" });
  const clearBtn = h("button", { class: "listen-head-btn", text: tl(LISTENING_STRINGS.clear) });
  // What listens shows as cards, the last one adding another.
  const activeList = h("div", { class: "picker-list listen-list listen-cards" });
  const historyList = h("div", { class: "picker-list listen-list" });

  // ── Listen for something: the form ──────────────────────────────────────
  const targetInput = h("input", {
    type: "text", class: "history-search listen-input", spellcheck: "false",
    placeholder: tl(LISTENING_STRINGS.targetHint), "aria-label": tl(LISTENING_STRINGS.target),
  }) as HTMLInputElement;
  const targetLabel = h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.target) });
  // Files and folders: the system's folder picker beside the path.
  const chooseBtn = h("button", { class: "listen-head-btn", text: tl(LISTENING_STRINGS.choose) });
  const targetRow = h("div", { class: "listen-target-row" }, targetInput, chooseBtn);
  // A service, an agent, a tool: picked from a list.
  const targetChips = h("div", { class: "listen-chips" });
  // No tool can listen yet: the workshop makes one.
  const noTools = h("div", { class: "listen-note", text: tl(LISTENING_STRINGS.noTools) });
  const workshopBtn = h("button", { class: "listen-head-btn", text: tl(LISTENING_STRINGS.workshop) });
  const noToolsRow = h("div", { class: "listen-target-row" }, workshopBtn);
  const textInput = h("input", {
    type: "text", class: "history-search listen-input", spellcheck: "false",
    placeholder: tl(LISTENING_STRINGS.textHint), "aria-label": tl(LISTENING_STRINGS.text), maxlength: "200",
  }) as HTMLInputElement;
  const textLabel = h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.text) });
  const amountInput = h("input", {
    type: "number", class: "history-search listen-input", min: "1", step: "1", inputmode: "numeric",
  }) as HTMLInputElement;
  const amountLabelEl = h("label", { class: "listen-label" });
  const taskInput = h("input", {
    type: "text", class: "history-search listen-input", spellcheck: "false",
    placeholder: tl(LISTENING_STRINGS.taskHint), "aria-label": tl(LISTENING_STRINGS.task), maxlength: "500",
  }) as HTMLInputElement;
  const untilChips = h("div", { class: "listen-chips" });
  const modeChips = h("div", { class: "listen-chips" });
  // GitHub: what on it (a pull request, issues, a workflow…), a word about
  // what GitHub asks for, and the names the repository has for the text.
  const kindLabel = h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.ghWhat) });
  const kindChips = h("div", { class: "listen-chips" });
  const ghNote = h("div", { class: "listen-note" });
  const nameChips = h("div", { class: "listen-chips" });
  /** The names the repository has for the text (workflows, environments, labels, categories), once asked. */
  let names: { for: string; list: string[] } = { for: "", list: [] };
  let namesTimer: ReturnType<typeof setTimeout> | null = null;
  const formError = h("div", { class: "listen-error" });
  let kind: ListenSource = "github.pr";
  let until: ListenUntil = "ready";
  let mode: ListenMode = "once";
  /** What the form picked from a list (a service, an agent, a tool). */
  let picked = "";
  /** The tools that can listen, once asked for. */
  let tools: ToolInfo[] = [];
  const startBtn = h("button", { class: "listen-head-btn listen-add" });
  const cancelBtn = h("button", { class: "listen-head-btn", text: tl(LISTENING_STRINGS.cancel) });
  const fields = h("div", { class: "listen-form-fields" },
    kindLabel, kindChips,
    targetLabel, targetRow, ghNote, targetChips, noTools, noToolsRow,
    h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.when) }), untilChips,
    textLabel, textInput, nameChips,
    amountLabelEl, amountInput,
    h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.how) }), modeChips,
    h("label", { class: "listen-label", text: tl(LISTENING_STRINGS.task) }), taskInput,
    formError);
  // The fields scroll, Cancel and Start stay; while more fields wait below, the last ones fade.
  const form = h("div", { class: "listen-form" }, fields, h("div", { class: "listen-form-buttons" }, cancelBtn, startBtn));
  const fieldsMore = () => fields.classList.toggle("more", fields.scrollTop + fields.clientHeight < fields.scrollHeight - 2);
  fields.addEventListener("scroll", fieldsMore);
  if (typeof ResizeObserver !== "undefined") {
    const resized = new ResizeObserver(fieldsMore);
    resized.observe(fields);
    // A field shown or hidden changes what is below without resizing the box.
    new MutationObserver(fieldsMore).observe(fields, { subtree: true, childList: true, attributes: true, attributeFilter: ["hidden"] });
  }

  function chip(label: string, on: boolean, onClick: () => void, title?: string): HTMLElement {
    return h("button", { class: on ? "picker-chip on" : "picker-chip", title, onclick: onClick }, label);
  }

  /** On a pull request, every time only for what happens again; a number of stars is reached once; elsewhere, always. */
  const canRepeat = () => kind === "github.pr" ? EVERY_UNTILS.includes(until as PrUntil) : !(kind === "github.stars" && until === "stars");

  /** The repository the form names, for the names it has (null: not one yet). */
  function namesRepo(): string | null {
    if (!isGitHubSource(kind) || !takesText(kind, until)) return null;
    const target = readGitHubTarget(kind, "comment", targetInput.value);
    return target && target !== "all" ? target.split(/[@#]/)[0] : null;
  }

  /** Asks GitHub for the names the repository has, a moment after it is written. */
  function askNames() {
    if (namesTimer) clearTimeout(namesTimer);
    namesTimer = setTimeout(async () => {
      const repo = namesRepo();
      const key = `${kind} ${repo}`;
      if (!repo || names.for === key) return;
      names = { for: key, list: [] };
      const list = (await Bridge.listenGitHubNames(kind, repo)) ?? [];
      if (names.for !== key) return;
      names = { for: key, list };
      drawChoices();
    }, 500);
  }

  /** The events the form offers: on the calendar, only one coming up; on a service, the rest. */
  function untilsNow(): readonly ListenUntil[] {
    if (kind === "github.pr") return LISTEN_UNTILS;
    const all: readonly ListenUntil[] = LOCAL_UNTILS[kind];
    if (kind === "service") return all.filter((u) => (u === "soon") === (picked === "calendar"));
    return all;
  }

  /** What the list to pick from holds: the services, the agents, the tools that can listen. */
  function picks(): { id: string; name: string }[] {
    if (kind === "service") return LISTEN_SERVICES.map((s) => ({ id: s.id, name: s.pill ? s.name : t(s.name) }));
    if (kind === "agent") return LISTEN_AGENTS.map((a) => ({ id: a.id, name: a.id === "any" ? t(a.name) : a.name }));
    if (kind === "tool") return tools.map((tool) => ({ id: tool.id, name: tool.name }));
    return [];
  }

  function drawChoices() {
    const untils = untilsNow();
    if (!untils.includes(until)) until = untils[0];
    // On GitHub: what on it, a chip each.
    clear(kindChips);
    for (const k of GITHUB_KINDS) {
      kindChips.append(chip(t(k.name), k.kind === kind, () => {
        if (k.kind === kind) return;
        kind = k.kind;
        until = FIRST_UNTIL[kind];
        mode = "once";
        formError.textContent = "";
        textInput.value = "";
        amountInput.value = "";
        taskInput.placeholder = t(kind === "github.pr" ? LISTENING_STRINGS.taskHint : LISTENING_STRINGS.taskHintOther);
        drawChoices();
        askNames();
      }));
    }
    kindLabel.hidden = !onGitHubKind(kind);
    kindChips.hidden = !onGitHubKind(kind);
    ghNote.textContent = kind === "github.notifications" ? t(LISTENING_STRINGS.ghNotificationsNote) : kind === "github.security" ? t(LISTENING_STRINGS.ghSecurityNote) : "";
    ghNote.hidden = !ghNote.textContent;
    // What to listen to: written, picked, or nothing (Windows' battery, any new email).
    const writes = !PICKS.has(kind) && !(kind === "email" && until === "new") && !(kind === "windows" && until !== "notification");
    const text = targetText(kind, until);
    targetLabel.textContent = t(text.label);
    targetLabel.hidden = !writes && !PICKS.has(kind);
    targetRow.hidden = !writes;
    targetInput.placeholder = text.hint ? t(text.hint) : "";
    targetInput.setAttribute("aria-label", t(text.label));
    clear(targetChips);
    for (const p of picks()) {
      targetChips.append(chip(p.name, p.id === picked, () => {
        picked = p.id;
        drawChoices();
      }));
    }
    targetChips.hidden = !PICKS.has(kind) || targetChips.childElementCount === 0;
    const toolless = kind === "tool" && tools.length === 0;
    noTools.hidden = !toolless;
    noToolsRow.hidden = !toolless;

    clear(untilChips);
    for (const u of untils) {
      const label = kind === "github.pr" ? UNTIL_TEXT[u as PrUntil] : LOCAL_UNTIL_TEXT[kind as LocalSource][u];
      untilChips.append(chip(t(label), u === until, () => {
        // Each event's number starts from its own default.
        if (u !== until) amountInput.value = "";
        until = u;
        if (!canRepeat()) mode = "once";
        drawChoices();
      }));
    }
    // The text a page or a tool shows; the words of an event's title; on
    // GitHub, a label, a workflow, an environment, a category.
    const onRest = isGitHubSource(kind);
    const wantsText = onRest ? takesText(kind, until) : until === "contains" || until === "gone" || until === "soon";
    const ghText = gitHubTextLabel(kind);
    textLabel.textContent = t(onRest ? ghText.label : until === "soon" ? LISTENING_STRINGS.titleWords : until === "gone" ? LISTENING_STRINGS.goneText : LISTENING_STRINGS.text);
    textInput.placeholder = t(onRest ? ghText.hint : until === "soon" ? LISTENING_STRINGS.titleWordsHint : until === "gone" ? LISTENING_STRINGS.goneHint : LISTENING_STRINGS.textHint);
    textLabel.hidden = !wantsText;
    textInput.hidden = !wantsText;
    // The names the repository has: a click writes one; All empties it.
    clear(nameChips);
    const repo = namesRepo();
    const shown = wantsText && repo && names.for === `${kind} ${repo}` ? names.list : [];
    if (shown.length) {
      const now = textInput.value.trim().toLowerCase();
      nameChips.append(chip(t(LISTENING_STRINGS.ghAll), now === "", () => {
        textInput.value = "";
        drawChoices();
      }));
      for (const name of shown) {
        nameChips.append(chip(name, now === name.toLowerCase(), () => {
          textInput.value = name;
          drawChoices();
        }));
      }
    }
    nameChips.hidden = shown.length === 0;
    const amount = amountOf(kind, until);
    amountLabelEl.hidden = !amount;
    amountInput.hidden = !amount;
    if (amount) {
      amountLabelEl.textContent = t(amountLabel(kind, until));
      amountInput.max = String(amount.max);
      amountInput.placeholder = String(amount.default);
      if (!amountInput.value) amountInput.value = String(amount.default);
    }
    clear(modeChips);
    modeChips.append(chip(t(LISTENING_STRINGS.once), mode === "once", () => {
      mode = "once";
      drawChoices();
    }));
    if (canRepeat()) {
      modeChips.append(chip(t(LISTENING_STRINGS.every), mode === "every", () => {
        mode = "every";
        drawChoices();
      }, t(kind === "github.pr" && (until === "checks" || until === "green") ? LISTENING_STRINGS.everyHint : LISTENING_STRINGS.everyLocal)));
    }
  }

  // ── Listen for something: the sources' menu ────────────────────────────
  const catalogGrid = h("div", { class: "listen-catalog-grid" });
  const catalogCancel = h("button", { class: "listen-head-btn", text: tl(LISTENING_STRINGS.cancel) });
  const catalog = h("div", { class: "listen-catalog" },
    h("div", { class: "listen-label listen-catalog-title", text: tl(LISTENING_STRINGS.pick) }),
    catalogGrid,
    h("div", { class: "listen-form-buttons" }, catalogCancel));
  // The tiles scroll between the title and Cancel, which stay; while more
  // tiles wait below, the last row fades out.
  const catalogMore = () =>
    catalogGrid.classList.toggle("more", catalogGrid.scrollTop + catalogGrid.clientHeight < catalogGrid.scrollHeight - 2);
  catalogGrid.addEventListener("scroll", catalogMore);
  if (typeof ResizeObserver !== "undefined") new ResizeObserver(catalogMore).observe(catalogGrid);

  function drawCatalog() {
    clear(catalogGrid);
    for (const source of SOURCES) {
      const icon = h("span", { class: "listen-tile" }, svg(source.icon, 14, { stroke: 1.8 }));
      icon.style.setProperty("--tile", source.color);
      const tileEl = h("button", { class: "listen-source" },
        h("span", { class: "listen-source-top" }, icon),
        h("span", { class: "listen-source-name", text: t(source.name) }),
        h("span", { class: "listen-source-hint", text: t(source.hint) }));
      tileEl.addEventListener("click", () => showForm(null, source.kind));
      catalogGrid.append(tileEl);
    }
  }

  function showCatalog() {
    view = "catalog";
    tab = "active";
    openRow = null;
    drawCatalog();
    draw();
  }

  function showList() {
    view = "list";
    editing = null;
    draw();
  }

  /** The tools that can listen, asked for when the form is on them. */
  async function loadTools() {
    tools = ((await Bridge.toolsList()) ?? []).filter(listenableTool);
    if (kind !== "tool") return;
    if (!tools.some((tool) => tool.id === picked)) picked = tools[0]?.id ?? "";
    drawChoices();
  }

  /** The form, empty (for the source picked in the menu) or with the watch it changes. */
  function showForm(watch: ListenWatch | null, source: ListenSource = "github.pr") {
    view = "form";
    editing = watch;
    tab = "active";
    kind = watch?.source ?? (watch ? "github.pr" : source);
    formError.textContent = "";
    const writes = !PICKS.has(kind);
    targetInput.value = !watch ? "" : onGitHub(watch) ? `${watch.repo}#${watch.number}` : writes ? watch.target ?? "" : "";
    if (watch && ["pc", "any", "inbox", "webhook", "all"].includes(watch.target ?? "") && writes && !onGitHub(watch)) targetInput.value = "";
    picked = watch && !writes ? watch.target ?? "" : FIRST_TARGET[kind] ?? "";
    chooseBtn.hidden = kind !== "fs";
    taskInput.placeholder = t(
      kind === "github.pr" ? LISTENING_STRINGS.taskHint
        : kind === "fs" || kind === "process" || kind === "web" ? LISTENING_STRINGS.taskHintLocal
          : kind === "email" ? LISTENING_STRINGS.taskHintEmail : LISTENING_STRINGS.taskHintOther,
    );
    textInput.value = watch?.text ?? "";
    amountInput.value = watch?.amount ? String(watch.amount) : "";
    taskInput.value = watch?.task ?? "";
    until = watch?.until ?? FIRST_UNTIL[kind];
    mode = watch?.mode ?? (kind === "webhook" ? "every" : "once");
    startBtn.textContent = t(watch ? LISTENING_STRINGS.save : LISTENING_STRINGS.start);
    names = { for: "", list: [] };
    drawChoices();
    askNames();
    draw();
    if (kind === "tool") void loadTools();
    if (!targetRow.hidden) targetInput.focus();
  }

  /** Why the target can't be listened to, or null when it can. */
  function wrongTarget(target: string): string | null {
    if (kind === "fs") return FULL_PATH.test(target) ? null : LISTENING_STRINGS.notPath;
    if (kind === "web") return /^https?:\/\/\S+$/i.test(target) ? null : LISTENING_STRINGS.notLink;
    if (kind === "process" && until.startsWith("port_")) return /^:?\d{1,5}$/.test(target) ? null : LISTENING_STRINGS.notPort;
    if (kind === "process") return target && !/[\\/:*?"<>|]/.test(target) ? null : LISTENING_STRINGS.notProgram;
    if (kind === "email" && until !== "new" && !target) return until === "from" ? LISTENING_STRINGS.noFrom : LISTENING_STRINGS.noWords;
    if (kind === "tool" && !target) return LISTENING_STRINGS.noTool;
    return null;
  }

  /** A click on Start still at work: a second one (or Enter) would start the same watch twice. */
  let starting = false;

  async function start() {
    if (starting) return;
    starting = true;
    try {
      await startWatch();
    } finally {
      starting = false;
    }
  }

  async function startWatch() {
    const task = taskInput.value.trim();
    // A change keeps the chat the watch answers to, and takes the old one's
    // place: Rust keeps its id (a webhook keeps its address) when it can.
    const chatId = editing?.chatId ?? currentChat();
    const replace = editing?.id ?? null;
    let watch: ListenWatch | null;
    if (kind === "github.pr") {
      const pr = readPullRequest(targetInput.value);
      if (!pr) {
        formError.textContent = t(LISTENING_STRINGS.notPr);
        targetInput.focus();
        return;
      }
      watch = await Bridge.listenAdd(pr.repo, pr.number, until, task, chatId, mode, replace);
    } else if (isGitHubSource(kind)) {
      const target = readGitHubTarget(kind, until, targetInput.value);
      if (!target) {
        formError.textContent = t(kind === "github.branch" ? LISTENING_STRINGS.ghNotBranch : kind === "github.issue" ? LISTENING_STRINGS.ghNotIssue : LISTENING_STRINGS.ghNotRepo);
        targetInput.focus();
        return;
      }
      const text = textInput.hidden ? "" : textInput.value.trim().replace(/["“”[\]]/g, "");
      const amount = amountInput.hidden ? 0 : Math.max(0, Math.round(Number(amountInput.value) || 0));
      const got = await Bridge.listenTryLocal(kind, target, until, text, task, chatId, mode, amount, replace);
      watch = got.watch ?? null;
      if (!watch) {
        formError.textContent = t(LISTENING_STRINGS.failed);
        return;
      }
    } else {
      const target = PICKS.has(kind) ? picked : targetRow.hidden ? "" : targetInput.value.trim().replace(/^["“]|["”]$/g, "");
      const wrong = wrongTarget(target);
      if (wrong) {
        formError.textContent = t(wrong);
        if (!targetRow.hidden) targetInput.focus();
        return;
      }
      const text = textInput.hidden ? "" : textInput.value.trim();
      if ((until === "contains" || until === "gone") && !text) {
        formError.textContent = t(LISTENING_STRINGS.noText);
        textInput.focus();
        return;
      }
      const amount = amountInput.hidden ? 0 : Math.max(0, Math.round(Number(amountInput.value) || 0));
      const got = await Bridge.listenTryLocal(kind, target.replace(/^:/, ""), until, text, task, chatId, mode, amount, replace);
      watch = got.watch ?? null;
      if (!watch) {
        formError.textContent = neededText(got.error) ?? t(LISTENING_STRINGS.failed);
        return;
      }
    }
    if (!watch) {
      formError.textContent = t(LISTENING_STRINGS.failed);
      return;
    }
    if (editing && editing.id !== watch.id) void Bridge.listenStop(editing.id);
    showList();
  }

  catalogCancel.addEventListener("click", () => showList());
  cancelBtn.addEventListener("click", () => showList());
  startBtn.addEventListener("click", () => void start());
  workshopBtn.addEventListener("click", () => opts.openWorkshop());
  chooseBtn.addEventListener("click", async () => {
    const folder = await Bridge.pickFolder();
    if (folder) targetInput.value = folder;
  });
  targetInput.addEventListener("input", () => {
    if (isGitHubSource(kind)) askNames();
  });
  textInput.addEventListener("input", () => {
    if (!nameChips.hidden) drawChoices();
  });
  for (const input of [targetInput, textInput, amountInput, taskInput]) {
    input.addEventListener("keydown", (e) => {
      if ((e as KeyboardEvent).key === "Enter") void start();
      if ((e as KeyboardEvent).key === "Escape") {
        // Back to the list, and no further: the island would close on it too.
        e.stopPropagation();
        showList();
      }
    });
  }
  activeTab.addEventListener("click", () => {
    tab = "active";
    view = "list";
    draw();
  });
  historyTab.addEventListener("click", () => {
    tab = "history";
    view = "list";
    void loadHistory();
    draw();
  });
  pauseAllBtn.addEventListener("click", () => {
    const anyOn = activeWatches(State.listening).length > 0;
    void Bridge.listenPause(null, anyOn);
  });
  clearBtn.addEventListener("click", () => {
    past = [];
    void Bridge.listenHistoryClear();
    draw();
  });

  async function loadHistory() {
    const got = await Bridge.listenHistory();
    if (!got) return;
    past = got;
    if (tab === "history") draw();
  }

  // ── The rows ────────────────────────────────────────────────────────────

  /** A click, or Enter, on the row. */
  function onPress(row: HTMLElement, run: () => void) {
    row.setAttribute("role", "button");
    row.setAttribute("tabindex", "0");
    row.addEventListener("click", run);
    row.addEventListener("keydown", (e) => {
      const key = (e as KeyboardEvent).key;
      if (key === "Enter" || key === " ") {
        e.preventDefault();
        run();
      }
    });
  }

  /** A row: the source's tile, what it waits for and what then, its labels on the right. */
  function row(w: ListenWatch, cls: string, title: string, name: string, detail: Node[], meta: Node[]): HTMLElement {
    return h("div", { class: `listen-row ${cls}`.trim(), title },
      watchTile(w),
      h("span", { class: "listen-text" },
        h("span", { class: "listen-name", text: name }),
        h("span", { class: "listen-detail" }, ...detail)),
      h("span", { class: "listen-meta" }, ...meta));
  }

  /** Under an open row: Pause, Edit, Go to the chat, Stop. */
  function rowActions(w: ListenWatch): HTMLElement {
    // Pause, play, the bubble and × are filled; the pencil is a stroke.
    const act = (label: string, icon: SVGSVGElement, run: () => void, kind = "") =>
      h("button", { class: kind ? `listen-act-btn ${kind}` : "listen-act-btn", onclick: (e: Event) => {
        e.stopPropagation();
        run();
      } }, icon, h("span", { text: label }));
    return h("div", { class: "listen-row-acts" },
      w.paused
        ? act(t(LISTENING_STRINGS.resume), svg(ICONS.play, 9), () => void Bridge.listenPause(w.id, false))
        : act(t(LISTENING_STRINGS.pause), svg(ICONS.pause, 9), () => void Bridge.listenPause(w.id, true)),
      act(t(LISTENING_STRINGS.edit), svg(ICONS.pencil, 10, { stroke: 1.8 }), () => showForm(w)),
      w.source === "webhook" ? copyAddress(w) : null,
      w.chatId === currentChat() || !chatKept(w.chatId) ? null : act(t(LISTENING_STRINGS.goToChat), svg(ICONS.bubble, 10), () => opts.goToChat(w.chatId)),
      act(t(LISTENING_STRINGS.stop), svg(ICONS.xmark, 9), () => {
        openRow = null;
        void Bridge.listenStop(w.id);
      }, "stop"));
  }

  /** A webhook's address, copied; the button says so for a moment. */
  function copyAddress(w: ListenWatch): HTMLElement {
    // Only its icon (its name in the tooltip), so the row's buttons stay on one line.
    const label = h("span", { text: "" });
    label.hidden = true;
    const btn = h("button", { class: "listen-act-btn", title: t(LISTENING_STRINGS.copyAddress), "aria-label": t(LISTENING_STRINGS.copyAddress), onclick: async (e: Event) => {
      e.stopPropagation();
      const url = await Bridge.listenWebhookUrl(w.id);
      if (!url) return;
      await writeClipboard(url);
      label.textContent = t(LISTENING_STRINGS.copied);
      label.hidden = false;
      window.setTimeout(() => {
        label.textContent = "";
        label.hidden = true;
      }, 1500);
    } }, svg(ICONS.copy, 10), label);
    return btn;
  }

  /** "Then: merge it · This chat": what Lumo does then, in which chat. */
  function thenAndChat(task: string, chatId: string): Node[] {
    const then = task
      ? [document.createTextNode(`${t(LISTENING_STRINGS.then)} `), h("span", { class: "listen-task", text: task })]
      : [document.createTextNode(t(LISTENING_STRINGS.onlyTell))];
    const chat = chatId === currentChat() ? t(LISTENING_STRINGS.thisChat) : t(LISTENING_STRINGS.otherChat);
    return [...then, document.createTextNode(` · ${chat}`)];
  }

  /**
   * What went wrong with a watch, said on it rather than ending it: GitHub
   * refuses the token (it keeps listening, Update opens Settings), or it was
   * paused for happening too often (Resume).
   */
  function warningLine(w: ListenWatch): HTMLElement | null {
    const fix = (label: string, run: () => void) => h("button", { class: "listen-head-btn listen-warn-btn", type: "button", onclick: (e: Event) => {
      e.stopPropagation();
      run();
    } }, h("span", { text: label }));
    if (w.warning === "token") {
      return h("span", { class: "listen-warn token" },
        h("span", { class: "listen-warn-text" }, h("span", { class: "listen-warn-dot" }), t(LISTENING_STRINGS.tokenWarn)),
        fix(t(LISTENING_STRINGS.tokenFix), () => opts.openPills()));
    }
    if (w.warning === "too_often" && w.paused) {
      return h("span", { class: "listen-warn too-often" },
        h("span", { class: "listen-warn-text" }, h("span", { class: "listen-warn-dot" }), t(LISTENING_STRINGS.tooOften)),
        fix(t(LISTENING_STRINGS.resume), () => void Bridge.listenPause(w.id, false)));
    }
    return null;
  }

  function watchRow(w: ListenWatch): HTMLElement {
    const event = untilText(w);
    const every = w.mode === "every";
    const status = w.paused
      ? t(LISTENING_STRINGS.paused)
      : every && (w.fired ?? 0) > 0 ? t(LISTENING_STRINGS.fired, { count: w.fired ?? 0 }) : listenedFor(w.startedAt);
    const open = openRow === w.id;
    const label = watchLabel(w);
    const el = row(w, `${w.paused ? "paused" : ""}${open ? " open" : ""}`, onGitHub(w) ? label : w.target ?? label, `${label} · ${event}`,
      thenAndChat(w.task, w.chatId),
      [pill(t(every ? LISTENING_STRINGS.every : LISTENING_STRINGS.once), every ? "every" : ""), h("span", { class: "listen-status", text: status })]);
    const warn = warningLine(w);
    if (warn) el.querySelector(".listen-text")?.append(warn);
    onPress(el, () => {
      openRow = open ? null : w.id;
      draw();
    });
    // The row and its buttons stay one block.
    return open ? h("div", { class: "listen-row-wrap open" }, el, rowActions(w)) : el;
  }

  /**
   * The new look's card (concepts/redesign, Listening B): the source's tile,
   * what it listens to, what happens then and how it stands. A click opens it
   * across the row, as the usual row with its buttons.
   */
  function watchCard(w: ListenWatch): HTMLElement {
    if (openRow === w.id) return h("div", { class: "listen-card-open" }, watchRow(w));
    const every = w.mode === "every";
    const status = w.paused
      ? t(LISTENING_STRINGS.paused)
      : every && (w.fired ?? 0) > 0 ? t(LISTENING_STRINGS.fired, { count: w.fired ?? 0 }) : listenedFor(w.startedAt);
    const label = watchLabel(w);
    const event = untilText(w);
    const then = w.task || t(LISTENING_STRINGS.onlyTell);
    const el = h("div", { class: `listen-card${w.paused ? " paused" : ""}`, title: `${label} · ${event}\n${then}` },
      h("span", { class: "listen-card-top" }, watchTile(w), every ? pill(t(LISTENING_STRINGS.every), "every") : null),
      h("span", { class: "listen-card-name", text: label }),
      h("span", { class: "listen-card-line", text: event }),
      h("span", { class: "listen-card-line dim", text: `${then} · ${status}` }),
      warningLine(w));
    onPress(el, () => {
      openRow = w.id;
      draw();
    });
    return el;
  }

  /** The last card: "+ Listen for something", the sources' menu. */
  function addCard(): HTMLElement {
    const el = h("div", { class: "listen-card add" },
      svg(ICONS.plus, 12), h("span", { text: t(LISTENING_STRINGS.add) }));
    onPress(el, () => showCatalog());
    return el;
  }

  function pastRow(p: ListenPast): HTMLElement {
    const w = p.watch;
    const el = row(w, "past", p.summary, p.summary, thenAndChat(w.task, w.chatId),
      [pill(t(p.met ? LISTENING_STRINGS.met : LISTENING_STRINGS.notMet), p.met ? "met" : "not-met"),
        h("span", { class: "listen-status", text: Date.now() - p.at < 60_000 ? t("just now") : t("{time} ago", { time: timeAgo(p.at) }) })]);
    if (w.chatId !== currentChat() && chatKept(w.chatId)) onPress(el, () => opts.goToChat(w.chatId));
    return el;
  }

  function draw() {
    const watches = State.listening;
    const on = activeWatches(watches).length;
    // The same number as the waves' badge: what listens now, the paused ones left out.
    count.textContent = on > 0 ? String(on) : "";
    activeTab.classList.toggle("on", tab === "active");
    historyTab.classList.toggle("on", tab === "history");
    pauseAllBtn.textContent = t(on > 0 ? LISTENING_STRINGS.pauseAll : LISTENING_STRINGS.resumeAll);
    const adding = view !== "list";
    pauseAllBtn.hidden = tab !== "active" || adding || watches.length === 0;
    clearBtn.hidden = tab !== "history" || past.length === 0;
    foot.hidden = adding || (tab === "history" && past.length === 0) || (tab === "active" && watches.length === 0);
    form.hidden = view !== "form";
    catalog.hidden = view !== "catalog";
    activeList.hidden = tab !== "active" || adding;
    historyList.hidden = tab !== "history";

    if (tab === "active" && !adding) {
      clear(activeList);
      if (openRow != null && !watches.some((w) => w.id === openRow)) openRow = null;
      for (const w of watches) activeList.append(watchCard(w));
      if (watches.length === 0) activeList.append(h("div", { class: "listen-cards-empty" }, empty(t(LISTENING_STRINGS.emptyTitle), t(LISTENING_STRINGS.emptyHint))));
      activeList.append(addCard());
    }
    if (tab === "history") {
      clear(historyList);
      // Newest first.
      for (const p of [...past].reverse()) historyList.append(pastRow(p));
      if (past.length === 0) historyList.append(empty(t(LISTENING_STRINGS.noHistory), t(LISTENING_STRINGS.noHistoryHint)));
    }
  }

  const foot = h("div", { class: "listen-foot" }, pauseAllBtn, clearBtn);
  // The panel covers the whole chat, its waves too: × closes it.
  const closeBtn = h("button", { class: "listen-close", title: tl(LISTENING_STRINGS.close), "aria-label": tl(LISTENING_STRINGS.close) },
    svg(ICONS.xmark, 10));
  closeBtn.addEventListener("click", () => opts.close());
  const el = h("div", { class: "picker listen-panel" },
    h("div", { class: "listen-head" },
      h("span", { class: "listen-title", text: tl(LISTENING_STRINGS.title) }), count,
      h("span", { class: "listen-seg" }, activeTab, historyTab),
      closeBtn),
    activeList, historyList, catalog, form, foot);

  return {
    el,
    draw,
    opened() {
      void loadHistory();
      draw();
    },
  };
}

/** The waves' title: what they open, and how many listen. */
export function listeningButtonTitle(watches: ListenWatch[]): string {
  const on = activeWatches(watches).length;
  return on > 0 ? t(LISTENING_STRINGS.button, { count: on }) : t(LISTENING_STRINGS.title);
}
