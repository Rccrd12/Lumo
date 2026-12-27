// Settings → Security, under "Let the AI use the computer": the model the
// chat hands its work on the screen to, which plans it and checks the
// result, and the one that does its steps. Claude Code's are its own agents
// (claude_code.rs computer_agents); an API model or a local one Lumo runs
// itself (computer_handoff.rs). Each picked from a menu like the projects'
// one: a search, the providers set up and their models, the effort under
// them. None picked: the chat's own model.

import { Bridge, type ModelInfo } from "../core/bridge";
import { modelLists } from "../core/model-lists";
import { apiCaps, effortsFor, isCliProvider, providerDef, visibleProviders, type ProviderDef } from "../core/providers";
import { shortModel } from "../core/orchestra-picks";
import type { OrchestraPick } from "../core/state";
import { t } from "../i18n/i18n";
import { STRINGS as CHAT_S, effortLabel } from "../views/chat-strings";
import { clear, h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { ORCHESTRA_STRINGS as ORC_S } from "../views/orchestra-strings";
import { setting } from "./parts";
import { save, settings } from "./store";

/** Claude Code: its own agents do the work. */
const CLAUDE_CODE = "claude-code";

/** The models Lumo knows of Claude Code, until it lists the user's own. */
const KNOWN: ModelInfo[] = [
  { id: "claude-fable-5-2", label: "Fable 5.2" },
  { id: "claude-opus-5-5", label: "Opus 5.5" },
  { id: "claude-sonnet-5-5", label: "Sonnet 5.5" },
  { id: "claude-haiku-5-5", label: "Haiku 5.5" },
];

export const COMPUTER_MODELS = {
  get plans() { return t("Plans"); },
  get plansHint() { return t("Writes the plan and checks the result."); },
  get carriesOut() { return t("Carries out"); },
  get carriesOutHint() { return t("Clicks and types through the whole plan, without stopping."); },
  get chatsModel() { return t("The chat's model"); },
  get samePlanner() { return t("The one that plans"); },
  get which() { return t("Every provider but Antigravity CLI, with a model that sees images."); },
  get fast() { return t("Fast"); },
  get fastHint() { return t("Answers quickly, a good pick to carry out a plan."); },
};

/** The small, quick models of each provider, by their names: Haiku, Flash and Flash-Lite, mini, nano, lite, luna. */
const FAST = /\b(haiku|flash|flash-lite|mini|nano|lite|luna)\b/i;

/** Whether the model `id` (`label`, as listed) is one of the quick ones, marked in Carries out's menu. */
export function isFast(id: string, label = ""): boolean {
  return FAST.test(`${id} ${label}`);
}

type Role = "computerPlanner" | "computerExecutor";

const NONE: OrchestraPick = { provider: "", model: "", effort: "" };

/**
 * Who can take a part: Claude Code, with its own agents, and every provider
 * Lumo runs in a chat of its own, but Antigravity CLI, which Google's terms
 * keep from running unasked (computer_handoff.rs by_lumo).
 */
export function takesPart(id: string): boolean {
  return id !== "antigravity-cli" && providerDef(id).id === id;
}

/**
 * The providers set up on this computer, asked each time a menu opens: this
 * page is only hidden when Settings closes, and a key may have been added since.
 */
function providers(): Promise<ProviderDef[]> {
  return Bridge.chatProviders().then(
    (ids) => visibleProviders(settings, Array.isArray(ids) ? new Set(ids) : null).filter((p) => takesPart(p.id)),
    () => visibleProviders(settings, null).filter((p) => takesPart(p.id)),
  );
}

const listed = modelLists(async (provider) => {
  const m = await Bridge.chatModels(provider);
  return Array.isArray(m) ? m : [];
});
/** `provider`'s models; Claude Code's known ones while it lists none. */
async function models(provider: string): Promise<ModelInfo[]> {
  const m = await listed(provider).catch(() => []);
  return (m.length || provider !== CLAUDE_CODE ? m : KNOWN).filter((x) => x.id !== "default");
}

/** The name `pick` shows: its model's label, or what does it instead. */
export function pickName(role: Role, pick: OrchestraPick, known: ModelInfo[] = KNOWN): string {
  if (!pick.model) return role === "computerPlanner" ? COMPUTER_MODELS.chatsModel : COMPUTER_MODELS.samePlanner;
  const label = known.find((m) => m.id === pick.model)?.label;
  if (label) return label;
  return pick.provider === CLAUDE_CODE || !pick.provider ? pick.model : shortModel(pick.provider, pick.model);
}

/** The efforts `pick`'s model takes, "" for its own first: a CLI's, an API model's list, a local server's word. */
const levelsKnown = new Map<string, string[]>();
async function levelsOf(pick: OrchestraPick): Promise<string[]> {
  if (!pick.model) return [];
  const provider = pick.provider || CLAUDE_CODE;
  const key = `${provider}|${pick.model}`;
  const known = levelsKnown.get(key);
  if (known) return known;
  let levels: string[] = [];
  try {
    if (isCliProvider(provider)) levels = [...effortsFor(provider)];
    else if (providerDef(provider).urlField) levels = (await Bridge.localCaps(provider, pick.model))?.reasoning ?? [];
    else levels = apiCaps((await models(provider)).find((m) => m.id === pick.model))?.reasoning ?? [];
  } catch {
    levels = [];
  }
  if (levels.length && levels[0] !== "") levels = ["", ...levels];
  // None may only mean its provider didn't answer: asked again the next time.
  if (levels.length) levelsKnown.set(key, levels);
  return levels;
}

/** The open menu, with how to close it. */
let openMenu: { el: HTMLElement; close: () => void } | null = null;

/** The two rows, shown while computer use is on. */
export function computerModelRows(): HTMLElement[] {
  return [
    pickRow("computerPlanner", COMPUTER_MODELS.plans, COMPUTER_MODELS.plansHint),
    pickRow("computerExecutor", COMPUTER_MODELS.carriesOut, COMPUTER_MODELS.carriesOutHint),
  ];
}

function pickRow(role: Role, label: string, hint: string): HTMLElement {
  const btn = h("button", { class: "cm-field", type: "button", "data-role": role });
  let known: ModelInfo[] = KNOWN;
  const draw = () => {
    clear(btn);
    const pick = settings[role] ?? NONE;
    const p = providerDef(pick.provider || CLAUDE_CODE);
    const accent = pick.model ? p.accent : "#80868e";
    const name = t(p.name);
    btn.title = pick.model;
    btn.append(
      h("span", { class: "cm-main" },
        h("i", { class: "cm-dot", style: `background:${accent}` }),
        h("b", { text: pickName(role, pick, known) }),
        pick.model ? h("i", { class: "cm-sub", text: pick.effort ? `${name} · ${effortLabel(pick.effort)}` : name }) : null),
      svg(ICONS.chevronDown, 10, { stroke: 2 }));
  };
  draw();
  const pick = settings[role] ?? NONE;
  void models(pick.provider || CLAUDE_CODE).then((m) => { known = m; draw(); });
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    const mine = openMenu?.el.dataset.role === role;
    openMenu?.close();
    if (!mine) open(btn, role, (m) => { if (m) known = m; draw(); });
  });
  const row = setting(label, hint, btn);
  row.classList.add("setting-under", "cm-row");
  row.title = COMPUTER_MODELS.which;
  return row;
}

/** The menu of `role` under `btn`; `changed` after each pick, with the models of the provider picked. */
function open(btn: HTMLElement, role: Role, changed: (models?: ModelInfo[]) => void) {
  const menu = h("div", { class: "cm-pop", "data-role": role });
  const list = h("div", { class: "cm-list" });
  const effort = h("div", { class: "cm-effort" });
  let q = "";
  let shown = true;
  let from: ProviderDef[] | null = null;
  const got = new Map<string, ModelInfo[]>();
  const get = (): OrchestraPick => settings[role] ?? NONE;
  const set = (pick: OrchestraPick) => {
    settings[role] = pick;
    void save();
    changed(got.get(pick.provider));
    drawList();
    void drawEffort();
  };
  const option = (name: string, accent: string, on: boolean, pick: () => void, title = "", fast = false) => {
    const b = h("button", { class: on ? "cm-opt on" : "cm-opt", type: "button", title },
      h("i", { class: "cm-dot", style: `background:${accent}` }),
      h("span", { class: "cm-opt-name", text: name }),
      fast ? h("span", { class: "cm-fast", text: COMPUTER_MODELS.fast, title: COMPUTER_MODELS.fastHint }) : null,
      on ? svg(ICONS.check, 10, { stroke: 2.4 }) : null);
    b.addEventListener("click", pick);
    return b;
  };
  const drawList = () => {
    const top = list.scrollTop;
    clear(list);
    const words = q.trim().toLowerCase();
    const now = get();
    const none = pickName(role, NONE);
    if (!words || none.toLowerCase().includes(words)) {
      list.append(h("div", { class: "cm-grp", text: t("Default") }), option(none, "#80868e", !now.model, () => set(NONE)));
    }
    for (const p of from ?? [providerDef(CLAUDE_CODE)]) {
      const name = t(p.name);
      const ms = got.get(p.id);
      if (ms == null) {
        if (!words) list.append(h("div", { class: "cm-grp", text: name }), h("div", { class: "cm-note", text: t(CHAT_S.loading) }));
        continue;
      }
      const mine = (now.provider || CLAUDE_CODE) === p.id && !!now.model;
      const rows = ms
        .filter((m) => !words || `${m.label} ${m.id} ${name}`.toLowerCase().includes(words))
        .map((m) => option(m.label || shortModel(p.id, m.id), p.accent, mine && now.model === m.id,
          () => set({ provider: p.id, model: m.id, effort: mine && now.model === m.id ? now.effort : "" }), m.id,
          role === "computerExecutor" && isFast(m.id, m.label)));
      if (rows.length) list.append(h("div", { class: "cm-grp", text: name }), ...rows);
    }
    list.scrollTop = top;
  };
  let drawn = 0;
  const drawEffort = async () => {
    const ticket = ++drawn;
    const now = get();
    const levels = await levelsOf(now);
    if (ticket !== drawn || !shown) return;
    clear(effort);
    effort.hidden = levels.length === 0;
    if (effort.hidden) return;
    const seg = h("div", { class: "cm-seg" });
    for (const e of levels) {
      const b = h("button", { class: now.effort === e ? "on" : "", type: "button", "data-effort": e, text: effortLabel(e) });
      b.addEventListener("click", () => set({ ...get(), effort: e }));
      seg.append(b);
    }
    effort.append(h("div", { class: "cm-effort-l" }, h("span", { text: t(CHAT_S.effort) }), h("b", { text: effortLabel(now.effort) })), seg);
  };
  const input = h("input", { class: "cm-search-input", type: "text", placeholder: t(ORC_S.searchModels), spellcheck: "false" }) as HTMLInputElement;
  input.addEventListener("input", () => { q = input.value; drawList(); });
  menu.append(h("div", { class: "cm-search" }, input), list, effort);
  effort.hidden = true;
  drawList();
  void drawEffort();
  // The providers set up, then each one's models as it answers.
  void providers().then((ps) => {
    if (!shown) return;
    from = ps;
    drawList();
    for (const p of ps) {
      void models(p.id).then((m) => {
        got.set(p.id, m);
        if (shown) drawList();
      });
    }
  });

  // Under the field; above it when there is more room there. Its list as
  // tall as the room allows, so the effort under it is always in sight.
  btn.parentElement?.append(menu);
  btn.classList.add("open");
  const place = () => placeMenu(btn, menu, list);
  // The model picked in sight, at once and when the effort shows under it.
  const fit = () => { place(); showPicked(list); };
  fit();
  const observer = typeof ResizeObserver === "function" ? new ResizeObserver(fit) : null;
  observer?.observe(effort);
  // Placed again when the page scrolls, not when its own list does.
  const scrolled = (e: Event) => { if (!menu.contains(e.target as Node)) place(); };
  const outside = (e: Event) => { if (!menu.contains(e.target as Node) && !btn.contains(e.target as Node)) close(); };
  const esc = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
  const close = () => {
    shown = false;
    menu.remove();
    btn.classList.remove("open");
    observer?.disconnect();
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("keydown", esc, true);
    window.removeEventListener("resize", place);
    window.removeEventListener("scroll", scrolled, true);
    if (openMenu?.el === menu) openMenu = null;
  };
  document.addEventListener("pointerdown", outside, true);
  document.addEventListener("keydown", esc, true);
  window.addEventListener("resize", place);
  window.addEventListener("scroll", scrolled, true);
  openMenu = { el: menu, close };
  queueMicrotask(() => input.focus?.());
}

/** The tallest the list gets, and the least it keeps when room is short. */
const LIST_MAX = 300;
const LIST_MIN = 96;
/** Kept free between the menu and the window's edge or the bar on top. */
const EDGE = 8;

/** `menu` under `btn`, or over it when there is more room above; `list` cut
 * to the room left, so the whole menu, its effort included, is on screen. */
export function placeMenu(btn: HTMLElement, menu: HTMLElement, list: HTMLElement) {
  const r = btn.getBoundingClientRect();
  // The search and the sections stay on top of the page in the island.
  const bar = document.querySelector<HTMLElement>(".sidebar");
  const barRect = bar && getComputedStyle(bar).position === "sticky" ? bar.getBoundingClientRect() : null;
  const top = barRect && barRect.width > window.innerWidth / 2 ? barRect.bottom : 0;
  const below = window.innerHeight - r.bottom - 6 - EDGE;
  const above = r.top - top - 6 - EDGE;
  const rest = menu.offsetHeight - list.offsetHeight;
  const whole = rest + Math.min(LIST_MAX, list.scrollHeight);
  const up = whole > below && above > below;
  menu.classList.toggle("up", up);
  list.style.maxHeight = `${Math.max(LIST_MIN, Math.min(LIST_MAX, (up ? above : below) - rest))}px`;
}

/** `list` scrolled just enough for its picked model to be whole in sight. */
function showPicked(list: HTMLElement) {
  const on = list.querySelector<HTMLElement>(".cm-opt.on");
  if (!on) return;
  const l = list.getBoundingClientRect();
  const o = on.getBoundingClientRect();
  if (o.bottom > l.bottom) list.scrollTop += o.bottom - l.bottom + 4;
  else if (o.top < l.top) list.scrollTop -= l.top - o.top + 4;
}
