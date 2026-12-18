// Settings → Security, under "Let Claude use the computer": the model the
// chat's Claude Code hands its work on the screen to, which plans it and
// checks the result, and the one that does its steps (claude_code.rs
// computer_agents). Each picked from a menu like the projects' one: a search,
// the models, the effort under them. None picked: the chat's own model.

import { Bridge, type ModelInfo } from "../core/bridge";
import { EFFORTS, providerDef } from "../core/providers";
import type { OrchestraPick } from "../core/state";
import { t } from "../i18n/i18n";
import { STRINGS as CHAT_S, effortLabel } from "../views/chat-strings";
import { clear, h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { ORCHESTRA_STRINGS as ORC_S } from "../views/orchestra-strings";
import { setting } from "./parts";
import { save, settings } from "./store";

/** The only provider whose agents the chat can start for now. */
const CLAUDE_CODE = "claude-code";
const ccName = () => t(providerDef(CLAUDE_CODE).name);

/** The models Lumo knows, until Claude Code lists the user's own. */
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
  get claudeCodeOnly() { return t("Used when the chat's provider is Claude Code."); },
};

type Role = "computerPlanner" | "computerExecutor";

const NONE: OrchestraPick = { provider: "", model: "", effort: "" };

/** Claude Code's models, asked once while the page is open. */
let listed: Promise<ModelInfo[]> | null = null;
function models(): Promise<ModelInfo[]> {
  listed ??= Bridge.chatModels(CLAUDE_CODE).then((m) => (m.length ? m : KNOWN), () => KNOWN);
  return listed;
}

/** The name `pick` shows: its model's label, or what does it instead. */
export function pickName(role: Role, pick: OrchestraPick, known: ModelInfo[] = KNOWN): string {
  if (!pick.model) return role === "computerPlanner" ? COMPUTER_MODELS.chatsModel : COMPUTER_MODELS.samePlanner;
  return known.find((m) => m.id === pick.model)?.label ?? pick.model;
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
  let known = KNOWN;
  const draw = () => {
    clear(btn);
    const pick = settings[role] ?? NONE;
    const accent = pick.model ? providerDef(CLAUDE_CODE).accent : "#80868e";
    btn.title = pick.model;
    btn.append(
      h("span", { class: "cm-main" },
        h("i", { class: "cm-dot", style: `background:${accent}` }),
        h("b", { text: pickName(role, pick, known) }),
        pick.model ? h("i", { class: "cm-sub", text: pick.effort ? `${ccName()} · ${effortLabel(pick.effort)}` : ccName() }) : null),
      svg(ICONS.chevronDown, 10, { stroke: 2 }));
  };
  draw();
  void models().then((m) => { known = m; draw(); });
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    const mine = openMenu?.el.dataset.role === role;
    openMenu?.close();
    if (!mine) open(btn, role, () => { draw(); });
  });
  const row = setting(label, hint, btn);
  row.classList.add("setting-under", "cm-row");
  row.title = COMPUTER_MODELS.claudeCodeOnly;
  return row;
}

/** The menu of `role` under `btn`; `changed` after each pick. */
function open(btn: HTMLElement, role: Role, changed: () => void) {
  const menu = h("div", { class: "cm-pop", "data-role": role });
  const list = h("div", { class: "cm-list" });
  const effort = h("div", { class: "cm-effort" });
  let q = "";
  let known: ModelInfo[] | null = null;
  const get = (): OrchestraPick => settings[role] ?? NONE;
  const set = (pick: OrchestraPick) => {
    settings[role] = pick;
    void save();
    changed();
    drawList();
    drawEffort();
  };
  const option = (name: string, accent: string, on: boolean, pick: () => void, title = "") => {
    const b = h("button", { class: on ? "cm-opt on" : "cm-opt", type: "button", title },
      h("i", { class: "cm-dot", style: `background:${accent}` }),
      h("span", { class: "cm-opt-name", text: name }),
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
    if (known == null) {
      list.append(h("div", { class: "cm-grp", text: ccName() }), h("div", { class: "cm-note", text: t(CHAT_S.loading) }));
    } else {
      const rows = known
        .filter((m) => m.id !== "default" && (!words || `${m.label} ${m.id}`.toLowerCase().includes(words)))
        .map((m) => option(m.label, providerDef(CLAUDE_CODE).accent, now.model === m.id,
          () => set({ provider: CLAUDE_CODE, model: m.id, effort: now.model === m.id ? now.effort : "" }), m.id));
      if (rows.length) list.append(h("div", { class: "cm-grp", text: ccName() }), ...rows);
    }
    list.scrollTop = top;
  };
  const drawEffort = () => {
    clear(effort);
    const now = get();
    effort.hidden = !now.model;
    if (!now.model) return;
    const seg = h("div", { class: "cm-seg" });
    for (const e of EFFORTS) {
      const b = h("button", { class: now.effort === e ? "on" : "", type: "button", "data-effort": e, text: effortLabel(e) });
      b.addEventListener("click", () => set({ ...get(), effort: e }));
      seg.append(b);
    }
    effort.append(h("div", { class: "cm-effort-l" }, h("span", { text: t(CHAT_S.effort) }), h("b", { text: effortLabel(now.effort) })), seg);
  };
  const input = h("input", { class: "cm-search-input", type: "text", placeholder: t(ORC_S.searchModels), spellcheck: "false" }) as HTMLInputElement;
  input.addEventListener("input", () => { q = input.value; drawList(); });
  menu.append(h("div", { class: "cm-search" }, input), list, effort);
  drawList();
  drawEffort();
  let shown = true;
  void models().then((m) => { known = m; if (shown) drawList(); });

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
  const outside = (e: Event) => { if (!menu.contains(e.target as Node) && e.target !== btn) close(); };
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
const LIST_MAX = 236;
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
