// Which model answers: the providers set up on the PC, then the models of the
// one picked, asked only then (a local server may have to start for its list).

import { h } from "../views/dom";
import type { RemoteModel, RemoteModels, RemoteProviders } from "../core/remote";
import { t } from "../i18n/i18n";
import { ask } from "./link";
import { dot, icon, sheet, whyOf } from "./ui";

/** A list may wait for a local server that is starting. */
const PATIENCE_MS = 40_000;

export function pickModel(now: RemoteModel | null, pick: (model: RemoteModel) => void) {
  const chips = h("div", { class: "rm-chips" });
  const list = h("div", { class: "rm-options" });
  const { close } = sheet(t("Model"), h("div", {}, chips, list));
  const say = (text: string) => list.replaceChildren(h("p", { class: "rm-empty", text }));
  let turn = 0;

  async function show(p: RemoteProviders["providers"][number]) {
    const mine = ++turn;
    for (const chip of chips.children) chip.classList.toggle("on", (chip as HTMLElement).dataset.id === p.id);
    say(t("Loading models…"));
    try {
      const { models } = await ask<RemoteModels>(`models?provider=${encodeURIComponent(p.id)}`, undefined, PATIENCE_MS);
      if (mine !== turn) return;
      if (!models.length) return say(t("No models here."));
      const row = (m: RemoteModels["models"][number]) => {
        const on = now?.provider === p.id && now.model === m.id;
        const el = h("button", { type: "button", class: on ? "rm-option on" : "rm-option" },
          h("span", {}, h("b", { text: m.name }), m.missing ? h("small", { text: m.missing }) : null), on ? icon.check() : null) as HTMLButtonElement;
        el.disabled = !!m.missing;
        el.addEventListener("click", () => {
          close();
          if (!on) pick({ provider: p.id, model: m.id, name: m.name, color: p.color });
        });
        return el;
      };
      const older = models.filter((m) => m.older && m.id !== now?.model);
      const more = h("button", { type: "button", class: "rm-option more", text: t("More models") });
      more.addEventListener("click", () => more.replaceWith(...older.map(row)));
      list.replaceChildren(...models.filter((m) => !older.includes(m)).map(row), ...(older.length ? [more] : []));
    } catch (err) {
      if (mine === turn) say(whyOf(err));
    }
  }

  say(t("Loading models…"));
  ask<RemoteProviders>("models", undefined, PATIENCE_MS).then(({ providers }) => {
    chips.replaceChildren(...providers.map((p) => {
      const chip = h("button", { type: "button", class: "rm-chip", "data-id": p.id }, dot(p.color), h("span", { text: p.name }));
      chip.addEventListener("click", () => void show(p));
      return chip;
    }));
    const first = providers.find((p) => p.id === now?.provider) ?? providers[0];
    if (first) void show(first);
    else say(t("No models here."));
  }).catch((err) => say(whyOf(err)));
}
