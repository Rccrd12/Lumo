// What was said on another device while this PC was off (src/remote/alone.ts)
// goes back into its chat here. Untouched meanwhile, the chat simply goes on
// from there; gone on here too, what the device said becomes a chat of its
// own beside it, from the same beginning, so neither loses a word.

import { NAME_CHARS, chatTitle, type ChatModel, type SavedChat, type SavedTurn } from "./chats";

/** What a device brings back. */
export interface FromDevice {
  /** The chat it went on in; one that began there has its id already. */
  chat: string;
  /** The id of the chat of its own it may need. */
  as: string;
  /** The chat as the device had it: how many turns, and when it was last saved. Null: it began there. */
  from: { turns: number; at: number } | null;
  /** What was asked and answered there. */
  turns: SavedTurn[];
  /** The model that answered; `picked`: chosen there for this chat, not only while the PC was off. */
  on: ChatModel & { picked: boolean };
  /** "iPhone": what a chat of its own is told apart by. */
  device: string;
}

/** Where it went: the chat to save, and the first of its turns that is new here. */
export interface Joined {
  chat: SavedChat;
  first: number;
  /** The name of a chat of its own beside the one it comes from; "" when it needs none. */
  name: string;
}

const same = (a: SavedTurn, b: SavedTurn) => a.role === b.role && a.at === b.at && a.content === b.content;

/** The chat `x` is already in: it came before, and the answer to the device got lost. */
export function alreadyIn(list: readonly SavedChat[], x: FromDevice): string | null {
  const last = x.turns[x.turns.length - 1];
  return list.find((c) => (c.id === x.chat || c.id === x.as) && c.turns.some((t) => same(t, last)))?.id ?? null;
}

/** `busy`: the chat is being answered here now. */
export function joinChat(list: readonly SavedChat[], x: FromDevice, busy: boolean): Joined {
  const there = list.find((c) => c.id === x.chat);
  const at = x.turns[x.turns.length - 1].at ?? Date.now();
  const { picked, ...on } = x.on;
  if (there && x.from && !busy && there.turns.length === x.from.turns && there.updatedAt === x.from.at) {
    return { chat: { ...there, ...(picked ? on : {}), updatedAt: at, turns: [...there.turns, ...x.turns] }, first: there.turns.length, name: "" };
  }
  // Gone on here, or deleted here: then only what was said there is left of it.
  const before = there && x.from ? there.turns.slice(0, x.from.turns) : [];
  const turns = [...before, ...x.turns];
  const tail = ` · ${x.device}`;
  return {
    chat: { id: x.from || there ? x.as : x.chat, title: chatTitle(turns), updatedAt: at, ...on, session: null, turns },
    first: 0,
    name: there ? `${[...there.title].slice(0, NAME_CHARS - tail.length).join("")}${tail}` : "",
  };
}
