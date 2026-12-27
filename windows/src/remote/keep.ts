// What the page keeps on the device: who it is connected to, the messages
// written while the PC didn't answer, and, over HTTPS alone (where the page
// opens with the PC off), the home and the last chats opened, to read them
// meanwhile. All of it goes when the device is disconnected. The whole chats,
// kept to go on without the PC, are in shelf.ts.

import type { RemoteChat, RemoteHome } from "../core/remote";

const PREFIX = "lumo.remote.";
/** The chats kept, the last opened. */
const MAX_CHATS = 12;
/** All they may take, in characters. */
const MAX_CHARS = 1_500_000;

/** A file on this device, not on the PC yet, is named with this first. */
export const HERE = "here:";

/** A file waiting for its message: what the PC calls it, or its place here with the PC off, and its name. */
export interface SentFile {
  file: string;
  name: string;
  /** A small picture of it (a data URL) and its bytes, for one that is here. */
  thumb?: string;
  size?: number;
}

/** A message on its way to the PC. */
export interface Outgoing {
  /** Its own name: sent twice because the first answer got lost, it goes once. */
  key: string;
  /** Its chat; null for a new one. */
  chat: string | null;
  /** The new chat it was written in, before the PC gave it an id: its messages stay together. */
  draft?: string;
  text: string;
  files?: SentFile[];
  at: number;
  /** The model picked for a new chat. */
  provider?: string;
  model?: string;
  effort?: string;
  /** The id the PC gave the new chat when what it may do without asking was picked, and that mode. */
  as?: string;
  mode?: string;
  /** The PC has it: it shows here until the chat does. */
  sent?: boolean;
  /** Why the PC didn't take it. */
  why?: string;
  /** It went, and nothing came back: the PC may have it. */
  tried?: boolean;
  /** The user has it wait for the PC. */
  waits?: boolean;
}

/** What the server said of this device, for the page to open without it. */
export interface Known {
  user: string;
  pc: string;
  lang: string;
  /** Images from the web are on. */
  images?: boolean;
}

/** A name nothing else has. */
export const ownName = () => [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, "0")).join("");

function read<T>(name: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(PREFIX + name);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function write(name: string, value: unknown) {
  try {
    if (value == null) localStorage.removeItem(PREFIX + name);
    else localStorage.setItem(PREFIX + name, JSON.stringify(value));
  } catch {
    // Full or refused: the page goes on without it.
  }
}

export const Keep = {
  known: () => read<Known | null>("known", null),
  setKnown: (known: Known) => write("known", known),
  /** One an older page kept has fewer lists. */
  home: () => {
    const home = read<RemoteHome | null>("home", null);
    return home && { ...home, ended: home.ended ?? [], projects: home.projects ?? [] };
  },
  setHome: (home: RemoteHome) => write("home", home),
  /** When the PC last answered (epoch ms). */
  seen: () => read<number>("seen", 0),
  setSeen: (at: number) => write("seen", at),
  outbox: () => read<Outgoing[]>("outbox", []).filter((m) => m && typeof m.text === "string" && typeof m.key === "string"),
  setOutbox: (list: Outgoing[]) => write("outbox", list.length ? list : null),
  chats: () => read<RemoteChat[]>("chats", []),
  /** `chat` as it was last seen, before the ones opened earlier. */
  addChat(chat: RemoteChat) {
    const list = [{ ...chat, live: null, queued: [] }, ...Keep.chats().filter((c) => c.id !== chat.id)].slice(0, MAX_CHATS);
    while (list.length > 1 && JSON.stringify(list).length > MAX_CHARS) list.pop();
    write("chats", list);
  },
  dropChat: (id: string) => write("chats", Keep.chats().filter((c) => c.id !== id)),
  /** The push service's address the PC was last given. */
  push: () => read<string>("push", ""),
  setPush: (endpoint: string) => write("push", endpoint || null),
  /** Disconnected: nothing of it stays here. */
  clear() {
    try {
      for (const name of Object.keys(localStorage)) if (name.startsWith("lumo.")) localStorage.removeItem(name);
    } catch {
      // Nothing was kept then.
    }
  },
};
