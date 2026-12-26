// The first time on a device: the six digits Settings shows on the PC.

import { h } from "../views/dom";
import { t, tn } from "../i18n/i18n";
import { AS_APP, deviceName, IOS } from "./device";
import { ask, Refused, start } from "./link";
import type { View } from "./home";
import { eyes, whyOf } from "./ui";

const DIGITS = 6;

export function buildConnect(): View {
  // One real field under six boxes: the phone's own number keys, and a paste.
  const input = h("input", { class: "rm-code-in", inputmode: "numeric", autocomplete: "one-time-code", maxlength: 12, "aria-label": t("Number on the PC") }) as HTMLInputElement;
  const boxes = Array.from({ length: DIGITS }, () => h("i"));
  const digits = h("div", { class: "rm-digits" }, ...boxes, input);
  const note = h("p", { class: "rm-hint" });
  const usual = () => {
    note.classList.remove("bad");
    note.textContent = t("It works once, for 2 minutes.");
  };
  let busy = false;

  const draw = () => {
    const typed = input.value;
    boxes.forEach((box, i) => {
      box.textContent = typed[i] ?? "";
      box.classList.toggle("cur", document.activeElement === input && i === Math.min(typed.length, DIGITS - 1));
    });
  };
  const wrong = (text: string) => {
    note.classList.add("bad");
    note.textContent = text;
    input.value = "";
    digits.classList.remove("no");
    void digits.offsetWidth;
    digits.classList.add("no");
    draw();
  };
  async function pair(code: string) {
    busy = true;
    digits.classList.add("busy");
    try {
      await ask("pair", { code, name: deviceName() });
      await start();
    } catch (err) {
      const code = err instanceof Refused ? err.code : "";
      wrong(code === "wrong" ? `${t("That isn't the number on the PC.")} ${tn("One try left.", "{count} tries left.", (err as Refused).left)}`
        : code === "locked" ? t("Too many tries. Ask for a new number on the PC.")
        : code === "none" ? t("That number has expired: a new one is on the PC.")
        : whyOf(err));
    } finally {
      busy = false;
      digits.classList.remove("busy");
    }
  }
  input.addEventListener("input", () => {
    input.value = input.value.replace(/\D/g, "").slice(0, DIGITS);
    if (input.value) usual();
    draw();
    if (input.value.length === DIGITS && !busy) void pair(input.value);
  });
  input.addEventListener("focus", draw);
  input.addEventListener("blur", draw);
  usual();
  draw();

  return {
    el: h("section", { class: "rm-connect" },
      h("div", { class: "rm-scroll" },
        h("div", { class: "rm-hero" }, eyes(), h("h1", { text: t("Connect this {device}", { device: deviceName() }) }),
          h("p", { text: t("Type the number you see on the PC, in Settings, Other devices.") })),
        digits, note,
        // The icon on the Home screen keeps its own sign-in, apart from Safari's.
        ...(IOS && !AS_APP ? [h("p", { class: "rm-hint wide", text: t("To have Lumo as an app, tap Share, then Add to Home Screen, and connect from there.") })] : []))),
    sync() {},
  };
}
