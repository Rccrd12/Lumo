// Island geometry: the size of each view and where Lumo sits in it. All values
// are logical pixels.

export type IslandMode = "hidden" | "compact" | "expanded";

export type IslandViewName =
  | "overview"
  /** The home (views/home.ts): what waits for you, the sessions, the live activities, the field. */
  | "home"
  | "approval"
  | "question"
  | "error"
  | "finished"
  | "upload"
  | "uploading"
  | "prompt"
  | "note"
  | "settings"
  | "greeting"
  | "recap"
  | "wardrobe"
  | "live"
  | "tools"
  /** The Email view (views/mail-view.ts): every address's emails, opened from the home's Email tile. */
  | "mail"
  /** The plan of an agent using the computer (views/computer-plan.ts): shown a moment as it starts and at each step done, and while paused with Esc. */
  | "computer"
  /** The agents' browser (views/browser-watch.ts): the hidden tabs of the chat's agents, live, one large or all side by side. */
  | "browser";

export type BotStateName =
  | "idle"
  | "working"
  | "thinking"
  | "searching"
  | "approval"
  | "question"
  | "error"
  | "finished"
  | "ratelimit"
  | "sleeping"
  | "dizzy";

export type BotEmoteName = "love" | "surprised" | "proud" | "wink" | "yawn" | "happy" | "annoyed";

export type AgentLayoutMode = "none" | "grid" | "pills" | "column";

export interface ViewLayout {
  height: number;
  botX: number;
  botY: number | null; // null = auto-centred
  botDiameter: number;
  agentMode: AgentLayoutMode;
}

/** The island's zoom range and default — island.rs has the same. */
export const DEFAULT_ISLAND_ZOOM = 1.15;
export const MIN_ISLAND_ZOOM = 0.8;
export const MAX_ISLAND_ZOOM = 1.6;

// No notch on a PC: these are the hidden/compact sizes from docs/SPEC.md.
export const NOTCH_W = 184;
export const NOTCH_H = 32;
export const COMPACT_W = 288; // NOTCH_W + 104

/**
 * Settings → Island → Closed island width (island.rs compact_width_of): the
 * closed island alone, the rest keeps its size. "normal" is COMPACT_W; "lumo"
 * keeps just Lumo's room and, mirrored, the energy leaf's (style.css #energy-leaf).
 * What the closed island says still widens it as much as it needs.
 */
export function compactWidth(name: string | undefined): number {
  switch (name) {
    case "narrower": return 216;
    case "narrow": return 144;
    case "lumo": return 72;
    default: return COMPACT_W;
  }
}
/**
 * Lumo's centre from the compact island's left end: close to it, about as
 * far as he is from its top and bottom.
 */
export const COMPACT_BOT_X = 18;
/**
 * The closed island grows to say something (core/compact.ts), as wide as what
 * it says and no wider, up to these: one live activity, two, more side by
 * side; a new email opens it into a small card. Only on the top and bottom
 * edges; standing upright on a side it stays as it is.
 */
export const COMPACT_SIZES = {
  one: { w: 380, h: NOTCH_H },
  two: { w: 540, h: NOTCH_H },
  many: { w: 620, h: NOTCH_H },
  mail: { w: 452, h: 120 },
  approval: { w: 452, h: 92 },
} as const;
export const EXPANDED_W = 640;
/**
 * While an agent uses the computer without a plan to show (or upright on a
 * side) the closed island is Lumo alone, round and yellow in the middle of a
 * short pill: nothing else is said beside him.
 */
export const COMPUTER_COMPACT_W = 144;
/**
 * With a plan, on the top or bottom edge, the closed island says the step
 * under way, the plan's segments, how far it is and Esc (views/computer-plan.ts
 * ComputerPill): as wide as that, from the short pill up to this.
 */
export const COMPUTER_COMPACT_MAX_W = COMPACT_SIZES.two.w;

/**
 * The closed island while an agent uses the computer, and Lumo in it (cy from
 * its top edge). `content`: how wide what it says next to Lumo needs it (0:
 * nothing to say): Lumo then sits at its left end, where he is on any closed
 * island that says something. Upright on a side it stays the short pill.
 */
export function computerCompact(dock: Dock, content = 0): { w: number; h: number; bot: BotPlacement } {
  if (content > 0 && !isUpright(dock)) {
    const w = Math.round(Math.min(COMPUTER_COMPACT_MAX_W, Math.max(COMPUTER_COMPACT_W, content)));
    // The closed island's place for his eyes (island.ts updateBotTargets adds 4 to COMPACT_BOT_X there).
    return { w, h: NOTCH_H, bot: { cx: COMPACT_BOT_X + 4, cy: NOTCH_H / 2, diameter: 20, opacity: 1 } };
  }
  const bot = { cx: COMPUTER_COMPACT_W / 2, cy: NOTCH_H / 2, diameter: 20, opacity: 1 };
  return isUpright(dock) ? { w: NOTCH_H, h: COMPUTER_COMPACT_W, bot } : { w: COMPUTER_COMPACT_W, h: NOTCH_H, bot };
}

/** One step of the computer use plan (views/computer-plan.ts .cu-step), and how many show before the list scrolls. */
export const COMPUTER_STEP_H = 30;
export const COMPUTER_MAX_STEPS = 8;

/**
 * The island's height for the computer use plan (look-new.css-like rules in
 * views/computer-plan.css): the top bar, the "Paused" banner, the agent's
 * answer or "is reading", the plan's box (its head and steps), the field to
 * write to the agent, and the footer (a countdown, or the buttons).
 */
export function computerViewHeight(steps: number, parts: { banner?: boolean; note?: boolean; field?: boolean; buttons?: boolean; footer?: boolean }): number {
  let h = 42 + 4 + 14;
  if (parts.banner) h += 34 + 8;
  if (parts.note) h += 36 + 8;
  h += 36 + (steps > 0 ? Math.min(steps, COMPUTER_MAX_STEPS) * COMPUTER_STEP_H + 6 : 0) + 2;
  if (parts.field) h += 40 + 10;
  if (parts.buttons) h += 34 + 10;
  else if (parts.footer) h += 22 + 10;
  return h;
}
/** The uploading view's track: 36 pt in from either side of the island (views/upload.ts). */
export const UPLOAD_TRACK_INSET = 36;
/** How much higher the uploading view's track sits when several files were dropped (.up-card.many in style.css). */
export const UPLOAD_MANY_LIFT = 18;

export const ROUNDED_CORNER = 14; // hidden / compact
/** Between the island and the edge of the screen it is docked to (island.rs EDGE_GAP). */
export const EDGE_GAP = 10;

/**
 * Settings → Island → Distance from the edge (island.rs edge_gap_of): "none";
 * "light", the usual one (EDGE_GAP); "medium", just enough for the cursor to
 * cross the top of the screen above the island without opening it (past the
 * island's 14 px hover margin); "wide".
 */
export function edgeGap(name: string | undefined): number {
  switch (name) {
    case "none": return 0;
    case "medium": return 18;
    case "wide": return 28;
    default: return EDGE_GAP;
  }
}export const EXPANDED_CORNER = 22;

export const VIEW_LAYOUTS: Record<IslandViewName, ViewLayout> = {
  overview: { height: 160, botX: 68, botY: null, botDiameter: 58, agentMode: "pills" },
  // Its geometry is its own (island.ts targetSize, homeHeight).
  home: { height: 160, botX: 68, botY: null, botDiameter: 58, agentMode: "none" },
  approval: { height: 160, botX: 62, botY: null, botDiameter: 56, agentMode: "column" },
  question: { height: 160, botX: 62, botY: null, botDiameter: 56, agentMode: "column" },
  error: { height: 160, botX: 62, botY: null, botDiameter: 58, agentMode: "column" },
  finished: { height: 160, botX: 62, botY: null, botDiameter: 58, agentMode: "column" },
  // Lumo in the card's top-left corner, where the drop sequence keeps him (upload/sequence.ts USC.REST_X/Y).
  upload: { height: 176, botX: 70, botY: 90, botDiameter: 62, agentMode: "column" },
  // botY 103 = bar top (42 + 58) + 3, so the dot really rides the bar.
  uploading: { height: 176, botX: 46, botY: 103, botDiameter: 20, agentMode: "none" },
  prompt: { height: 160, botX: 52, botY: null, botDiameter: 44, agentMode: "column" },
  note: { height: 160, botX: 60, botY: null, botDiameter: 50, agentMode: "column" },
  // The whole Settings page in a frame (views/settings-frame.ts): room for it
  // (the list of sections and the search above it, whole), and Lumo steps
  // aside to leave it the full width. Within island.rs PANEL_H with the widest gap.
  settings: { height: 450, botX: 54, botY: 64, botDiameter: 0, agentMode: "none" },
  greeting: { height: 150, botX: 320, botY: 90, botDiameter: 0, agentMode: "none" },
  // 24 more than the other cards, for the two lines with top agent, project,
  // busiest day, longest session, permissions and questions.
  recap: { height: 184, botX: 62, botY: null, botDiameter: 58, agentMode: "column" },
  // 44 more than the other cards, for computer use on a line under the edge lights.
  wardrobe: { height: 204, botX: 68, botY: null, botDiameter: 58, agentMode: "none" },
  // A Gemini Live call (views/live.ts): the chat's room, Lumo where he is in it.
  live: { height: 240, botX: 52, botY: null, botDiameter: 44, agentMode: "column" },
  // The Tools tab (views/tools.ts): the list, Lumo where he is in the chat.
  tools: { height: 340, botX: 52, botY: null, botDiameter: 44, agentMode: "none" },
  // The Email view (views/mail-view.ts): the addresses' buttons and a list, as the Tools tab.
  mail: { height: 340, botX: 52, botY: null, botDiameter: 44, agentMode: "none" },
  // The agents' browser (views/browser-watch.ts): room for a tab's page, wide as a page wants (BROWSER_VIEW_W),
  // and tall enough for its whole page at that width (browserViewHeight), within BROWSER_VIEW_MAX_H.
  browser: { height: 440, botX: 52, botY: null, botDiameter: 44, agentMode: "none" },
  // The computer use plan (views/computer-plan.ts): its own height, for its steps (computerViewHeight).
  computer: { height: 160, botX: 52, botY: null, botDiameter: 44, agentMode: "none" },
};

// The upload views above are only the fallback geometry. Once a file is actually
// dropped the whole sequence — Lumo included — is drawn by src/upload, which
// owns its own constants (USC, upload/sequence.ts).

/** The question view with options to pick from: room for two rows of them. */
export const QUESTION_PICKER_H = 200;

/** The permission card with an email the AI wants to send: room to read it before Send. */
export const EMAIL_CARD_H = 344;
/**
 * The tallest a permission card grows to show all it holds (views.ts
 * fitHeight): its command scrolls past six lines, so this is room to spare.
 */
export const APPROVAL_MAX_H = 440;

/** Chat view grows with the conversation — IslandContainer.chatPromptHeight. */
export function chatPromptHeight(messageCount: number): number {
  return Math.min(300, 240 + messageCount * 40);
}

/** The most the chat grows by itself for a long answer; a height dragged to goes past it. */
export const CHAT_AUTO_MAX_H = 440;
/** The chat less its messages: the top bar, the buttons over the field, the field. */
const CHAT_CHROME_H = 156;
/** One line of a message in the chat (style.css .md-p). */
const CHAT_LINE_H = 22;

/**
 * The lines a card that puts the chat's CLI right takes (views/chat-fix.ts:
 * its title, two lines of words, its buttons or the install command, the
 * room around it), on top of its message's own words.
 */
export const FIX_CARD_LINES = 6;

/**
 * Roughly how many lines the last two messages take in the chat, at about
 * 7.3 px a letter across the island less 60 px: a table row counts a little
 * more than a line, a blank line half of one, each message one and a half
 * for the room around it and its buttons, and a card that puts the CLI right
 * (sign in, install, connect agy) FIX_CARD_LINES more.
 */
export function chatTextLines(messages: readonly { content: string; fix?: string }[], islandW: number): number {
  const perLine = Math.max(20, Math.floor((islandW - 60) / 7.3));
  let lines = 0;
  for (const m of messages.slice(-2)) {
    lines += 1.5;
    if (m.fix) lines += FIX_CARD_LINES;
    for (const line of m.content.replace(/\r\n/g, "\n").split("\n")) {
      const text = line.trim();
      if (!text) lines += 0.5;
      else if (/^\|?\s*:?-{3,}/.test(text)) continue;
      else if (text.startsWith("|")) lines += 1.6;
      else lines += Math.ceil(Array.from(text).length / perLine);
    }
  }
  return lines;
}

/**
 * The chat's height for what its last messages say (chatTextLines): taller
 * than chatPromptHeight for a long answer, up to CHAT_AUTO_MAX_H, so it is
 * not read through a slit; the island's own when they are short.
 */
export function chatAutoHeight(messages: readonly { content: string; fix?: string }[], islandW: number): number {
  return Math.min(CHAT_AUTO_MAX_H, Math.round(CHAT_CHROME_H + chatTextLines(messages, islandW) * CHAT_LINE_H));
}

export const MIN_ISLAND_W = 560;
export const MAX_ISLAND_W = 1200;
/** The agents' browser view's least width (views/browser-watch.ts): a page's picture big enough to read. */
export const BROWSER_VIEW_W = 860;
/** The agents' browser view's tallest by itself (island.rs BROWSER_H: its window keeps room for it). */
export const BROWSER_VIEW_MAX_H = 720;
/** The browser view less its page: the top bar, the tabs, the page's address bar, the line under it. */
const BROWSER_CHROME_H = 187;
/** The browser view's page less the island's width: the view's sides and the frame's border. */
const BROWSER_PAGE_SIDES = 56;

/**
 * The agents' browser view as tall as its whole page needs at the island's
 * width `w` (a tab is 1280 × 800, 16:10), within BROWSER_VIEW_MAX_H: a
 * taller page than there is room for shows whole too, smaller (style.css .bw-body.one).
 */
export function browserViewHeight(w: number): number {
  return Math.min(BROWSER_VIEW_MAX_H, BROWSER_CHROME_H + Math.ceil(((w - BROWSER_PAGE_SIDES) * 10) / 16));
}
/** A height the user dragged the island to — island.rs clamps it the same. */
export const MIN_ISLAND_H = 160;
export const MAX_ISLAND_H = 640;
/** The chat never gets shorter than this, whatever height was picked. */
const MIN_CHAT_H = 200;
/** The chat's message count while a list (models, past chats, screen) fills it: the most room. */
export const CHAT_PANEL_OPEN = 99;
/** A list open in the chat needs room for its rows and the text field below it. */
const MIN_PANEL_H = 340;
/** The chat's message count while the Listening panel fills it: its rows want more room than a list. */
export const CHAT_LISTENING = 149;
const MIN_LISTENING_H = 440;
/** The chat's message count in the tool workshop, whose panel needs room for its draft and buttons. */
export const CHAT_FORGE = 199;
const MIN_FORGE_H = 440;

/** The display edge the island hangs from. */
export type Dock = "top" | "bottom" | "left" | "right";

export function parseDock(v: unknown): Dock {
  return v === "bottom" || v === "left" || v === "right" ? v : "top";
}

/** On a side the closed island stands upright. */
export function isUpright(dock: Dock): boolean {
  return dock === "left" || dock === "right";
}

/** What the user dragged the grips to: the open island's width, its height (0 = each view's own). */
export interface IslandShape {
  width: number;
  height: number;
}

export const DEFAULT_SHAPE: IslandShape = { width: EXPANDED_W, height: 0 };

/**
 * The slot a view's size is kept under (island.rs SIZE_SLOTS): the chat and a
 * Gemini Live call (which takes the chat's room) share one, every other view
 * has its own, so resizing the chat leaves the home as it was. Null for the
 * launch greeting, the drop zone and the upload, which keep their own size
 * whatever was dragged (islandSize).
 */
export function sizeSlot(view: IslandViewName): string | null {
  if (view === "greeting" || view === "upload" || view === "uploading") return null;
  return view === "prompt" || view === "live" ? "chat" : view;
}

/** The sizes the grips left: one per view's slot, and the one every view shared before. */
export interface KeptSizes {
  islandWidth: number;
  islandHeight: number;
  islandSizes?: Partial<Record<string, { width: number; height: number }>>;
}

/** What the grips were dragged to for `view`: its own size, or the shared one when it has none yet. */
export function viewShape(kept: KeptSizes, view: IslandViewName): IslandShape {
  const slot = sizeSlot(view);
  const own = slot ? kept.islandSizes?.[slot] : undefined;
  return own ? { width: own.width, height: own.height } : { width: kept.islandWidth, height: kept.islandHeight };
}

export function islandWidth(shape: IslandShape): number {
  return Number.isFinite(shape.width) ? Math.min(MAX_ISLAND_W, Math.max(MIN_ISLAND_W, shape.width)) : EXPANDED_W;
}

/** The picked height, in range, or 0 when none was picked. */
export function pickedHeight(shape: IslandShape): number {
  const h = shape.height;
  if (!Number.isFinite(h) || h <= 0) return 0;
  return Math.min(MAX_ISLAND_H, Math.max(MIN_ISLAND_H, h));
}

/** The chat's height: the one picked, or one that grows with the messages. */
export function chatHeight(shape: IslandShape, messageCount: number): number {
  const picked = pickedHeight(shape);
  const floor = messageCount >= CHAT_FORGE
    ? MIN_FORGE_H
    : messageCount >= CHAT_LISTENING ? MIN_LISTENING_H : messageCount >= CHAT_PANEL_OPEN ? MIN_PANEL_H : MIN_CHAT_H;
  return Math.max(floor, picked > 0 ? picked : chatPromptHeight(messageCount));
}

/** The island's resize grips: its four edges and four corners. */
export type Grip = "left" | "right" | "top" | "bottom" | "top-left" | "top-right" | "bottom-left" | "bottom-right";

export const GRIPS: Grip[] = ["left", "right", "top", "bottom", "top-left", "top-right", "bottom-left", "bottom-right"];

/**
 * An offset this far along its edge, either way, puts the island in that
 * end's corner (Rust island.rs CORNER): the window stops against the end of
 * the edge and the island is drawn against it, closed or open.
 */
export const CORNER_OFFSET = 100_000;

/** The end of its edge the island is in the corner of: the left (or top) one, the right (or bottom) one, or none. */
export type Corner = "start" | "end" | null;

export function cornerOf(offset: number): Corner {
  if (!Number.isFinite(offset) || Math.abs(offset) < CORNER_OFFSET) return null;
  return offset < 0 ? "start" : "end";
}

/**
 * How a grip changes the size, given the edge the island hangs from: 2 for a
 * side whose opposite side follows it (the island stays centred), ±1 for a
 * free edge, 0 for a size it leaves alone. Null: that grip is on the docked
 * edge, or on the side against the corner it is in, so it is not offered; in
 * a corner the other side is free. island.rs applies the same factors.
 */
export function gripFactors(grip: Grip, dock: Dock, corner: Corner = null): { fx: number; fy: number } | null {
  const sides = grip.split("-");
  if (sides.includes(dock)) return null;
  const across = isUpright(dock);
  const held = corner == null ? null : across ? (corner === "start" ? "top" : "bottom") : corner === "start" ? "left" : "right";
  if (held && sides.includes(held)) return null;
  // Along the edge a side's opposite follows it, keeping the island centred; not in a corner.
  const along = corner == null ? 2 : 1;
  let fx = 0;
  let fy = 0;
  for (const side of sides) {
    if (side === "left") fx = across ? -1 : -along;
    if (side === "right") fx = across ? 1 : along;
    if (side === "top") fy = across ? -along : -1;
    if (side === "bottom") fy = across ? along : 1;
  }
  return { fx, fy };
}

/** A grip being dragged (island.ts): the factors it moves the size by, the edge the island hangs from, and where it was drawn when the drag began. */
export interface ResizePin {
  fx: number;
  fy: number;
  dock: Dock;
  from: { x: number; y: number; w: number; h: number };
  /** How far the window's top left corner moved since then, in page pixels (island.rs grown_frame). */
  moved: { x: number; y: number };
}

/**
 * Where the island is drawn while a grip is dragged: where it was on the
 * screen, growing or shrinking as the grip's factors say (gripFactors: 2
 * keeps its middle, 1 its left or top side, −1 its right or bottom one); a
 * size the grip leaves alone keeps the side it hangs from. The window grows
 * meanwhile (island.rs resize) from its top left corner, which moves only
 * against the end of the display (`moved`, taken back): the island never
 * follows the middle of a window that changes size under it.
 */
export function pinnedRect(pin: ResizePin, w: number, h: number): { x: number; y: number; w: number; h: number } {
  const { fx, fy, dock, from, moved } = pin;
  const keepX = fx !== 0 ? fx : dock === "left" ? 1 : dock === "right" ? -1 : 2;
  const keepY = fy !== 0 ? fy : dock === "top" ? 1 : dock === "bottom" ? -1 : 2;
  const along = (keep: number, start: number, size: number, now: number) =>
    keep === 1 ? start : keep === -1 ? start + size - now : start + (size - now) / 2;
  return { x: along(keepX, from.x, from.w, w) - moved.x, y: along(keepY, from.y, from.h, h) - moved.y, w, h };
}

export function islandSize(
  mode: IslandMode,
  view: IslandViewName,
  chatCount = 0,
  shape: IslandShape = DEFAULT_SHAPE,
  dock: Dock = "top",
  peek: { w: number; h: number } | null = null,
  compactW = COMPACT_W,
): { w: number; h: number } {
  const upright = isUpright(dock);
  switch (mode) {
    case "hidden": {
      // No notch to hide inside on a PC: the island retracts into the edge of
      // the screen instead of sitting there as a bar. Never wider than the
      // closed island, so a narrow one does not widen as it goes.
      const hiddenW = Math.min(NOTCH_W, compactW);
      return upright ? { w: 0, h: hiddenW } : { w: hiddenW, h: 0 };
    }
    case "compact":
      if (upright) return { w: NOTCH_H, h: compactW };
      return peek ? { w: Math.max(compactW, peek.w), h: Math.max(NOTCH_H, peek.h) } : { w: compactW, h: NOTCH_H };
    case "expanded": {
      // The launch greeting is drawn in a fixed 640 × 150 space
      // (character/greeting.ts): a size dragged for the other views would leave it
      // off-centre in a box too big for it.
      if (view === "greeting") return { w: EXPANDED_W, h: VIEW_LAYOUTS.greeting.height };
      // A file being dropped, and the upload after it, are a moment: their own
      // compact size, never the one dragged for the other views, which could
      // turn the drop zone into a wall over half the screen.
      if (view === "upload" || view === "uploading") return { w: EXPANDED_W, h: VIEW_LAYOUTS[view].height };
      const h = view === "prompt"
        ? chatHeight(shape, chatCount)
        : Math.max(VIEW_LAYOUTS[view].height, pickedHeight(shape));
      // A web page is wide: the agents' browser never narrower than BROWSER_VIEW_W.
      if (view === "browser") return { w: Math.max(islandWidth(shape), BROWSER_VIEW_W), h };
      return { w: islandWidth(shape), h };
    }
  }
}

export interface BotPlacement {
  cx: number;
  cy: number;
  diameter: number;
  opacity: number;
}

/** Room around his eyes that still counts as them (px), for a hand that lands a little off. */
export const EYES_HIT_PAD = 6;

/**
 * Whether a point (measured from the island's top-left corner) is on Lumo.
 * Whole, he is the circle of his canvas. As his eyes alone on the open island
 * (engine.ts eyesOnly: the island is his body), he is only his eyes: the box
 * of the two (looks.ts LOOK_EYES, with room for where they look and their
 * bob) and EYES_HIT_PAD around it. The rest — the top bar's sides, the model
 * picker's provider chips right under him — belongs to the island, and a
 * press or the mouse resting there never pokes him or makes him blink.
 */
export function onLumo(
  x: number,
  y: number,
  bot: { cx: number; cy: number; size: number },
  eyesOnly: boolean,
): boolean {
  if (eyesOnly) {
    // His radius R is 0.3 of the canvas (engine.ts drawRound); the eyes sit
    // at ±0.3 R, 0.19 R wide and 0.4 R tall, and look up to 0.1 R aside.
    const R = bot.size * 0.3;
    return Math.abs(x - bot.cx) <= 0.5 * R + EYES_HIT_PAD &&
      Math.abs(y - bot.cy) <= 0.3 * R + EYES_HIT_PAD;
  }
  const r = bot.size / 2;
  return (x - bot.cx) ** 2 + (y - bot.cy) ** 2 <= r * r;
}

/** IslandRootView.botPosition — cy is measured from the island's top edge. */
export function botPosition(
  mode: IslandMode,
  view: IslandViewName,
  islandH: number,
  uploadProgress = 0,
  islandW = EXPANDED_W,
  uploadMany = false,
): BotPlacement {
  switch (mode) {
    case "hidden":
      return { cx: 46, cy: 16, diameter: 6, opacity: 0 };
    case "compact":
      return { cx: COMPACT_BOT_X, cy: 16, diameter: 20, opacity: 1 };
    case "expanded": {
      const layout = VIEW_LAYOUTS[view];
      if (view === "uploading") {
        return {
          // Along the track, as wide as the card leaves it (views/upload.ts):
          // a smaller island has a shorter track.
          cx: UPLOAD_TRACK_INSET + uploadProgress * Math.max(0, islandW - 2 * UPLOAD_TRACK_INSET),
          // Several files: the track sits higher, their own bars under it (.up-card.many).
          cy: (layout.botY ?? 103) - (uploadMany ? UPLOAD_MANY_LIFT : 0),
          diameter: layout.botDiameter,
          opacity: 1,
        };
      }
      if (layout.botY != null) {
        return { cx: layout.botX, cy: layout.botY, diameter: layout.botDiameter, opacity: 1 };
      }
      // Centre of the fixed 84 pt card (8 pt top inset + 34 pt header → content at y = 42)
      const headerBottom = 42;
      const cardH = 84;
      const cy = headerBottom + (islandH - headerBottom - cardH) / 2 + cardH / 2;
      return { cx: layout.botX, cy, diameter: layout.botDiameter, opacity: 1 };
    }
  }
}

/**
 * Lumo sits in the middle of the open island's top bar (8 pt inset + 34 pt header), as his
 * eyes alone (engine.ts eyesOnly: the diameter sizes them), and the views take
 * the whole width. Null where he stays where he is: the greeting and the
 * Settings frame have none.
 */
export const NEW_LOOK_BOT = { cy: 25, diameter: 64 } as const;
/** The closed island shows his eyes alone, bigger than the whole ring was. */
export const NEW_LOOK_COMPACT_DIAMETER = 40;

/** In the new look a few views take more height, for what the board gives them (look-new.css). */
/** Plus the line "Allow for this session" under the permission's two buttons. */
export const NEW_LOOK_SESSION_ALLOW_H = 30;
/** The new look's overview while a plan's usage card is open in it (views/usage.ts PlanCard): its limits whole. */
export const NEW_LOOK_PLAN_CARD_H = 252;
/** The new look's overview while the GitHub card shows a list (views/github.ts listDetail): three rows whole, the fourth showing. */
export const NEW_LOOK_GH_LIST_H = 304;

/** The new look's overview with a program's sessions in the background (views/background.ts): its label, rows and note whole. */
export function newLookBackgroundHeight(rows: number): number {
  return 110 + rows * 60;
}

/** The steps a plan asking to start shows before its list scrolls (look-new.css .plan-ask-steps). */
export const PLAN_ASK_MAX_STEPS = 8;

/**
 * How much taller than a permission card the new look's card for a plan is:
 * its steps (28 px each, up to PLAN_ASK_MAX_STEPS, in a box) take the place of
 * the command and of the line saying what it is for.
 */
export function planAskExtra(steps: number): number {
  return Math.min(steps, PLAN_ASK_MAX_STEPS) * 28 + 12 - 62;
}

export const NEW_LOOK_HEIGHT: Partial<Record<IslandViewName, number>> = { approval: 196, overview: 184, tools: 372, wardrobe: 236, mail: 440 };

/**
 * The Tools tab as tall as its rows (50 px each, 5 between them) above "Add a
 * tool", up to the new look's 372, past which the list scrolls; its full
 * height while a tool is open or there is none (rows null).
 */
export function toolsViewHeight(rows: number | null): number {
  const most = NEW_LOOK_HEIGHT.tools ?? 372;
  return rows == null ? most : Math.min(most, 161 + rows * 55);
}

/** The error card with the last step in grey under the reason (views.ts buildError): one line more. */
export function errorCardHeight(lastStep: boolean): number {
  return VIEW_LAYOUTS.error.height + (lastStep ? 18 : 0);
}

/**
 * The finished card: Claude's final message on up to three lines (style.css
 * .title.final), counted from its length at about 7.2 px a letter across the
 * card's text (the island less 50 px).
 */
export function finishedCardHeight(text: string, islandW: number): number {
  const perLine = Math.max(20, Math.floor((islandW - 50) / 7.2));
  const lines = Math.min(3, Math.max(1, Math.ceil(Array.from(text).length / perLine)));
  return VIEW_LAYOUTS.finished.height + (lines - 1) * 21;
}

/** The new look's question card: its options one under the other, each this tall with its description. */
export const NEW_LOOK_OPTION_H = 46;
export function newLookQuestionHeight(options: number, multiSelect: boolean): number {
  return 156 + (options + (multiSelect ? 1 : 0)) * NEW_LOOK_OPTION_H;
}

/**
 * The question card's height for all its questions, at most `max`: as tall as
 * the tallest, since the second or third may have more choices than the first.
 */
export function questionsHeight(questions: readonly { options: readonly unknown[]; multiSelect?: boolean }[], max = 440): number {
  return Math.min(max, Math.max(0, ...questions.map((q) => newLookQuestionHeight(q.options.length, q.multiSelect === true))));
}

/** The new look's home is this much wider than the other views (880 at the usual width): wider rather than taller (views/home.ts). */
export const NEW_LOOK_HOME_W = 880;
/**
 * How narrow the new look's home goes: its grips take the width below the
 * other views' narrowest (Rust island.rs NARROWEST), the tiles two to a row
 * still whole and the sessions' column room for its lines. Three tiles side
 * by side need more, and keep the home at NEW_LOOK_HOME_THREE_MIN_W.
 */
export const NEW_LOOK_HOME_MIN_W = 680;
export const NEW_LOOK_HOME_THREE_MIN_W = 800;
/** The narrowest the shared width goes on the new look's home (island_resize's minWidth). */
export const NEW_LOOK_HOME_MIN_SHARED = NEW_LOOK_HOME_MIN_W - (NEW_LOOK_HOME_W - EXPANDED_W);

/** The new look's home's width for the shared one: as much wider as ever, down to its own narrowest. */
export function homeWidth(shape: IslandShape, threeTiles: boolean): number {
  const shared = Number.isFinite(shape.width) ? Math.min(MAX_ISLAND_W, Math.max(NEW_LOOK_HOME_MIN_SHARED, shape.width)) : EXPANDED_W;
  return Math.max(shared + NEW_LOOK_HOME_W - EXPANDED_W, threeTiles ? NEW_LOOK_HOME_THREE_MIN_W : 0);
}

export function newLookBot(view: IslandViewName, islandW: number): BotPlacement | null {
  // (A drop keeps him there: the file flies up to him, upload/canvas.ts.)
  if (view === "greeting") return null;
  return { cx: islandW / 2, cy: NEW_LOOK_BOT.cy, diameter: NEW_LOOK_BOT.diameter, opacity: 1 };
}

/** The new look's light along the island's edge (wardrobe, look-new.css): as it was, softer, a line, a glow. */
export const EDGE_LIGHTS = ["full", "soft", "line", "glow"] as const;
export type EdgeLight = (typeof EDGE_LIGHTS)[number];

export function parseEdgeLight(raw: unknown): EdgeLight {
  return (EDGE_LIGHTS as readonly unknown[]).includes(raw) ? (raw as EdgeLight) : "full";
}

/** The new look's light along the island's edge: Lumo's colour, warm at rest. */
export function edgeLightColor(s: BotStateName): string {
  return s === "idle" || s === "sleeping" || s === "dizzy" ? "#FFD68C" : botGlowColor(s);
}

export function botGlowColor(s: BotStateName): string {
  switch (s) {
    case "working":
      return "#3B9EFF";
    case "thinking":
      return "#A78BFA";
    case "searching":
      return "#6366F1";
    case "approval":
      return "#F5A524";
    case "error":
      return "#F4505E";
    case "finished":
      return "#34D399";
    case "ratelimit":
      return "#F59E0B";
    default:
      return "#FFFFFF";
  }
}

export function botGlowOpacity(s: BotStateName): number {
  switch (s) {
    case "idle":
    case "sleeping":
      return 0.15;
    case "dizzy":
      return 0;
    default:
      return 0.65;
  }
}

// Card wash colours (CardBackground.washColor)
export type Wash = "red" | "green" | "pink" | "amber" | "cyan" | "indigo" | "soft" | null;

export function washRGBA(wash: Wash): string {
  switch (wash) {
    case "red":
      return "rgba(244,80,94,0.55)";
    case "green":
      return "rgba(52,211,153,0.5)";
    case "pink":
      return "rgba(244,114,182,0.55)";
    case "amber":
      return "rgba(245,165,36,0.42)";
    case "cyan":
      return "rgba(34,211,238,0.38)";
    case "indigo":
      return "rgba(99,102,241,0.5)";
    case "soft":
      return "rgba(255,255,255,0.08)";
    default:
      return "rgba(0,0,0,0)";
  }
}

/** The island's size after Ctrl + "+", "-" or "0", or null for any other key. */
export function zoomStep(key: string, current: number): number | null {
  const now = Number.isFinite(current) ? current : DEFAULT_ISLAND_ZOOM;
  const round = (z: number) => Math.round(Math.min(MAX_ISLAND_ZOOM, Math.max(MIN_ISLAND_ZOOM, z)) * 100) / 100;
  if (key === "+" || key === "=") return round(now + 0.1);
  if (key === "-" || key === "_") return round(now - 0.1);
  if (key === "0") return DEFAULT_ISLAND_ZOOM;
  return null;
}
