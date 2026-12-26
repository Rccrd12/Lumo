// The projects' own pages (concept progetti v2), drawn by views/orchestra.ts
// in the chat's place: the card that leads to them from the empty chat, the
// list of projects, and the form that makes one or changes it (New project,
// and the gear of a project open). The form: a name and its icon (a picker
// with a search, simple line icons, a colour and a reset), what to work on, a
// folder, the coordinator's and the threads' models (a menu with a search,
// the models grouped by provider, the effort under them), and whether the
// threads go on by themselves once the usage limits reset.

import { h, svg, clear } from "./dom";
import { ICONS } from "./icons";
import { Bridge, type ModelInfo } from "../core/bridge";
import { GOAL_MAX, Orchestra, type OrchestraMemoryNote, type OrchestraSummary, type ProjectFields } from "../core/orchestra-bridge";
import { ORCHESTRA_ACCENT, agyLed, orchestraProviders, shortModel, type OrchestraRole } from "../core/orchestra-picks";
import { apiCaps, effortsFor, isCliProvider, providerDef } from "../core/providers";
import { cliModelName } from "../core/model-names";
import { defaultOrchestrator, isOrchestratorRow, offersOrchestrator, orchestratorListed, orchestratorModel, orchestratorName, orchestratorRoles, parseOrchestrator, roleName, stepRole, withRoleLevel, type Orchestration } from "../core/orchestrator";
import { groupByEffort, groupOf, levelOf, variantFor, type ModelGroup } from "../core/effort-groups";
import { agyHeadless } from "../core/terms";
import { Sound } from "../core/sound";
import { State, type OrchestraPick } from "../core/state";
import { t, tn } from "../i18n/i18n";
import { sentAgo } from "./chat-messages";
import { STRINGS, effortLabel } from "./chat-strings";
import { readyProviders } from "./chat-models";
import { DEFAULT_ICON, GEAR_LINE, NONE_LINE, PROJECT_COLORS, REPO_LINE, SEARCH_LINE, findIcons, iconSvg, projectMark } from "./project-icons";
import { ORCHESTRA_STRINGS as S } from "./orchestra-strings";

export { GEAR_LINE };

// ── The empty chat's card ────────────────────────────────────────────────────

/** "3 projects · 1 waiting for you": what the empty chat's card says of them. */
export function projectsCount(list: readonly OrchestraSummary[]): string {
  if (list.length === 0) return "";
  const waiting = list.filter((p) => p.state === "waiting").length;
  const all = tn("{count} project", S.projectCount, list.length);
  return waiting > 0 ? `${all} · ${tn("{count} waiting for you", S.waitingCount, waiting)}` : all;
}

/** The card under the empty chat's three ways to start: a click opens the projects. */
export function projectsCard(list: readonly OrchestraSummary[] | null, open: () => void): HTMLElement {
  const count = list ? projectsCount(list) : "";
  const waiting = list?.some((p) => p.state === "waiting") ?? false;
  const mark = projectMark("box", ORCHESTRA_ACCENT, 30, 15);
  const el = h("button", { class: "pj-start" },
    mark,
    h("span", { class: "pj-start-text" },
      h("b", { text: t(S.projects) }),
      h("small", { text: t(S.projectsSub) })),
    count ? h("span", { class: waiting ? "pj-start-count asking" : "pj-start-count", text: count }) : null,
    svg(ICONS.chevronRight, 10, { stroke: 2.2 }));
  el.addEventListener("click", () => open());
  return el;
}

// ── The list ─────────────────────────────────────────────────────────────────

/** Where a project stands, as its pill says it, and its colour. */
export function stateOf(p: OrchestraSummary): { text: string; color: string } {
  switch (p.state) {
    case "waiting":
      return { text: t(S.waiting), color: "#f5c542" };
    case "working": {
      const plan = p.planTotal > 0 ? ` · ${t(S.planPill, { done: p.planDone, total: p.planTotal })}` : "";
      return { text: `${tn("{count} at work", S.atWork, p.working)}${plan}`, color: "#7cb4ff" };
    }
    case "paused":
      return { text: t(S.paused), color: "#fb923c" };
    case "done":
      return { text: t(S.done), color: "#4ade80" };
    case "stopped":
      return { text: t(S.stopped), color: "#9aa0a8" };
    default:
      return { text: t(S.ready), color: "#9aa0a8" };
  }
}

/** Who plays the two roles, short: "Opus 5.5 → gemma-4-26b". */
export function modelsLine(coordinator: OrchestraPick, thread: OrchestraPick): string {
  // As the menus name them (a CLI's models), not by their ids; agy's Orchestrator
  // with its two models in brackets, apart from the arrow between the roles.
  const name = (p: OrchestraPick) => {
    if (!p.model) return "";
    const o = parseOrchestrator(p.model);
    return o ? `Orchestrator (${roleName(o.planner)} → ${roleName(o.executor)})` : modelName(p.provider, p.model);
  };
  const c = name(coordinator);
  const x = name(thread);
  return c && x ? `${c} → ${x}` : c || x;
}

/**
 * The projects in the order the user dragged them to (`order`, by id); those
 * not in it, new since, first, the newest on top.
 */
export function orderProjects<T extends { id: string; updated: number }>(list: readonly T[], order: readonly string[]): T[] {
  const at = new Map(order.map((id, i) => [id, i]));
  const fresh = list.filter((p) => !at.has(p.id)).sort((a, b) => b.updated - a.updated);
  const placed = list.filter((p) => at.has(p.id)).sort((a, b) => at.get(a.id)! - at.get(b.id)!);
  return [...fresh, ...placed];
}

/** What the list of projects does with what the user picks. */
export interface ProjectListActions {
  open(id: string): void;
  create(): void;
  back(): void;
  /** The project's settings, in its place. */
  settings(id: string): void;
  /** Its new name: an error to show, or null. */
  rename(id: string, title: string): Promise<string | null>;
  remove(id: string): void;
  /** The projects in the order the user dragged them to. */
  reorder(ids: string[]): void;
}

/** Pixels the pointer moves, held down on a card, before the card follows it. */
const DRAG_FROM = 5;

/**
 * The projects under "Projects", the way back to the chat and New project, in
 * the order the user dragged them to (`orderProjects`). A card's … (or a right
 * click) opens its menu: Open, Rename, Project settings, Delete project; held
 * down and dragged, a card takes another place, the others making room.
 */
export function buildProjectList(list: readonly OrchestraSummary[] | null, on: ProjectListActions): HTMLElement {
  const fresh = h("button", { class: "pj-new" }, svg(ICONS.plus, 9), h("span", { text: t(S.newProject) }));
  fresh.addEventListener("click", () => on.create());
  // The way back to the chat, first in the row.
  const back = h("button", { class: "pj-back", title: t(S.backToChats), "aria-label": t(S.backToChats) },
    svg(ICONS.chevronLeft, 10, { stroke: 2.2 }), h("span", { text: t(S.chat) }));
  back.addEventListener("click", () => on.back());
  const page = h("div", { class: "pj-panel" }, h("div", { class: "pj-head" }, back, h("span", { class: "pj-title", text: t(S.projects) }), fresh));
  if (list == null) {
    page.append(h("div", { class: "pj-none", text: t(STRINGS.loading) }));
    return page;
  }
  if (list.length === 0) page.append(h("div", { class: "pj-none", text: t(S.noProjects) }));
  const cards: HTMLElement[] = [];
  let menu: { card: HTMLElement; el: HTMLElement; armed: ReturnType<typeof setTimeout> | null } | null = null;
  const closeMenu = () => {
    if (!menu) return;
    if (menu.armed) clearTimeout(menu.armed);
    menu.card.classList.remove("menu-open");
    menu.el.remove();
    menu = null;
  };
  // A click anywhere else closes the menu.
  page.addEventListener("pointerdown", (e) => {
    if (menu && !menu.el.contains(e.target as Node) && !(e.target as Element).closest?.(".pj-card-more")) closeMenu();
  });

  /** The card's name turned into a field: Enter or a click away keeps it, Escape leaves it. */
  const rename = (p: OrchestraSummary, card: HTMLElement) => {
    const name = card.querySelector<HTMLElement>(".pj-name");
    if (!name) return;
    const field = h("input", { class: "pj-rename", value: p.title, maxlength: 80, "aria-label": t(S.rename) }) as HTMLInputElement;
    let done = false;
    const finish = async (keep: boolean) => {
      if (done) return;
      done = true;
      const title = field.value.trim();
      if (keep && title && title !== p.title) {
        const err = await on.rename(p.id, title);
        if (!err) {
          p = { ...p, title };
          name.textContent = title;
        }
      }
      field.replaceWith(name);
      card.classList.remove("renaming");
    };
    field.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Enter") void finish(true);
      if (e.key === "Escape") void finish(false);
    });
    field.addEventListener("blur", () => void finish(true));
    for (const type of ["click", "pointerdown"]) field.addEventListener(type, (e) => e.stopPropagation());
    card.classList.add("renaming");
    name.replaceWith(field);
    field.focus();
    field.select();
  };

  const openMenu = (p: OrchestraSummary, card: HTMLElement) => {
    closeMenu();
    const el = h("div", { class: "pj-pop pj-card-menu", role: "menu" });
    el.addEventListener("click", (e) => e.stopPropagation());
    el.addEventListener("pointerdown", (e) => e.stopPropagation());
    const row = (icon: string, text: string, act: () => void, cls = "") => {
      const b = h("button", { class: `orc-actions-row${cls}`, role: "menuitem" }, svg(icon, 11, { stroke: 1.8 }), h("span", { text }));
      b.addEventListener("click", act);
      return b;
    };
    const del = row(ICONS.trash, t(S.deleteProject), () => {
      if (!menu) return;
      if (menu.armed) {
        closeMenu();
        // The card leaves its place, the others close up.
        card.style.height = `${card.offsetHeight}px`;
        void card.offsetHeight;
        card.classList.add("leaving");
        setTimeout(() => on.remove(p.id), 240);
        return;
      }
      del.classList.add("armed");
      del.querySelector("span")!.textContent = t(S.deleteSure);
      menu.armed = setTimeout(() => {
        if (!menu) return;
        menu.armed = null;
        del.classList.remove("armed");
        del.querySelector("span")!.textContent = t(S.deleteProject);
      }, 4000);
    }, " danger");
    el.append(
      row(ICONS.arrowUpRight, t(S.openProject), () => { closeMenu(); on.open(p.id); }),
      row(ICONS.pencil, t(S.rename), () => { closeMenu(); rename(p, card); }),
      row(GEAR_LINE, t(S.projectSettings), () => { closeMenu(); on.settings(p.id); }),
      h("div", { class: "orc-actions-sep" }),
      del,
    );
    card.classList.add("menu-open");
    card.append(el);
    // Under the card, or over it near the bottom of the list.
    const room = page.getBoundingClientRect().bottom - card.getBoundingClientRect().bottom;
    if (room < el.offsetHeight + 8) el.classList.add("up");
    menu = { card, el, armed: null };
    Sound.play("pop");
  };

  /** Held down and dragged: the card follows the pointer, the others make room, and it lands in its place. */
  const drag = (card: HTMLElement, down: PointerEvent) => {
    const startY = down.clientY;
    const startScroll = page.scrollTop;
    let moving = false;
    let from = cards.indexOf(card);
    let to = from;
    // Where each card is, from the top of the list's content, as the drag starts.
    let tops: number[] = [];
    let step = 0;
    const move = (e: PointerEvent) => {
      let dy = e.clientY - startY + (page.scrollTop - startScroll);
      if (!moving) {
        if (Math.abs(dy) < DRAG_FROM || cards.length < 2) return;
        moving = true;
        closeMenu();
        from = cards.indexOf(card);
        tops = cards.map((c) => c.offsetTop);
        step = card.offsetHeight + 8;
        card.setPointerCapture(down.pointerId);
        card.classList.add("dragging");
        page.classList.add("sorting");
      }
      // Near an edge of the list, it scrolls.
      const box = page.getBoundingClientRect();
      if (e.clientY < box.top + 28) page.scrollTop -= 8;
      else if (e.clientY > box.bottom - 28) page.scrollTop += 8;
      // Never past the first card or the last.
      const last = cards.length - 1;
      dy = Math.max(tops[0] - tops[from], Math.min(dy, tops[last] + cards[last].offsetHeight - card.offsetHeight - tops[from]));
      card.style.transform = `translateY(${dy}px) scale(1.015)`;
      // Its middle among the others' middles: its place.
      const mid = tops[from] + dy + card.offsetHeight / 2;
      to = cards.filter((c, i) => i !== from && mid > tops[i] + c.offsetHeight / 2).length;
      cards.forEach((c, i) => {
        if (c === card) return;
        const shift = from < to && i > from && i <= to ? -step : from > to && i >= to && i < from ? step : 0;
        c.style.transform = shift ? `translateY(${shift}px)` : "";
      });
    };
    const up = (e: PointerEvent) => {
      card.removeEventListener("pointermove", move);
      card.removeEventListener("pointerup", up);
      card.removeEventListener("pointercancel", up);
      if (!moving) return;
      // The click that ends a drag opens nothing. It comes at once, or not at
      // all (a drag cut short has none): the next one is a real one.
      if (e.type !== "pointercancel") {
        const swallow = (c: Event) => c.stopImmediatePropagation();
        card.addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => card.removeEventListener("click", swallow, { capture: true }), 0);
      }
      // It lands where it goes: the room the others made for it.
      const land = to === from ? 0 : to > from ? tops[to] + cards[to].offsetHeight - card.offsetHeight - tops[from] : tops[to] - tops[from];
      card.classList.add("landing");
      card.style.transform = `translateY(${land}px)`;
      const settle = () => {
        page.classList.remove("sorting");
        for (const c of cards) {
          c.classList.add("still");
          c.style.transform = "";
        }
        card.classList.remove("dragging", "landing");
        if (to !== from) {
          cards.splice(from, 1);
          cards.splice(to, 0, card);
          const after = cards[to + 1] ?? null;
          page.insertBefore(card, after);
          on.reorder(cards.map((c) => c.dataset.project ?? ""));
          Sound.play("blip");
        }
        void page.offsetHeight;
        for (const c of cards) c.classList.remove("still");
      };
      setTimeout(settle, 200);
    };
    card.addEventListener("pointermove", move);
    card.addEventListener("pointerup", up);
    card.addEventListener("pointercancel", up);
  };

  for (const p of orderProjects(list, State.settings.orchestraOrder ?? [])) {
    const state = stateOf(p);
    const more = h("button", { class: "pj-card-more", title: t(S.projectActions), "aria-label": t(S.projectActions), "aria-haspopup": "menu" },
      svg(ICONS.ellipsis, 13, { stroke: 1.8 }));
    const card = h("div", { class: "pj-card", role: "button", tabindex: 0, "data-project": p.id },
      projectMark(p.icon, p.color),
      h("span", { class: "pj-main" },
        h("span", { class: "pj-name", text: p.title || t(S.untitled) }),
        p.goal ? h("span", { class: "pj-goal", text: p.goal.split("\n")[0] }) : null,
        h("span", { class: "pj-meta" },
          h("span", { class: "pj-state", style: `color:${state.color};background:${state.color}1f` }, h("i", { class: "pj-dot", style: `background:${state.color}` }), h("span", { text: state.text })),
          h("span", { class: "pj-models", text: modelsLine(p.coordinator, p.thread) }))),
      h("span", { class: "pj-side" }, h("span", { class: "pj-when", text: sentAgo(p.updated) }), more));
    more.addEventListener("click", (e) => {
      e.stopPropagation();
      if (menu?.card === card) closeMenu();
      else openMenu(p, card);
    });
    more.addEventListener("pointerdown", (e) => e.stopPropagation());
    card.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openMenu(p, card);
    });
    card.addEventListener("click", () => {
      if (card.classList.contains("renaming")) return;
      on.open(p.id);
    });
    card.addEventListener("keydown", (e) => {
      if (e.target === card && (e.key === "Enter" || e.key === " ")) {
        e.preventDefault();
        on.open(p.id);
      }
    });
    card.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || card.classList.contains("renaming")) return;
      drag(card, e);
    });
    cards.push(card);
    page.append(card);
  }
  return page;
}

// ── The form ─────────────────────────────────────────────────────────────────

export interface ProjectForm {
  el: HTMLElement;
  /** What the form says now. */
  fields(): ProjectFields;
  /** Closes what is open over it (a menu): true when something was. */
  dismiss(): boolean;
}

/** A repository of the user's, for a project's environment. */
interface RepoName {
  name: string;
  private: boolean;
  description: string;
}

/** The user's GitHub repositories, asked once while the island is open (a failure is asked again). */
let reposListed: Promise<RepoName[]> | null = null;

function reposOf(): Promise<RepoName[]> {
  if (!reposListed) {
    const got = Orchestra.repoNames().then((list) => (Array.isArray(list) ? list : []));
    got.catch(() => {
      reposListed = null;
    });
    reposListed = got;
  }
  return reposListed;
}

const AGY = "antigravity-cli";

/** agy's models grouped by effort (core/effort-groups.ts), its Orchestrator row left out. */
function agyGroups(models: readonly ModelInfo[]): ModelGroup[] {
  return groupByEffort(models.map((m) => m.id).filter((id) => !parseOrchestrator(id)));
}

/** The models each provider lists, asked once while the island is open. */
const listed = new Map<string, Promise<ModelInfo[]>>();
/** The efforts each model takes, by "provider|model". */
const levelsKnown = new Map<string, string[]>();

function modelsOf(provider: string): Promise<ModelInfo[]> {
  let got = listed.get(provider);
  if (!got) {
    const p = providerDef(provider);
    got = (async () => {
      // Nothing is asked of a provider that has no key yet.
      if (p.key && !(await Bridge.secretPresent(p.key))) return [];
      const models = await Bridge.chatModels(provider);
      if (!Array.isArray(models)) return [];
      // Antigravity CLI over ACP leads its project with its Orchestrator alone: its
      // threads are the plans the planner hands its executor, which no other model has.
      if (provider === "antigravity-cli" && !agyHeadless()) return agyProjectModels(models, State.settings.chatModels?.[provider] ?? "");
      // Headless, its Orchestrator is one row among its models, a model as any other.
      if (provider === "antigravity-cli") return withOrchestrator(models, State.settings.chatModels?.[provider] ?? "");
      return models.filter((m) => !isOrchestratorRow(m.id));
    })();
    // A failure is asked again the next time.
    got.catch(() => listed.delete(provider));
    listed.set(provider, got);
  }
  return got;
}

/**
 * agy's Orchestrator rows (one per planner) as one row, where the first is, as
 * the chat's picker shows it: the chat's planner and executor when it uses
 * Orchestrator, else agy's first of each (core/orchestrator.ts). None when agy
 * lists no Orchestrator.
 */
export function withOrchestrator(models: readonly ModelInfo[], chatModel: string): ModelInfo[] {
  const ids = models.map((m) => m.id);
  const groups = groupByEffort(ids);
  const at = models.findIndex((m) => isOrchestratorRow(m.id));
  const rest = models.filter((m) => !isOrchestratorRow(m.id));
  if (at < 0 || !offersOrchestrator(ids, groups)) return rest;
  const pick = (orchestratorListed(ids, groups, chatModel) ? parseOrchestrator(chatModel) : null) ?? defaultOrchestrator(groups);
  if (pick) rest.splice(Math.min(at, rest.length), 0, { id: orchestratorModel(pick), label: orchestratorName(pick) });
  return rest;
}

/** What a project led by Antigravity CLI may be led by: its Orchestrator alone (withOrchestrator). */
export function agyProjectModels(models: readonly ModelInfo[], chatModel: string): ModelInfo[] {
  return withOrchestrator(models, chatModel).filter((m) => parseOrchestrator(m.id));
}

/** A long path by its end, where its name is: "…\\Documenti\\Contratti". */
export function shortPath(path: string, max = 28): string {
  if (path.length <= max) return path;
  const sep = path.includes("\\") ? "\\" : "/";
  const parts = path.split(sep).filter(Boolean);
  let out = parts.pop() ?? path;
  while (parts.length > 0 && out.length + parts[parts.length - 1].length + 1 <= max - 2) out = `${parts.pop()}${sep}${out}`;
  return `…${sep}${out}`;
}

/** A model's name as the menus say it (and a project's model button). */
export function modelName(provider: string, model: string, label?: string): string {
  if (!model) return t(STRINGS.noModel);
  if (label) return label;
  const o = parseOrchestrator(model);
  if (o) return orchestratorName(o);
  return isCliProvider(provider) ? cliModelName(provider, model) : shortModel(provider, model);
}

/** The efforts `pick`'s model takes: a CLI's own, an API model's list, a local model's server's word. */
async function levelsOf(pick: OrchestraPick): Promise<string[]> {
  if (!pick.model) return [];
  const key = `${pick.provider}|${pick.model}`;
  const known = levelsKnown.get(key);
  if (known) return known;
  const p = providerDef(pick.provider);
  let levels: string[] = [];
  try {
    if (isCliProvider(p.id)) levels = effortsFor(p.id).filter(Boolean);
    else if (p.urlField) levels = (await Bridge.localCaps(p.id, pick.model))?.reasoning ?? [];
    else levels = apiCaps((await modelsOf(p.id)).find((m) => m.id === pick.model))?.reasoning ?? [];
  } catch {
    levels = [];
  }
  levelsKnown.set(key, levels);
  return levels;
}

/** The least a menu's list shows beside its field (a provider and four of its models), else the menu goes over the field. */
const MIN_LIST = 150;

/**
 * The form of a new project (`mode` "new") or of one open ("edit": its
 * settings, with Delete). `save` answers what went wrong, or null.
 */
export function buildProjectForm(opts: {
  mode: "new" | "edit";
  fields: ProjectFields;
  save(fields: ProjectFields): Promise<string | null>;
  cancel(): void;
  remove?(): void;
  /** A project open: what its members keep for later, and how the user forgets a note (its memory after). */
  memory?: readonly OrchestraMemoryNote[];
  forget?(subject: string): Promise<readonly OrchestraMemoryNote[] | null>;
}): ProjectForm {
  const f: ProjectFields = structuredClone(opts.fields);
  f.repos = f.repos ?? [];
  const editing = opts.mode === "edit";
  /** The menu open over the form, and the field it belongs to. */
  let pop: HTMLElement | null = null;
  let popFor: HTMLElement | null = null;
  /** The side of its field the menu opened on: it stays there while open. */
  let popSide: "below" | "above" | null = null;
  /** Where it went once over its field, short of room: it stays there while open, so its rows don't move under the mouse. */
  let popOver: number | null = null;
  let saving = false;
  let deleteArmed: ReturnType<typeof setTimeout> | null = null;

  const page = h("div", { class: "pj-page" });
  const form = h("div", { class: "pj-form" });
  page.append(form);
  form.addEventListener("scroll", () => closePop());

  // ── Name and icon
  const markBtn = h("button", { class: "pj-mark-btn", title: t(S.nameAndIcon), "aria-label": t(S.nameAndIcon) });
  const drawMark = () => {
    clear(markBtn);
    markBtn.append(projectMark(f.icon || DEFAULT_ICON, f.color, 24, 13));
  };
  drawMark();
  const name = h("input", { class: "pj-name-input", type: "text", maxlength: "60", placeholder: t(S.namePlaceholder), spellcheck: "false" }) as HTMLInputElement;
  name.value = f.title;
  const nameField = h("span", { class: "pj-field pj-namefield" }, markBtn, name);
  markBtn.addEventListener("click", () => togglePop(nameField, iconPicker));

  // ── What to work on
  const goal = h("textarea", { class: "pj-area", rows: "3", maxlength: String(GOAL_MAX), placeholder: t(S.goalPlaceholder) }) as HTMLTextAreaElement;
  goal.value = f.goal;
  const count = h("div", { class: "pj-count" });
  const drawCount = () => {
    count.textContent = `${goal.value.length} / ${GOAL_MAX}`;
  };
  drawCount();

  // ── The folder
  const folderText = h("span", { class: "pj-folder-text" });
  const folderClear = h("button", { class: "pj-folder-x", title: t(S.clearFolder), "aria-label": t(S.clearFolder) }, svg(ICONS.xmark, 8));
  const folderBtn = h("button", { class: "pj-field sel pj-folder" },
    h("span", { class: "pj-sel-main" }, iconSvg("folder", 13), folderText),
    svg(ICONS.chevronDown, 10, { stroke: 2 }));
  const drawFolder = () => {
    folderText.textContent = f.folder ? shortPath(f.folder) : t(S.pickFolder);
    folderText.classList.toggle("empty", !f.folder);
    folderBtn.title = f.folder;
    folderClear.hidden = !f.folder;
  };
  drawFolder();
  folderBtn.addEventListener("click", () => {
    closePop();
    void Bridge.pickFolder().then((path) => {
      if (!path) return;
      f.folder = path;
      drawFolder();
    });
  });
  folderClear.addEventListener("click", () => {
    f.folder = "";
    drawFolder();
  });

  // ── Its environment: the user's GitHub repositories, cloned for it (orchestra.rs ensure_repos)
  const env = h("div", { class: "pj-env" });
  const addRepo = h("button", { class: "pj-repo-add" }, svg(ICONS.plus, 10, { stroke: 2.2 }), h("span", { text: t(S.addRepo) }));
  /** GitHub's token saved in Lumo: null until known. */
  let github: boolean | null = null;
  const drawEnv = () => {
    clear(env);
    for (const r of f.repos) {
      const x = h("button", { class: "pj-repo-x", title: t(S.removeRepo), "aria-label": `${t(S.removeRepo)} ${r}` }, svg(ICONS.xmark, 7));
      x.addEventListener("click", () => {
        f.repos = f.repos.filter((y) => y !== r);
        drawEnv();
      });
      env.append(h("span", { class: "pj-repo", title: r }, svg(REPO_LINE, 12, { stroke: 1.8 }), h("span", { class: "pj-repo-name", text: r }), x));
    }
    if (github === false) env.append(h("div", { class: "pj-env-note", text: t(S.connectGithub) }));
    else if (f.repos.length < 8) env.append(addRepo);
  };
  drawEnv();
  void Bridge.secretPresent("github-token").then(
    (yes) => {
      github = !!yes;
      drawEnv();
    },
    () => {
      github = false;
      drawEnv();
    },
  );
  addRepo.addEventListener("click", () => togglePop(env, repoPicker));

  // ── The models
  const coordBtn = h("button", { class: "pj-field sel pj-coord" });
  const threadBtn = h("button", { class: "pj-field sel pj-thread" });
  const drawPick = (btn: HTMLElement, pick: OrchestraPick) => {
    clear(btn);
    const p = providerDef(pick.provider);
    btn.title = pick.model;
    btn.append(
      h("span", { class: "pj-sel-main" },
        h("i", { class: "pj-pdot", style: `background:${p.accent}` }),
        h("b", { text: modelName(pick.provider, pick.model) }),
        h("i", { class: "pj-sel-sub", text: pick.effort ? `${t(p.name)} · ${effortLabel(pick.effort)}` : t(p.name) })),
      svg(ICONS.chevronDown, 10, { stroke: 2 }));
    btn.classList.toggle("open", popFor === btn);
  };
  // Antigravity CLI as the coordinator: the threads are its executor's plans, no model to pick.
  const threadNote = h("small", { text: t(S.agyLedNote) });
  const threadLbl = h("span", { class: "pj-lbl" }, h("span", { text: t(S.thread) }), threadNote);
  const drawPicks = () => {
    drawPick(coordBtn, f.coordinator);
    const led = agyLed(f.coordinator);
    threadNote.hidden = !led;
    (threadBtn as HTMLButtonElement).disabled = led;
    if (led) {
      if (popFor === threadBtn) closePop();
      clear(threadBtn);
      threadBtn.append(h("span", { class: "pj-sel-main" },
        h("i", { class: "pj-pdot", style: `background:${providerDef("antigravity-cli").accent}` }),
        h("b", { text: t(S.agyExecutor) })));
    } else {
      drawPick(threadBtn, f.thread);
    }
  };
  drawPicks();
  coordBtn.addEventListener("click", () => togglePop(coordBtn, () => modelMenu("coordinator")));
  threadBtn.addEventListener("click", () => togglePop(threadBtn, () => modelMenu("thread")));

  // ── Resume
  const resume = h("button", { class: "pj-switch", role: "switch", "aria-label": t(S.resumeLabel) });
  const drawResume = () => {
    resume.classList.toggle("on", f.resume);
    resume.setAttribute("aria-checked", String(f.resume));
  };
  drawResume();
  resume.addEventListener("click", () => {
    f.resume = !f.resume;
    Sound.play("pop");
    drawResume();
  });

  // ── Cancel, Create or Save, Delete
  const error = h("div", { class: "pj-error" });
  error.hidden = true;
  const saveBtn = h("button", { class: "pj-b primary", text: t(editing ? S.save : S.create) });
  const cancelBtn = h("button", { class: "pj-b", text: t(S.cancel) });
  const drawSave = () => {
    (saveBtn as HTMLButtonElement).disabled = saving || !name.value.trim();
  };
  drawSave();
  name.addEventListener("input", () => {
    f.title = name.value;
    drawSave();
  });
  goal.addEventListener("input", () => {
    f.goal = goal.value;
    drawCount();
  });
  cancelBtn.addEventListener("click", () => opts.cancel());
  saveBtn.addEventListener("click", () => void submit());
  let deleteBtn: HTMLElement | null = null;
  if (editing && opts.remove) {
    const remove = opts.remove;
    const del = h("button", { class: "pj-b danger", text: t(S.deleteProject) });
    del.addEventListener("click", () => {
      // A second click within a few seconds: the project and its chats go for good.
      if (deleteArmed) {
        clearTimeout(deleteArmed);
        deleteArmed = null;
        remove();
        return;
      }
      del.textContent = t(S.deleteSure);
      del.classList.add("armed");
      deleteArmed = setTimeout(() => {
        deleteArmed = null;
        del.textContent = t(S.deleteProject);
        del.classList.remove("armed");
      }, 4000);
    });
    deleteBtn = del;
  }

  async function submit() {
    if (saving || !name.value.trim()) return;
    saving = true;
    drawSave();
    closePop();
    f.title = name.value.trim();
    f.goal = goal.value;
    const failed = await opts.save(structuredClone(f));
    saving = false;
    drawSave();
    error.textContent = failed ?? "";
    error.hidden = !failed;
  }

  let close: HTMLElement | null = null;
  if (editing) {
    close = h("button", { class: "pj-x", title: t(S.close), "aria-label": t(S.close) }, svg(ICONS.xmark, 9));
    close.addEventListener("click", () => opts.cancel());
  }
  const row = (label: HTMLElement | string, field: HTMLElement, cls = "") =>
    h("div", { class: `pj-row ${cls}`.trim() }, typeof label === "string" ? h("span", { class: "pj-lbl", text: label }) : label, field);
  form.append(
    h("h3", { class: "pj-h" }, h("span", { text: t(editing ? S.projectSettings : S.newProject) }), close),
    row(t(S.nameAndIcon), nameField),
    h("div", { class: "pj-q", text: t(S.goalQuestion) }),
    goal,
    count,
    row(h("span", { class: "pj-lbl" }, h("span", { text: t(S.folder) }), h("small", { text: t(S.folderNote) })),
      h("span", { class: "pj-folder-wrap" }, folderBtn, folderClear)),
    row(h("span", { class: "pj-lbl" }, h("span", { text: t(S.environment) }), h("small", { text: t(S.environmentNote) })), env, "pj-env-row"),
    h("div", { class: "pj-sep" }),
    h("h3", { class: "pj-h", text: t(S.models) }),
    row(t(S.coordinator), coordBtn),
    row(threadLbl, threadBtn),
    h("div", { class: "pj-sep" }),
    row(t(S.resumeLabel), resume, "pj-resume"),
    ...(editing && opts.forget ? [h("div", { class: "pj-sep" }), memoryBox()] : []),
    error,
    h("div", { class: "pj-actions" }, deleteBtn, cancelBtn, saveBtn));

  // ── The project's memory (save_memory), in its settings

  /** Its notes, each with who kept it and Forget; the user reads what every member reads. */
  function memoryBox(): HTMLElement {
    const list = h("div", { class: "pj-memory" });
    const drawNotes = (notes: readonly OrchestraMemoryNote[]) => {
      clear(list);
      if (notes.length === 0) list.append(h("div", { class: "pj-memory-none", text: t(S.memoryEmpty) }));
      for (const n of notes) {
        const forget = h("button", { class: "pj-memory-x", title: t(S.forget), "aria-label": t(S.forget) }, svg(ICONS.xmark, 8));
        forget.addEventListener("click", () => {
          forget.disabled = true;
          void opts.forget?.(n.subject).then((after) => {
            if (after) {
              Sound.play("pop");
              drawNotes(after);
            } else forget.disabled = false;
          });
        });
        list.append(h("div", { class: "pj-memory-note" },
          h("div", { class: "pj-memory-head" }, h("span", { class: "pj-memory-subject", text: n.subject }), forget),
          h("div", { class: "pj-memory-text", text: n.text })));
      }
    };
    drawNotes(opts.memory ?? []);
    return h("div", { class: "pj-memory-box" },
      h("h3", { class: "pj-h" }, h("span", { text: t(S.memory) })),
      h("div", { class: "pj-memory-about", text: t(S.memoryNote) }),
      list);
  }

  // ── The menus over the form

  function closePop() {
    if (!pop) return;
    pop.remove();
    const was = popFor;
    pop = null;
    popFor = null;
    popSide = null;
    popOver = null;
    if (was === coordBtn || was === threadBtn) drawPicks();
  }

  function togglePop(field: HTMLElement, make: () => HTMLElement) {
    const same = popFor === field;
    closePop();
    if (same) return;
    popFor = field;
    pop = make();
    pop.style.width = `${field.getBoundingClientRect().width || 300}px`;
    page.append(pop);
    if (field === coordBtn || field === threadBtn) drawPicks();
    place();
  }

  /**
   * Under its field when it fits there at its full height, else over it when
   * that fits or has more room, its list shortened to the room on that side.
   * With too little room on either side for a few rows of its list, over its
   * field instead, as tall as the page lets it be, and there until it closes.
   * Placed again each time its content changes (the models answering, the
   * effort shown or gone), its list measured from its own full height each
   * time: what it shows depends on the room it has, never on what was picked
   * before, on the side it opened on.
   */
  function place() {
    if (!pop || !popFor) return;
    const f0 = popFor.getBoundingClientRect();
    const b = page.getBoundingClientRect();
    pop.style.left = `${Math.max(0, f0.left - b.left)}px`;
    const list = pop.querySelector<HTMLElement>(".pj-list");
    const scrolled = list?.scrollTop ?? 0;
    if (list) list.style.maxHeight = "";
    // The list as tall as its style lets it be (its models may not be in yet).
    const full = list ? (typeof getComputedStyle === "function" ? parseFloat(getComputedStyle(list).maxHeight) : 0) || list.offsetHeight : 0;
    const rest = pop.offsetHeight - (list?.offsetHeight ?? 0);
    const below = b.bottom - f0.bottom - 10;
    const above = f0.top - b.top - 4;
    if (!popSide) popSide = below >= rest + full || below >= above ? "below" : "above";
    const fit = (room: number) => {
      if (list && rest + list.offsetHeight > room) list.style.maxHeight = `${Math.max(80, room - rest)}px`;
    };
    const room = popSide === "below" ? below : above;
    if (popOver == null && (!list || room - rest >= Math.min(full, MIN_LIST))) {
      fit(room);
      pop.style.top = popSide === "below"
        ? `${f0.bottom - b.top + 6}px`
        : `${Math.max(0, f0.top - b.top - pop.offsetHeight - 6)}px`;
    } else {
      fit(b.height - 8);
      // On its field's side as far as the page lets it be.
      popOver ??= popSide === "below" ? f0.top - b.top : f0.bottom - b.top - pop.offsetHeight;
      popOver = Math.max(4, Math.min(popOver, b.height - pop.offsetHeight - 4));
      pop.style.top = `${popOver}px`;
    }
    if (list) list.scrollTop = scrolled;
  }

  /** Search, the icons, the colours, and Reset. */
  function iconPicker(): HTMLElement {
    const grid = h("div", { class: "pj-grid" });
    const drawGrid = (q = "") => {
      clear(grid);
      const names = findIcons(q);
      if (names.length === 0) grid.append(h("div", { class: "pj-none small", text: t(S.noIcons) }));
      for (const n of names) {
        const on = (f.icon || DEFAULT_ICON) === n;
        const b = h("button", { class: on ? "pj-icon on" : "pj-icon", title: n, "data-icon": n, style: on && f.color ? `color:${f.color}` : "" }, iconSvg(n, 17, 1.6));
        b.addEventListener("click", () => {
          f.icon = n;
          drawMark();
          drawGrid(q);
        });
        grid.append(b);
      }
    };
    drawGrid();
    const colors = h("div", { class: "pj-colors" });
    const drawColors = () => {
      clear(colors);
      for (const c of PROJECT_COLORS) {
        const b = h("button", { class: `pj-color${c ? "" : " none"}${f.color === c ? " on" : ""}`, style: c ? `background:${c}` : "", "data-color": c, "aria-label": c || t(S.noColor) });
        b.addEventListener("click", () => {
          f.color = c;
          drawMark();
          drawColors();
          drawGrid(query.value);
        });
        colors.append(b);
      }
    };
    drawColors();
    const query = searchBox(t(S.searchIcons), (q) => drawGrid(q));
    const reset = h("button", { class: "pj-reset" }, svg(NONE_LINE, 14, { stroke: 1.8 }), h("span", { text: t(S.resetIcon) }));
    reset.addEventListener("click", () => {
      f.icon = "";
      f.color = "";
      drawMark();
      drawColors();
      drawGrid(query.value);
    });
    return h("div", { class: "pj-pop pj-pop-icons" },
      h("label", { class: "pj-search" }, svg(SEARCH_LINE, 13, { stroke: 1.8 }), query),
      grid, colors, reset);
  }

  /** Search and the user's repositories not in the environment yet: a click adds one. */
  function repoPicker(): HTMLElement {
    const list = h("div", { class: "pj-list" });
    let q = "";
    let got: RepoName[] | string | null = null;
    const draw = () => {
      clear(list);
      if (got == null) {
        list.append(h("div", { class: "pj-opt-note", text: t(STRINGS.loading) }));
        return;
      }
      if (typeof got === "string") {
        list.append(h("div", { class: "pj-opt-note", text: got }));
        return;
      }
      const words = q.trim().toLowerCase();
      const rows = got.filter((r) => !f.repos.includes(r.name) && (!words || `${r.name} ${r.description}`.toLowerCase().includes(words)));
      if (rows.length === 0) {
        list.append(h("div", { class: "pj-none small", text: t(S.noRepos) }));
        return;
      }
      for (const r of rows.slice(0, 100)) {
        const b = h("button", { class: "pj-opt pj-repo-opt", title: r.description || r.name, "data-repo": r.name },
          svg(REPO_LINE, 12, { stroke: 1.8 }),
          h("span", { class: "pj-opt-name", text: r.name }),
          r.private ? h("span", { class: "pj-opt-tag", text: t(S.privateRepo) }) : null);
        b.addEventListener("click", () => {
          f.repos = [...f.repos, r.name];
          Sound.play("blip");
          closePop();
          drawEnv();
        });
        list.append(b);
      }
    };
    const search = searchBox(t(S.searchRepos), (v) => {
      q = v;
      draw();
    });
    const menu = h("div", { class: "pj-pop pj-pop-repos" }, h("label", { class: "pj-search" }, svg(SEARCH_LINE, 13, { stroke: 1.8 }), search), list);
    draw();
    void reposOf().then(
      (repos) => {
        got = repos;
      },
      (err) => {
        got = String(err).replace(/^Error:\s*/, "");
      },
    ).then(() => {
      if (pop !== menu) return;
      draw();
      place();
    });
    return menu;
  }

  /** The models' menu of a role's field. */
  function modelMenu(role: OrchestraRole): HTMLElement {
    const key = role === "coordinator" ? "coordinator" : "thread";
    return buildModelMenu({
      role,
      get: () => f[key],
      set: (pick) => {
        f[key] = pick;
        drawPicks();
      },
      placed: place,
      open: (menu) => pop === menu,
    });
  }

  // A click away from the menu closes it.
  page.addEventListener("pointerdown", (e) => {
    const target = e.target as Node | null;
    if (!pop || !target) return;
    if (pop.contains(target) || popFor?.contains(target)) return;
    closePop();
  });

  return {
    el: page,
    fields: () => ({ ...structuredClone(f), title: name.value, goal: goal.value }),
    dismiss() {
      if (!pop) return false;
      closePop();
      return true;
    },
  };
}

function searchBox(placeholder: string, run: (q: string) => void): HTMLInputElement {
  const input = h("input", { class: "pj-search-input", type: "text", placeholder, spellcheck: "false" }) as HTMLInputElement;
  input.addEventListener("input", () => run(input.value));
  queueMicrotask(() => input.focus?.());
  return input;
}

/**
 * The models' menu: a search, the models grouped by provider (the CLIs other
 * than Claude Code left out for the coordinator), the effort under them.
 * `get` and `set` the pick it shows; `placed` once its height changed;
 * `open` whether it is still on screen.
 */
export function buildModelMenu(o: {
  role: OrchestraRole;
  get(): OrchestraPick;
  set(pick: OrchestraPick): void;
  placed(): void;
  open(menu: HTMLElement): boolean;
}): HTMLElement {
  const role = o.role;
  const list = h("div", { class: "pj-list" });
  const effort = h("div", { class: "pj-effort" });
  const providers = orchestraProviders(State.settings, readyProviders, role);
  const got = new Map<string, ModelInfo[] | string>();
  let q = "";
  const drawList = () => {
    // Drawn again as providers answer: where the list was scrolled stays.
    const top = list.scrollTop;
    clear(list);
    const words = q.trim().toLowerCase();
    let any = false;
    for (const p of providers) {
      const models = got.get(p.id);
      const rows: HTMLElement[] = [];
      if (models == null) rows.push(h("div", { class: "pj-opt-note", text: t(STRINGS.loading) }));
      else if (typeof models === "string") rows.push(h("div", { class: "pj-opt-note", text: models }));
      else {
        // Antigravity CLI: a model's variants by effort on one row, the effort under the
        // list picks the variant (as in the chat's picker); its Orchestrator one row too.
        const groups = p.id === AGY ? agyGroups(models) : null;
        const placed = new Set<ModelGroup>();
        for (const m of models) {
          const now = o.get();
          const mine = now.provider === p.id;
          const g = groups && !parseOrchestrator(m.id) ? groupOf(groups, m.id) : undefined;
          if (g && placed.has(g)) continue;
          if (g) placed.add(g);
          const grouped = g != null && g.levels.length > 0;
          const label = grouped ? cliModelName(p.id, g.name) : modelName(p.id, m.id, m.label);
          if (words && !`${label} ${m.id} ${t(p.name)}`.toLowerCase().includes(words)) continue;
          const on = mine && (grouped ? [...g.ids.values()].includes(now.model) : parseOrchestrator(m.id) ? parseOrchestrator(now.model) != null : now.model === m.id);
          const b = h("button", { class: on ? "pj-opt on" : "pj-opt", title: m.id, "data-model": m.id },
            h("i", { class: "pj-pdot", style: `background:${p.accent}` }),
            h("span", { class: "pj-opt-name", text: label }),
            on ? svg(ICONS.check, 10, { stroke: 2.4 }) : null);
          b.addEventListener("click", () => {
            const at = o.get();
            const same = at.provider === p.id;
            // A group: its variant at the level in use; the Orchestrator: the one in use, if it is.
            const model = grouped && groups ? ([...g.ids.values()].includes(at.model) && same ? at.model : variantFor(g, same ? levelOf(groups, at.model) : ""))
              : parseOrchestrator(m.id) && same && parseOrchestrator(at.model) ? at.model
              : m.id;
            o.set({ provider: p.id, model, effort: p.id === AGY ? "" : same && at.model === model ? at.effort : "" });
            Sound.play("blip");
            drawList();
            void drawEffort();
          });
          rows.push(b);
        }
      }
      if (words && rows.every((r) => !r.classList.contains("pj-opt"))) continue;
      any = true;
      list.append(h("div", { class: "pj-grp", text: t(p.name) }), ...rows);
    }
    if (!any) list.append(h("div", { class: "pj-none small", text: t(S.noModels) }));
    list.scrollTop = top;
  };
  let drawn = 0;
  let shown = false;
  /** The effort segment of `levels`, `current` on; a click on one gives `set` it. */
  const seg = (levels: string[], current: string, set: (e: string) => void): HTMLElement => {
    const row = h("div", { class: "pj-seg" });
    for (const e of levels) {
      const b = h("button", { class: current === e ? "on" : "", "data-effort": e, text: effortLabel(e) });
      b.addEventListener("click", () => {
        set(e);
        Sound.play("pop");
        void drawEffort();
      });
      row.append(b);
    }
    return row;
  };
  /**
   * Antigravity CLI: the effort of the model picked is one of its variants;
   * with its Orchestrator, a Planner and an Executor, each with ‹ › through
   * the models agy lets take that role and its own effort. False when the
   * pick is not agy's.
   */
  const drawAgyEffort = (): boolean => {
    const pick = o.get();
    const models = got.get(AGY);
    if (pick.provider !== AGY || !Array.isArray(models)) return false;
    const groups = agyGroups(models);
    clear(effort);
    const orch = parseOrchestrator(pick.model);
    if (orch) {
      const roles = orchestratorRoles(groups);
      const save = (next: Orchestration) => o.set({ ...o.get(), model: orchestratorModel(next), effort: "" });
      for (const [role, label, count] of [["planner", STRINGS.planner, roles.planners.length], ["executor", STRINGS.executor, roles.executors.length]] as const) {
        const arrow = (step: number, text: string, hint: string) => {
          const b = h("button", { class: "pj-orch-step", title: t(hint), "aria-label": t(hint), text, disabled: count < 2 });
          b.addEventListener("click", () => {
            const now = parseOrchestrator(o.get().model) ?? orch;
            save(stepRole(groups, now, role, step));
            Sound.play("blip");
            drawList();
            void drawEffort();
          });
          return b;
        };
        const g = groupOf(groups, orch[role]);
        effort.append(
          h("div", { class: "pj-effort-l pj-orch-l" },
            h("span", { text: t(label) }),
            h("span", { class: "pj-orch-pick" }, arrow(-1, "‹", STRINGS.previousModel), h("b", { text: roleName(orch[role]), title: orch[role] }), arrow(1, "›", STRINGS.nextModel))),
        );
        if (g && g.levels.length > 1) {
          effort.append(seg(g.levels, levelOf(groups, orch[role]), (e) => {
            const now = parseOrchestrator(o.get().model) ?? orch;
            save(withRoleLevel(groups, now, role, e));
          }));
        }
      }
      effort.hidden = false;
      o.placed();
      return true;
    }
    const g = groupOf(groups, pick.model);
    effort.hidden = !g || g.levels.length === 0;
    if (g && !effort.hidden) {
      const level = levelOf(groups, pick.model);
      effort.append(
        h("div", { class: "pj-effort-l" }, h("span", { text: t(S.effort) }), h("b", { text: effortLabel(level) })),
        seg(g.levels, level, (e) => {
          if (g.ids.has(e)) o.set({ ...o.get(), model: g.ids.get(e)!, effort: "" });
          drawList();
        }),
      );
    }
    o.placed();
    return true;
  };
  const drawEffort = async () => {
    const ticket = ++drawn;
    if (drawAgyEffort()) return;
    const pick = o.get();
    const levels = await levelsOf(pick);
    if (ticket !== drawn) return;
    clear(effort);
    effort.hidden = levels.length === 0;
    if (effort.hidden) {
      o.placed();
      return;
    }
    const seg = h("div", { class: "pj-seg" });
    for (const e of levels) {
      const b = h("button", { class: pick.effort === e ? "on" : "", "data-effort": e, text: effortLabel(e) });
      b.addEventListener("click", () => {
        // A second click on the level on: back to the model's own.
        const now = o.get();
        o.set({ ...now, effort: now.effort === e ? "" : e });
        Sound.play("pop");
        void drawEffort();
      });
      seg.append(b);
    }
    effort.append(h("div", { class: "pj-effort-l" }, h("span", { text: t(S.effort) }), h("b", { text: effortLabel(o.get().effort) })), seg);
    o.placed();
  };
  effort.hidden = true;
  drawList();
  void drawEffort();
  for (const p of providers) {
    void modelsOf(p.id).then(
      (models) => got.set(p.id, models.length ? models : t(S.noModels)),
      (err) => got.set(p.id, String(err).replace(/^Error:\s*/, "")),
    ).then(() => {
      // Still open: the provider's models join the list, the model picked in sight.
      if (!o.open(menu)) return;
      drawList();
      o.placed();
      // agy's efforts are its models' variants: known once its list is.
      if (p.id === AGY && o.get().provider === AGY) void drawEffort();
      if (!shown) {
        const on = list.querySelector<HTMLElement>(".pj-opt.on");
        if (on) {
          shown = true;
          // Where it sits in the list (the list is the menu's own scroller).
          const at = on.getBoundingClientRect().top - list.getBoundingClientRect().top + list.scrollTop;
          list.scrollTop = Math.max(0, at - list.clientHeight / 2 + on.offsetHeight / 2);
        }
      }
    });
  }
  const search = searchBox(t(S.searchModels), (v) => {
    q = v;
    drawList();
  });
  const menu = h("div", { class: "pj-pop pj-pop-models" },
    h("label", { class: "pj-search" }, svg(SEARCH_LINE, 13, { stroke: 1.8 }), search),
    list, effort);
  return menu;
}
