// What a chat's AI may do without asking: the PC's own modes, under the same
// names, in a panel. One that lets actions through with no card needs what an
// Allow does: the user's leave to answer from here, and Face ID where it is on.

import { h } from "../views/dom";
import { modeText } from "../views/chat-strings";
import type { ChatPermissions } from "../core/chats";
import { asksLess, hasPermissions, parsePermissionMode, permissionModesFor, providerDef, storedPermissionMode, type PermissionMode } from "../core/providers";
import { t } from "../i18n/i18n";
import { Now } from "./link";
import { icon, sheet, toast, whyOf } from "./ui";

/** The mode of a chat `provider` answers; null: it has none, or isn't known yet. */
export function modeOf(provider: string | undefined, permissions: ChatPermissions | undefined): PermissionMode | null {
  return provider && permissions && hasPermissions(provider) ? parsePermissionMode(storedPermissionMode(permissions, provider), provider) : null;
}

export const modeName = (provider: string, mode: PermissionMode) => t(modeText(providerDef(provider), mode).name);

/** `pick` tells the PC; the panel stays until it has it. */
export function pickMode(provider: string, now: PermissionMode, pick: (mode: PermissionMode) => Promise<void>) {
  const hello = Now.hello;
  const why = !hello?.answers ? t("Modes that ask less are picked on the PC.") : hello.confirms && !hello.secure ? t("Allowing needs Lumo's Tailscale address.") : "";
  const list = h("div", { class: "rm-options", role: "radiogroup", "aria-label": t("Permissions") });
  const modes = permissionModesFor(provider);
  list.append(...modes.map((mode) => {
    const on = mode === now;
    const { name, note } = modeText(providerDef(provider), mode);
    const el = h("button", { type: "button", class: on ? "rm-option on" : "rm-option", role: "radio", "aria-checked": String(on) },
      h("span", {}, h("b", { text: t(name) }), h("small", { text: t(note) })),
      on ? icon.check() : asksLess(mode) && hello?.confirms && !why ? icon.face() : null) as HTMLButtonElement;
    el.disabled = !on && asksLess(mode) && why !== "";
    el.addEventListener("click", async () => {
      if (on) return close();
      list.classList.add("busy");
      try {
        await pick(mode);
        close();
      } catch (err) {
        list.classList.remove("busy");
        toast(whyOf(err));
      }
    });
    return el;
  }));
  const { close } = sheet(t("Permissions"), h("div", { class: "rm-modes" }, list, why && modes.some(asksLess) ? h("p", { class: "rm-note", text: why }) : null));
}
