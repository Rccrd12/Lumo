// How much of the plans is used, the same numbers as on the PC's home: a card
// with one figure each, and after a tap every limit and when it resets.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { USAGE_TEXT } from "../core/chat-usage";
import { PLAN_TEXT, effectivePct, isOutdated, planColor, resetLabel } from "../core/plan";
import type { RemoteUsage } from "../core/remote";
import { t } from "../i18n/i18n";
import { ask } from "./link";
import { dot, label, sheet, toast, whyOf } from "./ui";

type Limit = RemoteUsage["limits"][number];

const TURNS_MS = 600;

/** The use that counts: of the limit nearest to its end. null: none is known now. */
function mostUsed(plan: RemoteUsage, now: number): number | null {
  const known = plan.limits.filter((l) => !isOutdated(l, now)).map((l) => effectivePct(l, now));
  return known.length ? Math.max(...known) : null;
}

const written = (pct: number | null) => (pct == null ? PLAN_TEXT.none : `${pct}%`);

function gauge(pct: number | null): HTMLElement {
  const fill = h("i");
  fill.style.width = `${pct ?? 0}%`;
  fill.style.background = planColor(pct);
  return h("span", { class: "rm-gauge" }, fill);
}

function limitRow(l: Limit, now: number): HTMLElement {
  const pct = isOutdated(l, now) ? null : effectivePct(l, now);
  const rest = l.resetsAt > now ? USAGE_TEXT.resets(resetLabel(l, l.weekly, now)) : pct == null ? "" : PLAN_TEXT.resetting;
  return h("div", { class: "rm-limit" },
    h("div", {}, h("b", { text: [l.group, l.weekly ? PLAN_TEXT.week : PLAN_TEXT.fiveHours].filter(Boolean).join(" · ") }), h("span", { text: l.low && pct != null && l.resetsAt > now ? PLAN_TEXT.plentyLeft : written(pct) })),
    gauge(pct), rest ? h("small", { text: rest }) : null);
}

/** `sync(null)`: none to show, or not here. */
export function usageCard(): { el: HTMLElement; sync(plans: readonly RemoteUsage[] | null): void } {
  const card = h("button", { type: "button", class: "rm-use" });
  const el = h("div", {}, label(USAGE_TEXT.title), card);
  /** Every limit, in the panel while it is open, and one Refresh for them all. */
  const all = h("div", { class: "rm-limits" });
  const again = h("button", { type: "button", class: "rm-bt rm-refresh" }) as HTMLButtonElement;
  /** Refresh was tapped here and the PC hasn't said it is at it; and since the panel opened: what kept it from new numbers shows. */
  let sending = false;
  let tapped = false;
  let plans: readonly RemoteUsage[] = [];
  let shows = "";
  const list = (now: number) => all.replaceChildren(...plans.map((plan) => h("section", {},
    h("h3", {}, dot(planColor(mostUsed(plan, now))), h("span", { text: plan.name })),
    ...(plan.limits.length ? plan.limits.map((l) => limitRow(l, now)) : [h("small", { text: PLAN_TEXT.none })]),
    tapped && plan.refresh?.problem ? h("p", { text: plan.refresh.problem }) : null)));
  function drawAgain() {
    const busy = sending || plans.some((p) => p.refresh?.busy);
    again.hidden = !plans.some((p) => p.refresh);
    if (again.childElementCount && again.disabled === busy) return;
    again.disabled = busy;
    again.replaceChildren(svg(ICONS.arrowClockwise, 18, { stroke: 2 }), h("span", { text: busy ? t("Refreshing…") : t("Refresh") }));
  }
  again.addEventListener("click", async () => {
    sending = tapped = true;
    drawAgain();
    try {
      // The turning stays long enough to be seen.
      await Promise.all([ask("usage", {}), new Promise((done) => setTimeout(done, TURNS_MS))]);
    } catch (err) {
      toast(whyOf(err));
    } finally {
      sending = false;
      drawAgain();
    }
  });
  card.addEventListener("click", () => {
    tapped = false;
    list(Date.now());
    drawAgain();
    sheet(USAGE_TEXT.title, h("div", {}, all, again));
  });
  return {
    el,
    sync(given) {
      el.hidden = !given?.length;
      if (!given?.length) return;
      const now = Date.now();
      plans = given;
      const figures = plans.map((plan) => ({ id: plan.id, name: plan.name, pct: mostUsed(plan, now) }));
      if (all.isConnected) list(now);
      drawAgain();
      if (shows === JSON.stringify(figures)) return;
      shows = JSON.stringify(figures);
      card.replaceChildren(...figures.map(({ name, pct }) => h("span", { class: "rm-use-one" }, h("small", { text: name }), gauge(pct), h("b", { text: written(pct) }))));
    },
  };
}
