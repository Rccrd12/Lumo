// The models each provider lists, kept for the menus that show them all at
// once (Settings' Plans and Carries out, a project's models), so opening one
// again is instant. Kept for a short while only: a key added, a server moved
// or a model set up since is in the menu the next time it opens, with Lumo
// still running. An empty list or a failure is not kept at all.

import type { ModelInfo } from "./bridge";

/** How long a list stands before the next menu asks for it again. */
const STANDS_MS = 60_000;

/** `ask` by provider, each one's answer kept for STANDS_MS and shared while it is on its way. */
export function modelLists(ask: (provider: string) => Promise<ModelInfo[]>, now: () => number = Date.now): (provider: string) => Promise<ModelInfo[]> {
  const kept = new Map<string, { at: number; models: Promise<ModelInfo[]> }>();
  return (provider) => {
    const known = kept.get(provider);
    if (known && now() - known.at < STANDS_MS) return known.models;
    const entry = { at: now(), models: ask(provider) };
    kept.set(provider, entry);
    const drop = () => { if (kept.get(provider) === entry) kept.delete(provider); };
    entry.models.then((models) => { if (!models.length) drop(); }, drop);
    return entry.models;
  };
}
