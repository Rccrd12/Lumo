// Computer use for the chat's Claude Code (src-tauri/src/computer.rs, lumo-hook
// --mcp): what one of its actions does, in words, for the Allow / Deny card.
// Approving "mcp__lumo__left_click" says nothing; approving "Click · 640, 320"
// or "Type · Hello" says what will happen.
//
// Pure: the tool's name and input in, the card's line out.

import { N_, t } from "../i18n/i18n";

/** Lumo's tools (lumo-hook --mcp, hook/src/mcp.rs NAMES). */
const NAMES = new Set([
  "screenshot", "zoom", "left_click", "right_click", "middle_click", "double_click", "triple_click", "mouse_move",
  "left_click_drag", "scroll", "type", "key", "wait", "cursor_position", "press", "set_text",
]);

/**
 * Which of Lumo's tools an agent's tool name is: Claude Code calls them
 * `mcp__lumo__<name>`, Antigravity CLI may put something else in front
 * (`mcp_lumo_<name>`, `lumo/<name>`). Null for any other tool.
 */
export function computerToolName(tool: string): string | null {
  // Only the server named `lumo`, with nothing in front but the agent's own
  // `mcp` (as lumo_tool in hook/src/mcp.rs): "mcp__work_lumo__…" is another server's.
  const m = /^(?:mcp[_/.:-]+)?lumo[_/.:-]+([a-z_]+)$/i.exec(tool);
  const name = m?.[1].toLowerCase() ?? "";
  return NAMES.has(name) ? name : null;
}

export const COMPUTER_TEXT = {
  click: N_("Click"),
  rightClick: N_("Right click"),
  middleClick: N_("Middle click"),
  doubleClick: N_("Double click"),
  tripleClick: N_("Triple click"),
  move: N_("Move the mouse"),
  drag: N_("Drag"),
  type: N_("Type"),
  key: N_("Press"),
  fill: N_("Fill in a field"),
  screenshot: N_("Look at the screen"),
  zoom: N_("Look closer at the screen"),
  wait: N_("Wait"),
  cursor: N_("Find the mouse"),
  here: N_("where the mouse is"),
  stopped: N_("Computer use over"),
  using: N_("Using the computer"),
};

/** Each way of scrolling, in full: a direction alone is also a value elsewhere ("left"). */
const SCROLLS: Record<string, string> = {
  up: N_("Scroll up"),
  down: N_("Scroll down"),
  left: N_("Scroll left"),
  right: N_("Scroll right"),
};


/** True for one of Lumo's computer use tools. */
export function isComputerTool(tool: string): boolean {
  return computerToolName(tool) != null;
}

/**
 * Whether a click on a permission card may give the island the keyboard (for
 * Y and N). Not for a computer action, nor while computer use is under way:
 * the island taking the keyboard brings it to the front, and Windows then
 * closes whatever the agent opened that goes away when it loses the front
 * (the Start menu, Search, a browser's suggestions, a drop-down), so the
 * next action would type into nothing. The card's buttons work without the
 * keyboard; its shortcut still gives it, the user's own choice.
 */
export function cardClickTakesKeyboard(
  tool: string,
  computer: { engaged: boolean; stopped: boolean } | null,
  computerActive: boolean,
): boolean {
  return !islandHoldsClicks(tool, computer, computerActive);
}

/**
 * Whether a click anywhere on the island must leave the front where it is
 * (Bridge.holdClicks): while an agent uses the computer, and while a computer
 * action's card waits. WebView2 brings the island to the front on a click by
 * itself, whatever the page does, so the island's own windows are told not to.
 */
export function islandHoldsClicks(
  tool: string | null,
  computer: { engaged: boolean; stopped: boolean } | null,
  computerActive: boolean,
): boolean {
  if (tool != null && isComputerTool(tool)) return true;
  return computerActive || !!(computer?.engaged && !computer.stopped);
}

/** Typed text for the card: ⏎ at each Enter (then a new line), ⇥ at each Tab. */
function typedText(text: string): string {
  return text.replace(/\r\n?|\n/g, "⏎\n").replace(/\t/g, "⇥");
}

/** A point the agent gave ([x, y], two numbers), or null. */
function pointOf(v: unknown): [number, number] | null {
  return Array.isArray(v) && v.length === 2 && v.every((n) => typeof n === "number" && Number.isFinite(n)) ? [v[0], v[1]] : null;
}

function point(v: unknown): string | null {
  const p = pointOf(v);
  return p ? `${p[0]}, ${p[1]}` : null;
}

/** The tools that act on a point of the screen: the card shows it (the drag: where it ends). */
const POINTED = new Set(["left_click", "right_click", "middle_click", "double_click", "triple_click", "mouse_move", "left_click_drag", "scroll", "press"]);

/**
 * The point a computer use action acts on, in the pixels of the agent's last
 * screenshot: a click's, a move's, a scroll's, a drag's end. Null for an
 * action with no point (typing, keys, looking) or one given none (where the
 * mouse already is).
 */
export function computerPoint(tool: string, input: Record<string, unknown>): [number, number] | null {
  const name = computerToolName(tool);
  return name != null && POINTED.has(name) ? pointOf(input.coordinate) : null;
}

/**
 * describeComputerAction's line in two: what is done ("Click") and on what
 * ("640, 320", the text to type, the keys), "" when it says nothing more.
 */
export function splitComputerLine(line: string): { label: string; detail: string } {
  const at = line.indexOf(" · ");
  return at < 0 ? { label: line, detail: "" } : { label: line.slice(0, at), detail: line.slice(at + 3) };
}

/**
 * Where the screen's crop goes in the card's `boxW`×`boxH` thumbnail, and
 * where its point lands there: the crop fills the box (cut on two sides if
 * its shape differs), moved so the point stays inside, at least `margin` from
 * the edges when it can.
 */
export function peekPlacement(
  crop: { width: number; height: number; at: [number, number] },
  boxW: number,
  boxH: number,
  margin = 8,
): { scale: number; left: number; top: number; x: number; y: number } {
  const w = crop.width > 0 ? crop.width : boxW;
  const h = crop.height > 0 ? crop.height : boxH;
  const scale = Math.max(boxW / w, boxH / h);
  const fit = (p: number, size: number, box: number) => {
    const scaled = size * scale;
    // Centred, then moved just enough for the point to be in the box.
    let off = (box - scaled) / 2;
    const at = p * scale + off;
    const m = Math.min(margin, box / 2);
    if (at < m) off += m - at;
    if (at > box - m) off -= at - (box - m);
    // Never past the crop's own edges.
    return Math.min(0, Math.max(box - scaled, off));
  };
  const left = fit(crop.at[0], w, boxW);
  const top = fit(crop.at[1], h, boxH);
  const round = (n: number) => Math.round(n * 100) / 100;
  return { scale: round(scale), left: round(left), top: round(top), x: round(crop.at[0] * scale + left), y: round(crop.at[1] * scale + top) };
}

/**
 * The card's line for a computer use action ("Click · 640, 320", "Type ·
 * Hello", "Press · ctrl+s"), or null when `tool` is not one of Lumo's.
 */
export function describeComputerAction(tool: string, input: Record<string, unknown>): string | null {
  const name = computerToolName(tool);
  if (name == null) return null;
  const at = point(input.coordinate) ?? t(COMPUTER_TEXT.here);
  const held = typeof input.text === "string" && input.text.trim() ? ` (${input.text.trim()})` : "";
  const line = (label: string, detail: string) => (detail ? `${t(label)} · ${detail}` : t(label));
  switch (name) {
    case "left_click":
      return line(COMPUTER_TEXT.click, at + held);
    case "right_click":
      return line(COMPUTER_TEXT.rightClick, at + held);
    case "middle_click":
      return line(COMPUTER_TEXT.middleClick, at + held);
    case "double_click":
      return line(COMPUTER_TEXT.doubleClick, at + held);
    case "triple_click":
      return line(COMPUTER_TEXT.tripleClick, at + held);
    case "mouse_move":
      return line(COMPUTER_TEXT.move, at);
    case "left_click_drag": {
      const from = point(input.start_coordinate) ?? "?";
      return line(COMPUTER_TEXT.drag, `${from} → ${at}`);
    }
    case "scroll": {
      const dir = typeof input.scroll_direction === "string" ? input.scroll_direction : "";
      const amount = typeof input.scroll_amount === "number" ? ` ×${input.scroll_amount}` : "";
      return line(SCROLLS[dir] ?? SCROLLS.down, `${at}${amount}${held}`);
    }
    case "type": {
      // All of it, as it will be typed: each line break is an Enter (a
      // command run in a terminal or in Run), each tab a Tab, so both are
      // shown where they fall. The card wraps and scrolls a long text; the
      // relay marks one it had to cut, which can't be allowed.
      const text = typeof input.text === "string" ? typedText(input.text) : "";
      return line(COMPUTER_TEXT.type, text);
    }
    case "press": {
      // An element of the list Lumo gave with the screenshot, pressed through
      // Windows: the card shows the screen at its point (Lumo adds it), else its name or its number.
      const el = typeof input.element === "number" || typeof input.element === "string" ? `#${String(input.element).replace(/^#/, "")}` : "";
      const name = typeof input.name === "string" && input.name.trim() ? `"${input.name.trim()}"` : "";
      return line(COMPUTER_TEXT.key, point(input.coordinate) ?? (name || el));
    }
    case "set_text": {
      // The whole text it puts in the field, as typing shows it.
      const text = typeof input.text === "string" ? typedText(input.text) : "";
      return line(COMPUTER_TEXT.fill, text);
    }
    case "key": {
      const keys = typeof input.text === "string" ? input.text.trim() : "";
      const times = typeof input.repeat === "number" && input.repeat > 1 ? ` ×${input.repeat}` : "";
      return line(COMPUTER_TEXT.key, keys + times);
    }
    case "screenshot":
      return t(COMPUTER_TEXT.screenshot);
    case "zoom":
      return t(COMPUTER_TEXT.zoom);
    case "wait":
      return t(COMPUTER_TEXT.wait);
    case "cursor_position":
      return t(COMPUTER_TEXT.cursor);
    default:
      return null;
  }
}
