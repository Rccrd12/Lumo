// Lumo on another device: a full-screen page the PC serves (remote/src/server.rs),
// which a phone, a tablet or another computer opens in its browser or from its
// Home screen. The chats, the models and the agents stay on the PC: this page
// shows them and asks for them (link.ts). With the PC off, if the user wants it,
// it goes on by itself with the chats it keeps (sync.ts, alone.ts).
//
// One view at a time on a narrow screen; on a wide one the home stays beside
// the chat. The address says which: #/, #/new, #/chat/ID, #/request/ID, and
// #/screen/ID, the chat with the PC's screen as big as the page.

import "../styles/01-base.css";
import "../styles/05-chat.css";
import "../styles/06-markdown.css";
import "../styles/16-context-card.css";
import "./remote.css";

import { h } from "../views/dom";
import { language, t } from "../i18n/i18n";
import { fromHere } from "./alone";
import { buildChat } from "./chat";
import { buildConnect } from "./connect";
import { AS_APP, IOS, refreshNotifications, register } from "./device";
import { heights } from "./fit";
import { buildHome, type View } from "./home";
import { look, newDraft, Now, onBecame, onNow, onOpened, send, start } from "./link";
import { Kept } from "./kept";
import { buildLock } from "./lock";
import { openMenu } from "./menu";
import { buildRequest } from "./request";
import { back, become, go, here, onMoved, type Way } from "./route";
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
let request: { id: string; view: View } | null = null;
let words = "";
let light = "";

/** Every view is written in the PC's language: another one, and they are made again. */
function build() {
  if (words === language() && home) return;
  chat?.rest?.();
  words = language();
  document.documentElement.lang = words;
  document.documentElement.dir = words === "ar" ? "rtl" : "ltr";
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
  connect = lock = null;
  request = null;
  side.replaceChildren(home.el);
}

function draw() {
  build();
  const route = here();
  const locked = Now.phase === "away" && Vault.state() === "locked";
  app.dataset.at = Now.phase === "connect" || locked ? "connect" : route.name;
  document.body.classList.toggle("away", Now.phase === "away" && !fromHere());
  const own = Now.home?.requests.length ?? 0;
  // With the PC away, only what is written here.
  const works = Now.phase === "away" ? [...Kept.owns.values()].some((o) => o.writing) : Now.chat?.live != null || Now.home?.chats.some((c) => c.dot === "working") || (Now.home?.working.length ?? 0) > 0;
  const shines = Now.phase === "away" && !fromHere() ? LIGHT.away : route.name === "chat" || route.name === "screen" ? (Now.chat?.live ? LIGHT.works : LIGHT.rest) : own && Now.phase !== "away" ? LIGHT.asks : works ? LIGHT.works : LIGHT.rest;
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
  homeField!.sync(Now.phase === "away" && !fromHere() ? t("Write for later…") : t("Ask me anything…"), "");
  if (route.name !== "request") request = null;
  // On a narrow screen the view one comes back from stays as it was: it is seen leaving.
  if (route.name === "home" && NARROW.matches && main.firstElementChild) return;
  let view: View;
  if (route.name === "request") {
    if (request?.id !== route.id) request = { id: route.id, view: buildRequest(route.id, back, openMenu) };
    view = request.view;
  } else view = chat!;
  if (main.firstElementChild !== view.el) main.replaceChildren(view.el);
  view.sync();
}

function moved(way: Way) {
  const route = here();
  const was = app.dataset.at;
  Now.draft = "";
  look(route.name === "chat" || route.name === "screen" ? route.id : null);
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

function fit() {
  const { whole, page, keyboard } = heights({
    iosApp: IOS && AS_APP,
    window: { width: window.innerWidth, height: window.innerHeight },
    screen: { width: screen.width, height: screen.height },
    sight: sight?.height ?? 0,
    writing: writes(),
  });
  root.style.height = `${whole}px`;
  app.style.height = `${page}px`;
  root.classList.toggle("typing", keyboard);
  window.scrollTo(0, 0);
}

/** Now, and once more when iOS has settled: it says the new size late. */
let settled: ReturnType<typeof setTimeout> | undefined;
function refit() {
  fit();
  clearTimeout(settled);
  settled = setTimeout(fit, 350);
}
for (const name of ["resize", "scroll"]) sight?.addEventListener(name, fit);
for (const name of ["resize", "orientationchange", "pageshow", "focus"]) window.addEventListener(name, refit);
for (const name of ["focusin", "focusout"]) document.addEventListener(name, refit);
document.addEventListener("visibilitychange", () => {
  // Another app's keyboard would be taken for the page's own.
  if (document.hidden && writes()) (document.activeElement as HTMLElement).blur();
  refit();
});

// An app is not zoomed: iOS asks it here too, not only in remote.html.
document.addEventListener("gesturestart", (e) => e.preventDefault());
// With a listener on it iOS shows what is pressed (:active).
document.addEventListener("touchstart", () => {}, { passive: true });

fit();
moved("still");
void beginAlone();
void start().then(refreshNotifications);
