// The chat's shield and its panel (views/chat.ts): what the AI may do without
// a card, from the next message on. Claude Code and Antigravity CLI start
// again with that mode at each turn. A local model, and a provider called by
// its API, whose actions are Lumo's tools run on this computer, have a fourth
// mode; local models also have the sandbox's level behind the chip in the title.

import { Bridge } from "../core/bridge";
import { chatPermissionsOf, permissionsFor, setChatPermissions, type ChatPermissions } from "../core/chats";
import { hasPermissions, parsePermissionMode, parseSandboxLevel, permissionModesFor, providerDef, storedPermissionMode, withPermissionMode, type ProviderDef } from "../core/providers";
import { Sound } from "../core/sound";
import { State } from "../core/state";
import { t, tc } from "../i18n/i18n";
import { saveSettings } from "./chat-attach";
import { SANDBOX_TEXT, STRINGS, modeText } from "./chat-strings";
import { clear, h, svg } from "./dom";
import { ICONS } from "./icons";

/**
 * What chat `id` may do without asking, from its first question on: a chat
 * that never had the shield picked keeps the default it was asked with, so
 * a later change in Settings → Security goes for new chats only.
 */
export function keptPermissions(id: string): ChatPermissions {
  const own = chatPermissionsOf(id);
  if (own) return own;
  const now = permissionsFor(id, State.settings);
  setChatPermissions(id, now);
  return now;
}

/**
 * What the chat on screen may do without asking: what was picked in it,
 * else Settings → Security → Default permissions, which a new chat starts with.
 */
function permissionsNow(): ChatPermissions {
  return permissionsFor(State.chatId, State.settings);
}

/** What the panel needs of the chat it opens over. */
export interface PermissionsHost {
  /** Before it opens: the chat's other panels go. */
  closeOthers(): void;
  /** It opened, or closed: it takes the conversation's place, or gives it back. */
  toggled(open: boolean): void;
}

export interface PermissionsPanel {
  readonly el: HTMLElement;
  readonly isOpen: boolean;
  open(): void;
  close(): void;
  /** The shield as the provider and the mode picked have it. */
  sync(): void;
}

/** A row of the panel: a mode or a sandbox level, its note under it, a check on the one picked. */
function permissionRow(p: ProviderDef, name: string, note: string, on: boolean, pick: () => void): HTMLElement {
  const row = h(
    "button",
    { class: on ? "picker-model perm-row on" : "picker-model perm-row", style: `--accent:${p.accent}` },
    h(
      "span",
      { class: "perm-text" },
      h("span", { class: "picker-model-name", text: name }),
      h("span", { class: "perm-note", text: note }),
    ),
    on ? svg(ICONS.check, 11, { stroke: 2.2 }) : null,
  );
  row.addEventListener("click", pick);
  return row;
}

/** `button`: the shield, in the chat's bar. */
export function buildPermissionsPanel(button: HTMLElement, host: PermissionsHost): PermissionsPanel {
  const list = h("div", { class: "picker-list" });
  const head = h("div", { class: "picker-title", text: t(STRINGS.permissions) });
  const el = h("div", { class: "picker permissions" }, head, list);
  let isOpen = false;
  /** What the panel shows with a local model: the modes, or the sandbox's levels. */
  let view: "modes" | "sandbox" = "modes";

  function show(next: typeof view) {
    view = next;
    draw();
  }

  function draw() {
    clear(list);
    const p = providerDef(State.settings.chatProvider);
    if (p.urlField !== null && view === "sandbox") drawSandbox(p);
    else drawModes(p);
  }

  function drawModes(p: ProviderDef) {
    drawHead(p);
    const current = parsePermissionMode(storedPermissionMode(permissionsNow(), p.id), p.id);
    for (const mode of permissionModesFor(p.id)) {
      const text = modeText(p, mode);
      list.append(permissionRow(p, t(text.name), t(text.note), mode === current, () => {
        // The stored mode, not the one shown: one mode serves every provider
        // but Antigravity CLI, which keeps its own, and a CLI shows a local
        // model's "off" as "default". It is this chat's alone: another chat,
        // and a new one, keep theirs (Settings → Security's default for a new one).
        const own = permissionsNow();
        if (storedPermissionMode(own, p.id) !== mode) {
          const next = withPermissionMode(own, p.id, mode);
          setChatPermissions(State.chatId, next);
          void Bridge.chatPermissions(State.chatId, next);
          Sound.play("blip");
        }
        close();
        State.notify();
      }));
    }
  }

  /** The panel's title: with a local model, the sandbox's chip beside it. */
  function drawHead(p: ProviderDef) {
    clear(head);
    if (p.urlField === null) {
      head.className = "picker-title";
      head.textContent = t(STRINGS.permissions);
      return;
    }
    const level = SANDBOX_TEXT[parseSandboxLevel(State.settings.localSandbox)];
    const chip = h(
      "button",
      { class: "sandbox-chip" },
      h("span", { text: t(STRINGS.sandbox) }),
      h("span", { class: "sandbox-level", style: `color:${level.color}`, text: tc(level.name) }),
      svg(ICONS.chevronRight, 9, { stroke: 2.2 }),
    );
    chip.addEventListener("click", () => show("sandbox"));
    head.className = "picker-title perm-head";
    head.append(h("span", { text: t(STRINGS.permissions) }), chip);
  }

  /** The sandbox's levels, under a way back to the modes. */
  function drawSandbox(p: ProviderDef) {
    clear(head);
    const back = h("button", { class: "perm-back" }, svg(ICONS.chevronLeft, 10, { stroke: 2.2 }), h("span", { text: t(STRINGS.isolate) }));
    back.addEventListener("click", () => show("modes"));
    head.className = "picker-title perm-head";
    head.append(back);
    const current = parseSandboxLevel(State.settings.localSandbox);
    for (const level of ["low", "high"] as const) {
      list.append(permissionRow(p, tc(SANDBOX_TEXT[level].name), t(SANDBOX_TEXT[level].note), level === current, () => {
        if (State.settings.localSandbox !== level) {
          State.settings = { ...State.settings, localSandbox: level };
          saveSettings();
          Sound.play("blip");
        }
        show("modes");
        State.notify();
      }));
    }
  }

  function toggle(open: boolean) {
    isOpen = open;
    button.classList.toggle("open", open);
    host.toggled(open);
  }

  function open() {
    host.closeOthers();
    show("modes");
    toggle(true);
  }

  function close() {
    if (isOpen) toggle(false);
  }

  /** The shield: shown for the CLIs, the model servers and the API providers, lit when they may do more than ask. */
  function sync() {
    const provider = State.settings.chatProvider;
    const shown = hasPermissions(provider);
    button.hidden = !shown;
    if (!shown) close();
    const mode = parsePermissionMode(storedPermissionMode(permissionsNow(), provider), provider);
    button.classList.toggle("lit", mode !== "default");
    button.title = `${t(STRINGS.permissions)} · ${t(modeText(providerDef(provider), mode).name)}`;
    button.setAttribute("aria-label", button.title);
  }

  button.addEventListener("click", () => {
    if (isOpen) close();
    else open();
  });

  return {
    el,
    get isOpen() {
      return isOpen;
    },
    open,
    close,
    sync,
  };
}
