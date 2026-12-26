// The page's home: Lumo, who waits for the user, who is at work or just
// finished, the projects and the same chats as on the PC, which can be
// searched. On a wide screen it stays beside the chat.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { chatWhen } from "../core/chat-dates";
import { isProjectChat } from "../core/chat-files";
import { NAME_CHARS, searchChats, type SavedChat } from "../core/chats";
import { mutedAs } from "../core/muted";
import { ORCHESTRA_ACCENT } from "../core/orchestra-picks";
import type { RemoteChatRow, RemoteHits, RemoteHome, RemoteProjectRow, RemoteRequest, RemoteWork } from "../core/remote";
import { N_, language, t, tc, tn } from "../i18n/i18n";
import { fromHere, stop } from "./alone";
import { Keep, type Outgoing } from "./keep";
import { Kept } from "./kept";
import { ask, asking, Now, removeChat, takeBack, told } from "./link";
import { newProject } from "./new-project";
import { type Choice, lift, press } from "./press";
import { bar, dot, eyes, icon, keyed, label, round, rowText, sheet, toast, whyOf } from "./ui";
import { usageCard } from "./usage";
import { Vault } from "./vault";

export interface View {
  el: HTMLElement;
  sync(): void;
  /** Another view has the page, until the next sync. */
  rest?(): void;
}

/** "Today at 13:20", as a time today and a date before. */
export function lastSeen(at: number): string {
  const d = new Date(at);
  const today = d.toDateString() === new Date().toDateString();
  return new Intl.DateTimeFormat(language(), today ? { hour: "2-digit", minute: "2-digit" } : { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }).format(d);
}

/** A chat's time, as short as it goes. */
export const when = (at: number) => (Date.now() - at < 60_000 ? t("now") : chatWhen(at));

/** Who is at work, and what a tap on each opens: the agents, the projects and the chats being answered. */
export function atWork(home: RemoteHome | null): (RemoteWork & { to: string })[] {
  if (!home) return [];
  const busy = (row: RemoteChatRow | RemoteProjectRow) => row.dot === "working";
  const row = (r: RemoteChatRow | RemoteProjectRow, aside: string, count: string) => ({ id: r.id, name: r.title, aside, color: r.color, line: r.line, count, ...(r.muted ? { muted: r.muted } : {}), to: `#/chat/${encodeURIComponent(r.id)}` });
  return [
    ...home.working.map((w) => ({ ...w, to: `#/agent/${encodeURIComponent(w.id)}` })),
    ...home.projects.filter(busy).map((p) => row(p, t("Project"), p.count)),
    ...home.chats.filter(busy).map((c) => row(c, "", "")),
  ];
}

/** The words under the greeting: what counts most now. */
function headline(): { title: string; line: string } {
  if (Now.phase === "away" && !fromHere()) {
    const at = Keep.seen();
    return { title: t("The PC doesn't answer"), line: at ? t("Last heard at {time}", { time: lastSeen(at) }) : t("It may be off or asleep.") };
  }
  const name = Now.hello?.user || Keep.known()?.user || "";
  const waiting = asking(Now.home);
  const working = atWork(Now.home).length;
  return {
    title: name ? t("Hi {name}", { name }) : t("Hi"),
    line: fromHere() ? t("I answer from here")
      : Now.starting ? t("Lumo is opening on the PC…")
      : !Now.home ? t("Connecting…")
      : waiting ? tn("One request waits for you", "{count} requests wait for you", waiting)
      : working ? tn("One is at work", "{count} are at work", working)
      : t("Nothing waits for you"),
  };
}

/** Lumo's eyes and what he says: on the home, and on a new chat of a wide screen. */
export function hero(): View {
  const slot = h("div");
  const title = h("h1");
  const line = h("p");
  let shut: boolean | null = null;
  return {
    el: h("div", { class: "rm-hero" }, slot, title, line),
    sync() {
      const away = Now.phase === "away" && !fromHere();
      if (shut !== away) {
        shut = away;
        slot.replaceChildren(eyes(away ? "shut" : ""));
      }
      const says = headline();
      if (title.textContent !== says.title) title.textContent = says.title;
      if (line.textContent !== says.line) line.textContent = says.line;
    },
  };
}

/** The PC and whether it answers, in the middle of the bar. */
function pcLine(): View {
  const light = dot("#34d399");
  const name = h("span");
  return {
    el: h("span", { class: "rm-pc" }, light, name),
    sync() {
      const away = Now.phase === "away";
      light.style.background = away ? "#7d828b" : Now.phase === "open" ? "#34d399" : "#f5a524";
      name.textContent = away ? t("PC out of reach") : Now.hello?.pc || Keep.known()?.pc || "Lumo";
    },
  };
}

const WAITS = N_("Goes when the PC is back");

/** A chat's name in a field, or its project's, with the old one ready to be written over. */
function rename(id: string) {
  const name = h("input", { type: "text", class: "rm-name-in", maxlength: String(NAME_CHARS), enterkeyhint: "done", autocomplete: "off", "aria-label": t("Name") }) as HTMLInputElement;
  const project = isProjectChat(id);
  name.value = Now.home?.[project ? "projects" : "chats"].find((c) => c.id === id)?.title ?? (Now.chat?.id === id ? Now.chat.title : "");
  const yes = h("button", { type: "submit", class: "rm-bt yes", text: t("Rename") }) as HTMLButtonElement;
  const form = h("form", { class: "rm-name" }, name, yes);
  const { close } = sheet(project ? t("Rename this project") : t("Rename this chat"), form);
  name.addEventListener("input", () => (yes.disabled = !name.value.trim()));
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (yes.disabled) return;
    yes.disabled = true;
    try {
      await ask("rename", { chat: id, title: name.value.trim() });
      close();
    } catch (err) {
      yes.disabled = false;
      toast(whyOf(err));
    }
  });
  // Within the tap: iOS brings the keyboard up only then.
  name.focus();
  name.select();
}

/** What can be done to a chat, the same as its row in Past chats on the PC (a project is deleted only there); `gone`: the one on the page was deleted. */
/** Whether the chat's row, or its project's, says it sends no notifications. */
const isMuted = (id: string) => [...(Now.home?.chats ?? []), ...(Now.home?.projects ?? [])].some((r) => r.muted === true && mutedAs(r.id) === mutedAs(id));

/** The notifications of a chat, of its whole project or of an agent, off or on again on every device. */
export async function mute(of: string, on: boolean) {
  try {
    await ask("mute", { of, on });
    toast(tc(on ? N_("chat|Muted") : N_("chat|Unmuted")));
  } catch (err) {
    toast(whyOf(err));
  }
}

const quietMark = () => h("span", { class: "rm-quiet", role: "img", "aria-label": tc("chat|Muted") }, svg(ICONS.bellOff, 15, { stroke: 1.8 }));

export function offerChoices(id: string, show: (choices: Choice[]) => void, gone: () => void) {
  if (Now.phase !== "open") {
    // One begun here is this device's alone: it can go without the PC.
    if (Kept.owns.get(id)?.from !== null) return toast(t("The PC doesn't answer."));
    return show([{
      icon: ICONS.trash, text: tc(N_("chat|Delete")), sure: t("Tap again to delete"), bad: true,
      run: () => {
        stop(id);
        void Kept.drop(id).catch(() => {});
        if (Now.chatId === id) gone();
        else told();
      },
    }]);
  }
  const quiet = isMuted(id);
  show([
    { icon: ICONS.pencil, text: t("Rename"), run: () => rename(id) },
    { icon: quiet ? ICONS.bell : ICONS.bellOff, text: tc(quiet ? N_("chat|Unmute") : N_("chat|Mute")), run: () => void mute(id, !quiet) },
    ...(isProjectChat(id) ? [] : [{
      icon: ICONS.trash, text: tc(N_("chat|Delete")), sure: t("Tap again to delete"), bad: true,
      run: async () => {
        const here = Now.chatId === id;
        try {
          await removeChat(id);
          if (here) gone();
        } catch (err) {
          toast(whyOf(err));
        }
      },
    }]),
  ]);
}

/** The projects and those just finished shown before a tap for the others. */
const FEW = 3;
/** What is typed is looked for once the typing stops. */
const TYPING_MS = 180;

/** The field that looks for a chat, in the place of the list's name. `found`: the chats with those words, or null while there are none to look for. */
function finder(found: (hits: RemoteHits["hits"] | null) => void, over: () => void) {
  const words = h("input", { type: "search", enterkeyhint: "search", autocomplete: "off", spellcheck: "false", placeholder: t("Search chats"), "aria-label": t("Search chats") }) as HTMLInputElement;
  const cancel = h("button", { type: "button", class: "rm-done", text: t("Cancel") });
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** The chats kept here with their words, read once while they are looked through. */
  let all: ReturnType<typeof Kept.said> | null = null;
  /** The PC away: in those. */
  const here = async (text: string): Promise<RemoteHits["hits"]> => {
    const chats = Kept.lines.size || Kept.owns.size ? await (all ??= Kept.said()) : Keep.chats();
    return searchChats(chats.map((c) => ({ id: c.id, title: c.title, turns: c.turns.map((x) => ({ role: x.role, content: x.text })) }) as unknown as SavedChat), text)
      .map((hit) => ({ id: hit.chat.id, line: hit.snippet, match: hit.match }));
  };
  const look = async () => {
    const text = words.value.trim();
    const mine = ++turn;
    if (!text) return found(null);
    const hits = Now.phase === "away" ? await here(text) : await ask<RemoteHits>("search", { text }).then((r) => r.hits, () => here(text));
    if (mine === turn) found(hits);
  };
  words.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(() => void look(), TYPING_MS);
  });
  // The keyboard's own button: what was found is there already, under it.
  words.addEventListener("keydown", (e) => {
    if (e.key === "Enter") words.blur();
    if (e.key === "Escape") cancel.click();
  });
  cancel.addEventListener("click", () => {
    turn++;
    all = null;
    clearTimeout(timer);
    words.value = "";
    over();
  });
  return { el: h("div", { class: "rm-find" }, h("div", { class: "rm-find-in" }, svg(SEARCH, 17, { stroke: 2 }), words), cancel), words };
}
const SEARCH = "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM15.3 15.3L20 20";

/** A passage with the word looked for in it. */
const passage = (line: string, [from, to]: [number, number]) =>
  h("div", { class: "rm-s" }, h("span", { text: line.slice(0, from) }), h("mark", { text: line.slice(from, to) }), h("span", { text: line.slice(to) }));

export function buildHome(go: (to: string) => void, menu: () => void): View {
  const pc = pcLine();
  const top = hero();
  const needs = h("div");
  const needsLabel = h("div");
  const usage = usageCard();
  const works = h("div");
  const worksLabel = h("div");
  const overs = h("div");
  const oversLabel = h("div");
  const projects = h("div");
  const projectsLabel = h("div");
  const list = h("div", { class: "rm-list" });
  const listLabel = label(t("Chat"));
  const empty = h("p", { class: "rm-empty" });
  // The passkey that opens the keys with the PC off is made here, once, on a tap.
  const face = h("button", { class: "rm-row hot", type: "button" }, icon.face(), rowText(t("Set up Face ID"), "", t("For when the PC is off")), h("span", { class: "rm-go", text: t("Set up") })) as HTMLButtonElement;
  face.addEventListener("click", async () => {
    face.disabled = true;
    try {
      await Vault.setUp();
    } catch (err) {
      toast(err instanceof DOMException ? t("Not confirmed.") : err instanceof Error && err.message ? err.message : whyOf(err));
    }
    face.disabled = false;
    told();
  });
  const seek = round(svg(SEARCH, 18, { stroke: 2 }), t("Search chats"), () => seeking(true), "rm-seek");
  const add = round(icon.plus(), t("New project"), () => newProject(go), "rm-seek");
  // Without a project yet, the way to the first.
  const first = h("button", { class: "rm-row", type: "button", onclick: () => newProject(go) }, h("span", { class: "rm-project", style: `--at:${ORCHESTRA_ACCENT}` }, icon.plus()), rowText(t("New project"), "", t("Several models work together on one goal")), icon.next());
  /** The chats with the words looked for; null: nothing is. */
  let hits: RemoteHits["hits"] | null = null;
  let finding = false;
  const find = finder((now) => {
    hits = now;
    body.scrollTop = 0;
    sync();
  }, () => seeking(false));
  const body = h("div", { class: "rm-scroll" }, top.el, h("div", { class: "rm-lists" },
    find.el, face, needsLabel, needs, usage.el, worksLabel, works, oversLabel, overs, h("div", { class: "rm-label-row always" }, projectsLabel, add), first, projects, h("div", { class: "rm-label-row" }, listLabel, seek), list, empty));
  const el = h("section", { class: "rm-home" },
    bar(round(icon.plus(), t("New chat"), () => go("#/new")), h("div", { class: "rm-brand" }, eyes("small"), h("div", {}, h("b", { text: "Lumo" }), pc.el)), round(icon.more(), t("More"), menu)),
    body);

  function seeking(on: boolean) {
    finding = on;
    hits = null;
    el.classList.toggle("finding", on);
    // Within the tap: iOS brings the keyboard up only then.
    if (on) find.words.focus();
    body.scrollTop = 0;
    sync();
  }

  /** The lists shown whole. */
  const whole = new Set<string>();
  /** The first of `rows`, and under them the way to the others. */
  function few<T extends { id: string }>(name: string, rows: readonly T[]): { rows: readonly T[]; more: HTMLElement[] } {
    if (whole.has(name) || rows.length <= FEW + 1) return { rows, more: [] };
    const more = h("button", { type: "button", class: "rm-all", text: t("Show all ({count})", { count: rows.length }) });
    more.addEventListener("click", () => {
      whole.add(name);
      sync();
    });
    return { rows: rows.slice(0, FEW), more: [more] };
  }
  const moreOvers = h("div");
  const moreProjects = h("div");
  overs.after(moreOvers);
  projects.after(moreProjects);

  /** A row that opens `to`, which may be another by the time it is tapped. */
  const opens = (cls: string, to: (el: HTMLElement) => string) => () => {
    const row = h("button", { class: cls, type: "button" });
    row.addEventListener("click", () => go(to(row)));
    return row;
  };
  const toOf = (row: HTMLElement) => row.dataset.to!;
  type Row = (RemoteChatRow & { waits: number; hit?: RemoteHits["hits"][number] }) | { id: string; out: Outgoing };
  type Asks = { id: string; to: string; request?: RemoteRequest; project?: RemoteProjectRow };

  function sync() {
    pc.sync();
    top.sync();
    face.hidden = finding || Now.phase !== "open" || Vault.state() !== "unset";
    listLabel.firstElementChild!.textContent = Now.phase === "away" && !fromHere() ? t("Chats kept on this device") : t("Chat");
    // The PC away: what waited may have been answered there meanwhile.
    const requests = Now.phase === "away" || finding ? [] : Now.home?.requests ?? [];
    const home = Now.phase === "away" || finding ? null : Now.home;
    const asks: Asks[] = [
      ...requests.map((r) => ({ id: r.id, to: `#/request/${encodeURIComponent(r.id)}`, request: r })),
      ...(home?.projects ?? []).filter((p) => p.dot === "waiting").map((p) => ({ id: p.id, to: `#/chat/${encodeURIComponent(p.id)}`, project: p })),
    ];
    needsLabel.replaceChildren(...(asks.length ? [label(t("Needs you"), asks.length)] : []));
    keyed<Asks>(needs, asks, (r) => r.id, opens("rm-row hot", toOf), (el, { to, request: r, project: p }) => {
      el.dataset.to = to;
      el.replaceChildren(dot(r?.color ?? p!.color),
        r ? rowText(r.name, r.aside, r.questions[0]?.question ?? (r.plan[0] || [r.tool, r.command].filter(Boolean).join(" · ")), !r.questions.length && !r.plan.length && !r.email) : rowText(p!.title, t("Project"), p!.line),
        h("span", { class: "rm-go", text: t("View") }));
    });
    usage.sync(home?.usage ?? null);
    const goes = () => icon.next();
    const working = atWork(home);
    worksLabel.replaceChildren(...(working.length ? [label(t("In progress"), working.length)] : []));
    keyed(works, working, (w) => w.to, opens("rm-row", toOf), (el, w) => {
      el.dataset.to = w.to;
      el.replaceChildren(dot(w.color), rowText(w.name, w.aside, w.line), w.muted ? quietMark() : "", w.count ? h("span", { class: "rm-c", text: w.count }) : "", goes());
    });
    const over = few("over", home?.ended ?? []);
    oversLabel.replaceChildren(...(over.rows.length ? [label(t("Finished"), home!.ended.length)] : []));
    keyed<RemoteWork>(overs, over.rows, (w) => w.id, opens("rm-row over", toOf), (el, w) => {
      el.dataset.to = `#/agent/${encodeURIComponent(w.id)}`;
      el.replaceChildren(h("span", { class: w.failed ? "rm-over-mark bad" : "rm-over-mark" }, svg(w.failed ? ICONS.warning : ICONS.check, w.failed ? 15 : 13, { stroke: w.failed ? 2 : 3 })),
        rowText(w.name, w.aside, w.line), w.muted ? quietMark() : "", h("span", { class: "rm-c", text: w.at ? when(w.at) : "" }), goes());
    });
    moreOvers.replaceChildren(...over.more);
    // Looked for, a project is found by its name.
    const named = hits ? (Now.home?.projects ?? []).filter((p) => p.title.toLowerCase().includes(find.words.value.trim().toLowerCase())) : home?.projects ?? [];
    const some = few("projects", named);
    // Made only with the PC there.
    const makes = Now.phase === "open" && home != null;
    projectsLabel.replaceChildren(...(some.rows.length || makes ? [label(t("Projects"))] : []));
    add.hidden = !makes || !some.rows.length;
    first.hidden = !makes || some.rows.length > 0;
    keyed<RemoteProjectRow>(projects, some.rows, (p) => p.id, (p) => {
      const row = h("button", { class: "rm-row", type: "button" });
      press(row, () => go(`#/chat/${encodeURIComponent(p.id)}`), () => offerChoices(p.id, (choices) => lift(row, choices), () => {}));
      return row;
    }, (el, p) => {
      el.replaceChildren(h("span", { class: "rm-project", style: `--at:${p.color}` }, svg(ICONS.folder, 18, { stroke: 1.7 })), rowText(p.title, "", p.line), p.muted ? quietMark() : "", p.count ? h("span", { class: "rm-c", text: p.count }) : "", goes());
    });
    moreProjects.replaceChildren(...some.more);
    // With the PC away, the chats this device has: all of them (kept.ts), or the last ones opened (keep.ts).
    const kept = Now.phase === "away" && !Kept.lines.size ? new Set(Keep.chats().map((c) => c.id)) : null;
    // Nothing typed yet: every chat, as before.
    const chatsHere = Kept.rows(Now.phase === "away" && !kept ? null : (Now.home?.chats ?? []).filter((c) => !kept || kept.has(c.id)));
    const found = hits && new Map(hits.map((hit) => [hit.id, hit]));
    const rows: Row[] = [
      ...Now.outbox.filter((m) => !finding && m.chat == null && !m.sent).map((m) => ({ id: `new ${m.key}`, out: m })),
      ...chatsHere.filter((c) => !found || found.has(c.id)).map((c) => ({ ...c, waits: Now.outbox.filter((m) => m.chat === c.id && !m.sent).length, ...(found ? { hit: found.get(c.id) } : {}) })),
    ];
    keyed<Row>(list, rows, (r) => r.id, (r) => {
      const el = h("button", { class: "rm-line", type: "button" });
      if (!("out" in r)) press(el, () => go(`#/chat/${encodeURIComponent(r.id)}`), () => offerChoices(r.id, (choices) => lift(el, choices), () => go("#/new")));
      return el;
    }, (el, r) => {
      if ("out" in r) {
        const back = h("span", { class: "rm-link", role: "button", text: t("Remove") });
        back.addEventListener("click", () => takeBack(r.out.key));
        el.replaceChildren(dot("#c9a565"), rowText(r.out.text || (r.out.files ?? []).map((f) => f.name).join(", "), "", r.out.why ?? t(WAITS)), back);
        el.classList.add("waits");
        return;
      }
      const hit = r.hit;
      const line = r.waits ? tn("One message to send", "{count} messages to send", r.waits) : r.line;
      el.classList.toggle("waits", r.waits > 0);
      el.classList.toggle("unread", r.dot === "unread");
      const words = rowText(r.title, "", hit ? "" : line);
      if (hit) words.append(passage(hit.line, hit.match));
      el.replaceChildren(dot(r.color), words, r.muted ? quietMark() : "", h("span", { class: "rm-c", text: when(r.at) }));
    });
    for (const el of list.children) el.classList.toggle("here", false);
    if (Now.chatId) list.querySelectorAll<HTMLElement>(".rm-line").forEach((el, i) => el.classList.toggle("here", rows[i]?.id === Now.chatId));
    list.hidden = rows.length === 0;
    empty.hidden = rows.length > 0 || !Now.home;
    empty.textContent = hits ? t("No chat has these words.") : Now.phase === "away" ? t("The chats you open over Tailscale stay readable here.") : t("Your chats show here.");
    seek.hidden = rows.length === 0 && !finding;
    if (hits && named.length) empty.hidden = true;
  }
  return { el, sync };
}
