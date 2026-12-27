// The chats as this device has them for when the PC is off: each one whole as
// the PC gave it (sync.ts), and beside it what was asked and answered here
// (alone.ts), until the PC has it too.

import type { KeptChat, KeptProvider, RemoteChat, RemoteChatRow, RemoteMade, RemoteModel, RemoteTurn } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { HERE, type SentFile } from "./keep";
import { became, Now, told } from "./link";
import { Shelf } from "./shelf";
import { Vault } from "./vault";

/** A chat's line in the list: what the page needs of it before it is opened. */
export interface Line {
  id: string;
  title: string;
  at: number;
  /** As the PC marked it: another once the chat is (core/remote.ts RemoteKeep). */
  was: string;
  turns: number;
  model: RemoteModel;
  /** Its files, each once, by the PC's name for it; `at`: when it last changed in the chat. */
  files: { id: string; name: string; size: number; at: number }[];
}

/** What Shelf holds of a file. */
export interface Stored {
  name: string;
  bytes: ArrayBuffer;
}

/** Where a file of a chat is in Shelf: one that was picked here has its place already. */
export const fileKey = (chat: string, file: string, name: string) => (file.startsWith(HERE) ? file : `${chat}/${file}/${name}`);

export interface OwnTurn {
  role: "user" | "assistant";
  text: string;
  at: number;
  files?: SentFile[];
  /** The files an answer made. */
  made?: MadeHere[];
  stopped?: boolean;
}

/** A file made here, with the PC off. */
export type MadeHere = Required<Pick<SentFile, "file" | "name" | "size">> & Pick<RemoteMade, "kind">;

/** What was said here in one chat. */
export interface Own {
  id: string;
  /** The id it takes if the chat went on, on the PC too. */
  as: string;
  /** The chat as it was when it went on here; null: it began here. */
  from: { turns: number; at: number } | null;
  title: string;
  at: number;
  turns: OwnTurn[];
  on: RemoteModel;
  /** `on` was picked for this chat, not only because the PC is off. */
  picked: boolean;
  /** The answer being written, as far as it came; `id`: Google's name for it. */
  writing?: { text: string; id: string; made?: MadeHere[] };
  /** Claude's computer in the cloud, with what it left there (container.ts). */
  container?: string;
  /** Questions that wait for it to end. */
  queued: { text: string; files?: SentFile[] }[];
  /** Why the last question has no answer. */
  failed?: string;
  /** Stopped before a word of its answer: it isn't asked again. */
  dropped?: boolean;
  /** Answered while another view was on screen. */
  unread?: boolean;
}

/** Where the files of a turn are in Shelf. */
const filesOf = (turn: OwnTurn) => [...(turn.files ?? []), ...(turn.made ?? [])].map((f) => f.file);

/** The turns shown at once, as the PC sends them (island/remote.ts). */
const MAX_TURNS = 80;
const ON_THE_PC = N_("{model} · runs on the PC");

const lines = new Map<string, Line>();
const owns = new Map<string, Own>();
let providers: KeptProvider[] = [];
/** The chat on screen or being answered, whole. */
const wholes = new Map<string, KeptChat>();
/** What the PC last said of a chat that goes on here. */
const fromPc = new Map<string, RemoteChat>();
/** What each answer is doing, for as long as the page is open. */
const doing = new Map<string, string>();

const modelLine = (m: RemoteModel) => (Vault.has(m.provider) ? m.name : t(ON_THE_PC, { model: m.name }));

export const Kept = {
  lines,
  owns,
  doing,
  providers: () => providers.filter((p) => Vault.has(p.id)),
  setProviders(list: KeptProvider[]) {
    providers = list;
    return Shelf.change(["facts", "providers", list]);
  },

  async load(): Promise<void> {
    for (const line of await Shelf.all<Line>("index")) lines.set(line.id, line);
    for (const own of await Shelf.all<Own>("own")) owns.set(own.id, own);
    providers = (await Shelf.get<KeptProvider[]>("facts", "providers")) ?? [];
  },

  async whole(id: string): Promise<KeptChat | null> {
    const line = lines.get(id);
    if (!line) return null;
    const had = wholes.get(id);
    if (had && had.at === line.at && had.turns.length === line.turns) return had;
    const chat = await Shelf.get<KeptChat>("chats", id);
    if (chat) wholes.set(id, chat);
    // One or two at a time: the rest is read again when it is opened.
    for (const other of wholes.keys()) if (wholes.size > 4 && other !== id && other !== Now.chatId) wholes.delete(other);
    return chat ?? null;
  },

  /** A chat as the PC has it now. */
  async take(chat: KeptChat, was: string): Promise<void> {
    const files = new Map<string, Line["files"][number]>();
    for (const turn of chat.turns) for (const { id, name, size } of [...(turn.files ?? []), ...(turn.made ?? [])]) if (id && size != null) files.set(id, { id, name, size, at: turn.at ?? 0 });
    const line: Line = { id: chat.id, title: chat.title, at: chat.at, was, turns: chat.turns.length, model: chat.model, files: [...files.values()] };
    await Shelf.change(["chats", chat.id, chat], ["index", chat.id, line]);
    lines.set(chat.id, line);
    wholes.delete(chat.id);
  },

  /** What was said here in `own` is on the PC, in chat `to`; null: only a question without its answer, which goes there as a message. */
  async handed(own: Own, to: string | null, said: OwnTurn[]): Promise<void> {
    Object.assign(own, { turns: said, queued: [], failed: undefined });
    const shows = Kept.shown(own.id);
    owns.delete(own.id);
    doing.delete(own.id);
    // On screen as it was, until the PC says it.
    if (to && shows && !fromPc.has(to)) fromPc.set(to, shows);
    if (to && to === own.id && shows) fromPc.set(to, shows);
    if (!to && Now.chatId === own.id) Now.chat = null;
    became(own.id, to);
    Kept.draw(own.id);
    await Shelf.change(["own", own.id], ...said.flatMap(filesOf).map((k): ["files", string] => ["files", k]));
  },

  /** The chat goes from here, with what was said in it here. */
  async drop(id: string): Promise<void> {
    lines.delete(id);
    wholes.delete(id);
    fromPc.delete(id);
    doing.delete(id);
    const mine = owns.get(id);
    owns.delete(id);
    const files = (await Shelf.keys("files")).filter((k) => k.startsWith(`${id}/`) || mine?.turns.some((turn) => filesOf(turn).includes(k)) || mine?.writing?.made?.some((f) => f.file === k));
    await Shelf.change(["index", id], ["chats", id], ["own", id], ...files.map((k): ["files", string] => ["files", k]));
  },

  forget() {
    lines.clear();
    owns.clear();
    wholes.clear();
    fromPc.clear();
    doing.clear();
    providers = [];
  },

  /** The model that answers `id`, as this device has it; null: it doesn't have the chat. */
  model: (id: string): RemoteModel | null => owns.get(id)?.on ?? lines.get(id)?.model ?? null,

  /** The file `f` of the chat `chat`, when it is here. */
  file: (chat: string, f: { id: string; name: string }) => Shelf.get<Stored>("files", fileKey(chat, f.id, f.name)),

  /** Every chat here with its words, to look for some in them. */
  async said(): Promise<Pick<RemoteChat, "id" | "title" | "turns">[]> {
    const all = new Map((await Shelf.all<KeptChat>("chats")).map((c): [string, Pick<RemoteChat, "id" | "title" | "turns">] => [c.id, c]));
    for (const { id, title, turns } of owns.values()) {
      const before = all.get(id);
      all.set(id, { id, title: before?.title ?? title, turns: [...(before?.turns ?? []), ...turns.map(({ role, text }) => ({ role, text }))] });
    }
    return [...all.values()];
  },

  /** `own` changed: kept, and drawn if it is on screen. */
  async save(own: Own): Promise<void> {
    owns.set(own.id, own);
    Kept.draw(own.id);
    await Shelf.change(["own", own.id, own]);
  },

  /** `chat`, as the PC has it, with what was said here after it. */
  over(id: string, chat: RemoteChat | null): RemoteChat | null {
    if (chat) fromPc.set(id, chat);
    else fromPc.delete(id);
    return chat || owns.has(id) ? Kept.shown(id) : null;
  },

  /** The chat on screen, as this device has it. */
  shown(id: string): RemoteChat | null {
    const own = owns.get(id);
    const pc = Now.phase === "away" ? null : fromPc.get(id) ?? null;
    const mine = wholes.get(id);
    const base: RemoteChat | null = pc ?? (mine ? { id, title: mine.title, model: mine.model, turns: mine.turns, live: null, queued: [] } : null);
    if (!own) return base && { ...base, turns: base.turns.slice(-MAX_TURNS) };
    const said: RemoteTurn[] = own.turns.map(({ files, made, role, text, at, stopped }) => ({
      role, text, at,
      ...(made?.length ? { made: made.map(({ file, name, size, kind }) => ({ id: file, name, size, kind })) } : {}),
      ...(files?.length ? { files: files.map(({ file, name, thumb, size }) => ({ name, ...(thumb ? { thumb } : {}), ...(size != null ? { id: file, size } : {}) })) } : {}),
      ...(stopped ? { stopped } : {}),
    }));
    // The PC said it before it answered that it took them.
    const last = base?.turns[base.turns.length - 1];
    const end = said[said.length - 1];
    if (pc && end && last?.role === end.role && last.text === end.text) said.length = 0;
    if (own.failed) said.push({ role: "assistant", text: own.failed, failed: true });
    return {
      ...base,
      id,
      title: base?.title ?? own.title,
      model: own.on,
      turns: [...(base?.turns ?? []), ...said].slice(-MAX_TURNS),
      live: own.writing ? { text: own.writing.text, label: doing.get(id) ?? t("Thinking…"), stopping: false } : base?.live ?? null,
      queued: [...(base?.queued ?? []), ...own.queued.map((q) => ({ text: q.text, ...(q.files ? { files: q.files.map(({ name }) => ({ name })) } : {}) }))],
    };
  },

  draw(id: string) {
    if (Now.chatId === id) {
      const chat = Kept.shown(id);
      if (chat) Now.chat = chat;
      if (chat) Now.gone = false;
    }
    told();
  },

  /** The list: the PC's rows, or with the PC away this device's own, and the chats that went on here in their place. */
  rows(pc: readonly RemoteChatRow[] | null): RemoteChatRow[] {
    const all: RemoteChatRow[] = pc ? [...pc] : [...lines.values()].map((l) => ({ id: l.id, title: l.title, at: l.at, color: l.model.color, line: modelLine(l.model), dot: null }));
    for (const own of owns.values()) {
      const at = all.findIndex((r) => r.id === own.id);
      const row: RemoteChatRow = {
        id: own.id, title: all[at]?.title ?? own.title, at: own.at, color: own.on.color,
        line: own.writing ? t("Answering") : own.on.name,
        dot: own.writing ? "working" : own.failed ? "error" : own.unread ? "unread" : null,
      };
      if (at >= 0) all[at] = row;
      else all.push(row);
    }
    return all.sort((a, b) => b.at - a.at);
  },
};
