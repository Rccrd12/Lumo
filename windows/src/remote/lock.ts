// The page with the PC off and "Ask for Face ID when Lumo opens" on: nothing
// of the chats shows until the user opens it (vault.ts).

import { h } from "../views/dom";
import { t } from "../i18n/i18n";
import type { View } from "./home";
import { told } from "./link";
import { opened } from "./sync";
import { eyes, icon, whyOf } from "./ui";
import { Vault } from "./vault";

export function buildLock(): View {
  const note = h("p", { class: "rm-hint bad" });
  const btn = h("button", { type: "button", class: "rm-bt yes" }, icon.face(), h("span", { text: t("Open") })) as HTMLButtonElement;
  let asking = new AbortController();
  const open = async (asked: boolean) => {
    // One left without an answer gives way to the tap.
    asking.abort();
    const mine = (asking = new AbortController());
    note.textContent = "";
    try {
      await Vault.unlock(mine.signal);
      opened();
      told();
    } catch (err) {
      // By itself the browser may want a tap first: the button is there for it.
      if (asked && mine === asking) note.textContent = err instanceof DOMException ? t("Not confirmed.") : whyOf(err);
    }
  };
  btn.addEventListener("click", () => void open(true));
  void open(false);
  return {
    el: h("section", { class: "rm-connect rm-lock" },
      h("div", { class: "rm-scroll" }, h("div", { class: "rm-hero" }, eyes("shut"), h("h1", { text: "Lumo" }), h("p", { text: t("The PC is out of reach. Your chats are on this device.") })), btn, note)),
    sync() {},
  };
}
