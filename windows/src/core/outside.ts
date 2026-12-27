// A text somebody else wrote (an email, a web page, GitHub, a file from the
// internet) that plainly gave the AI orders (src-tauri/src/outside.rs,
// `chat-outside`): said under the answer that read it, on the line a problem
// of the answer has (ChatMessage.warning), with its words on a click. Nothing
// else shows for it: no card, no sound, nothing on the closed island.

import type { AnswerWarning } from "./chats";

export type OutsideSource = "mail" | "web" | "github" | "file";
const SOURCES: OutsideSource[] = ["mail", "web", "github", "file"];

/** The longest text kept, whatever comes (what outside.rs sends is shorter). */
const MAX_WORDS = 400;

/** A `chat-outside` event as the answer's warning: null when it is not one. */
export function outsideWarningOf(raw: unknown): AnswerWarning | null {
  const r = raw as { source?: unknown; words?: unknown } | null;
  if (!r || typeof r !== "object" || typeof r.words !== "string" || !r.words.trim()) return null;
  const source = SOURCES.find((s) => s === r.source) ?? "web";
  return { kind: `outside-${source}`, message: r.words.trim().slice(0, MAX_WORDS) };
}

/** Where a saved warning's text came from: null when it is about something else. */
export function outsideSourceOf(kind: string): OutsideSource | null {
  return SOURCES.find((s) => kind === `outside-${s}`) ?? null;
}
