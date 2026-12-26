// Which model answers and how hard it thinks: the providers set up on the PC,
// then the models of the one picked, asked only then (a local server may have
// to start for its list), and the efforts of the model in use under them.

import { h } from "../views/dom";
import { parseOrchestrator } from "../core/orchestrator";
import type { RemoteLevel, RemoteLevels, RemoteModel, RemoteModels, RemoteProviders } from "../core/remote";
import { t } from "../i18n/i18n";
import { fromHere } from "./alone";
import { Kept } from "./kept";
import { ask } from "./link";
import { dot, icon, label, sheet, whyOf } from "./ui";

/** A list may wait for a local server that is starting. */
const PATIENCE_MS = 40_000;

type Provider = RemoteProviders["providers"][number];
type Listed = RemoteModels["models"][number];

/** `m` with the effort in use, if it takes it; else its own. */
export function modelAt(p: Provider, m: Listed, effort: string): RemoteModel {
  const level = m.levels?.find((l) => l.id === effort) ?? m.levels?.find((l) => l.model === m.id);
  return withLevel({ provider: p.id, model: m.id, name: m.name, color: p.color }, level);
}

function withLevel(m: RemoteModel, level: RemoteLevel | undefined): RemoteModel {
  return { provider: m.provider, model: level?.model ?? m.model, name: m.name, color: m.color, effort: level?.id ?? "", ...(level?.id ? { effortName: level.name } : {}) };
}

/** The row `on` is: its own, that of one of its efforts, or the one any Orchestrator is under. */
export const isRow = (m: Listed, on: string) => m.id === on || !!m.levels?.some((l) => l.model === on) || (parseOrchestrator(m.id) != null && parseOrchestrator(on) != null);

/** The PC's lists, those of the chat `of` when there is one; with the PC off, those of who answers from here. */
const listed = {
  providers: (of: string) => (fromHere() ? Promise.resolve({ providers: Kept.providers() }) : ask<RemoteProviders>(`models?${of.slice(1)}`, undefined, PATIENCE_MS)),
  models: (id: string, of: string): Promise<RemoteModels> => {
    const p = fromHere() ? Kept.providers().find((x) => x.id === id) : undefined;
    return p ? Promise.resolve({ models: p.models.map((m) => ({ ...m, levels: m.levels ?? [] })) }) : ask<RemoteModels>(`models?provider=${encodeURIComponent(id)}${of}`, undefined, PATIENCE_MS);
  },
};

/** `pick` hears each choice at once; the panel stays for the effort where there is one. `chat`: whose model it is, since not every provider can work in a project. */
export function pickModel(now: RemoteModel | null, chat: string | null, pick: (model: RemoteModel) => void) {
  let on = now;
  const of = chat ? `&chat=${encodeURIComponent(chat)}` : "";
  const chips = h("div", { class: "rm-chips" });
  const list = h("div", { class: "rm-options" });
  const grid = h("div", { class: "rm-levels", role: "radiogroup", "aria-label": t("Effort") });
  const efforts = h("div", { class: "rm-efforts" }, label(t("Effort")), grid);
  efforts.hidden = true;
  const { close } = sheet(t("Model"), h("div", { class: "rm-models" }, chips, list, efforts), t("Done"));
  let turn = 0;

  const say = (text: string, again?: () => void) => {
    list.replaceChildren(h("p", { class: "rm-empty", text }), ...(again ? [h("button", { type: "button", class: "rm-option more", text: t("Try again"), onclick: again })] : []));
  };

  /** The efforts of the model in use, when it is one of `p`'s: true where there are some. */
  async function drawEfforts(p: Provider, models: Listed[]): Promise<boolean> {
    const mine = turn;
    const m = on?.provider === p.id ? models.find((x) => isRow(x, on!.model)) : undefined;
    let levels = m?.levels ?? [];
    if (m && !m.levels) {
      efforts.hidden = true;
      levels = await ask<RemoteLevels>(`models?provider=${encodeURIComponent(p.id)}&model=${encodeURIComponent(m.id)}${of}`, undefined, PATIENCE_MS).then((r) => r.levels, () => []);
      if (mine !== turn || !isRow(m, on!.model)) return true;
    }
    efforts.hidden = levels.length < 2;
    if (efforts.hidden) return false;
    const at = levels.some((l) => l.id === (on!.effort ?? "")) ? on!.effort ?? "" : "";
    grid.dataset.n = String(levels.length);
    grid.replaceChildren(...levels.map((l) => {
      const el = h("button", { type: "button", class: l.id === at ? "rm-level on" : "rm-level", role: "radio", "aria-checked": String(l.id === at), text: l.name });
      el.addEventListener("click", () => {
        if (l.id === at) return;
        on = withLevel(on!, l);
        pick(on);
        void drawEfforts(p, m!.levels ? models : models.map((x) => (x === m ? { ...m!, levels } : x)));
      });
      return el;
    }));
    return true;
  }

  function drawList(p: Provider, models: Listed[], all = false) {
    const row = (m: Listed) => {
      const here = on?.provider === p.id && isRow(m, on.model);
      const el = h("button", { type: "button", class: here ? "rm-option on" : "rm-option" },
        h("span", {}, h("b", { text: m.name }), m.missing ? h("small", { text: m.missing }) : null), here ? icon.check() : null) as HTMLButtonElement;
      el.disabled = !!m.missing;
      el.addEventListener("click", async () => {
        if (!here) {
          on = modelAt(p, m, on?.effort ?? "");
          pick(on);
          drawList(p, models, all);
        }
        if (!(await drawEfforts(p, models))) close();
      });
      return el;
    };
    const older = all ? [] : models.filter((m) => m.older && !(on?.provider === p.id && isRow(m, on.model)));
    const more = h("button", { type: "button", class: "rm-option more", text: t("More models"), onclick: () => drawList(p, models, true) });
    list.replaceChildren(...models.filter((m) => !older.includes(m)).map(row), ...(older.length ? [more] : []));
  }

  async function show(p: Provider) {
    const mine = ++turn;
    for (const chip of chips.children) chip.classList.toggle("on", (chip as HTMLElement).dataset.id === p.id);
    efforts.hidden = true;
    say(t("Loading models…"));
    try {
      const { models } = await listed.models(p.id, of);
      if (mine !== turn) return;
      if (!models.length) return say(t("No models here."));
      drawList(p, models);
      void drawEfforts(p, models);
    } catch (err) {
      if (mine === turn) say(whyOf(err), () => void show(p));
    }
  }

  async function providers() {
    say(t("Loading models…"));
    try {
      const { providers } = await listed.providers(of);
      chips.replaceChildren(...providers.map((p) => h("button", { type: "button", class: "rm-chip", "data-id": p.id, onclick: () => void show(p) }, dot(p.color), h("span", { text: p.name }))));
      const first = providers.find((p) => p.id === on?.provider) ?? providers[0];
      if (first) void show(first);
      else say(t("No models here."));
    } catch (err) {
      say(whyOf(err), () => void providers());
    }
  }
  void providers();
}
