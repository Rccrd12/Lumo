// An agent's session on the page: what it says, its plan, the files it
// changed and its steps, while it works and for a while after it ends.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { renderAnswer } from "../views/context-card";
import type { RemoteAgent, RemoteChange } from "../core/remote";
import { language, N_, t, tc, tn } from "../i18n/i18n";
import { mute, type View, when } from "./home";
import { Now } from "./link";
import { bar, dot, eyes, icon, keyed, label, planList, round, rowText } from "./ui";

/** The steps shown before a tap for the others. */
const SHOWN = 30;

const STATE: Record<RemoteAgent["state"], string> = { working: N_("At work"), waiting: N_("Waiting for you"), done: N_("Finished"), failed: N_("Stopped on an error") };

/** "13:20": when a step came. */
const clock = (at: number) => new Intl.DateTimeFormat(language(), { hour: "2-digit", minute: "2-digit" }).format(at);

/** The files a session changed, with how much. */
export const changeRows = (changes: readonly RemoteChange[]) => h("div", { class: "rm-list" }, ...changes.map((c) =>
  h("div", { class: "rm-line" }, rowText(c.name, "", c.created ? t("New file") : t("Changed")),
    h("span", { class: "rm-edit" }, h("ins", { text: `+${c.added}` }), h("del", { text: `−${c.removed}` })))));

export function buildAgent(back: () => void, go: (to: string) => void): View {
  const name = h("b");
  const aside = h("span");
  const doing = h("span");
  const now = h("div", { class: "rm-doing" }, eyes("small"), doing);
  const waits = h("button", { type: "button", class: "rm-row hot" });
  const says = h("div", { class: "reply rm-answer" });
  const plan = h("div");
  const changes = h("div");
  const stepsLabel = h("div");
  const steps = h("div", { class: "rm-did" });
  const more = h("button", { type: "button", class: "rm-option more", text: t("Earlier steps") });
  const folder = h("div", { class: "rm-folder" });
  const gone = h("p", { class: "rm-empty" });
  const talk = h("div", { class: "rm-talk rm-agent" }, gone, now, waits, says, plan, changes, stepsLabel, steps, more, folder);
  const scroll = h("div", { class: "rm-scroll" }, talk);
  let shown = "";
  let of: string | null = null;
  let all = false;
  let request = "";
  let quiet = false;
  const bell = round(svg(ICONS.bell, 20, { stroke: 1.8 }), "", async () => {
    bell.disabled = true;
    if (of) await mute(of, !quiet);
    bell.disabled = false;
  });
  waits.addEventListener("click", () => go(`#/request/${encodeURIComponent(request)}`));
  more.addEventListener("click", () => {
    all = true;
    shown = "";
    sync();
  });

  /**
   * A step, or an end of the line that joins them (`end`): how it stands, on
   * top of the newest step, and where it began, under the oldest.
   */
  type Step = RemoteAgent["steps"][number] & { key: string; now?: boolean; end?: "top" | "bad" | "start" | "before" };

  /** One step: a tap opens what its line cuts short. */
  function drawStep(el: HTMLElement, s: Step) {
    const open = el.classList.contains("open");
    el.className = `rm-step${s.now ? " now" : ""}${s.end ? ` end ${s.end}` : ""}${open ? " open" : ""}`;
    const longer = !!(s.more || s.code);
    const line = h(longer ? "button" : "div", { class: "rm-step-line", ...(longer ? { type: "button", "aria-expanded": String(open) } : {}) }, h("i"), h("span", { text: s.text }),
      h("time", { text: s.now ? t("Now") : s.at ? clock(s.at) : "" }), longer ? icon.down() : null);
    if (longer) line.addEventListener("click", () => line.setAttribute("aria-expanded", String(el.classList.toggle("open"))));
    el.replaceChildren(line, ...(longer ? [h("div", { class: "rm-step-more" }, s.more ? h("p", { text: s.more }) : null, s.code ? h("div", { class: "rm-code", text: s.code }) : null)] : []));
  }

  function sync() {
    if (Now.agentId !== of) {
      of = Now.agentId;
      all = false;
      scroll.scrollTop = 0;
    }
    const a = Now.agent;
    const row = a ?? [...(Now.home?.working ?? []), ...(Now.home?.ended ?? [])].find((x) => x.id === of);
    // The request it waits for: one tap away.
    const asks = Now.phase === "away" ? undefined : Now.home?.requests.find((r) => r.agent === of);
    const is = JSON.stringify([a, row, asks, Now.agentGone, Now.phase, all]);
    if (is === shown) return;
    shown = is;
    name.textContent = row?.name ?? "Lumo";
    // No three dots here: there is nothing else to do to it.
    bell.classList.toggle("none", !row || Now.phase !== "open");
    quiet = row?.muted === true;
    bell.classList.toggle("off", quiet);
    bell.title = tc(quiet ? N_("chat|Unmute") : N_("chat|Mute"));
    bell.setAttribute("aria-label", bell.title);
    bell.replaceChildren(svg(quiet ? ICONS.bellOff : ICONS.bell, 20, { stroke: 1.8 }));
    aside.replaceChildren(...(row ? [dot(row.color), h("span", { text: row.aside || (a ? t(STATE[a.state]) : "") })] : []));
    gone.hidden = !!a;
    gone.textContent = Now.phase === "away" ? t("The PC doesn't answer.") : Now.agentGone ? t("This one is over, and Lumo no longer has what it did.") : t("Connecting…");
    const works = a?.state === "working" || a?.state === "waiting";
    now.hidden = !a;
    if (a) doing.textContent = a.state === "working" ? a.line : [t(STATE[a.state]), a.at ? when(a.at) : ""].filter(Boolean).join(" · ");
    doing.classList.toggle("rm-wave", a?.state === "working");
    now.classList.toggle("bad", a?.state === "failed");
    now.classList.toggle("over", !!a && !works);
    waits.hidden = !asks;
    if (asks) {
      request = asks.id;
      waits.replaceChildren(dot(asks.color), rowText(asks.title, "", [asks.tool, asks.command].filter(Boolean).join(" · "), !asks.email), h("span", { class: "rm-go", text: t("View") }));
    }
    says.hidden = !a?.says;
    if (a?.says) renderAnswer(says, a.says);
    plan.replaceChildren(...(a?.plan.length ? [label(t("Its plan")), planList(a.plan)] : []));
    changes.replaceChildren(...(a?.changes.length ? [label(t("Files changed"), a.changes.length), changeRows(a.changes)] : []));
    // The newest first: what it does now is what one looks for. Its place in the whole session names a step.
    const before = a?.before ?? 0;
    const list = (a?.steps ?? []).map((s, i, whole): Step => ({ ...s, key: String(before + i), now: a!.state === "working" && i === whole.length - 1 })).reverse();
    if (a && list.length) {
      if (a.state !== "working") list.unshift({ key: "top", text: t(STATE[a.state]), end: a.state === "failed" ? "bad" : "top", ...(a.at ? { at: a.at } : {}) });
      list.push(before ? { key: "before", text: tn("One step before these", "{count} steps before these", before), end: "before" } : { key: "start", text: tc(N_("steps|Start")), end: "start" });
    }
    stepsLabel.replaceChildren(...(list.length ? [label(t("What it did"))] : []));
    keyed<Step>(steps, all ? list : list.slice(0, SHOWN), (s) => `${of} ${s.key}`, () => h("div"), drawStep);
    more.hidden = all || list.length <= SHOWN;
    folder.textContent = a?.folder ?? "";
    folder.hidden = !a?.folder;
    if (folder.textContent) folder.prepend(svg(ICONS.folder, 15, { stroke: 1.7 }));
  }

  return {
    el: h("section", { class: "rm-chat rm-agentpage" }, bar(round(icon.back(), t("Back"), back, "rm-round rm-back"), h("div", { class: "rm-title" }, name, aside), bell), scroll),
    sync,
  };
}
