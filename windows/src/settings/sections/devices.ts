// Settings → Other devices: Lumo's page for a phone, a tablet or another
// computer (remote.rs, src/remote/). Its switch, where it is reached from, a
// new device's address and number, the devices connected and what they may do.

import { Bridge, onEvent, type RemoteStatus, type RemoteTailscale } from "../../core/bridge";
import { chatWhen } from "../../core/chat-dates";
import { QR_QUIET, qrModules, qrPath } from "../../core/qr";
import { N_, t } from "../../i18n/i18n";
import { h } from "../../views/dom";
import { AWAY_KEYS, awayKey, providerDef } from "../../core/providers";
import { accentDot, errorText, group, sectionHead, setting, statusDot, wideSetting } from "../parts";
import { CHAT_STRINGS } from "./chat";
import { save, select, settings, toggle, whileShown } from "../store";

export const DEVICES = {
  page: N_("Other devices"),
  intro: N_("Chat with Lumo from your phone, your tablet or another computer."),
  on: N_("Use Lumo from other devices"),
  onHint: N_("Only the ones you connect here get in."),
  from: N_("From where"),
  home: N_("Home Wi-Fi"),
  homeHint: N_("Nothing else to install. If Windows asks, let Lumo through."),
  active: N_("On"),
  starting: N_("Starting…"),
  tailscale: N_("Away from home too, with Tailscale"),
  tailscaleHint: N_("Optional. Adds notifications and an encrypted connection."),
  tailscaleMissing: N_("Install it on this PC and on your device, with the same account."),
  tailscaleOff: N_("Tailscale is closed on this PC. Open it and sign in."),
  tailscaleVisit: N_("Tailscale wants your yes on its site, only once."),
  setUp: N_("Set up…"),
  get: N_("Get Tailscale"),
  open: N_("Open the page"),
  connect: N_("Connect a device"),
  scan: N_("Scan the code or open the address"),
  add: N_("Add Lumo to your apps"),
  addHint: N_("In the browser's menu, Add to Home Screen or Install."),
  type: N_("Open Lumo and type this number"),
  left: N_("It works once, for {time} more."),
  locked: N_("Too many wrong numbers were typed. Make a new one to go on."),
  fresh: N_("New number"),
  connected: N_("Connected devices"),
  now: N_("Connected now."),
  used: N_("Last used: {when}."),
  may: N_("What they may do"),
  answer: N_("Answer permissions"),
  answerHint: N_("Each one waits for your tap, with the whole command in front of you."),
  confirm: N_("Confirm before allowing"),
  confirmHint: N_("With Face ID, a fingerprint or Windows Hello. It needs Tailscale."),
  computer: N_("Start using the computer"),
  computerHint: N_("The mouse moves with nobody at the PC, and the device sees its screen live."),
  off: N_("With the PC off"),
  alone: N_("Chat with the PC off"),
  aloneHint: N_("Your devices keep the chats and ask the AI with your key."),
  aloneNeeds: N_("It needs Tailscale, which you turn on above."),
  keys: N_("Keys for the devices"),
  keysHint: N_("Make new ones with their own spending limit, or use this PC's."),
  keyWorks: N_("It works. Your devices get it the next time they open Lumo."),
  pcKey: N_("Use this PC's"),
  pcKeyOn: N_("With this PC's key. If you lose a device, change it here too."),
  face: N_("Ask for Face ID when Lumo opens"),
  faceHint: N_("Or for a fingerprint or Windows Hello. Only with the PC off."),
  pc: N_("The PC"),
  awake: N_("Keep the PC awake"),
  awakeHint: N_("Plugged in, it doesn't go to sleep. The screen still turns off."),
};

/** Who the devices can ask by themselves (providers.ts AWAY_KEYS). */
const AWAY_AIS = [
  { id: "anthropic", name: "Claude", placeholder: "sk-ant-…", where: "platform.claude.com" },
  { id: "google", name: "Google AI", placeholder: "AIza…", where: "aistudio.google.com" },
];

/** The key they ask one of them with: made for them and typed here once, kept in the Credential Manager, or this PC's own once picked. */
function keyRow(ai: (typeof AWAY_AIS)[number]): HTMLElement {
  const own = AWAY_KEYS[ai.id];
  const pcs = awayKey(ai.id, [ai.id]);
  const picked = () => settings.remoteAlonePcKeys.includes(ai.id);
  const pick = (on: boolean) => {
    settings.remoteAlonePcKeys = [...settings.remoteAlonePcKeys.filter((id) => id !== ai.id), ...(on ? [ai.id] : [])];
    return save();
  };
  const input = h("input", { type: "password", autocomplete: "off", spellcheck: "false", "aria-label": ai.name, style: "flex:1 1 auto;min-width:0" }) as HTMLInputElement;
  const light = statusDot(false);
  const from = t("Key from {site}", { site: ai.where });
  const hint = h("span", { text: from });
  const saveBtn = h("button", { type: "button", text: CHAT_STRINGS.save });
  const removeBtn = h("button", { type: "button", class: "danger", text: CHAT_STRINGS.remove });
  const pcBtn = h("button", { type: "button", text: t(DEVICES.pcKey) });
  /** What is there now: this PC's key once picked, the devices' own, or none yet. */
  const show = async () => {
    const [has, pcHas] = await Promise.all([own, pcs].map(async (key) => (await Bridge.secretPresent(key)) === true));
    const pc = pcHas && picked();
    const present = pc || (has && !picked());
    input.placeholder = present ? CHAT_STRINGS.stored : ai.placeholder;
    light.style.background = present ? "#22c55e" : "#f4505e";
    hint.textContent = pc ? t(DEVICES.pcKeyOn) : from;
    input.hidden = saveBtn.hidden = pc;
    removeBtn.hidden = !present;
    pcBtn.hidden = present || !pcHas;
  };
  /** Asks for the models, which only a key that works opens. */
  const tried = async () => {
    await show();
    await Bridge.remoteModels(ai.id);
    hint.textContent = t(DEVICES.keyWorks);
  };
  const wrong = (err: unknown) => {
    light.style.background = "#f5a524";
    hint.textContent = errorText(err);
  };
  saveBtn.addEventListener("click", async () => {
    const value = input.value.trim();
    if (!value) return;
    try {
      await Bridge.secretSet(own, value);
      input.value = "";
      if (picked()) await pick(false);
      await tried();
    } catch (err) {
      wrong(err);
    }
  });
  pcBtn.addEventListener("click", async () => {
    try {
      await pick(true);
      await tried();
    } catch (err) {
      wrong(err);
    }
  });
  removeBtn.addEventListener("click", async () => {
    try {
      // This PC's own stays where it is: the devices only stop having it.
      if (picked()) await pick(false);
      else await Bridge.secretClear(own);
      await show();
    } catch (err) {
      wrong(err);
    }
  });
  removeBtn.hidden = pcBtn.hidden = true;
  input.placeholder = ai.placeholder;
  void show();
  return wideSetting(h("span", { class: "with-dot" }, accentDot(providerDef(ai.id).accent), ai.name, light), hint, input, saveBtn, removeBtn, pcBtn);
}

const TAILSCALE_SITE = "https://tailscale.com/download";
const SVG = "http://www.w3.org/2000/svg";

function qr(address: string): SVGElement | null {
  const modules = qrModules(address);
  if (!modules) return null;
  const size = modules.length + 2 * QR_QUIET;
  const el = document.createElementNS(SVG, "svg");
  el.setAttribute("viewBox", `0 0 ${size} ${size}`);
  el.setAttribute("shape-rendering", "crispEdges");
  el.setAttribute("role", "img");
  el.setAttribute("aria-label", address);
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", qrPath(modules));
  el.append(path);
  return el;
}

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

/** Redraws the section on screen when the server or its devices change; one listener for every redraw of Settings. */
let changed: (() => void) | null = null;
let listening = false;

export function devicesSection(): HTMLElement {
  let status: RemoteStatus | null = null;
  let tailscale: RemoteTailscale | null = null;
  /** The address shown, when the user picked another than the first. */
  let picked = "";

  // ── From where ──────────────────────────────────────────────────────────────
  const homeState = h("span", { class: "device-state" });
  const tailHint = h("span", { class: "setting-hint" });
  const tailSide = h("div", { class: "device-side" });
  let opened = false;

  function drawTailscale() {
    const at = tailscale;
    const button = (text: string, run: () => void) => h("button", { type: "button", text, onclick: run });
    const set = (on: boolean) => async () => {
      for (const b of tailSide.querySelectorAll("button")) b.disabled = true;
      tailscale = (await Bridge.remoteTailscaleSet(on)) ?? tailscale;
      draw();
    };
    const steps = !opened && at?.state !== "on";
    tailHint.textContent = at?.problem ? at.problem
      : at?.visit ? t(DEVICES.tailscaleVisit)
      : steps ? t(DEVICES.tailscaleHint)
      : at?.state === "missing" ? t(DEVICES.tailscaleMissing)
      : at?.state === "off" ? t(DEVICES.tailscaleOff)
      : t(DEVICES.tailscaleHint);
    tailSide.replaceChildren(...(!at ? []
      : at.state === "on" ? [stateDot(t(DEVICES.active)), button(t("Turn off"), () => void set(false)())]
      : at.visit ? [button(t(DEVICES.open), () => void Bridge.openUrl(at.visit!))]
      : at.state === "ready" ? [button(t("Turn on"), () => void set(true)())]
      : steps ? [button(t(DEVICES.setUp), () => {
          opened = true;
          drawTailscale();
        })]
      : at.state === "missing" ? [button(t(DEVICES.get), () => void Bridge.openUrl(TAILSCALE_SITE))]
      : [button(t("Try again"), () => void look())]));
  }

  // ── A new device ────────────────────────────────────────────────────────────
  const code = h("div", { class: "device-qr" });
  const address = h("span", { class: "device-address" });
  const digits = h("span", { class: "device-digits" });
  const left = h("span", {});
  const freshBtn = h("button", { type: "button", text: t(DEVICES.fresh), onclick: () => void number(true) });
  const pair = h("div", { class: "device-pair" }, code, h("ol", {},
    h("li", {}, h("b", { text: t(DEVICES.scan) }), address),
    h("li", {}, h("b", { text: t(DEVICES.add) }), h("span", { text: t(DEVICES.addHint) })),
    h("li", {}, h("b", { text: t(DEVICES.type) }), digits, left, freshBtn)));
  let coded = "";

  function drawPair() {
    // Tailscale's first: it answers at home too, and brings all the rest.
    const all = [...(tailscale?.state === "on" && tailscale.address ? [tailscale.address] : []), ...(status?.addresses ?? [])];
    const shown = all.includes(picked) ? picked : all[0] ?? "";
    const key = JSON.stringify([all, shown]);
    if (key === coded) return;
    coded = key;
    const drawing = shown ? qr(shown) : null;
    code.replaceChildren(...(drawing ? [drawing] : []));
    address.replaceChildren(all.length > 1
      ? select(all.map((a): [string, string] => [a, a.replace(/\/$/, "")]), shown, (v) => {
          picked = v;
          drawPair();
        })
      : h("code", { text: shown.replace(/\/$/, "") }));
  }

  /** Asked for once a second, and only while the page is on screen: no number is open otherwise. */
  let ticking: ReturnType<typeof setTimeout> | undefined;
  const onScreen = () => pair.isConnected && !document.hidden && pair.checkVisibility();
  async function number(fresh = false) {
    clearTimeout(ticking);
    if (!status?.running || !onScreen()) return;
    let now = await Bridge.remoteNumber(fresh);
    if (now && !now.digits && !now.locked) now = await Bridge.remoteNumber(true);
    if (!now) return;
    digits.replaceChildren(...(now.digits ? [h("i", { text: now.digits.slice(0, 3) }), h("i", { text: now.digits.slice(3) })] : []));
    digits.hidden = !now.digits;
    left.textContent = now.locked ? t(DEVICES.locked) : t(DEVICES.left, { time: clock(now.seconds) });
    freshBtn.hidden = !now.locked;
    clearTimeout(ticking);
    if (!now.locked) ticking = setTimeout(() => void number(), 1000);
  }

  // ── The devices connected ───────────────────────────────────────────────────
  const devices = h("div", { class: "devices-part" });
  function drawDevices() {
    const all = status?.devices ?? [];
    devices.replaceChildren(...(all.length ? [group(t(DEVICES.connected)), ...all.map((d) =>
      setting(d.name, d.open ? t(DEVICES.now) : t(DEVICES.used, { when: chatWhen(d.used) }),
        h("button", { type: "button", class: "danger", text: t("Disconnect"), onclick: () => void Bridge.remoteDisconnect(d.id) })))] : []));
  }

  const stateDot = (text: string, color = "#22c55e") => h("span", { class: "device-state" }, h("i", { style: `background:${color}` }), h("span", { text }));

  function draw() {
    const problem = status?.problem ?? "";
    homeState.replaceChildren(problem ? stateDot(problem, "#f5a524") : status?.running ? stateDot(t(DEVICES.active)) : h("span", { text: t(DEVICES.starting) }));
    drawTailscale();
    aloneHint.textContent = t(tailscale && tailscale.state !== "on" ? DEVICES.aloneNeeds : DEVICES.aloneHint);
    pairBlock.hidden = !status?.running;
    drawPair();
    drawDevices();
    void number();
  }

  async function look() {
    if (!settings.remoteOn) return;
    status = await Bridge.remoteStatus();
    draw();
    // Its own program is asked: later than the rest.
    tailscale = (await Bridge.remoteTailscale()) ?? tailscale;
    draw();
  }

  // ── The page ────────────────────────────────────────────────────────────────
  const pairBlock = h("div", { class: "devices-part" }, group(t(DEVICES.connect)), pair);
  const tailRow = setting(t(DEVICES.tailscale), tailHint, tailSide);
  const keep = <K extends "remoteAnswer" | "remoteConfirm" | "remoteComputer" | "remoteAwake" | "remoteAlone" | "remoteAloneConfirm">(key: K, then?: (on: boolean) => void) =>
    toggle(settings[key], (on) => {
      settings[key] = on;
      then?.(on);
      void save();
    });
  const confirmRow = setting(t(DEVICES.confirm), t(DEVICES.confirmHint), keep("remoteConfirm"));
  const computerRow = setting(t(DEVICES.computer), t(DEVICES.computerHint), keep("remoteComputer"));
  const under = (on: boolean) => {
    confirmRow.hidden = !on;
    computerRow.hidden = !on;
  };
  under(settings.remoteAnswer);
  const aloneHint = h("span", { text: t(DEVICES.aloneHint) });
  const aloneRows = h("div", { class: "devices-part" },
    setting(t(DEVICES.keys), t(DEVICES.keysHint)),
    ...AWAY_AIS.map(keyRow),
    setting(t(DEVICES.face), t(DEVICES.faceHint), keep("remoteAloneConfirm")));
  aloneRows.hidden = !settings.remoteAlone;
  const rest = h("div", { class: "devices-rest" },
    group(t(DEVICES.from)),
    setting(t(DEVICES.home), t(DEVICES.homeHint), homeState),
    tailRow,
    pairBlock,
    devices,
    group(t(DEVICES.may)),
    setting(t(DEVICES.answer), t(DEVICES.answerHint), keep("remoteAnswer", under)),
    confirmRow,
    computerRow,
    group(t(DEVICES.off)),
    setting(t(DEVICES.alone), aloneHint, keep("remoteAlone", (on) => (aloneRows.hidden = !on))),
    aloneRows,
    group(t(DEVICES.pc)),
    setting(t(DEVICES.awake), t(DEVICES.awakeHint), keep("remoteAwake")));
  rest.hidden = !settings.remoteOn;

  const el = h("section", { class: "devices-section" },
    ...sectionHead(t(DEVICES.page), t(DEVICES.intro)),
    setting(t(DEVICES.on), t(DEVICES.onHint), toggle(settings.remoteOn, async (on) => {
      settings.remoteOn = on;
      rest.hidden = !on;
      status = null;
      await save();
      void look();
    })),
    rest);

  // The number starts when the page comes on screen: picked in the list, or the island opened on it.
  new IntersectionObserver((seen) => {
    if (seen.some((s) => s.isIntersecting)) void number();
  }).observe(pair);
  // Tailscale may have been installed or signed in meanwhile.
  whileShown(el, "focus", () => {
    if (el.checkVisibility()) void look();
  });
  changed = () => void look();
  if (!listening) {
    listening = true;
    void onEvent<unknown>("remote-changed", () => changed?.());
  }
  draw();
  void look();
  return el;
}
