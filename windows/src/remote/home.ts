// The page's home: Lumo, who waits for the user, who is at work, and the same
// chats as on the PC. On a wide screen it stays beside the chat.

import { h } from "../views/dom";
import { ICONS } from "../views/icons";
import { chatWhen } from "../core/chat-dates";
import { NAME_CHARS } from "../core/chats";
import type { RemoteChatRow, RemoteRequest, RemoteWork } from "../core/remote";
import { N_, language, t, tn } from "../i18n/i18n";
import { fromHere, stop } from "./alone";
import { Keep, type Outgoing } from "./keep";
import { Kept } from "./kept";
import { ask, Now, removeChat, takeBack, told } from "./link";
import { type Choice, lift, press } from "./press";
import { bar, dot, eyes, icon, keyed, label, round, rowText, sheet, toast, whyOf } from "./ui";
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
const when = (at: number) => (Date.now() - at < 60_000 ? t("now") : chatWhen(at));

/** The words under the greeting: what counts most now. */
function headline(): { title: string; line: string } {
  if (Now.phase === "away" && !fromHere()) {
    const at = Keep.seen();
    return { title: t("The PC doesn't answer"), line: at ? t("Last heard at {time}", { time: lastSeen(at) }) : t("It may be off or asleep.") };
  }
  const name = Now.hello?.user || Keep.known()?.user || "";
  const waiting = Now.home?.requests.length ?? 0;
  const working = (Now.home?.working.length ?? 0) + (Now.home?.chats.filter((c) => c.dot === "working").length ?? 0);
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

/** A chat's name in a field, with the old one ready to be written over. */
function rename(id: string) {
  const name = h("input", { type: "text", class: "rm-name-in", maxlength: String(NAME_CHARS), enterkeyhint: "done", autocomplete: "off", "aria-label": t("Name") }) as HTMLInputElement;
  name.value = Now.home?.chats.find((c) => c.id === id)?.title ?? (Now.chat?.id === id ? Now.chat.title : "");
  const yes = h("button", { type: "submit", class: "rm-bt yes", text: t("Rename") }) as HTMLButtonElement;
  const form = h("form", { class: "rm-name" }, name, yes);
  const { close } = sheet(t("Rename this chat"), form);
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

/** What can be done to a chat, the same as its row in Past chats on the PC; `gone`: the one on the page was deleted. */
export function offerChoices(id: string, show: (choices: Choice[]) => void, gone: () => void) {
  if (Now.phase !== "open") {
    // One begun here is this device's alone: it can go without the PC.
    if (Kept.owns.get(id)?.from !== null) return toast(t("The PC doesn't answer."));
    return show([{
      icon: ICONS.trash, text: t("chat|Delete"), sure: t("Tap again to delete"), bad: true,
      run: () => {
        stop(id);
        void Kept.drop(id).catch(() => {});
        if (Now.chatId === id) gone();
        else told();
      },
    }]);
  }
  show([
    { icon: ICONS.pencil, text: t("Rename"), run: () => rename(id) },
    {
      icon: ICONS.trash, text: t("chat|Delete"), sure: t("Tap again to delete"), bad: true,
      run: async () => {
        const here = Now.chatId === id;
        try {
          await removeChat(id);
          if (here) gone();
        } catch (err) {
          toast(whyOf(err));
        }
      },
    },
  ]);
}

export function buildHome(go: (to: string) => void, menu: () => void): View {
  const pc = pcLine();
  const top = hero();
  const needs = h("div");
  const needsLabel = h("div");
  const works = h("div");
  const worksLabel = h("div");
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
  const body = h("div", { class: "rm-scroll" }, top.el, h("div", { class: "rm-lists" }, face, needsLabel, needs, worksLabel, works, listLabel, list, empty));

  const request = (r: RemoteRequest) => {
    const el = h("button", { class: "rm-row hot", type: "button" });
    el.addEventListener("click", () => go(`#/request/${encodeURIComponent(r.id)}`));
    return el;
  };
  type Row = (RemoteChatRow & { waits: number }) | { id: string; out: Outgoing };

  return {
    el: h("section", { class: "rm-home" },
      bar(round(icon.plus(), t("New chat"), () => go("#/new")), h("div", { class: "rm-brand" }, eyes("small"), h("div", {}, h("b", { text: "Lumo" }), pc.el)), round(icon.more(), t("More"), menu)),
      body),
    sync() {
      pc.sync();
      top.sync();
      face.hidden = Now.phase !== "open" || Vault.state() !== "unset";
      listLabel.firstElementChild!.textContent = Now.phase === "away" && !fromHere() ? t("Chats kept on this device") : t("Chat");
      // The PC away: what waited may have been answered there meanwhile.
      const requests = Now.phase === "away" ? [] : Now.home?.requests ?? [];
      const working = Now.phase === "away" ? [] : Now.home?.working ?? [];
      needsLabel.replaceChildren(...(requests.length ? [label(t("Needs you"), requests.length)] : []));
      keyed(needs, requests, (r) => r.id, request, (el, r) => {
        el.replaceChildren(dot(r.color), rowText(r.name, r.aside, r.questions[0]?.question ?? (r.plan[0] || [r.tool, r.command].filter(Boolean).join(" · ")), !r.questions.length && !r.plan.length && !r.email), h("span", { class: "rm-go", text: t("View") }));
      });
      worksLabel.replaceChildren(...(working.length ? [label(t("In progress"), working.length)] : []));
      keyed<RemoteWork>(works, working, (w) => w.id, () => h("div", { class: "rm-row" }), (el, w) => {
        el.replaceChildren(dot(w.color), rowText(w.name, w.aside, w.line), w.count ? h("span", { class: "rm-c", text: w.count }) : h("span"));
      });
      // With the PC away, the chats this device has: all of them (kept.ts), or the last ones opened (keep.ts).
      const kept = Now.phase === "away" && !Kept.lines.size ? new Set(Keep.chats().map((c) => c.id)) : null;
      const chats = Kept.rows(Now.phase === "away" && !kept ? null : Now.home?.chats ?? []);
      const rows: Row[] = [
        ...Now.outbox.filter((m) => m.chat == null && !m.sent).map((m) => ({ id: `new ${m.key}`, out: m })),
        ...chats.filter((c) => !kept || kept.has(c.id)).map((c) => ({ ...c, waits: Now.outbox.filter((m) => m.chat === c.id && !m.sent).length })),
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
        const line = r.waits ? tn("One message to send", "{count} messages to send", r.waits) : r.line;
        el.classList.toggle("waits", r.waits > 0);
        el.classList.toggle("unread", r.dot === "unread");
        el.replaceChildren(dot(r.color), rowText(r.title, "", line), h("span", { class: "rm-c", text: when(r.at) }));
      });
      for (const el of list.children) el.classList.toggle("here", false);
      if (Now.chatId) list.querySelectorAll<HTMLElement>(".rm-line").forEach((el, i) => el.classList.toggle("here", rows[i]?.id === Now.chatId));
      list.hidden = rows.length === 0;
      empty.hidden = rows.length > 0 || !Now.home;
      empty.textContent = Now.phase === "away" ? t("The chats you open over Tailscale stay readable here.") : t("Your chats show here.");
    },
  };
}
