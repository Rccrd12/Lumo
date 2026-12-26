// The panel behind the three dots: notifications, the icon, and leaving.

import { h } from "../views/dom";
import { t } from "../i18n/i18n";
import { AS_APP, IOS, noNotifications, setNotifications } from "./device";
import { ask, disconnected, Now } from "./link";
import { sheet, toast, whyOf } from "./ui";

/** Chrome's own way to install the page, kept for a tap. */
let install: (Event & { prompt: () => Promise<void> }) | null = null;
window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  install = e as typeof install;
});

export function openMenu() {
  const body = h("div", { class: "rm-options" });
  const { close } = sheet("Lumo", body);

  const why = noNotifications();
  const on = () => Now.hello?.pushOn === true && !why;
  const toggle = h("button", { type: "button", class: "rm-option", role: "switch" },
    h("span", {}, h("b", { text: t("Notifications") }), h("small", { text: why || t("When someone needs you or an answer is ready.") })), h("i", { class: "rm-switch" })) as HTMLButtonElement;
  const draw = () => {
    toggle.classList.toggle("on", on());
    toggle.setAttribute("aria-checked", String(on()));
  };
  toggle.disabled = why !== "" || !Now.hello;
  toggle.addEventListener("click", async () => {
    toggle.disabled = true;
    try {
      await setNotifications(!on());
    } catch (err) {
      toast(whyOf(err));
    }
    toggle.disabled = false;
    draw();
  });
  draw();
  body.append(toggle);

  if (!AS_APP && (install || IOS)) {
    const add = h("button", { type: "button", class: "rm-option" },
      h("span", {}, h("b", { text: t("Add to the Home screen") }), h("small", { text: IOS ? t("Tap Share in Safari, then Add to Home Screen.") : t("Lumo opens in its own window.") }))) as HTMLButtonElement;
    add.disabled = !install;
    add.addEventListener("click", () => {
      close();
      void install?.prompt();
      install = null;
    });
    body.append(add);
  }

  // Two taps: connecting again takes a new number from the PC.
  let sure = false;
  const says = h("b", { text: t("Disconnect this device") });
  const leave = h("button", { type: "button", class: "rm-option bad" }, h("span", {}, says)) as HTMLButtonElement;
  leave.addEventListener("click", async () => {
    if (!sure) {
      sure = true;
      says.textContent = t("Tap again to disconnect");
      return;
    }
    leave.disabled = true;
    try {
      await ask("leave", {});
      close();
      disconnected();
    } catch (err) {
      leave.disabled = false;
      toast(whyOf(err));
    }
  });
  body.append(leave);
  if (Now.hello?.version) body.append(h("p", { class: "rm-hint", text: t("Version {version}", { version: Now.hello.version }) }));
}
