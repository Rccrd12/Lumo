// The messages of a chat on the page, each drawn as what it is: a question,
// an answer with the files it made, and in a project what its members say to
// each other, their questions and Lumo's own lines.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { renderAnswer } from "../views/context-card";
import { copyButton, renderMarkdown, writeClipboard } from "../views/markdown";
import { sentAgo } from "../core/chat-dates";
import type { RemoteTurn } from "../core/remote";
import { language, t } from "../i18n/i18n";
import { ask, Now } from "./link";
import { filesRow, madeCards } from "./made";
import { type Choice, lift, press } from "./press";
import { toast, whyOf } from "./ui";

/** What a message can have done to it from the page. */
export interface TurnDoes {
  go: (to: string) => void;
  /** The question `turn` is asked again; `text`: in these words. */
  again: (turn: RemoteTurn, text?: string) => Promise<void>;
  /** The question `turn` goes to the field, to be written again; `last`: nothing but its answer follows it. */
  edit: (turn: RemoteTurn, last: boolean) => void;
}

const under = (name: string, icon: string, run: (el: HTMLButtonElement) => void) => {
  const el = h("button", { type: "button", class: "rm-copy", "aria-label": name, title: name }, svg(icon, 17, { stroke: 1.8 })) as HTMLButtonElement;
  el.addEventListener("click", () => run(el));
  return el;
};

/** When a message was sent, as the PC says it under each. */
function sentWhen(at: number | undefined): HTMLElement | null {
  if (at == null) return null;
  return h("time", { class: "rm-when", datetime: new Date(at).toISOString(), title: new Date(at).toLocaleString(language()), text: sentAgo(at) });
}

/** How long ago each message in `into` was sent is said again, as time goes by. */
export function drawTimes(into: HTMLElement) {
  for (const el of into.querySelectorAll<HTMLTimeElement>(".rm-when")) {
    const says = sentAgo(Date.parse(el.dateTime));
    if (el.textContent !== says) el.textContent = says;
  }
}

/** A question's own words again: `el` waits for the PC's yes. */
async function repeat(does: TurnDoes, turn: RemoteTurn, el?: HTMLButtonElement) {
  if (el) el.disabled = true;
  await does.again(turn).catch((err) => toast(whyOf(err)));
  if (el) el.disabled = false;
}

/** A message in the chat `chat`; `last`: the last question. */
export interface Shown {
  chat: string;
  turn: RemoteTurn;
  last: boolean;
  /** Nothing followed it. */
  bare: boolean;
}

/** What each question drawn is now, for the finger held on it. */
const questions = new WeakMap<HTMLElement, { s: Shown; does: TurnDoes }>();

/** Where a message goes. A question held grows a little, with what can be done to it. */
export function turnBox(): HTMLElement {
  const el = h("div");
  press(el, () => {}, () => {
    const now = questions.get(el);
    // The photos and files that went with it too.
    const parts = [...el.children].filter((c): c is HTMLElement => c.matches(".rm-files, .rm-bub"));
    if (!now || !parts.length) return;
    const { s: { turn, last }, does } = now;
    const choices: Choice[] = [
      ...(turn.text.trim() ? [{ icon: ICONS.copy, filled: true, text: t("Copy"), run: () => void writeClipboard(turn.text) }] : []),
      ...(turn.id && Now.phase === "open" ? [{ icon: ICONS.pencil, text: t("Edit"), run: () => does.edit(turn, last) }] : []),
    ];
    if (choices.length) lift(parts, choices, "rm-of-bub", turn.at == null ? "" : sentAgo(turn.at));
  });
  return el;
}

export function drawTurn(el: HTMLElement, s: Shown, does: TurnDoes) {
  const { turn, chat } = s;
  questions.delete(el);
  const made = turn.made?.length ? [madeCards(chat, turn.made, does.go)] : [];
  switch (turn.role) {
    case "user": return drawQuestion(el, s, does);
    case "note": return drawNote(el, turn, made, does);
    case "relay": return drawRelay(el, turn, does);
    case "card": return drawCard(el, s);
  }
  const retry = turn.id ? under(t("Retry"), ICONS.arrowClockwise, (btn) => void repeat(does, turn, btn)) : null;
  if (turn.failed) {
    el.className = "rm-failed";
    el.replaceChildren(svg(ICONS.warning, 17, { stroke: 1.8 }), h("span", { text: turn.text }), ...(retry ? [retry] : []));
    return;
  }
  el.className = "rm-said";
  const answer = h("div", { class: "reply rm-answer" });
  renderAnswer(answer, turn.text);
  const words = turn.text.trim() !== "";
  el.replaceChildren(...(words ? [answer] : []), ...made,
    ...(turn.warning ? [h("div", { class: "rm-warning", text: turn.warning })] : []),
    ...(turn.stopped ? [h("div", { class: "rm-note", text: t("Stopped") })] : []),
    ...(words || retry ? [h("div", { class: "rm-under" }, words ? copyButton(turn.text, "rm-copy", 17) : null, retry, sentWhen(turn.at))] : []));
}

function drawQuestion(el: HTMLElement, s: Shown, does: TurnDoes) {
  const { turn, last, bare } = s;
  questions.set(el, { s, does });
  el.className = "rm-asked";
  const said = h("div", { class: "rm-bub" });
  renderMarkdown(said, turn.text);
  // A mouse has nothing to hold: the last one's Edit is in sight there (remote.css).
  const acts = turn.id && last ? [h("div", { class: bare ? "rm-under" : "rm-under rm-mouse-only" },
    sentWhen(turn.at),
    under(t("Edit"), ICONS.pencil, () => does.edit(turn, last)),
    bare ? under(t("Retry"), ICONS.arrowClockwise, (btn) => void repeat(does, turn, btn)) : null)] : [];
  el.replaceChildren(...filesRow(turn.files, s.chat, does.go), ...(turn.text.trim() ? [said] : []), ...acts);
}

/** A line of Lumo's own: a thread that started, a file taken. */
function drawNote(el: HTMLElement, turn: RemoteTurn, made: HTMLElement[], does: TurnDoes) {
  el.className = turn.text ? "rm-line-note" : "rm-said";
  if (!turn.text) return el.replaceChildren(...made);
  const { to } = turn;
  el.replaceChildren(to
    ? h("button", { type: "button", onclick: () => does.go(`#/chat/${encodeURIComponent(to)}`) }, h("span", { text: turn.text }), svg(ICONS.chevronRight, 12, { stroke: 2.4 }))
    : h("span", { text: turn.text }), ...made);
}

/** What a member of a project says to another: in a few lines, all of it after a tap. */
function drawRelay(el: HTMLElement, turn: RemoteTurn, does: TurnDoes) {
  el.className = "rm-relay";
  const { to } = turn;
  const who = h("span", { class: "rm-relay-who" }, svg(ICONS.bubble, 14, { stroke: 1.8 }), h("span", { text: turn.who ?? "" }), to ? svg(ICONS.chevronRight, 12, { stroke: 2.4 }) : null);
  if (to) return el.replaceChildren(h("button", { type: "button", onclick: () => does.go(`#/chat/${encodeURIComponent(to)}`) }, who));
  const text = h("div", { class: "reply rm-answer" });
  renderAnswer(text, turn.text);
  const all = h("button", { type: "button", class: "rm-link", text: t("Show all") });
  all.addEventListener("click", () => el.classList.add("open"));
  el.classList.toggle("long", turn.text.length > 420 || turn.text.split("\n").length > 7);
  el.replaceChildren(who, text, all);
}

/** A question of the project for the user: a tap on an option answers it. */
function drawCard(el: HTMLElement, { chat, turn }: Shown) {
  const { options = [], chose } = turn.card ?? {};
  const open = chose === undefined;
  const may = open && Now.hello?.answers === true;
  el.className = open ? "rm-choose open" : "rm-choose";
  const list = h("div", { class: "rm-options", role: "radiogroup" });
  options.forEach((o, i) => {
    const btn = h("button", { type: "button", class: i === chose ? "rm-option on" : "rm-option", role: "radio", "aria-checked": String(i === chose) },
      h("span", {}, h("b", {}, h("span", { text: o.label }), o.best ? h("em", { text: t("Recommended") }) : null), o.about ? h("small", { text: o.about }) : null),
      h("i", { class: "rm-tick" }, svg(ICONS.check, 14, { stroke: 3 }))) as HTMLButtonElement;
    btn.disabled = !may;
    btn.addEventListener("click", async () => {
      list.classList.add("busy");
      btn.classList.add("on");
      try {
        await ask("choose", { chat, turn: turn.id, choice: i });
      } catch (err) {
        list.classList.remove("busy");
        btn.classList.remove("on");
        toast(whyOf(err));
      }
    });
    list.append(btn);
  });
  el.replaceChildren(h("span", { class: "rm-relay-who", text: turn.who ?? "" }), h("h2", { text: turn.text }), list,
    ...(open && !may && Now.hello ? [h("p", { class: "rm-note", text: t("Answer this one on the PC.") })] : []));
}
