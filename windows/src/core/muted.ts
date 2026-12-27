// The chats, the projects and the agents' sessions whose notifications the user
// turned off, from another device: none of them sends one, to any device, until
// it is turned on again there. A project is muted whole, with all its chats.

const KEY = "lumo.muted.v1";
/** The oldest go past this many: of chats long gone, mostly. */
const MAX_MUTED = 500;

/** What is muted when the chat or session `id` is: itself, or its project. */
export const mutedAs = (id: string) => id.replace(/^(orch-.+)-m-[^-]+$/, "$1");

function muted(): string[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(kept) ? kept.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}

/** Whether a chat, or a session, is muted now: the answer is asked for each. */
export function mutedNow(): (id: string) => boolean {
  const all = new Set(muted());
  return (id) => all.has(mutedAs(id));
}

export function setMuted(id: string, on: boolean) {
  const me = mutedAs(id);
  const others = muted().filter((x) => x !== me);
  localStorage.setItem(KEY, JSON.stringify(on ? [...others, me].slice(-MAX_MUTED) : others));
}
