// The AIs a device asks by itself while the PC is off: Claude and Google,
// the two whose API answers a web page. One question at a time, its answer
// as it is written.
//
// The connection may break half way: the phone locks, another app comes in
// front. Google goes on by itself and is asked for its answer later, by its
// name; Claude gives an answer only over the connection it was asked on, so it
// is asked again and goes on from what had already come.

import { N_, t } from "../i18n/i18n";

/** A picture, a PDF or a text that goes with a message. */
export interface Piece {
  name: string;
  type: string;
  bytes: ArrayBuffer;
}

export interface Said {
  role: "user" | "assistant";
  text: string;
  files: Piece[];
}

export interface Question {
  provider: string;
  model: string;
  /** How hard it thinks; "" its own. */
  effort: string;
  key: string;
  system: string;
  said: Said[];
  /** What had come of this answer already. */
  written: string;
  /** What Google calls the answer it is writing. */
  id: string;
}

export interface Hears {
  /** All of the answer so far. */
  text(whole: string): void;
  /** What it is doing while it writes nothing; "" while it does. */
  doing(words: string): void;
  /** Google's name for it; "" once it is gone from there. */
  id(id: string): void;
  /** Something came, whatever it is: the connection lives. */
  alive(): void;
}

/** The connection broke: the answer can still be had. */
export class Lost extends Error {}
/** The AI said no, in words for the user. */
export class Declined extends Error {}

const CUT = N_("The answer was cut off at the length limit: ask to continue.");
const NOTHING = N_("No response text.");
const THINKING = N_("Thinking…");
const SEARCHING = N_("Searching the web");
const GO_ON = "Your answer was cut off by the connection. Continue exactly from where it stops, in the same language: don't repeat anything, don't comment on it, don't start over.";

type Json = Record<string, unknown>;
type Refusal = { status: number; text: string };

/** The answer whole. Breaks with Lost or Declined; `signal` stops it. */
export function answer(q: Question, hears: Hears, signal: AbortSignal): Promise<string> {
  hears.doing(t(THINKING));
  return q.provider === "google" ? google(q, hears, signal) : claude(q, hears, signal);
}

// ── The connection ────────────────────────────────────────────────────────────

const wait = (ms: number, signal: AbortSignal) => new Promise<void>((done, failed) => {
  if (signal.aborted) return failed(new Lost());
  signal.addEventListener("abort", () => failed(new Lost()), { once: true });
  setTimeout(done, ms);
});

async function call(url: string, headers: Record<string, string>, body: unknown, signal: AbortSignal, method = body === undefined ? "GET" : "POST"): Promise<Response> {
  try {
    return await fetch(url, { method, signal, headers: { ...headers, ...(body === undefined ? {} : { "content-type": "application/json" }) }, ...(body === undefined ? {} : { body: JSON.stringify(body) }), cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer" });
  } catch {
    throw new Lost();
  }
}

/** The provider's own words for what went wrong. */
async function refusalOf(r: Response): Promise<Refusal> {
  const raw = await r.text().catch(() => "");
  let said: unknown;
  try {
    said = JSON.parse(raw);
  } catch {
    // Not theirs: the status says enough.
  }
  const error = ((Array.isArray(said) ? said[0] : said) as { error?: { message?: string } } | undefined)?.error;
  return { status: r.status, text: error?.message ?? "" };
}

/** Too many requests, or trouble on their side: worth asking again. */
const passes = (status: number) => status === 429 || status >= 500;

function declined(name: string, r: Refusal): Declined {
  if (r.status === 401 || r.status === 403 || /api[ _-]?key/i.test(r.text)) return new Declined(t("{name} doesn't take the devices' key. Check it in Settings on the PC.", { name }));
  return new Declined(r.text ? `${name}: ${r.text}` : t("{name} doesn't answer now. Try again later.", { name }));
}

/** What a stream says, event by event. Ends with the stream; breaks with Lost. */
async function* events(r: Response, hears: Hears): AsyncGenerator<Json> {
  const reader = r.body!.getReader();
  const text = new TextDecoder();
  let rest = "";
  for (;;) {
    let chunk: ReadableStreamReadResult<Uint8Array>;
    try {
      chunk = await reader.read();
    } catch {
      throw new Lost();
    }
    hears.alive();
    rest += chunk.done ? "\n" : text.decode(chunk.value, { stream: true });
    const lines = rest.split(/\r?\n/);
    rest = lines.pop()!;
    for (const line of lines) {
      if (!line.startsWith("data:")) continue;
      try {
        yield JSON.parse(line.slice(5)) as Json;
      } catch {
        // "[DONE]", or a line cut by the end.
      }
    }
    if (chunk.done) return;
  }
}

/** Asks until it is taken: `loosen` takes out of the body what this model refuses, false when nothing is left to take. */
async function taken(ask: () => Promise<Response>, name: string, loosen: (r: Refusal) => boolean, signal: AbortSignal): Promise<Response> {
  for (let tries = 0; ;) {
    const r = await ask();
    if (r.ok) return r;
    const no = await refusalOf(r);
    if (passes(no.status) && tries < 3) await wait(2000 * 2 ** tries++, signal);
    else if (no.status !== 400 || !loosen(no)) throw declined(name, no);
  }
}

export function base64(bytes: ArrayBuffer): string {
  const all = new Uint8Array(bytes);
  let raw = "";
  for (let i = 0; i < all.length; i += 0x8000) raw += String.fromCharCode(...all.subarray(i, i + 0x8000));
  return btoa(raw);
}

/** Past this an inline text is cut, as in the app (chat.rs). */
const MAX_TEXT = 200_000;
const inline = (f: Piece) => `File: ${f.name}\n\n${new TextDecoder().decode(f.bytes).slice(0, MAX_TEXT)}`;

// ── Claude ────────────────────────────────────────────────────────────────────

const CLAUDE = "https://api.anthropic.com/v1/messages";
/** Rounds of a long search, each asked for when the one before pauses. */
const MAX_ROUNDS = 8;

type Block = Json & { type: string; text?: string };

function claudeMessage(m: Said): Json {
  const files = m.files.map((f): Json => {
    if (f.type === "text/plain") return { type: "text", text: inline(f) };
    const source = { type: "base64", media_type: f.type, data: base64(f.bytes) };
    return f.type === "application/pdf" ? { type: "document", source, title: f.name.slice(0, 200) } : { type: "image", source };
  });
  return { role: m.role, content: [...files, ...(m.text.trim() || !files.length ? [{ type: "text", text: m.text.trim() || "…" }] : [])] };
}

/** Longer than this it is no word, but a language written without spaces. */
const LONGEST_WORD = 40;

/** `written` as it goes back to Claude: without the word it broke in or, inside a block of code, the line. */
export function unbroken(written: string): string {
  const inCode = (written.match(/^\s*(```|~~~)/gm)?.length ?? 0) % 2 === 1;
  if (inCode) return written.slice(0, written.lastIndexOf("\n") + 1);
  // A space after its last word says that one is over.
  const last = /\S*$/.exec(written)![0];
  return last.length > LONGEST_WORD ? written : written.slice(0, written.length - last.length);
}

async function claude(q: Question, hears: Hears, signal: AbortSignal): Promise<string> {
  const before = unbroken(q.written);
  const messages = q.said.map(claudeMessage);
  if (before.trim()) messages.push({ role: "assistant", content: [{ type: "text", text: before.trimEnd() }] }, { role: "user", content: [{ type: "text", text: GO_ON }] });
  const cache = { cache_control: { type: "ephemeral" } };
  const body: Json = {
    model: q.model, max_tokens: 32_000, stream: true, messages, fallbacks: "default", ...cache,
    system: [{ type: "text", text: q.system, ...cache }],
    tools: [{ type: "web_search_20260209", name: "web_search", max_uses: 5 }],
    ...(q.effort ? { output_config: { effort: q.effort } } : {}),
  };
  const drops: [string, RegExp][] = [["output_config", /effort|output_config/], ["tools", /web_search|tools/], ["fallbacks", /fallback/]];
  const loosen = ({ text }: Refusal) => {
    if (body.max_tokens !== 8192 && text.includes("max_tokens")) {
      body.max_tokens = 8192;
      return true;
    }
    const drop = drops.find(([name, says]) => name in body && says.test(text));
    if (drop) delete body[drop[0]];
    return !!drop;
  };
  const headers = { "x-api-key": q.key, "anthropic-version": "2023-06-01", "anthropic-dangerous-direct-browser-access": "true" };
  const ask = () => call(CLAUDE, { ...headers, ...("fallbacks" in body ? { "anthropic-beta": "server-side-fallback-2026-07-01" } : {}) }, body, signal);

  let text = before;
  for (let round = 0; ; round++) {
    const { blocks, stop } = await claudeRound(await taken(ask, "Claude", loosen, signal), text, hears, (now) => (text = now));
    if (stop === "pause_turn" && round < MAX_ROUNDS) {
      messages.push({ role: "assistant", content: blocks });
      continue;
    }
    if (stop === "max_tokens") text = text.trim() ? `${text}\n\n_${t(CUT)}_` : text;
    if (!text.trim()) throw new Declined(t(NOTHING));
    return text.trim();
  }
}

async function claudeRound(r: Response, before: string, hears: Hears, wrote: (whole: string) => void): Promise<{ blocks: Block[]; stop: string }> {
  const blocks: Block[] = [];
  let text = before;
  let looked = false;
  let input = "";
  const add = (more: string) => {
    if (!more) return;
    // A new sentence after a search starts a paragraph of its own.
    if (looked && /[^\s]$/.test(text) && /^[^\s]/.test(more)) text += "\n\n";
    looked = false;
    // The space the answer broke at is there already.
    text += text === before && /[ \t]$/.test(text) ? more.replace(/^ +/, "") : more;
    wrote(text);
    hears.text(text);
    hears.doing("");
  };
  for await (const e of events(r, hears)) {
    const at = e.index as number;
    if (e.type === "content_block_start") {
      const block = { ...(e.content_block as Block) };
      blocks[at] = block;
      input = "";
      if (block.type === "server_tool_use") {
        looked = true;
        hears.doing(t(SEARCHING));
      } else if (block.type === "text") add(block.text ?? "");
      else if (block.type === "thinking") hears.doing(t(THINKING));
    } else if (e.type === "content_block_delta") {
      const d = e.delta as Json & { type: string };
      const block = blocks[at];
      if (!block) continue;
      if (d.type === "text_delta") {
        block.text = (block.text ?? "") + d.text;
        add(d.text as string);
      } else if (d.type === "input_json_delta") input += d.partial_json;
      else if (d.type === "thinking_delta") block.thinking = ((block.thinking as string) ?? "") + d.thinking;
      else if (d.type === "signature_delta") block.signature = d.signature;
      else if (d.type === "citations_delta") block.citations = [...((block.citations as unknown[]) ?? []), d.citation];
    } else if (e.type === "content_block_stop") {
      if (input) {
        try {
          blocks[at].input = JSON.parse(input);
        } catch {
          // Cut: it goes back as it started.
        }
        input = "";
      }
    } else if (e.type === "message_delta") {
      const { stop_reason: stop, stop_details: why } = e.delta as { stop_reason?: string; stop_details?: { explanation?: string } };
      if (stop === "refusal") throw new Declined(why?.explanation || t("Claude declined this one."));
      if (stop) return { blocks: blocks.filter(Boolean), stop };
    } else if (e.type === "error") {
      const { type, message } = e.error as { type?: string; message?: string };
      // Trouble on their side, half way: asked again from here, like a broken connection.
      if (type === "overloaded_error" || type === "api_error" || type === "rate_limit_error") throw new Lost();
      throw new Declined(`Claude: ${message ?? type}`);
    }
  }
  // It ended before saying so.
  throw new Lost();
}

// ── Google ────────────────────────────────────────────────────────────────────

const GOOGLE = "https://generativelanguage.googleapis.com/v1beta";
/** How often an answer Google writes by itself is asked for. */
const LOOK_MS = 1500;
/** Google's levels; the app's others are the nearest of these. */
const LEVELS: Record<string, string> = { none: "minimal", minimal: "minimal", low: "low", medium: "medium", high: "high", xhigh: "high", max: "high" };

interface Interaction {
  id?: string;
  status?: string;
  output_text?: string;
  steps?: { type?: string; content?: { type?: string; text?: string }[] }[];
  error?: { message?: string };
}

/** What an interaction wrote so far. */
export function writtenIn(it: Interaction): string {
  const text = (it.steps ?? []).filter((s) => s.type === "model_output").flatMap((s) => s.content ?? []).filter((c) => c.type === "text").map((c) => c.text ?? "").join("");
  return (text || it.output_text || "").trim();
}

/** An interaction that is over: its text, or why there is none. */
function outcome(it: Interaction): string {
  const text = writtenIn(it);
  if (it.status === "incomplete" && text) return `${text}\n\n_${t(CUT)}_`;
  if (text) return text;
  throw new Declined(it.error?.message ? `Google: ${it.error.message}` : t(NOTHING));
}

const goesOn = (status: string | undefined) => status === "in_progress" || status === "queued";

async function google(q: Question, hears: Hears, signal: AbortSignal): Promise<string> {
  const headers = { "x-goog-api-key": q.key };
  const at = (id: string) => `${GOOGLE}/interactions/${encodeURIComponent(id)}`;
  /** Nothing of it stays on Google's servers once it is here. */
  const over = (id: string) => {
    hears.id("");
    void call(at(id), headers, undefined, new AbortController().signal, "DELETE").catch(() => {});
  };

  /** It goes on there: asked for until it is over. */
  const follow = async (id: string): Promise<string | null> => {
    for (;;) {
      const r = await call(at(id), headers, undefined, signal);
      hears.alive();
      // Not there any more: asked from the start.
      if (r.status === 404 || r.status === 403) return null;
      if (!r.ok) throw new Lost();
      const it = (await r.json().catch(() => {
        throw new Lost();
      })) as Interaction;
      const text = writtenIn(it);
      if (text) hears.text(text);
      if (!goesOn(it.status)) {
        over(id);
        return outcome(it);
      }
      hears.doing(text ? "" : t(THINKING));
      await wait(LOOK_MS, signal);
    }
  };
  if (q.id) {
    const had = await follow(q.id);
    if (had != null) return had;
    hears.id("");
  }

  const level = LEVELS[q.effort];
  const body: Json = {
    model: q.model,
    system_instruction: q.system,
    input: q.said.map((m) => ({
      type: m.role === "user" ? "user_input" : "model_output",
      content: [
        ...m.files.map((f) => (f.type === "text/plain" ? { type: "text", text: inline(f) } : { type: f.type === "application/pdf" ? "document" : "image", data: base64(f.bytes), mime_type: f.type })),
        ...(m.text.trim() || !m.files.length ? [{ type: "text", text: m.text.trim() || "…" }] : []),
      ],
    })),
    tools: [{ type: "google_search" }],
    ...(level ? { generation_config: { thinking_level: level } } : {}),
    background: true, store: true, stream: true,
  };
  const drops: [string, RegExp][] = [["generation_config", /thinking|generation_config/i], ["tools", /search|tool/i]];
  let plain = false;
  const loosen = ({ text }: Refusal) => {
    const drop = drops.find(([name, says]) => name in body && says.test(text));
    if (drop) delete body[drop[0]];
    return !!drop;
  };
  let r = await call(`${GOOGLE}/interactions`, headers, body, signal);
  for (let tries = 0; !r.ok; ) {
    const no = await refusalOf(r);
    if (passes(no.status) && tries < 3) await wait(2000 * 2 ** tries++, signal);
    else if (no.status !== 400 || !loosen(no)) {
      // A model that can't go on by itself: asked the plain way, over the connection alone.
      if (no.status === 401 || no.status === 403 || no.status === 429 || /api[ _-]?key/i.test(no.text)) throw declined("Google", no);
      plain = true;
      break;
    }
    r = await call(`${GOOGLE}/interactions`, headers, body, signal);
  }
  if (plain) return googlePlain(q, "tools" in body, "generation_config" in body ? level : "", hears, signal);

  let id = "";
  let text = "";
  try {
    for await (const e of events(r, hears)) {
      const it = e.interaction as Interaction | undefined;
      const named = it?.id ?? (e.interaction_id as string | undefined);
      if (named && !id) hears.id((id = named));
      if (e.event_type === "step.start") {
        if (/search/.test((e.step as { type?: string } | undefined)?.type ?? "")) hears.doing(t(SEARCHING));
      } else if (e.event_type === "step.delta") {
        const d = e.delta as { type?: string; text?: string };
        if (d.type !== "text" || !d.text) continue;
        text += d.text;
        hears.text(text);
        hears.doing("");
      } else if (e.event_type === "interaction.completed") {
        if (id) over(id);
        return outcome({ ...it, output_text: writtenIn(it ?? {}) || text });
      } else if (e.event_type === "error") throw new Declined(`Google: ${(e.error as { message?: string } | undefined)?.message ?? ""}`);
    }
  } catch (err) {
    // Broken with a name to ask for it by: whoever asked comes back with it.
    if (err instanceof Declined && id) over(id);
    throw err;
  }
  if (!id) throw new Lost();
  const rest = await follow(id);
  if (rest == null) throw new Lost();
  return rest;
}

/** Google's older way: the answer only over the connection it was asked on, from the start when it breaks. */
async function googlePlain(q: Question, searches: boolean, level: string, hears: Hears, signal: AbortSignal): Promise<string> {
  const body: Json = {
    systemInstruction: { parts: [{ text: q.system }] },
    contents: q.said.map((m) => ({
      role: m.role === "user" ? "user" : "model",
      parts: [
        ...m.files.map((f) => (f.type === "text/plain" ? { text: inline(f) } : { inlineData: { mimeType: f.type, data: base64(f.bytes) } })),
        ...(m.text.trim() || !m.files.length ? [{ text: m.text.trim() || "…" }] : []),
      ],
    })),
    ...(searches ? { tools: [{ google_search: {} }] } : {}),
    ...(level ? { generationConfig: { thinkingConfig: { thinkingLevel: level } } } : {}),
  };
  const drops: [string, RegExp][] = [["generationConfig", /thinking/i], ["tools", /search|tool/i]];
  const loosen = ({ text }: Refusal) => {
    const drop = drops.find(([name, says]) => name in body && says.test(text));
    if (drop) delete body[drop[0]];
    return !!drop;
  };
  const r = await taken(() => call(`${GOOGLE}/models/${encodeURIComponent(q.model)}:streamGenerateContent?alt=sse`, { "x-goog-api-key": q.key }, body, signal), "Google", loosen, signal);
  let text = "";
  let end = "";
  for await (const e of events(r, hears)) {
    const one = (e.candidates as { content?: { parts?: { text?: string; thought?: boolean }[] }; finishReason?: string }[] | undefined)?.[0];
    const more = (one?.content?.parts ?? []).filter((p) => !p.thought).map((p) => p.text ?? "").join("");
    if (more) {
      text += more;
      hears.text(text);
      hears.doing("");
    }
    end = one?.finishReason ?? end;
    if ((e.promptFeedback as { blockReason?: string } | undefined)?.blockReason) end = "BLOCKED";
  }
  if (!end) throw new Lost();
  if (!text.trim()) throw new Declined(t(NOTHING));
  return end === "MAX_TOKENS" ? `${text.trim()}\n\n_${t(CUT)}_` : text.trim();
}

/** Stop was pressed on an answer Google writes by itself: it ends there too, and nothing of it stays. */
export function forgetAt(key: string, id: string) {
  const headers = { "x-goog-api-key": key };
  const never = new AbortController().signal;
  const at = `${GOOGLE}/interactions/${encodeURIComponent(id)}`;
  void call(`${at}/cancel`, headers, {}, never).catch(() => {}).then(() => call(at, headers, undefined, never, "DELETE")).catch(() => {});
}
