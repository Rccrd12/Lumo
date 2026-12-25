// A chat on the page: its messages, its answer as it is written on the PC,
// and the field. A new one has Lumo's greeting in the messages' place.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { renderAnswer } from "../views/context-card";
import { copyButton, renderMarkdown } from "../views/markdown";
import type { RemoteFile, RemoteLive, RemoteModel, RemoteTurn } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { again, answers, fromHere, has, inPlaceOf, pick, stop as stopHere, writes } from "./alone";
import { HERE, type Outgoing } from "./keep";
import { Kept } from "./kept";
import { answerHere, ask, letWait, newDraft, Now, send, takeBack } from "./link";
import { hero, offerChoices, type View } from "./home";
import { pickModel } from "./models";
import { drop } from "./press";
import { buildScreen } from "./screen";
import { bar, dot, eyes, field, icon, keyed, readWhen, round, rowText, toast, whyOf } from "./ui";

const WAITS = N_("Goes when the PC is back");
const ON_THE_PC = N_("This model runs on the PC, which is off");
const NO_WORD = N_("The PC didn't answer");
/** This near its end, the chat follows what is written. */
const NEAR_PX = 90;

/** What the messages' place shows, each piece with its key. */
type Piece =
  | { kind: "turn"; key: string; turn: RemoteTurn }
  | { kind: "queued"; key: string; text: string; files: RemoteFile[]; next: boolean }
  /** `by`: who can answer it from here instead, `why` it isn't sent. */
  | { kind: "out"; key: string; text: string; files: RemoteFile[]; why: string; waits: boolean; by: RemoteModel | null; tried: boolean }
  /** Under what was said here: where it goes, or the question once more. */
  | { kind: "under"; key: string; again: boolean };

/** What went with a question: a picture small, any other file by its name. */
const filesRow = (files: readonly RemoteFile[] = []) => (files.length
  ? [h("div", { class: "rm-files" }, ...files.map((f) => (f.thumb
    ? h("img", { class: "rm-pic", src: f.thumb, alt: f.name, title: f.name })
    : h("span", {}, svg(ICONS.paperclip, 13, { stroke: 1.8 }), h("span", { text: f.name })))))]
  : []);

function drawTurn(el: HTMLElement, turn: RemoteTurn) {
  if (turn.role === "user") {
    el.className = "rm-asked";
    const said = h("div", { class: "rm-bub" });
    renderMarkdown(said, turn.text);
    el.replaceChildren(
      ...filesRow(turn.files),
      ...(turn.text.trim() ? [said] : []));
    return;
  }
  if (turn.failed) {
    el.className = "rm-failed";
    el.replaceChildren(svg(ICONS.warning, 17, { stroke: 1.8 }), h("span", { text: turn.text }));
    return;
  }
  el.className = "rm-said";
  const answer = h("div", { class: "reply rm-answer" });
  renderAnswer(answer, turn.text);
  el.replaceChildren(answer,
    ...(turn.warning ? [h("div", { class: "rm-warning", text: turn.warning })] : []),
    ...(turn.stopped ? [h("div", { class: "rm-note", text: t("Stopped") })] : []),
    ...(turn.text.trim() ? [h("div", { class: "rm-under" }, copyButton(turn.text, "rm-copy", 17))] : []));
}

/** `left`: the chat on the page was deleted from it. */
export function buildChat(back: () => void, left: () => void, go: (to: string) => void): View {
  // The bar: the chat's name and who answers it, which a tap changes.
  const name = h("b");
  const model = h("button", { class: "rm-model", type: "button" });
  const backBtn = round(icon.back(), t("Back"), back, "rm-round rm-back");
  const more = round(icon.more(), t("More"), () => {
    if (Now.chatId) offerChoices(Now.chatId, (choices) => drop(more, choices), left);
  });
  more.setAttribute("aria-haspopup", "menu");
  const greeting = hero();
  const pieces = h("div", { class: "rm-pieces" });
  // The answer being written: its text, and the eyes with what it is doing.
  const writing = h("div", { class: "reply rm-answer" });
  const doing = h("span");
  const at = h("div", { class: "rm-doing" }, eyes("small"), doing);
  const live = h("div", { class: "rm-said live" }, writing, at);
  const waits = h("button", { class: "rm-row hot", type: "button" });
  const gone = h("p", { class: "rm-empty" });
  const talk = h("div", { class: "rm-talk" }, greeting.el, gone, pieces, live, waits);
  const scroll = h("div", { class: "rm-scroll" }, talk);
  const toEnd = round(svg(ICONS.arrowDown, 18), t("To the end"), () => scroll.scrollTo({ top: scroll.scrollHeight, behavior: "smooth" }), "rm-to-end");

  // The PC's screen, while it is used for this chat.
  const watched = buildScreen(go);

  /** The model picked for a new chat. */
  let picked: RemoteModel | null = null;
  let shown: string | null = null;
  let wrote = "";
  let follows = true;
  let asks = "";

  const nowModel = () => (Now.chatId ? Now.chat?.model : picked ?? (fromHere() ? inPlaceOf(Now.home?.model ?? null) : Now.home?.model)) ?? null;
  /** Who can answer `m` from here, the PC away and its own model there. */
  const standsIn = (m: Outgoing) => (!fromHere() || m.waits || !has(m.chat) || m.files?.some((f) => !f.file.startsWith(HERE)) ? null : inPlaceOf(m.chat ? Kept.model(m.chat) : nowModel()));
  const input = field({
    send(text, files) {
      follows = true;
      if (Now.chatId) send(Now.chatId, text, undefined, undefined, files);
      else send(null, text, newDraft(), picked ?? undefined, files);
    },
    stop() {
      if (Now.chatId && writes(Now.chatId)) stopHere(Now.chatId);
      else if (Now.chatId) void ask("stop", { chat: Now.chatId }).catch((err) => toast(whyOf(err)));
    },
  });
  model.addEventListener("click", () => {
    const here = fromHere() || (Now.chatId != null && Kept.owns.has(Now.chatId));
    if (here ? !has(Now.chatId) : Now.phase !== "open") return;
    pickModel(nowModel(), (next) => {
      if (Now.chatId && here) pick(Now.chatId, next);
      else if (Now.chatId) void ask("model", { chat: Now.chatId, provider: next.provider, model: next.model, effort: next.effort }).catch((err) => toast(whyOf(err)));
      else {
        picked = next;
        sync();
      }
    });
  });
  waits.addEventListener("click", () => go(`#/request/${encodeURIComponent(asks)}`));
  let top = 0;
  scroll.addEventListener("scroll", () => {
    // The page turned, or something under it grew: only going up leaves the end.
    follows = scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop < NEAR_PX || (follows && scroll.scrollTop >= top);
    top = scroll.scrollTop;
    toEnd.hidden = follows;
  }, { passive: true });
  // A picture or a card that takes its height later, the keyboard coming up: the end stays in sight.
  new ResizeObserver(() => {
    if (follows) scroll.scrollTop = scroll.scrollHeight;
  }).observe(talk);
  new ResizeObserver(() => {
    if (follows) scroll.scrollTop = scroll.scrollHeight;
  }).observe(scroll);

  function drawLive(now: RemoteLive | null) {
    live.hidden = !now;
    if (!now) {
      if (wrote) writing.replaceChildren();
      wrote = "";
      return;
    }
    if (now.text !== wrote) {
      wrote = now.text;
      renderAnswer(writing, now.text, { streaming: true });
    }
    writing.hidden = !now.text;
    const words = now.stopping ? t("Stopping…") : now.label;
    if (doing.textContent !== words) doing.textContent = words;
  }

  function sync() {
    const id = Now.chatId;
    if (id !== shown) {
      // Another chat, or a new one: from its end.
      follows = true;
      picked = null;
      shown = id;
      wrote = "";
    }
    const chat = Now.chat;
    const mine = id && Now.phase === "away" ? Kept.owns.get(id) : undefined;
    const list: Piece[] = [
      ...(chat?.turns ?? []).map((turn, i): Piece => ({ kind: "turn", key: `${id} ${i} ${turn.role}`, turn })),
      ...(chat?.queued ?? []).map((q, i): Piece => ({ kind: "queued", key: `queued ${i}`, text: q.text, files: q.files ?? [], next: q.next === true })),
      ...(mine?.turns.length && !mine.writing ? [{ kind: "under", key: "under", again: mine.failed != null } satisfies Piece] : []),
      ...Now.outbox.filter((m) => (id ? m.chat === id || m.draft === id : m.chat == null && m.draft === Now.draft))
        .map((m): Piece => ({ kind: "out", key: m.key, text: m.text, files: (m.files ?? []).map((f) => ({ name: f.name, ...(f.thumb ? { thumb: f.thumb } : {}) })), why: m.why ?? "", waits: Now.phase === "away", by: m.why ? null : standsIn(m), tried: m.tried === true })),
    ];
    const isNew = !id && !list.length;
    greeting.el.hidden = !isNew;
    if (isNew) greeting.sync();
    gone.hidden = !Now.gone;
    if (Now.gone) gone.textContent = t("This chat is no longer there.");
    const title = chat?.title || (id ? Now.home?.chats.find((c) => c.id === id)?.title || t("Chat") : t("New chat"));
    if (name.textContent !== title) name.textContent = title;
    const on = nowModel();
    const elsewhere = fromHere() && !answers(on);
    const says = on ? [on.name, elsewhere ? t("runs on the PC") : on.effortName, fromHere() && !elsewhere ? t("from here") : ""].filter(Boolean).join(" · ") : "";
    const shows = on ? `${on.color} ${says}` : "";
    model.hidden = !on;
    if (model.dataset.shows !== shows) {
      model.dataset.shows = shows;
      model.replaceChildren(...(on ? [dot(on.color), h("span", { text: says }), icon.down()] : []));
    }
    keyed<Piece>(pieces, list, (p) => p.key, () => h("div"), (el, p) => {
      if (p.kind === "turn") return drawTurn(el, p.turn);
      if (p.kind === "under") {
        el.className = "rm-under-here";
        const once = h("button", { type: "button", class: "rm-link", text: t("Try again"), onclick: () => again(Now.chatId!) });
        return el.replaceChildren(p.again ? once : h("div", { class: "rm-note", text: t("It goes to the PC when it is back") }));
      }
      el.className = "rm-asked later";
      const said = [...filesRow(p.files), ...(p.text ? [h("div", { class: "rm-bub", text: p.text })] : [])];
      if (p.kind === "queued") return el.replaceChildren(...said, h("div", { class: "rm-wait" }, icon.clock(), h("span", { text: readWhen(p.next) })));
      if (p.why) {
        const drop = h("button", { type: "button", class: "rm-link", text: t("Remove"), onclick: () => takeBack(p.key) });
        return el.replaceChildren(...said, h("div", { class: "rm-wait bad" }, h("span", { text: p.why }), drop));
      }
      if (p.by) {
        const { key, by } = p;
        const mine = () => Now.outbox.find((m) => m.key === key);
        const card = h("div", { class: "rm-choice" }, h("b", { text: t(p.tried ? NO_WORD : ON_THE_PC) }),
          h("button", { type: "button", class: "rm-bt yes", text: t("Answer now with {model}", { model: by.name }), onclick: () => {
            const m = mine();
            if (m) answerHere(m, by);
          } }),
          h("button", { type: "button", class: "rm-more", text: t("Wait for the PC"), onclick: () => {
            const m = mine();
            if (m) letWait(m);
          } }));
        el.className = "rm-asked choosing";
        return el.replaceChildren(...said, card);
      }
      el.replaceChildren(...said, ...(p.waits ? [h("div", { class: "rm-wait" }, icon.clock(), h("span", { text: t(WAITS) }))] : []));
    });
    const here = id != null && writes(id);
    drawLive(Now.phase === "away" && !here ? null : chat?.live ?? null);
    watched.sync(chat);
    const works = !watched.el.hidden;
    // Its own request: answered from here, one tap away.
    const request = id && Now.phase === "open" ? Now.home?.requests.find((r) => r.chat === id) : undefined;
    waits.hidden = !request;
    if (request && asks !== request.id) {
      asks = request.id;
      waits.replaceChildren(dot("#f5a524"), rowText(request.title, "", [request.tool, request.command].filter(Boolean).join(" · "), !request.email), h("span", { class: "rm-go", text: t("View") }));
    }
    more.classList.toggle("none", !id || Now.gone);
    input.el.hidden = Now.gone;
    input.sync(Now.phase === "away" && !fromHere() ? t("Write for later…") : isNew ? t("Ask me anything…") : works ? t("Write while it works…") : t("Go on…"), chat?.live && !works && (Now.phase === "open" || here) ? (chat.live.stopping ? "stopping" : "stop") : "");
    if (follows) scroll.scrollTop = scroll.scrollHeight;
    toEnd.hidden = follows;
  }

  const el = h("section", { class: "rm-chat" },
    bar(backBtn, h("div", { class: "rm-title" }, name, model), more),
    watched.el, scroll, h("div", { class: "rm-end" }, toEnd), input.el);
  // On a computer a file is dropped anywhere on the chat.
  el.addEventListener("dragover", (e) => {
    if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
  });
  el.addEventListener("drop", (e) => {
    if (!e.dataTransfer?.files.length) return;
    e.preventDefault();
    if (!Now.gone) input.take(e.dataTransfer.files);
  });
  return { el, sync, rest: watched.rest };
}
