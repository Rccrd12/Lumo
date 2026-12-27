// The computer Claude has in Anthropic's cloud, for the answers a device asks
// for with the PC off: it runs commands there, without the internet, and
// makes files.
//
// Anthropic gives a file only to its Files API, which answers no web page. So
// the files go through the conversation instead: Claude's code there calls
// `give_file` and `open_file`, and this page answers them. What passes that
// way stays between the code and the page: the model doesn't read it.

import { base64 } from "./direct";

/** Where the files of a question come from and go to: this device. */
export interface Desk {
  /** The files of the chat it can open, by name, the newest first. */
  names: string[];
  open(name: string): Promise<ArrayBuffer | null>;
  /** A file made for the user; one of the same name in this answer goes. */
  give(name: string, bytes: ArrayBuffer): Promise<void>;
  /** Those this answer gave so far, by name. */
  given(): string[];
}

type Json = Record<string, unknown>;

const MB = 1024 * 1024;
/** One file, either way; and all those of an answer, which go again with each of its requests (32 MB at most, written a third longer). */
const MOST_ONE = 10 * MB;
const MOST_ALL = 18 * MB;
/** The names Claude is told: the rest still open. */
const MOST_NAMES = 60;

const CALLER = "code_execution_20260120";

const file = (name: string, description: string, more: Json = {}): Json => ({
  name, description, allowed_callers: [CALLER],
  input_schema: { type: "object", properties: { name: { type: "string", description: "The file's name with its extension, no folders" }, ...more }, required: ["name", ...Object.keys(more)] },
});

/** Beside web_search_20260209 it costs nothing but its tokens. */
export const CODE_TOOLS: Json[] = [
  { type: CALLER, name: "code_execution" },
  file("give_file", `Gives the user a file made here: it shows under your answer, and they open it and save it on their device. Call it from Python once for each finished file: print(await give_file({"name": "report.xlsx", "data": base64.b64encode(open("/tmp/report.xlsx", "rb").read()).decode()})). Returns "ok", or a text that starts with "error:". ${MOST_ONE / MB} MB at most each.`,
    { data: { type: "string", description: "The whole file, in base64" } }),
  file("open_file", `Reads a file of this chat, sent by the user or made in an earlier answer. Call it from Python: data = await open_file({"name": "sales.xlsx"}), then open("/tmp/sales.xlsx", "wb").write(base64.b64decode(data)). Returns the whole file in base64, or a text that starts with "error:".`),
];

/** What the AI is told of it, after Lumo's own instructions; `given`: what this answer gave before it was cut off. */
export const codeNote = (names: readonly string[], given: readonly string[]) =>
  " You do have a small Linux computer of your own, in the cloud, with Python and a shell (code_execution). Use it for exact calculations, data, charts and any file the user asks for: Excel, Word, PowerPoint, PDF, pictures, code, zip. It has no internet and it isn't the user's computer: it sees none of their folders and programs. The user gets a file only when Python there calls give_file, and sees it as a card under your answer: never write its path or a link to it."
  + (names.length ? ` The files of this chat that open_file reads: ${names.slice(0, MOST_NAMES).join(", ")}.` : "")
  + (given.length ? ` The user already has, from this answer: ${given.join(", ")}.` : "");

/** A name this device and the PC both take, with nothing of a folder in it. */
export function plainName(name: unknown): string {
  const last = String(name ?? "").split(/[\\/]/).pop()!;
  const clean = last.replace(/[\u0000-\u001f\u007f<>:"|?*]/g, "_").replace(/^[\s.]+|[\s.]+$/g, "");
  if (clean.length <= 120) return clean || "file";
  const end = /\.[^.]{1,12}$/.exec(clean)?.[0] ?? "";
  return clean.slice(0, 120 - end.length) + end;
}

function bytesOf(data: string): ArrayBuffer | null {
  try {
    const raw = atob(data.replace(/\s+/g, ""));
    const all = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) all[i] = raw.charCodeAt(i);
    return all.buffer;
  } catch {
    return null;
  }
}

/** Answers what the code there asks, for one answer: gives what goes back for each call. */
export function carrier(desk: Desk): (call: Json) => Promise<Json> {
  let carried = 0;
  /** Why `size` more bytes can't pass; null when they can. */
  const tooMuch = (size: number) => {
    if (size > MOST_ONE) return `error: ${MOST_ONE / MB} MB at most for one file`;
    if (carried + size > MOST_ALL) return `error: ${MOST_ALL / MB} MB at most for all the files of one answer`;
    carried += size;
    return null;
  };

  async function give(input: Json): Promise<string> {
    const bytes = typeof input.data === "string" ? bytesOf(input.data) : null;
    if (!bytes?.byteLength) return "error: data has to be the whole file in base64";
    const no = tooMuch(bytes.byteLength);
    if (no) return no;
    try {
      await desk.give(plainName(input.name), bytes);
      return "ok";
    } catch {
      return "error: the user's device has no more room";
    }
  }

  async function open(input: Json, byCode: boolean): Promise<string> {
    if (!byCode) return "error: call open_file from Python, in code_execution";
    const name = String(input.name ?? "");
    const bytes = await desk.open(name).catch(() => null);
    if (!bytes) return `error: no file called ${name}. There are: ${desk.names.slice(0, MOST_NAMES).join(", ") || "none"}`;
    return tooMuch(bytes.byteLength) ?? base64(bytes);
  }

  return async (call) => {
    const input = (call.input ?? {}) as Json;
    const byCode = /^code_execution/.test(String((call.caller as Json | undefined)?.type ?? ""));
    const content = call.name === "give_file" ? await give(input) : call.name === "open_file" ? await open(input, byCode) : "error: there is no such tool";
    return { type: "tool_result", tool_use_id: call.id, content };
  };
}
