// The files of a chat: the cards of those an answer made or changed, the ones
// that went with a question, and the page of one of them, which shows it and
// gives it to this device. They stay on the PC, which gives them by name
// (remote/src/server.rs), never by where they are; with it off, they are those
// this device keeps (kept.ts).

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { renderAnswer } from "../views/context-card";
import { copyButton } from "../views/markdown";
import type { RemoteFile, RemoteMade } from "../core/remote";
import { formatSize } from "../core/screen";
import { N_, t, tc, tn } from "../i18n/i18n";
import { AS_APP, IOS } from "./device";
import type { View } from "./home";
import { HERE } from "./keep";
import { Kept } from "./kept";
import { ask, bytes, Now } from "./link";
import { bar, icon, round, toast, whyOf } from "./ui";
import { zoomable } from "./zoom";

/** The cards under one answer; the rest after a tap. */
const SHOWN = 3;
const MB = 1024 * 1024;
/** What is shown whole on the page, by kind. */
const MOST_TEXT = MB;
const MOST_PICTURE = 32 * MB;
/** A card's own picture. */
const MOST_THUMB = 3 * MB;
/** An iPhone shares a file only with all of it at hand: up to this it comes before the tap, up to the other after it. */
const AT_ONCE = 20 * MB;
const MOST_SHARED = 200 * MB;
/** The rows of a table shown. */
const MOST_ROWS = 300;

const GONE = N_("No longer on the PC");

const PICTURE = /\.(png|jpe?g|gif|webp|avif|bmp|svg)$/i;
const TEXT = /\.(txt|log|json|jsonl|xml|ya?ml|toml|ini|cfg|conf|env|html?|css|scss|less|js|mjs|cjs|jsx|ts|tsx|vue|svelte|py|rb|php|rs|go|java|kt|kts|swift|c|h|cc|cpp|hpp|cs|sql|sh|bash|zsh|ps1|psm1|bat|cmd|lua|pl|r|m|tex|srt|vtt|diff|patch|gradle|properties|gitignore|dockerfile)$/i;
const MARKDOWN = /\.(md|markdown|mdx)$/i;
const TABLE = /\.(csv|tsv)$/i;

const TYPES: Record<string, string> = {
  pdf: "application/pdf", zip: "application/zip", json: "application/json",
  txt: "text/plain", md: "text/markdown", csv: "text/csv", html: "text/html", htm: "text/html", css: "text/css", js: "text/javascript",
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", avif: "image/avif", bmp: "image/bmp", svg: "image/svg+xml",
  mp3: "audio/mpeg", wav: "audio/wav", m4a: "audio/mp4", mp4: "video/mp4", mov: "video/quicktime", webm: "video/webm",
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
};

const extension = (name: string) => /[^.]\.([^.]+)$/.exec(name)?.[1] ?? "";
const typeOf = (name: string) => TYPES[extension(name).toLowerCase()] ?? "application/octet-stream";

/** How the page shows a file, or "" when it can't. */
export function shownAs(name: string, size: number): "picture" | "markdown" | "table" | "text" | "" {
  if (PICTURE.test(name)) return size <= MOST_PICTURE ? "picture" : "";
  if (size > MOST_TEXT) return "";
  return MARKDOWN.test(name) ? "markdown" : TABLE.test(name) ? "table" : TEXT.test(name) || !extension(name) ? "text" : "";
}

/** A table's cells, as CSV writes them: a quoted one may hold commas, lines and doubled quotes. */
export function cellsOf(text: string, most = MOST_ROWS): string[][] {
  const head = text.slice(0, text.search(/[\r\n]|$/));
  const [mark] = ["\t", ";", ","].map((m) => [m, head.split(m).length] as const).reduce((a, b) => (b[1] >= a[1] ? b : a));
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  const end = () => {
    row.push(cell);
    cell = "";
  };
  for (let i = 0; i < text.length && rows.length < most; i++) {
    const c = text[i];
    if (quoted) {
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') cell += text[++i];
      else quoted = false;
    } else if (c === '"' && !cell) quoted = true;
    else if (c === mark) end();
    else if (c === "\n") {
      end();
      rows.push(row);
      row = [];
    } else if (c !== "\r") cell += c;
  }
  if (rows.length < most && (cell || row.length)) {
    end();
    rows.push(row);
  }
  return rows;
}

const KIND = { created: N_("file|Created"), edited: N_("file|Edited") };
/** A file of a chat the page may ask for; no `kind`: it went with a question. */
type Held = Omit<RemoteMade, "kind"> & Partial<Pick<RemoteMade, "kind">>;
const about = (f: Held) => (f.size == null ? t(GONE) : [f.kind ? tc(KIND[f.kind]) : "", extension(f.name).toUpperCase(), formatSize(f.size)].filter(Boolean).join(" · "));
const fileIcon = (name: string, size: number) => (PICTURE.test(name) ? svg(ICONS.photo, size, { stroke: 1.8 }) : svg(ICONS.doc, size));
const at = (chat: string, f: Held) => `made?chat=${encodeURIComponent(chat)}&file=${encodeURIComponent(f.id)}`;

/** `f` as this device keeps it: the PC is away, or never had it. */
const kept = async (chat: string, f: Held): Promise<Blob | null> => {
  const had = Now.phase === "away" || f.id.startsWith(HERE) ? await Kept.file(chat, f).catch(() => undefined) : undefined;
  return had ? new Blob([had.bytes], { type: typeOf(f.name) }) : null;
};

export const fileAt = (chat: string, id: string) => `#/file/${encodeURIComponent(chat)}/${encodeURIComponent(id)}`;

/** The picture itself, small; null where there is none to show by the PC's own type (an SVG comes as bytes, and shows on its page only) or it is too much for a card. */
function small(chat: string, f: Held): HTMLImageElement | null {
  if (f.size == null || f.size > MOST_THUMB || !PICTURE.test(f.name) || /\.svg$/i.test(f.name)) return null;
  const img = h("img", { alt: "", loading: "lazy" }) as HTMLImageElement;
  if (Now.phase !== "away" && !f.id.startsWith(HERE)) img.src = `/api/${at(chat, f)}`;
  else {
    void kept(chat, f).then((had) => {
      if (!had) return img.remove();
      img.src = URL.createObjectURL(had);
      img.addEventListener("load", () => URL.revokeObjectURL(img.src), { once: true });
    });
  }
  return img;
}

/** What went with a question: a picture small, any other file by its name. A tap opens it, once the PC has it for the chat `chat`. */
export function filesRow(files: readonly RemoteFile[] = [], chat = "", go: (to: string) => void = () => {}): HTMLElement[] {
  if (!files.length) return [];
  const one = (f: RemoteFile) => {
    const inside = f.thumb ? h("img", { src: f.thumb, alt: f.name }) as HTMLImageElement : [svg(ICONS.paperclip, 13, { stroke: 1.8 }), h("span", { text: f.name })];
    const parts = Array.isArray(inside) ? inside : [inside];
    const { id } = f;
    if (!id) return h("span", { class: f.thumb ? "rm-pic" : "", title: f.name }, ...parts);
    const el = h("button", { type: "button", class: f.thumb ? "rm-pic" : "", title: f.name, "aria-label": f.name }, ...parts);
    el.addEventListener("click", () => go(fileAt(chat, id)));
    // What the chat keeps of it is tiny: the picture itself takes its place.
    const real = f.thumb ? small(chat, { id, name: f.name, size: f.size ?? null }) : null;
    if (real) {
      real.loading = "eager";
      real.onload = () => el.replaceChildren(real);
    }
    return el;
  };
  return [h("div", { class: "rm-files" }, ...files.map(one))];
}

/** The cards of an answer's files, each the way to its page. */
export function madeCards(chat: string, files: readonly RemoteMade[], go: (to: string) => void): HTMLElement {
  const card = (f: RemoteMade) => {
    const tile = h("span", { class: `rm-tile ${f.kind}` }, fileIcon(f.name, 21));
    const el = h("button", { type: "button", class: "rm-made" }, tile,
      h("span", { class: "rm-t" }, h("span", { class: "rm-n", text: f.name }), h("span", { class: "rm-s", text: about(f) })),
      svg(ICONS.chevronRight, 15, { stroke: 2.2 })) as HTMLButtonElement;
    el.disabled = f.size == null;
    el.addEventListener("click", () => go(fileAt(chat, f.id)));
    const img = small(chat, f);
    if (img) {
      img.onload = () => tile.classList.add("pic");
      img.onerror = () => img.remove();
      tile.append(img);
    }
    return el;
  };
  const box = h("div", { class: "rm-mades" }, ...files.slice(0, SHOWN).map(card));
  const rest = files.slice(SHOWN);
  if (rest.length) {
    const more = h("button", { type: "button", class: "rm-made more", text: tn("One more file", "{count} more files", rest.length) });
    more.addEventListener("click", () => more.replaceWith(...rest.map(card)));
    box.append(more);
  }
  return box;
}

/** Whether this device's own panel takes `file`: on an iPhone the one way to its files and its apps. */
const shares = (file: File) => {
  try {
    return navigator.canShare?.({ files: [file] }) === true;
  } catch {
    return false;
  }
};

export function buildFile(chat: string, id: string, back: () => void): View {
  const name = h("b");
  const aside = h("span");
  const copies = h("span");
  const body = h("div", { class: "rm-file" });
  const part = h("i");
  const came = h("div", { class: "rm-came" }, part);
  const buttons = h("div", { class: "rm-btns" });
  const over = new AbortController();
  let file: Held | null = null;
  let shown = "";
  /** All of it, once asked. */
  let whole: Promise<Blob> | null = null;
  let picture = "";
  /** The address it is saved from, where it has to be there before the tap. */
  let link = "";

  const say = (text: string, again?: () => void) => {
    body.replaceChildren(h("div", { class: "rm-noview" }, h("span", { class: `rm-tile ${file?.kind ?? ""}` }, fileIcon(file?.name ?? "", 34)), h("p", { text }),
      again ? h("button", { type: "button", class: "rm-bt", text: t("Try again"), onclick: again }) : null));
  };

  function get(f: Held): Promise<Blob> {
    if (whole) return whole;
    came.hidden = false;
    part.style.width = "0";
    const mine = kept(chat, f).then((had) => had ?? bytes(at(chat, f), undefined, (n) => (part.style.width = `${Math.min(100, (n / Math.max(1, f.size!)) * 100)}%`), over.signal));
    whole = mine;
    mine.catch(() => (whole = null)).finally(() => (came.hidden = true));
    return mine;
  }

  async function show(f: Held) {
    const as = shownAs(f.name, f.size!);
    el.classList.toggle("picture", as === "picture");
    if (!as) return say(t("No preview for this file. Save it to open it."));
    body.replaceChildren();
    try {
      const all = await get(f);
      if (file !== f) return;
      if (as === "picture") {
        URL.revokeObjectURL(picture);
        picture = URL.createObjectURL(new Blob([all], { type: typeOf(f.name) }));
        const img = h("img", { class: "rm-picture", src: picture, alt: f.name }) as HTMLImageElement;
        img.onerror = () => say(t("No preview for this file. Save it to open it."));
        return body.replaceChildren(zoomable(img));
      }
      const text = await all.text();
      if (file !== f) return;
      copies.replaceChildren(copyButton(text, "rm-round", 18));
      if (!text.trim()) return say(t("This file is empty."));
      if (as === "markdown") {
        const page = h("div", { class: "reply rm-answer" });
        renderAnswer(page, text);
        return body.replaceChildren(page);
      }
      const rows = as === "table" ? cellsOf(text) : [];
      if (rows.length < 2) return body.replaceChildren(h("div", { class: "rm-code", text }));
      const line = (cells: string[], of: "th" | "td") => h("tr", {}, ...cells.map((c) => h(of, { text: c })));
      body.replaceChildren(h("div", { class: "rm-table" }, h("table", {}, h("thead", {}, line(rows[0], "th")), h("tbody", {}, ...rows.slice(1).map((r) => line(r, "td"))))),
        ...(rows.length === MOST_ROWS ? [h("p", { class: "rm-hint", text: tn("The first row.", "The first {count} rows.", MOST_ROWS) })] : []));
    } catch (err) {
      if (file === f && !over.signal.aborted) say(whyOf(err), () => void show(f));
    }
  }

  const named = (f: Held, all: BlobPart[] = []) => new File(all, f.name, { type: typeOf(f.name) });

  /** To the device's own panel, which wants it all and a tap a moment ago. */
  async function share(f: Held) {
    const all = named(f, [await get(f)]);
    try {
      await navigator.share({ files: [all] });
    } catch (err) {
      if (err instanceof DOMException && err.name === "NotAllowedError") toast(t("It's here now. Tap again."));
      else if (!(err instanceof DOMException && err.name === "AbortError")) throw err;
    }
  }

  /** The browser takes it by itself, as any file it downloads. */
  async function save(f: Held) {
    if (Now.phase === "away" || f.id.startsWith(HERE)) {
      const to = URL.createObjectURL(await get(f));
      (h("a", { href: to, download: f.name }) as HTMLAnchorElement).click();
      return void setTimeout(() => URL.revokeObjectURL(to), 60_000);
    }
    // An iPhone's app has no place for it: it opens over the app, within the tap or not at all.
    if (link) return void window.open(link, "_blank");
    const { to } = await ask<{ to: string }>("saving", { chat, file: f.id });
    const a = h("a", { href: to, download: f.name }) as HTMLAnchorElement;
    a.click();
  }

  function offer(f: Held) {
    const button = (text: string, cls: string, first: SVGElement, does: () => Promise<void>) => {
      const el = h("button", { type: "button", class: cls }, first, h("span", { text })) as HTMLButtonElement;
      el.addEventListener("click", async () => {
        el.disabled = true;
        await does().catch((err) => toast(whyOf(err)));
        el.disabled = false;
      });
      return el;
    };
    const can = f.size! <= MOST_SHARED && shares(named(f));
    const down = () => svg(SAVE, 20, { stroke: 1.9 });
    buttons.replaceChildren(...(IOS && can
      ? [button(t("Save or share"), "rm-bt yes", svg(SHARE, 20, { stroke: 1.9 }), () => share(f))]
      : [...(can && TOUCH ? [button(t("Share"), "rm-bt", svg(SHARE, 20, { stroke: 1.9 }), () => share(f))] : []), button(t("Save"), "rm-bt yes", down(), () => save(f))]));
    if (IOS && can && f.size! <= AT_ONCE) void get(f).catch(() => {});
    if (IOS && AS_APP && !can && Now.phase !== "away") void ask<{ to: string }>("saving", { chat, file: f.id }).then(({ to }) => (link = to), () => {});
  }

  const el = h("section", { class: "rm-filepage" },
    bar(round(icon.back(), t("Back"), back), h("div", { class: "rm-title" }, name, aside), copies),
    h("div", { class: "rm-scroll" }, body), h("div", { class: "rm-answers" }, came, buttons));
  came.hidden = true;
  return {
    el,
    sync() {
      const f = Now.chat?.turns.flatMap((turn): Held[] => [...(turn.made ?? []), ...(turn.files ?? []).flatMap((x) => (x.id ? { id: x.id, name: x.name, size: x.size ?? null } : []))]).filter((m) => m.id === id).at(-1);
      const now = f ? JSON.stringify(f) : `${Now.gone} ${Now.phase === "away"} ${!!Now.chat}`;
      if (now === shown) return;
      shown = now;
      name.textContent = f?.name ?? t("File");
      aside.textContent = f ? about(f) : "";
      if (f && f.size != null) {
        file = f;
        whole = null;
        offer(f);
        return void show(f);
      }
      if (f) file = null;
      // The chat is on its way, or the page was opened on a file it no longer has.
      say(f || Now.gone || Now.chat ? t(GONE) : Now.phase === "away" ? t("The PC doesn't answer.") : t("Connecting…"));
      buttons.replaceChildren();
    },
    rest() {
      over.abort();
      URL.revokeObjectURL(picture);
    },
  };
}

/** A phone or a tablet: its panel is where a file goes from. */
const TOUCH = matchMedia("(hover: none) and (pointer: coarse)").matches;
const SAVE = "M12 4v10.5M7.5 10.5L12 15l4.5-4.5M5 19.5h14";
const SHARE = "M12 14.5V3.8M8 7.5l4-4 4 4M8 10.5H6.5a1.5 1.5 0 0 0-1.5 1.5v7A1.5 1.5 0 0 0 6.5 20.5h11a1.5 1.5 0 0 0 1.5-1.5v-7a1.5 1.5 0 0 0-1.5-1.5H16";
