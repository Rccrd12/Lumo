// One request: what is asked, in full, and the answers its card has on the PC,
// on a page of its own and at the end of the chat it comes from. A tap answers
// that one request; nothing answers it alone.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import type { RemoteEmail, RemoteRequest } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { changeRows } from "./agent";
import { confirming } from "./device";
import { ask, Now } from "./link";
import type { View } from "./home";
import { bar, eyes, icon, label, round, toast, whyOf } from "./ui";

type Decision = "allow" | "deny" | "always" | "edits" | "answer";

/** The email as it goes, every word of it. */
function mail(m: RemoteEmail): HTMLElement {
  const row = (name: string, value: string) => (value ? h("div", { class: "rm-mail-row" }, h("span", { text: name }), h("b", { text: value })) : null);
  return h("div", { class: "rm-mail" },
    row(t("From"), m.from), row(t("To"), m.to.join(", ")), row(t("Cc"), m.cc.join(", ")), row(t("Subject"), m.subject || t("(no subject)")),
    h("div", { class: "rm-mail-body", text: m.body }),
    m.files.length ? h("div", { class: "rm-files" }, ...m.files.map((f) => h("span", {}, svg(ICONS.paperclip, 13, { stroke: 1.8 }), h("span", { text: `${f.name} (${f.size})` })))) : null);
}

const ELSEWHERE = N_("Nothing left to answer here");

/** What a request asks and its answers, wherever they are shown. `answered`: it was, from here. */
export function buildAsk(heading: "h1" | "h2", answered: () => void, go: (to: string) => void) {
  const title = h(heading);
  const body = h("div", { class: "rm-ask" });
  const answers = h("div", { class: "rm-answers" });
  let now: RemoteRequest | null = null;
  let shown = "";
  let busy = false;
  /** What is picked so far, by question. */
  const picks = new Map<string, Set<string>>();

  async function decide(decision: Decision, pressed: HTMLElement) {
    if (busy || !now) return;
    const { id, questions } = now;
    busy = true;
    answers.classList.add("busy");
    pressed.classList.add("pressed");
    const given = decision === "answer" ? Object.fromEntries(questions.map((q) => {
      const labels = [...(picks.get(q.question) ?? [])];
      return [q.question, q.multiSelect ? labels : labels[0]];
    })) : undefined;
    try {
      await confirming(decision !== "deny", id, decision, (proof) => ask("decide", { request: id, decision, answers: given, proof }));
      answered();
    } catch (err) {
      toast(whyOf(err));
      if (now?.id !== id) return;
      free();
      pressed.classList.remove("pressed");
    }
  }

  function free() {
    busy = false;
    answers.classList.remove("busy");
  }

  function button(text: string, cls: string, decision: Decision, first?: SVGElement): HTMLButtonElement {
    const el = h("button", { type: "button", class: cls }, first ?? null, h("span", { text })) as HTMLButtonElement;
    el.addEventListener("click", () => void decide(decision, el));
    return el;
  }

  function questions(r: RemoteRequest, ready: () => void): HTMLElement[] {
    return r.questions.map((q, i) => {
      const set = picks.get(q.question) ?? new Set<string>();
      picks.set(q.question, set);
      const options = h("div", { class: "rm-options" });
      const draw = () => {
        for (const el of options.children) {
          const on = set.has((el as HTMLElement).dataset.label ?? "");
          el.classList.toggle("on", on);
          el.setAttribute("aria-checked", String(on));
        }
        ready();
      };
      options.append(...q.options.map((o) => {
        const el = h("button", { type: "button", class: "rm-option", role: q.multiSelect ? "checkbox" : "radio", "data-label": o.label },
          h("span", {}, h("b", { text: o.label }), o.description ? h("small", { text: o.description }) : null), h("i", { class: "rm-tick" }, icon.check()));
        el.addEventListener("click", () => {
          if (q.multiSelect && set.has(o.label)) set.delete(o.label);
          else {
            if (!q.multiSelect) set.clear();
            set.add(o.label);
          }
          draw();
        });
        return el;
      }));
      draw();
      // The first one is the title already.
      return h("div", { class: "rm-question" }, i > 0 ? h("h2", { text: q.question }) : null, options);
    });
  }

  function draw(r: RemoteRequest) {
    title.textContent = r.title;
    const send = r.questions.length ? button(t("Send"), "rm-bt yes", "answer") : null;
    const ready = () => {
      if (send) send.disabled = !r.questions.every((q) => picks.get(q.question)?.size);
    };
    const code = r.command && !r.email ? h("div", { class: "rm-code" },
      r.tool ? h("b", { text: `${r.tool} ` }) : null, h("span", { text: r.command }),
      r.tail ? h("i", { text: "…" }) : null, r.tail ? h("span", { text: r.tail }) : null) : null;
    body.replaceChildren(
      ...(r.email ? [mail(r.email)] : []),
      ...(r.plan.length ? [h("ol", { class: "rm-plan" }, ...r.plan.map((step) => h("li", { text: step })))] : []),
      ...(code ? [code] : []),
      ...(r.edit ? [h("div", { class: "rm-edit" }, h("ins", { text: `+${r.edit.added}` }), h("del", { text: `−${r.edit.removed}` }))] : []),
      ...(r.folder ? [h("div", { class: "rm-folder", text: r.folder })] : []),
      ...(r.about ? [h("p", { class: "rm-about", text: r.about })] : []),
      ...(r.warning ? [h("div", { class: "rm-warning" }, svg(ICONS.warning, 16, { stroke: 1.8 }), h("span", { text: r.warning }))] : []),
      ...questions(r, ready),
      ...(r.changes.length ? [label(t("Before this")), changeRows(r.changes)] : []),
      ...(r.agent ? [h("button", { type: "button", class: "rm-option more", text: t("See all it did"), onclick: () => go(`#/agent/${encodeURIComponent(r.agent)}`) })] : []));

    // What can be answered from here (Settings → Other devices), and what only on the PC.
    const hello = Now.hello;
    const locked = hello?.confirms === true && !hello.secure;
    const note = !hello?.answers || r.onlyHere ? t("Answer this one on the PC.") : locked ? t("Allowing needs Lumo's Tailscale address.") : "";
    const face = hello?.confirms ? icon.face() : undefined;
    const yes = !note && r.allow && !r.questions.length ? button(r.email ? t("Send") : r.plan.length ? t("Approve") : t("Allow"), "rm-bt yes", "allow", face) : null;
    if (send) send.hidden = note !== "";
    const deny = hello?.answers ? button(r.email ? t("Discard") : t("Deny"), "rm-bt", "deny") : null;
    answers.replaceChildren(
      ...(note ? [h("p", { class: "rm-note", text: note })] : []),
      h("div", { class: "rm-btns" }, deny, yes, send),
      ...(!note && r.always ? [button(r.always, "rm-more", "always")] : []),
      ...(!note && r.edits ? [button(t("Approve and let it edit files without asking"), "rm-more", "edits")] : []));
    ready();
  }

  return {
    title,
    body,
    answers,
    /** An answer is on its way, or just went: the request may be gone already. */
    busy: () => busy,
    sync(r: RemoteRequest | null) {
      // Every word of it, and what this device may do: drawn again only when one changes.
      const next = JSON.stringify([r, Now.hello?.answers, Now.hello?.confirms]);
      if (r?.id !== now?.id) {
        free();
        picks.clear();
      } else if (busy || next === shown) return;
      now = r;
      shown = next;
      if (r) return draw(r);
      body.replaceChildren();
      answers.replaceChildren();
    },
  };
}

export function buildRequest(id: string, back: () => void, menu: () => void, go: (to: string) => void): View {
  const name = h("b");
  const aside = h("span");
  const { title, body, answers, busy, sync } = buildAsk("h1", back, go);
  let gone = "";
  const el = h("section", { class: "rm-request" },
    bar(round(icon.back(), t("Back"), back), h("div", { class: "rm-title" }, name, aside), round(icon.more(), t("More"), menu)),
    h("div", { class: "rm-scroll" }, h("div", { class: "rm-hero" }, eyes(), title), body), answers);
  return {
    el,
    sync() {
      if (busy()) return;
      const r = Now.home?.requests.find((x) => x.id === id);
      name.textContent = r?.name ?? "Lumo";
      aside.textContent = r?.aside ?? "";
      if (r && Now.phase !== "away") {
        gone = "";
        return sync(r);
      }
      const why = !Now.home ? t("Connecting…") : Now.phase === "away" ? t("The PC doesn't answer") : t(ELSEWHERE);
      if (gone === why) return;
      gone = why;
      sync(null);
      title.textContent = why;
      answers.replaceChildren(h("div", { class: "rm-btns" }, h("button", { type: "button", class: "rm-bt", text: t("Back"), onclick: back })));
    },
  };
}
