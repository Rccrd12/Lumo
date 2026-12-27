// Lumo on another device: a full-screen page the PC serves (remote/src/server.rs),
// which a phone, a tablet or another computer opens in its browser or from its
// Home screen. The chats, the models and the agents stay on the PC: this page
// shows them and asks for them (link.ts). With the PC off, if the user wants it,
// it goes on by itself with the chats it keeps (sync.ts, alone.ts).
//
// One view at a time on a narrow screen; on a wide one the home stays beside
// the chat. The address says which: #/, #/new, #/chat/ID, #/request/ID,
// #/agent/ID, #/file/CHAT/ID, a file of that chat, and #/screen/ID, the chat
// with the PC's screen as big as the page.

import "../styles/01-base.css";
import "../styles/05-chat.css";
import "../styles/06-markdown.css";
import "../styles/16-context-card.css";
import "./remote.css";

import { h } from "../views/dom";
import { imagesFrom, webImagesOn } from "../views/rich/image";
import { language, t } from "../i18n/i18n";
import { buildAgent } from "./agent";
import { fromHere } from "./alone";
import { buildChat } from "./chat";
import { buildConnect } from "./connect";
import { AS_APP, IOS, IPAD, refreshNotifications, register } from "./device";
import { askKeys, barLeft, Hold } from "./bar";
import { covered, EARLY_MS, GONE_MS, heights, RISES_MS } from "./fit";
import { atWork, buildHome, type View } from "./home";
import { Kept } from "./kept";
import { asking, bytes, look, newDraft, Now, onBecame, onNow, onOpened, send, start } from "./link";
import { buildLock } from "./lock";
import { buildFile } from "./made";
import { openMenu } from "./menu";
import { buildRequest } from "./request";
import { renew } from "./renew";
import { back, become, go, here, onMoved, type Route, type Way } from "./route";
import { came, hearFingers, left as gone, step } from "./story";
import { beginAlone } from "./sync";
import { closeAll, eyes, field } from "./ui";
import { Vault } from "./vault";

/** The light on top: what counts most now (the island's colours). */
const LIGHT = { asks: "#f5a524", works: "#3b9eff", rest: "#ffd68c", away: "#6d6350" };

/** One view at a time (remote.css). */
const NARROW = matchMedia("(max-width: 899px)");
const CALM = matchMedia("(prefers-reduced-motion: reduce)");

const app = document.getElementById("lumo")!;
const glow = h("div", { class: "rm-glow" });
const side = h("div", { class: "rm-side" });
const main = h("div", { class: "rm-main" });
app.append(glow, side, main);

let home: View | null = null;
let homeField: ReturnType<typeof field> | null = null;
let chat: View | null = null;
let connect: View | null = null;
let lock: View | null = null;
let agent: View | null = null;
/** A request or a file, by its address: made for it, and gone with it. */
let single: { at: string; view: View } | null = null;
let words = "";
let light = "";

// This page asks no other site for a picture: the PC downloads it (web_image.rs).
imagesFrom(async (url, asked) => (await bytes("picture", { url, asked })).arrayBuffer());

/** Every view is written in the PC's language, with its images from the web or without: another one, and they are made again. */
function build() {
  const now = `${language()} ${webImagesOn()}`;
  if (words === now && home) return;
  chat?.rest?.();
  words = now;
  document.documentElement.lang = language();
  document.documentElement.dir = language() === "ar" ? "rtl" : "ltr";
  home = buildHome(go, openMenu);
  // On a narrow screen the field is on the home too: what is sent there opens a new chat.
  homeField = field({
    send(text, files) {
      go("#/new");
      send(null, text, newDraft(), undefined, files);
    },
  });
  home.el.append(homeField.el);
  // Deleted from its own page: back to the list, or a new one beside it.
  chat = buildChat(back, () => (NARROW.matches ? back() : go("#/new")), go);
  agent = buildAgent(back, go);
  connect = lock = null;
  leave();
  side.replaceChildren(home.el);
}

function leave() {
  single?.view.rest?.();
  single = null;
}

/** The view of the address `route`, made the first time it is asked. */
function one(route: Extract<Route, { name: "request" | "file" }>): View {
  if (single?.at !== location.hash) {
    leave();
    single = { at: location.hash, view: route.name === "file" ? buildFile(route.id, route.file, back) : buildRequest(route.id, back, openMenu, go) };
  }
  return single.view;
}

function draw() {
  build();
  const route = here();
  const locked = Now.phase === "away" && Vault.state() === "locked";
  const away = Now.phase === "away" && !fromHere();
  app.dataset.at = Now.phase === "connect" || locked ? "connect" : route.name;
  document.body.classList.toggle("away", away);
  // With the PC away, only what is written here.
  const own = Now.phase === "away" ? 0 : asking(Now.home);
  const works = Now.phase === "away" ? [...Kept.owns.values()].some((o) => o.writing) : Now.chat?.live != null || atWork(Now.home).length > 0;
  const mine = route.name === "agent" ? (Now.agent?.state === "waiting" ? LIGHT.asks : Now.agent?.state === "working" ? LIGHT.works : LIGHT.rest)
    : route.name === "file" ? LIGHT.rest
    : route.name === "chat" || route.name === "screen" ? (Now.chat?.live ? LIGHT.works : LIGHT.rest) : "";
  const shines = away ? LIGHT.away : mine ? mine : own ? LIGHT.asks : works ? LIGHT.works : LIGHT.rest;
  // Only when it changes: the whole page is styled again with it.
  if (light !== shines) app.style.setProperty("--light", (light = shines));
  if (Now.phase === "connect" || (route.name !== "chat" && route.name !== "screen")) chat?.rest?.();

  if (Now.phase === "connect") {
    connect ??= buildConnect();
    if (main.firstElementChild !== connect.el) main.replaceChildren(connect.el);
    return;
  }
  connect = null;
  if (locked) {
    lock ??= buildLock();
    if (main.firstElementChild !== lock.el) main.replaceChildren(lock.el);
    return;
  }
  lock = null;
  if (Now.phase === "opening" && !Now.home) {
    if (!main.querySelector(".rm-opening")) main.replaceChildren(h("div", { class: "rm-opening" }, eyes()));
    return;
  }
  home!.sync();
  homeField!.sync(away ? t("Write for later…") : t("Ask me anything…"), "");
  if (route.name !== "request" && route.name !== "file") leave();
  // On a narrow screen the view one comes back from stays as it was: it is seen leaving.
  if (route.name === "home" && NARROW.matches && main.firstElementChild) return;
  const view = route.name === "request" || route.name === "file" ? one(route) : route.name === "agent" ? agent! : chat!;
  if (main.firstElementChild !== view.el) main.replaceChildren(view.el);
  view.sync();
}

function moved(way: Way) {
  const route = here();
  const was = app.dataset.at;
  Now.draft = "";
  look(route.name === "chat" || route.name === "screen" || route.name === "file" ? route.id : null, route.name === "agent" ? route.id : null);
  if (way !== "still") closeAll();
  draw();
  if (was) follow(was, way);
}

const EASE = { duration: 360, easing: "cubic-bezier(0.22, 0.8, 0.24, 1)" };
let moving: Animation[] = [];

/** One view at a time: the next one comes in from its side as the one before leaves by the other. */
function follow(was: string, way: Way) {
  for (const a of moving) a.cancel();
  moving = [];
  app.classList.remove("moving");
  if (way === "still" || !NARROW.matches || CALM.matches) return;
  const to = (way === "in" ? 1 : -1) * (document.documentElement.dir === "rtl" ? -1 : 1);
  const comes = [{ transform: `translateX(${to * 100}%)` }, { transform: "none" }];
  const leaves = [{ transform: "none" }, { transform: `translateX(${to * -100}%)` }];
  const home = (at: string) => at === "home";
  // The screen grows where it is (remote.css).
  if (was === "screen" || app.dataset.at === "screen") return;
  if (home(was) === home(app.dataset.at!)) {
    moving = [main.animate([{ transform: `translateX(${to * 44}px)`, opacity: 0 }, { transform: "none", opacity: 1 }], { ...EASE, duration: 260 })];
    return;
  }
  app.classList.add("moving");
  moving = [side.animate(home(was) ? leaves : comes, EASE), main.animate(home(was) ? comes : leaves, EASE)];
  const [mine] = moving;
  mine.onfinish = () => {
    if (moving[0] === mine) app.classList.remove("moving");
  };
}

// One drawing a frame, whatever was said meanwhile.
let asked = false;
onNow(() => {
  void renew();
  if (asked) return;
  asked = true;
  // Not requestAnimationFrame: it waits for as long as the page is behind another.
  setTimeout(() => {
    asked = false;
    draw();
  }, 16);
});

// The first message of a new chat went: the page moves to that chat, if it is still on it.
onOpened((m, id) => {
  if (Now.chatId == null ? m.draft === Now.draft : m.draft === Now.chatId) become(`#/chat/${encodeURIComponent(id)}`);
});

// One begun here has another id on the PC now.
onBecame((id) => become(`#/chat/${encodeURIComponent(id)}`));

onMoved(moved);
NARROW.addEventListener("change", draw);
register(go);

// ── Its height ────────────────────────────────────────────────────────────────

const sight = window.visualViewport;
const root = document.documentElement;
const writes = () => document.activeElement?.matches("#lumo :is(textarea, input:not([type=file]))") === true;

/** Written with no keyboard on the screen: a real one is connected, and the cursor stays. */
let real = false;
/** It came up for the field that has the cursor now. */
let rose = false;
let bared: ReturnType<typeof setTimeout> | undefined;
/** The keyboard didn't come for the cursor: asked again from here, twice, before the cursor goes too. */
const RETRY_MS = [EARLY_MS, 1500];
let retries: ReturnType<typeof setTimeout>[] = [];

/**
 * iOS now and then takes the keyboard away and leaves the field its cursor,
 * back from the photos or another app: the bar with the arrows stays over the
 * field, and a tap there opens nothing. The cursor goes too.
 */
function noKeys(bare: boolean, unsure: boolean) {
  if (!bare && !unsure && writes()) {
    rose = true;
    real = unsettled = false;
    came();
  }
  if (bare && !real && IOS && !IPAD) {
    bared ??= setTimeout(() => {
      bared = undefined;
      // As it is now: a busy page hears late that the keyboard came.
      if (!room().bare) return;
      step("taken away");
      done();
    }, rose ? GONE_MS : Math.max(GONE_MS, RISES_MS - (performance.now() - since)));
  } else {
    clearTimeout(bared);
    bared = undefined;
  }
}

/** Since the page opened, or came back, no keyboard of its own was seen: iOS may still hold another app's. */
let unsettled = true;

/** The most in sight with nobody writing, by the width of the page: a phone is turned. */
const rests = new Map<number, number>();
let stays = false;
const left = barLeft(writes, () => {
  stays = true;
  fit();
});
/** Back from another app, or from a panel of iOS's own. */
const returned = () => {
  stays = false;
  unsettled = true;
  if (IOS && !document.hidden) left.back();
};

/**
 * What was in sight as the field took the cursor, with another app's keyboard
 * still counted: until iOS says something else, nothing tells whether this one came.
 */
let old = 0;
let taken = -Infinity;
/** When the keyboard was last asked by hand. */
let since = -Infinity;

const room = () => heights({
  iosApp: IOS && AS_APP,
  window: { width: window.innerWidth, height: window.innerHeight },
  screen: { width: screen.width, height: screen.height },
  sight: sight?.height ?? 0,
  writing: writes(),
  rest: rests.get(window.innerWidth) ?? 0,
  stays,
  old,
  early: performance.now() - taken < EARLY_MS,
});

function fit() {
  if (Hold.on) return;
  if (!writes() && !document.hidden) rests.set(window.innerWidth, Math.max(sight?.height ?? 0, rests.get(window.innerWidth) ?? 0));
  const { whole, page, keyboard, bare, unsure } = room();
  root.style.height = `${whole}px`;
  app.style.height = `${page}px`;
  // Not "typing": the chat's own dots bounce under that name (06-markdown.css).
  root.classList.toggle("keys-up", keyboard);
  // The field has the cursor and nothing to write with: a tap on it asks again (ui.ts).
  root.classList.toggle("no-keys", bare || unsure);
  step(`sight ${Math.round(sight?.height ?? 0)}/${whole}${unsure ? " old" : keyboard ? " keys" : ""}`);
  if (writes() && !unsure) old = 0;
  noKeys(bare, unsure);
  // Or another one is still counted, and would be taken for this page's.
  root.classList.toggle("unsettled", unsettled || (!writes() && covered(whole, sight?.height ?? 0)));
  window.scrollTo(0, 0);
}

/** Now, and once more when iOS has settled: it says the new size late. */
let settled: ReturnType<typeof setTimeout> | undefined;
function refit() {
  fit();
  clearTimeout(settled);
  settled = setTimeout(fit, 350);
}
Hold.over = refit;
for (const name of ["resize", "scroll"]) sight?.addEventListener(name, fit);
for (const name of ["resize", "orientationchange", "pageshow", "focus"]) window.addEventListener(name, refit);
for (const name of ["pageshow", "focus"]) window.addEventListener(name, returned);
document.addEventListener("keydown", () => {
  if (writes() && room().bare) real = true;
}, true);
// Something was written: the keyboard iOS counts is this page's, though it is as tall as the one before.
document.addEventListener("input", () => {
  if (!writes()) return;
  came();
  if (!old) return;
  old = 0;
  fit();
}, true);
// Not at once: iOS takes the cursor away in the middle of a tap, and a page that
// moved under the finger loses it.
for (const name of ["focusin", "focusout"]) document.addEventListener(name, () => setTimeout(refit));
// Not every time does iOS say that the keyboard went: with a cursor, it is looked at.
let looks: ReturnType<typeof setInterval> | undefined;
document.addEventListener("focusin", (e) => {
  rose = false;
  if (writes() && !Hold.retries) step("cursor");
  if (writes() && !Hold.retries) {
    since = performance.now();
    // From one field to another the keyboard is this page's own, and one asked again (bar.ts) is looked at as it was.
    if (!(e.relatedTarget as Element | null)?.matches(FIELD)) {
      const { height = 0 } = sight ?? {};
      old = covered(room().whole, height) ? height : 0;
      taken = since;
      if (old) setTimeout(fit, EARLY_MS + 20);
    }
    if (IOS && !IPAD) askAgain(document.activeElement as HTMLElement);
  }
  // Asked again: the wait of the time before would take it away as it comes up.
  clearTimeout(bared);
  bared = undefined;
  if (!IOS || IPAD || !writes()) return;
  clearInterval(looks);
  looks = setInterval(() => (writes() ? fit() : clearInterval(looks)), 1000);
});
/** Without another tap: iOS gives a field its keyboard also when the cursor comes from another one. */
function askAgain(area: HTMLElement) {
  for (const retry of retries) clearTimeout(retry);
  retries = RETRY_MS.map((ms) => setTimeout(() => {
    if (document.activeElement !== area || real || rose || Hold.on) return;
    const { bare, unsure } = room();
    if (!bare && !unsure) return;
    step("retry");
    Hold.retries = true;
    askKeys(area);
    Hold.retries = false;
  }, ms + 40));
}

document.addEventListener("visibilitychange", () => {
  step(document.hidden ? "hidden" : "shown");
  if (document.hidden) {
    gone();
    Hold.on = false;
  }
  // Another app's keyboard would be taken for the page's own.
  if (document.hidden && writes()) (document.activeElement as HTMLElement).blur();
  if (document.hidden) left.away();
  else returned();
  refit();
});

hearFingers();
document.addEventListener("focusout", (e) => {
  if (!Hold.retries && app.contains(e.target as Element)) step("no cursor");
});

// A tap beside the field closes the keyboard, as in any app: iOS leaves it up. A finger
// that scrolls doesn't, nor one on a button until it is pressed: the page would move under it.
const WRITING = ".rm-comp, .rm-find-in, .rm-name";
const FIELD = "textarea, input";
let touched: { x: number; y: number; at: number } | null = null;
let finger = false;
document.addEventListener("pointerdown", (e) => (finger = e.pointerType !== "mouse"), true);
// Nor does iOS close it as a finger lands on a button: Send and Rename went unheard,
// their button gone from under the finger with the keyboard.
document.addEventListener("mousedown", (e) => {
  if (finger && writes() && !(e.target as Element).closest(FIELD)) e.preventDefault();
});
const done = () => (document.activeElement as HTMLElement).blur();
document.addEventListener("touchstart", (e) => {
  const [one] = e.touches;
  touched = e.touches.length === 1 && writes() ? { x: one.clientX, y: one.clientY, at: e.timeStamp } : null;
}, { passive: true });
document.addEventListener("touchend", (e) => {
  const from = touched;
  const [one] = e.changedTouches;
  touched = null;
  if (!from || !writes() || e.timeStamp - from.at > 500 || Math.hypot(one.clientX - from.x, one.clientY - from.y) > 10) return;
  if (!(e.target as Element).closest(`${WRITING}, button, a, input`)) done();
}, { passive: true });
document.addEventListener("click", (e) => {
  const on = e.target as Element;
  // What it opened may have a field of its own by now.
  if (writes() && on.closest("button, a") && !on.closest(`${WRITING}, .rm-over`) && !document.activeElement!.closest(".rm-over, .rm-find")) done();
});

// An app is not zoomed: iOS asks it here too, not only in remote.html.
document.addEventListener("gesturestart", (e) => e.preventDefault());
// With a listener on it iOS shows what is pressed (:active).
document.addEventListener("touchstart", () => {}, { passive: true });

fit();
moved("still");
void beginAlone();
void start().then(refreshNotifications);
