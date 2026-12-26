// An email as its sender drew it, in the Email view (views/mail-view.ts): the
// rules that need no page, so tests/mail-html.test.mjs runs them as they are.
// The HTML comes from mail.rs (mail_html); the view shows it in a frame with
// no scripts, its links opened in the browser by a click, the images it links
// to (and its backgrounds) hidden until Load images. The frame has its own
// CSP (EMAIL_FRAME_CSP): nothing of the email reaches the web, whatever the
// island's own CSP lets in.

/** The images an email may load after Load images; the ones after stay hidden. */
export const MAX_EMAIL_IMAGES = 60;

/** How wide an HTML email is drawn for (most are made 600 px wide). */
export const EMAIL_WIDTH = 600;

/** The smallest an email is drawn to fit: below it, it scrolls sideways. */
const MIN_ZOOM = 0.5;

/** Elements an email can't keep: they run, load or go somewhere. */
export const DROPPED_TAGS = ["script", "noscript", "iframe", "frame", "frameset", "object", "embed", "applet", "base", "link", "meta", "form", "portal", "template"];

/**
 * The frame's sandbox: no scripts, no forms, no pop-ups, no navigation. Same
 * origin only so the island can fit it and hear its clicks: with scripts
 * allowed too, the email would be the island itself (its IPC), so never add
 * allow-scripts here (tests/mail-html.test.mjs checks it).
 */
export const EMAIL_FRAME_SANDBOX = "allow-same-origin";

/**
 * The frame's own CSP, put first in its document: nothing of the email is
 * fetched (its CSS, fonts, SVG, videos, forms), only the images Lumo hands
 * over (data:, blob:) are shown. It stands whatever the island's CSP is.
 */
export const EMAIL_FRAME_CSP = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:";

/** Whether `url` is an image on the web, which waits for Load images (https only: web_image.rs). */
export function webImageUrl(url: string): boolean {
  return /^https:\/\//i.test(url.trim());
}

/** Whether `url` is a data: URL, the pictures that come inside the email (mail.rs turns its cid: into them). */
export function isDataUrl(url: string): boolean {
  return /^data:/i.test(url.trim());
}

/**
 * The address an image of the email is asked at by Load images: its own when
 * https; an http one, or a "//site/…" one, on https (most image sites serve
 * both; web_image.rs only ever asks https, and one that doesn't answer stays
 * hidden). null for anything else (cid:, a path).
 */
export function httpsImage(url: string): string | null {
  const u = url.trim();
  if (/^https:\/\//i.test(u)) return u;
  if (/^http:\/\//i.test(u)) return `https://${u.slice(7)}`;
  if (u.startsWith("//") && u.length > 2) return `https:${u}`;
  return null;
}

/**
 * The web address of an element's background, which Load images downloads
 * too: its background attribute, else the first url() of background or
 * background-image in its style. null when it has none (or one of data:).
 * `empty`: the size attributes of an element with nothing in it, which alone
 * gives its background its size (one with words in it grows with them).
 */
export function backgroundUrl(attr: string | null, style: string, empty: { width: string | null; height: string | null } | null = null): string | null {
  // A tracker's address or a pixel's is never downloaded, as a background no more than as a picture.
  const ok = (u: string | null) => (u && !trackingPixel(u, empty?.width ?? null, empty?.height ?? null, empty ? style : "") ? u : null);
  const own = attr?.trim();
  if (own) return ok(httpsImage(own));
  const m = /(?:^|;)\s*background(?:-image)?\s*:[^;]*?url\(\s*(['"]?)([^'")\s]+)\1\s*\)/i.exec(style);
  return m ? ok(httpsImage(m[2])) : null;
}

/** Whether a link of the email opens in the browser on a click: http and https only. */
export function opensInBrowser(href: string): boolean {
  return /^https?:\/\//i.test(href.trim());
}

/**
 * What a click on a link of the email hands to the browser: the address as
 * the corner shows it (linkParts reads it the same way), with its spaces,
 * tabs and backslashes made what a browser makes of them. null for one that
 * opens nothing.
 */
export function browserUrl(href: string): string | null {
  if (!opensInBrowser(href)) return null;
  try {
    const u = new URL(href.trim());
    return u.hostname && /^https?:$/.test(u.protocol) ? u.href : null;
  } catch {
    return null;
  }
}

/**
 * A mailto: link of the email, as the mail program is handed it: only its
 * address ("mailto:ada@example.com"), never what it asks to fill in or attach
 * (?subject=, ?attach=). null for anything else.
 */
export function mailtoUrl(href: string): string | null {
  const m = /^mailto:([^?#]*)/i.exec(href.trim());
  if (!m) return null;
  let address: string;
  try {
    address = decodeURIComponent(m[1]).trim();
  } catch {
    return null;
  }
  return /^[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$/.test(address) ? `mailto:${address}` : null;
}

/** The place a link inside the email goes to ("#offerte" → "offerte"), or null for one that goes elsewhere. */
export function anchorOf(href: string): string | null {
  const h = href.trim();
  if (!h.startsWith("#") || h.length < 2) return null;
  try {
    return decodeURIComponent(h.slice(1));
  } catch {
    return h.slice(1);
  }
}

/**
 * What the corner says while the pointer is on a link: where it really goes,
 * its site always whole at its end (a long name keeps its last part, the
 * domain that owns it: "paypal.com.login-renewal.evil.example" is evil's),
 * then the path, without the query that tracks the click. null for a link
 * that goes nowhere a click takes.
 */
export function linkParts(href: string): { host: string; path: string } | null {
  if (!opensInBrowser(href)) return null;
  try {
    const u = new URL(href.trim());
    if (!u.hostname) return null;
    const host = u.hostname.length > 60 ? `…${u.hostname.slice(-59)}` : u.hostname;
    let path = u.pathname === "/" ? "" : safeDecode(u.pathname).replace(/\/$/, "");
    if (path.length > 60) path = `${path.slice(0, 59)}…`;
    return { host, path };
  } catch {
    return null;
  }
}

function safeDecode(path: string): string {
  try {
    return decodeURI(path);
  } catch {
    return path;
  }
}

/** How much an email `width` wide is shrunk to fit `room`: 1 when it fits. */
export function fitZoom(width: number, room: number): number {
  if (!(width > 0) || !(room > 0) || width <= room + 1) return 1;
  return Math.max(MIN_ZOOM, room / width);
}

/** The web images to load for Load images: each address once, in order, MAX_EMAIL_IMAGES at most. */
export function imagesToLoad(urls: string[]): string[] {
  return [...new Set(urls.map((u) => u.trim()).filter(webImageUrl))].slice(0, MAX_EMAIL_IMAGES);
}

/** How many of an email's web images Load images leaves out: past MAX_EMAIL_IMAGES, each address once. */
export function imagesLeftOut(urls: string[]): number {
  return Math.max(0, new Set(urls.map((u) => u.trim()).filter(webImageUrl)).size - MAX_EMAIL_IMAGES);
}

/**
 * The box a hidden image keeps (its stand-in is a 1×1 pixel): its own size
 * when the email gives its height; with only a width, "h" (48 px tall rather
 * than a square); with neither, "wh" (48 × 48). "auto" is no size.
 */
export function hiddenBox(width: string | null, height: string | null, style: string): "" | "h" | "wh" {
  const has = (attr: string | null, prop: string) =>
    /^\s*\d/.test(attr ?? "") || new RegExp(`(^|;)\\s*${prop}\\s*:\\s*\\d`, "i").test(style);
  if (has(height, "height")) return "";
  return has(width, "width") ? "h" : "wh";
}

/**
 * The services that count an email's opening with a picture of their own,
 * and the paths those pictures go by: never loaded, even after Load images.
 */
const TRACKER_HOSTS = /(^|\.)(list-manage\.com|mailtrack\.io|mailstat\.us|sidekickopen\d*\.com|getnotify\.com|bananatag\.com|yesware\.com|mixmax\.com|mailfoogae\.appspot\.com)$/i;
const TRACKER_PATHS = /\/(track\/open(\.php)?|wf\/open|e\/o\/[^/]+|tr\/op\/[^/]+|trk\/open|open\.php|o\.gif|open\.gif|open\.png|pixel(\.gif|\.png)?|beacon(\.gif|\.png)?)\/?$/i;

/** The width an email's picture is wanted at, given by widths in a srcset: the frame's (600 px) twice, for a sharp screen. */
const SRCSET_WIDTH = 1200;

/**
 * The candidates of a srcset, as a browser reads them: each address (which
 * may hold commas itself) with its width ("800w") or density ("2x", 1 when
 * it says none).
 */
function srcsetCandidates(srcset: string): { url: string; w: number; x: number }[] {
  const out: { url: string; w: number; x: number }[] = [];
  let at = 0;
  while (at < srcset.length) {
    while (at < srcset.length && /[\s,]/.test(srcset[at])) at++;
    let end = at;
    while (end < srcset.length && !/\s/.test(srcset[end])) end++;
    let url = srcset.slice(at, end);
    at = end;
    let descriptor = "";
    if (url.endsWith(",")) {
      url = url.replace(/,+$/, "");
    } else {
      // Up to the comma that ends the candidate (one inside brackets is the descriptor's own).
      let depth = 0;
      while (at < srcset.length && (srcset[at] !== "," || depth > 0)) {
        if (srcset[at] === "(") depth++;
        else if (srcset[at] === ")") depth = Math.max(0, depth - 1);
        descriptor += srcset[at++];
      }
    }
    if (!url) continue;
    const w = /(?:^|\s)(\d+)w(?:\s|$)/.exec(descriptor);
    const x = /(?:^|\s)(\d+(?:\.\d+)?|\.\d+)x(?:\s|$)/.exec(descriptor);
    out.push({ url, w: w ? Number(w[1]) : 0, x: x ? Number(x[1]) : 1 });
  }
  return out;
}

/**
 * The address an image of an email shows: its src, or with none (a picture
 * given only by srcset), the one of its srcset a browser would take in the
 * frame: by widths, the smallest at least SRCSET_WIDTH wide (else the
 * widest); by densities, the highest up to 2x (else the lowest). The frame
 * takes srcset out (views/mail-view.ts), so without this such an image would
 * never load, not even after Load images.
 */
export function imageSource(src: string, srcset: string): string {
  const own = src.trim();
  if (own) return own;
  const all = srcsetCandidates(srcset);
  const wide = all.filter((c) => c.w > 0).sort((a, b) => a.w - b.w);
  if (wide.length) return (wide.find((c) => c.w >= SRCSET_WIDTH) ?? wide[wide.length - 1]).url;
  const dense = all.filter((c) => c.x > 0).sort((a, b) => a.x - b.x);
  if (!dense.length) return "";
  return (dense.filter((c) => c.x <= 2).pop() ?? dense[0]).url;
}

/** The pixels in each of CSS's lengths, those that don't hang on the page's size; a font's size is taken as 16 px. */
const CSS_PX: Record<string, number> = { "": 1, px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, q: 96 / 101.6, em: 16, rem: 16, ex: 8, ch: 8 };

/** The sizes in px an element is given for `prop`: its attribute's, then its style's. */
function sizesOf(attr: string | null, prop: "width" | "height", style: string): { own: number[]; styled: number[] } {
  // The attribute as a browser reads it: its number, whatever follows, unless a percentage.
  const own = /^\s*(\d+(?:\.\d*)?|\.\d+)\s*(%?)/.exec(attr ?? "");
  const styled = [...style.matchAll(new RegExp(`(?:^|;)\\s*${prop}\\s*:\\s*\\+?(\\d+(?:\\.\\d+)?|\\.\\d+)([a-z]*|%)\\s*(?:!\\s*important\\s*)?(?=;|$)`, "gi"))];
  const px = (n: string, unit: string) => (Number(n) === 0 ? 0 : Number(n) * (CSS_PX[unit.toLowerCase()] ?? NaN));
  return { own: own ? [px(own[1], own[2])] : [], styled: styled.map((m) => px(m[1], m[2])) };
}

/** A web address's path as its server reads it: "%6Fpen.gif" is open.gif. */
function plainPath(path: string): string {
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

/**
 * Whether an image of an email is there to tell its sender it was opened:
 * a picture of 2 × 2 px or less (or 0 wide or tall), or one from a service
 * or a path made for that (TRACKER_HOSTS, TRACKER_PATHS). Never loaded. One
 * its style hides (display: none, max-height: 0) is not one for that:
 * newsletters hide their phone pictures that way and show them from their own
 * CSS. An image like any other can still carry who it was sent to in its
 * address: only not loading it keeps the opening quiet.
 */
export function trackingPixel(src: string, width: string | null, height: string | null, style: string): boolean {
  const w = sizesOf(width, "width", style);
  const tall = sizesOf(height, "height", style);
  const tiny = (s: typeof w) => [...s.own, ...s.styled].some((px) => px < 3);
  if (tiny(w) && tiny(tall)) return true;
  const hidden = /(^|;)\s*(display\s*:\s*none|max-height\s*:\s*0)/i.test(style);
  if ([...w.own, ...tall.own, ...(hidden ? [] : [...w.styled, ...tall.styled])].includes(0)) return true;
  try {
    const u = new URL(httpsImage(src) ?? src.trim());
    return TRACKER_HOSTS.test(u.hostname) || TRACKER_PATHS.test(u.pathname) || TRACKER_PATHS.test(plainPath(u.pathname));
  } catch {
    return false;
  }
}

/** What an email's HTML from Rust (mail.rs MailHtml) reads as: its own text, or its bytes in their charset; "" for none. */
export function readMailHtml(raw: unknown): string {
  const got = (raw ?? {}) as { html?: unknown; bytes?: unknown; charset?: unknown };
  if (typeof got.html === "string" && got.html) return got.html;
  if (typeof got.bytes !== "string" || !got.bytes) return "";
  let bytes: Uint8Array;
  try {
    bytes = Uint8Array.from(atob(got.bytes), (c) => c.charCodeAt(0));
  } catch {
    return "";
  }
  const label = typeof got.charset === "string" ? got.charset.trim() : "";
  try {
    return new TextDecoder(label || "utf-8").decode(bytes);
  } catch {
    // A charset no browser knows: read as UTF-8, what most mail is.
    return new TextDecoder("utf-8").decode(bytes);
  }
}

/** Whether an attribute of an email's element is dropped: event handlers, links to scripts, and the ones below. */
export function droppedAttribute(name: string, value: string): boolean {
  const n = name.toLowerCase();
  if (n.startsWith("on")) return true;
  // A shadow root declared in the HTML would hold a page this cleaning never sees;
  // a name would stand for the frame's own methods (document.addEventListener…).
  if (n === "shadowrootmode" || n === "shadowroot" || n === "name") return true;
  // Lumo's own marks (data-lumo-src: an image to load): never the email's.
  if (n.startsWith("data-lumo-")) return true;
  if (n === "href" || n === "src" || n === "action" || n === "formaction" || n === "xlink:href") {
    return /^\s*(javascript|vbscript|data:text\/html)/i.test(value.replace(/[\u0000-\u001f]/g, ""));
  }
  return false;
}

/** The style the frame adds: a white page, the hidden images as a grey box with an image's sign. */
export const EMAIL_FRAME_STYLE = `
html { background: #fff; overflow-y: hidden; }
body { margin: 0; padding: 12px 14px; background: #fff; color: #1f2329; font: 14px/1.5 -apple-system, "Segoe UI", system-ui, sans-serif; overflow-wrap: break-word; }
img[data-lumo-src] { background: #eef0f3 url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='22' height='22' viewBox='0 0 24 24' fill='none' stroke='%23a3a9b3' stroke-width='1.6'%3E%3Crect x='3' y='5' width='18' height='14' rx='2'/%3E%3Ccircle cx='9' cy='10' r='1.6'/%3E%3Cpath d='M4 17l5-5 4 4 3-3 4 4'/%3E%3C/svg%3E") center / 22px no-repeat; border-radius: 6px; }
img[data-lumo-src][width="1"], img[data-lumo-src][height="1"] { background: none; }
img[data-lumo-src][data-lumo-box="h"] { height: 48px !important; }
img[data-lumo-src][data-lumo-box="wh"] { width: 48px !important; height: 48px !important; }
a { cursor: pointer; }
`;
