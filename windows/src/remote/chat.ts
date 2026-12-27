// A chat on the page: its messages, its answer as it is written on the PC,
// and the field. A new one has Lumo's greeting in the messages' place; one of
// a project has the project's other chats over it, and one whose AI follows a
// plan the step it is at.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { renderAnswer } from "../views/context-card";
import { Ink, inkWorks, QUIET } from "../views/ink";
import { isProjectChat } from "../core/chat-files";
import type { ChatPermissions } from "../core/chats";
import { asksLess, withPermissionMode } from "../core/providers";
import type { RemoteChat, RemoteFile, RemoteModel, RemotePlan, RemoteProject, RemoteTurn } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { again, answers, fromHere, has, inPlaceOf, pick, stop as stopHere, writes } from "./alone";
import { HERE, type Outgoing } from "./keep";
import { Kept } from "./kept";
import { answerHere, ask, letWait, newDraft, Now, send, takeBack } from "./link";
import { hero, offerChoices, type View } from "./home";
import { pickModel } from "./models";
import { modeName, modeOf, pickMode } from "./permissions";
import { confirming } from "./device";
import { drop } from "./press";
import { buildAsk } from "./request";
import { become } from "./route";
import { buildScreen } from "./screen";
import { followEnd } from "./follow";
import { filesRow } from "./made";
import { drawTimes, drawTurn, turnBox, type TurnDoes } from "./turns";
import { bar, dot, eyes, field, icon, keyed, planList, planRing, readWhen, redraw, round, sheet, toast, whyOf } from "./ui";

const WAITS = N_("Goes when the PC is back");
const ON_THE_PC = N_("This model runs on the PC, which is off");
const NO_WORD = N_("The PC didn't answer");
/** "3 min ago" under the messages is said again this often. */
const TIMES_MS = 30_000;

/** What the messages' place shows, each piece with its key. */
type Piece =
  | { kind: "turn"; key: string; chat: string; turn: RemoteTurn; last: boolean; bare: boolean }
  | { kind: "queued"; key: string; text: string; files: RemoteFile[]; next: boolean }
  /** `by`: who can answer it from here instead, `why` it isn't sent. */
  | { kind: "out"; key: string; text: string; files: RemoteFile[]; why: string; waits: boolean; by: RemoteModel | null; tried: boolean }
  /** Under what was said here: where it goes, or the question once more. */
  | { kind: "under"; key: string; again: boolean };

/** Every step of a plan done: it leaves the chat once the answer is over, and More has it. */
const over = (plan: RemotePlan) => plan.every((s) => s.status === "done");
/** The step to name: the one under way, else the next, else the last. */
const stepOf = (plan: RemotePlan) => (plan.find((s) => s.status === "active") ?? plan.find((s) => s.status === "pending") ?? plan[plan.length - 1]).text;

interface Rail {
  el: HTMLElement;
  /** `plan`: what the chat's AI follows now, or none. */
  sync(chat: string | null, project: RemoteProject | undefined, plan: RemotePlan): void;
  /** All the steps of the plan, moving on as it does. */
  open(plan: RemotePlan): void;
}

/** Over the messages: the chats of the project `chat` is in, its coordinator's and its threads', and the plan. */
function buildRail(): Rail {
  const row = h("div", { class: "rm-members", role: "tablist" });
  const ring = planRing();
  const planned = h("button", { type: "button", class: "rm-planned" }, ring.el);
  const el = h("div", { class: "rm-rail" }, row, planned);
  /** The project's chats start with this: going from one to another, its row stays. */
  let of = "";
  let shown: RemotePlan = [];
  /** The steps in the sheet, while it is open. */
  const steps = h("div");
  const open = (plan: RemotePlan) => {
    steps.replaceChildren(planList(plan));
    sheet(t("The plan"), steps, t("Done"));
  };
  planned.addEventListener("click", () => open(shown));
  return {
    el,
    open,
    sync(chat, project, plan) {
      const own = chat && isProjectChat(chat) ? chat.slice(0, chat.lastIndexOf("-") + 1) : "";
      if (own !== of) {
        of = own;
        keyed<Member>(row, [], (m) => m.chat, () => h("button"), () => {});
      }
      if (project) {
        keyed<Member>(row, project.members, (m) => m.chat, (m) => {
          const btn = h("button", { type: "button", role: "tab" });
          btn.addEventListener("click", () => {
            if (Now.chatId !== m.chat) become(`#/chat/${encodeURIComponent(m.chat)}`);
          });
          return btn;
        }, (btn, m) => {
          btn.className = `rm-member ${m.state}`;
          btn.replaceChildren(m.state === "done" ? svg(ICONS.check, 12, { stroke: 3 }) : dot(m.state === "waiting" ? "#f5a524" : m.state === "failed" ? "#f4505e" : m.color), h("span", {}, h("b", { text: m.name }), h("small", { text: m.line })));
        });
      }
      [...row.children].forEach((btn, i) => {
        const on = project?.members[i] ? project.members[i].chat === chat : btn.classList.contains("on");
        if (on && !btn.classList.contains("on")) requestAnimationFrame(() => btn.scrollIntoView({ block: "nearest", inline: "center", behavior: "smooth" }));
        btn.classList.toggle("on", on);
        btn.setAttribute("aria-selected", String(on));
      });
      if (steps.isConnected && plan.length && JSON.stringify(plan) !== JSON.stringify(shown)) steps.replaceChildren(planList(plan));
      shown = plan;
      planned.hidden = !plan.length;
      if (plan.length) {
        const done = plan.filter((s) => s.status === "done").length;
        ring.set(done, plan.length);
        redraw(ring.el, h("b", { text: t("{done} of {total}", { done, total: plan.length }) }), h("span", { text: stepOf(plan) }), icon.next());
      }
      row.hidden = !of || !row.children.length;
      el.hidden = row.hidden && !plan.length;
    },
  };
}
type Member = RemoteProject["members"][number];

/** `left`: the chat on the page was deleted from it. */
export function buildChat(back: () => void, left: () => void, go: (to: string) => void): View {
  // The bar: the chat's name and who answers it, which a tap changes.
  const name = h("b");
  const model = h("button", { class: "rm-model", type: "button" });
  const backBtn = round(icon.back(), t("Back"), back, "rm-round rm-back");
  const more = round(icon.more(), t("More"), () => {
    const plan = Now.chat?.plan ?? [];
    if (Now.chatId) offerChoices(Now.chatId, (choices) => drop(more, [...(plan.length ? [{ icon: ICONS.checkCircle, text: t("The plan"), run: () => rail.open(plan) }] : []), ...choices]), left);
  });
  more.setAttribute("aria-haspopup", "menu");
  const greeting = hero();
  const pieces = h("div", { class: "rm-pieces" });
  // The answer being written: its text, and the eyes with what it is doing.
  const writing = h("div", { class: "reply rm-answer" });
  const doing = h("span", { class: "rm-wave" });
  const at = h("div", { class: "rm-doing" }, eyes("small"), doing);
  const live = h("div", { class: "rm-said live" }, writing, at);
  // Its own request, answered here: the whole of it, and its buttons under it.
  const asks = buildAsk("h2", () => {}, go);
  const asked = h("div", { class: "rm-asks", role: "group" }, asks.title, asks.body, asks.answers);
  const gone = h("p", { class: "rm-empty" });
  const talk = h("div", { class: "rm-talk" }, greeting.el, gone, pieces, live, asked);
  const scroll = h("div", { class: "rm-scroll" }, talk);
  const toEnd = round(svg(ICONS.arrowDown, 18), t("To the end"), () => scroll.scrollTo({ top: scroll.scrollHeight, behavior: "smooth" }), "rm-to-end");

  // The PC's screen, while it is used for this chat.
  const watched = buildScreen(go);
  const rail = buildRail();
  // In the field's place, where only the project's coordinator is written to.
  const locked = h("p", { class: "rm-locked" });

  /** The model picked for a new chat. */
  let picked: RemoteModel | null = null;
  /** What a new chat may do without asking, picked here: the PC keeps it under the id the chat will have. */
  let begun: { chat: string; permissions: ChatPermissions } | null = null;
  let shown: string | null = null;
  /**
   * The answer being written, uncovered at a steady pace as on the PC
   * (views/ink.ts); it goes on in the finished answer until all of it shows.
   */
  let ink: Ink | null = null;
  /** The chat was here before its answer's first words: they are written from the start. */
  let early = false;
  /** The last message while the answer had no words yet; null when none is awaited. */
  let before: RemoteTurn | null = null;
  /** The text the answer stopped at, the wait before it counts as a pause, and whether it does. */
  let lulled: string | null = null;
  let lullTimer: ReturnType<typeof setTimeout> | undefined;
  let idle = false;
  /** The chat as it was when the PC last said nothing of it: kept here, or before the page was put away. */
  let stale: RemoteChat | null = null;
  const unsure = () => {
    early = false;
    stale = Now.chat;
  };
  let wrote = "";
  const end = followEnd(scroll, (away) => (toEnd.hidden = !away));
  /** Another view had the page: the chat comes back where it was. */
  let away = false;

  const does: TurnDoes = {
    go,
    async again(turn, text) {
      await ask("again", { chat: Now.chatId, turn: turn.id, was: turn.text, ...(text === undefined ? {} : { text }) });
      end.hold();
    },
    edit(turn, last) {
      const chat = Now.chatId;
      input.edit(turn.text, last ? "" : t("What comes after it goes."), (text) => {
        const mine = Now.chatId === chat;
        void (mine ? does.again(turn, text) : Promise.resolve()).catch((err) => {
          toast(whyOf(err));
          // Not taken: the words are not lost.
          if (Now.chatId === chat) input.put(text);
        });
      });
    },
  };

  const nowModel = () => (Now.chatId ? Now.chat?.model : picked ?? (fromHere() ? inPlaceOf(Now.home?.model ?? null) : Now.home?.model)) ?? null;
  const nowPermissions = () => (Now.chatId ? Now.chat?.permissions : begun?.permissions ?? Now.home?.permissions);
  /** Answered from here it uses nothing of the PC's: there is nothing to allow. */
  const nowMode = () => (fromHere() ? null : modeOf(nowModel()?.provider, nowPermissions()));
  /** Who can answer `m` from here, the PC away and its own model there. */
  const standsIn = (m: Outgoing) => (!fromHere() || m.waits || !has(m.chat) || m.files?.some((f) => !f.file.startsWith(HERE)) ? null : inPlaceOf(m.chat ? Kept.model(m.chat) : nowModel()));
  const input = field({
    send(text, files) {
      end.hold();
      if (Now.chatId) send(Now.chatId, text, undefined, undefined, files);
      else {
        const mode = begun && nowMode();
        send(null, text, newDraft(), picked ?? undefined, files, mode ? { as: begun!.chat, mode } : undefined);
      }
    },
    modes() {
      const [id, provider, mode, own] = [Now.chatId, nowModel()?.provider, nowMode(), begun];
      if (!provider || !mode) return;
      if (Now.phase !== "open") return toast(t("The PC doesn't answer."));
      const chat = id ?? own?.chat ?? "";
      pickMode(provider, mode, async (next) => {
        const said = await confirming(asksLess(next), chat, `mode ${next}`, (proof) => ask<{ chat: string }>("mode", { chat, provider, mode: next, proof }));
        const now = nowPermissions();
        if (id || Now.chatId || !now) return;
        begun = { chat: said.chat, permissions: withPermissionMode(now, provider, next) };
        sync();
      });
    },
    stop() {
      if (Now.chatId && writes(Now.chatId)) stopHere(Now.chatId);
      else if (Now.chatId) void ask("stop", { chat: Now.chatId }).catch((err) => toast(whyOf(err)));
    },
  });
  model.addEventListener("click", () => {
    const here = fromHere() || (Now.chatId != null && Kept.owns.has(Now.chatId));
    if (here ? !has(Now.chatId) : Now.phase !== "open") return;
    pickModel(nowModel(), Now.chatId, (next) => {
      if (Now.chatId && here) pick(Now.chatId, next);
      else if (Now.chatId) void ask("model", { chat: Now.chatId, provider: next.provider, model: next.model, effort: next.effort }).catch((err) => toast(whyOf(err)));
      else {
        picked = next;
        sync();
      }
    });
  });
  // A picture or a card that takes its height later, the keyboard coming up: the end stays in sight.
  const grown = new ResizeObserver(() => end.keep());
  grown.observe(talk);
  grown.observe(scroll);

  function dropInk() {
    ink?.stop();
    ink = null;
  }

  /** The answer being written, `heard` while who writes it is; `turns`: the messages before it, already on the page. */
  function drawLive(chat: RemoteChat | null, turns: RemoteTurn[], heard: boolean) {
    const now = heard ? chat?.live ?? null : null;
    if (!now?.text) {
      // Just finished: what isn't uncovered yet goes on in its place among the messages.
      const last = turns[turns.length - 1];
      const into = last?.role === "assistant" && !last.failed ? pieces.children[turns.length - 1]?.querySelector<HTMLElement>(".rm-answer") : null;
      // What comes with its end is written on too, even the whole of it: a short answer, or a PC slow to say it.
      if (!ink && into && early && before && (last.at !== before.at || last.text !== before.text) && chat && !chat.live && inkWorks()) ink = new Ink(() => {});
      if (into && ink && (ink.behind || (wrote && last.text.length > wrote.length))) {
        ink.update(last.text, true);
        if (ink.target !== into) ink.mount(into, (el, words) => renderAnswer(el, words, { streaming: words.length < last.text.length }));
      } else dropInk();
      if (wrote) writing.replaceChildren();
      wrote = "";
      before = (now && last) || null;
      if (chat && chat !== stale) early = Now.phase === "open" || fromHere();
    } else if (!inkWorks()) {
      if (now.text !== wrote) renderAnswer(writing, now.text, { streaming: true });
      wrote = now.text;
    } else {
      if (!ink || !wrote) {
        dropInk();
        ink = new Ink((el, words) => renderAnswer(el, words, { streaming: true }));
      }
      before = null;
      ink.update(now.text);
      // Gone back to its tools: its last word is whole.
      if (now.label) ink.pause();
      if (!wrote) {
        // Already under way when the chat was opened: as far as it got, at once.
        if (!early) ink.skip();
        ink.mount(writing);
      }
      wrote = now.text;
    }
    live.hidden = !now;
    lull(now && !now.label && !now.stopping ? now.text : null);
    if (!now) return;
    writing.hidden = !now.text;
    const words = now.stopping ? t("Stopping…") : now.label || (idle ? t("Thinking…") : "");
    if (doing.textContent !== words) doing.textContent = words;
  }

  /**
   * The answer writes and has stopped at `text`, with nothing said of what it
   * does (not every AI says that it prepares a tool): after a moment it is
   * thinking, and the eyes are never left with no words. null: that is said.
   */
  function lull(text: string | null) {
    if (text === lulled) return;
    lulled = text;
    idle = false;
    clearTimeout(lullTimer);
    if (text === null) return;
    lullTimer = setTimeout(() => {
      idle = true;
      doing.textContent = t("Thinking…");
    }, QUIET);
  }

  function sync() {
    const id = Now.chatId;
    if (id !== shown) {
      // Another chat, or a new one: from its end.
      end.hold();
      picked = null;
      begun = null;
      shown = id;
      dropInk();
      writing.replaceChildren();
      wrote = "";
      unsure();
      input.leave();
    } else if (away) end.back();
    away = false;
    const chat = Now.chat;
    const mine = id && Now.phase === "away" ? Kept.owns.get(id) : undefined;
    const turns = chat?.turns ?? [];
    const lastAsked = turns.reduce((at, turn, i) => (turn.role === "user" ? i : at), -1);
    const list: Piece[] = [
      ...turns.map((turn, i): Piece => ({ kind: "turn", key: `${id} ${i} ${turn.role}`, chat: chat!.id, turn, last: i === lastAsked, bare: i === turns.length - 1 })),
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
    const title = chat?.title || (id ? Now.home?.[isProjectChat(id) ? "projects" : "chats"].find((c) => c.id === id)?.title || t("Chat") : t("New chat"));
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
    keyed<Piece>(pieces, list, (p) => p.key, (p) => (p.kind === "turn" ? turnBox() : h("div")), (el, p) => {
      if (p.kind === "turn") return drawTurn(el, p, does);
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
    drawLive(chat, turns, Now.phase !== "away" || here);
    drawTimes(pieces);
    watched.sync(chat);
    const works = !watched.el.hidden;
    // Over the PC's screen its own steps are in sight already.
    const plan = chat?.project?.plan ?? chat?.plan ?? [];
    rail.sync(id, chat?.project, works || (!chat?.project && !chat?.live && over(plan)) ? [] : plan);
    const request = id && Now.phase === "open" ? Now.home?.requests.find((r) => r.chat === id) : undefined;
    asked.hidden = !request;
    asks.sync(request ?? null);
    more.classList.toggle("none", !id || Now.gone);
    const no = chat?.project?.locked ?? "";
    locked.hidden = !no || Now.gone;
    if (locked.textContent !== no) locked.textContent = no;
    input.el.hidden = Now.gone || no !== "";
    const mode = nowMode();
    input.guard(mode && { name: modeName(on!.provider, mode), lit: mode !== "default" });
    input.sync(Now.phase === "away" && !fromHere() ? t("Write for later…") : isNew ? t("Ask me anything…") : works ? t("Write while it works…") : t("Go on…"), chat?.live && !works && (Now.phase === "open" || here) ? (chat.live.stopping ? "stopping" : "stop") : "");
    end.keep();
  }

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) unsure();
  });
  setInterval(() => {
    if (pieces.isConnected && !document.hidden) drawTimes(pieces);
  }, TIMES_MS);
  const el = h("section", { class: "rm-chat" },
    bar(backBtn, h("div", { class: "rm-title" }, name, model), more),
    rail.el, watched.el, scroll, h("div", { class: "rm-end" }, toEnd), locked, input.el);
  // On a computer a file is dropped anywhere on the chat.
  el.addEventListener("dragover", (e) => {
    if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
  });
  el.addEventListener("drop", (e) => {
    if (!e.dataTransfer?.files.length) return;
    e.preventDefault();
    if (!Now.gone) input.take(e.dataTransfer.files);
  });
  return {
    el,
    sync,
    rest() {
      away = true;
      watched.rest();
    },
  };
}
