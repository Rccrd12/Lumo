// Settings → Local models → Mantissa (mantissa.rs): its folder, its two
// models (Inkling 2 Mini, Qwen4-35B-A3B) and which one the chat uses,
// Mantissa's own setup and Inkling's download in a window of their own,
// Inkling's options (the graphics card, the context, vision, the drafter),
// Qwen4's Drafting (DFlash 2 by default, kept in Mantissa's own config),
// and Lumo starting and stopping it the way it does Unsloth Studio.
// Mantissa is asked only while this is on screen.

import { Bridge, MANTISSA_EVENT, MANTISSA_INKLING, MANTISSA_QWEN4, onEvent, type MantissaDraft, type MantissaInstall, type MantissaQwenContext, type MantissaServer } from "../core/bridge";
import { providerDef } from "../core/providers";
import { durationText } from "../core/duration";
import { N_, t } from "../i18n/i18n";
import { h, clear } from "../views/dom";
import { accentDot, errorText, setting, statusDot, wideSetting } from "./parts";
import { save, select, settings, toggle, whileShown } from "./store";
import { CHAT_STRINGS } from "./sections/chat";

/** Where Mantissa is published: its Windows release, for "Get Mantissa". */
const RELEASES = "https://github.com/Rccrd12/mantissa/releases/latest";

const STRINGS = {
  folderHint: N_("Mantissa's folder: a clone set up with START-MANTISSA.bat, or its Windows release extracted."),
  folderPlaceholder: N_("Mantissa's folder"),
  choose: N_("Choose…"),
  get: N_("Get Mantissa"),
  autoStart: N_("Start and stop it by itself"),
  autoStartHint: N_("Lumo starts Mantissa in the background when you pick it in the chat."),
  inklingReady: N_("Ready: Lumo starts it with the settings below."),
  download: N_("Download"),
  setup: N_("Set up"),
  setupAgain: N_("Set up again"),
  qwenFiles: N_("Files"),
  qwenFilesHint: N_("unsloth's quants of Qwen4-35B-A3B: a smaller one leaves more of the computer's memory free. Mantissa's setup downloads and prepares it, with the context below, in a window of its own."),
  qwenContextHint: N_("Qwen4's setup writes it: on Automatic it picks the one for this PC's card. Another applies once you set it up again."),
  /** Set up, Mantissa on: a change reloads it in place (mantissa.rs set_qwen_context), as long as its last load took. */
  qwenContextLive: N_("Changing it reloads the model, about {time} on this PC."),
  qwenContextReload: N_("Changing it reloads the model."),
  /** Set up, Mantissa off: Lumo writes it into Qwen4's config. */
  qwenContextNext: N_("Mantissa uses it from its next start."),
  model: N_("Model"),
  ready: N_("Ready"),
  notReady: N_("Not ready"),
  qwenSmallCard: N_("Qwen4 needs a card of 6 GB or more, and this PC's has {gb} GB: Inkling 2 Mini runs better on it. Its setup asks before it goes on."),
  quantOption: N_("{quant} · {gb} GB"),
  setupRunning: N_("Mantissa's setup runs in a window of its own. Come back when it's done: Lumo looks at the folder again."),
  downloadRunning: N_("The download runs in a window of its own, which asks before it starts. Come back when it's done."),
  checkAgain: N_("Check again"),
  card: N_("Graphics card"),
  cardHint: N_("Its longest context and the drafter follow it. Mantissa picks the rest itself when it starts."),
  cardAuto: N_("Automatic"),
  cardAutoGb: N_("Automatic · {gb} GB"),
  card24: N_("24 GB or more: everything on the card"),
  context: N_("Context"),
  contextHint: N_("More context leaves less of the card's memory for the experts, so answers come a little slower."),
  /** A context past what the card holds (mantissa.rs fits_context): offered, as Mantissa's setup offers it. */
  contextPast: N_("{size} · a chat past {fits} stops the model"),
  vision: N_("Images"),
  visionHint: N_("Inkling reads pictures with its image encoder, on the processor: it takes nothing from the card, and a new picture takes a few seconds."),
  /** The encoder was built for the graphics card (mantissa.rs vision_on_card). */
  visionCardHint: N_("Inkling reads pictures with its image encoder, built for the graphics card: it runs there, taking 1.3 GB of it, when the card has room (24 GB or more, no drafter, up to 256K of context), and on the processor otherwise."),
  visionMissing: N_("The image encoder isn't built, or mmproj-BF16.gguf isn't in the models folder."),
  drafter: N_("Drafter"),
  drafterHint: N_("Thinking Machines' drafter guesses the next words: code and edits come up to 1.5 times faster. It takes about 1 GB of the card's memory."),
  drafterMissing: N_("Its weights aren't there: mtp.safetensors goes in the models folder."),
  drafterSmallCard: N_("On a card under 24 GB the drafter slows Inkling down: checking its guesses runs more experts on the processor."),
  drafting: N_("Drafting"),
  draftingHint: N_("A drafter guesses the next words, so answers come faster and stay the same. Mantissa's Models page shows the same setting."),
  dflash2Missing: N_("DFlash 2, the fastest drafter, isn't on this PC: Download adds it, about 0.8 GB."),
  draftAuto: N_("Auto"),
  draftOff: N_("Off"),
  blockCjk: N_("Block Chinese, Japanese and Korean characters"),
  blockCjkHint: N_("Keeps them out of answers, where Qwen4 sometimes slips into Chinese."),
  stopAfter: N_("Stop after"),
  stopAfterHint: N_("Only if Lumo started it: a Mantissa you started yourself stays on."),
  minutes5: N_("5 minutes with no question"),
  minutes15: N_("15 minutes with no question"),
  hour: N_("1 hour with no question"),
  exit: N_("When Lumo quits"),
  never: N_("Never"),
  checking: N_("Checking…"),
  off: N_("Off: it starts when you use it in the chat."),
  offPlain: N_("Off."),
  starting: N_("Starting Mantissa…"),
  reloading: N_("Reloading Qwen4 with {size} of context…"),
  loaded: N_("{model} · context {size}"),
  ownedAfter: N_("Started by Lumo: it stops after {minutes} minutes with no question."),
  ownedExit: N_("Started by Lumo: it stops when Lumo quits."),
  ownedNever: N_("Started by Lumo: it stays on."),
  theirs: N_("On: started outside Lumo, so Lumo leaves it as it is."),
  outdated: N_("Started with other settings: they apply when it starts again."),
  start: N_("Start now"),
  stop: N_("Stop now"),
  restart: N_("Restart now"),
};

/** The contexts Mantissa's setup offers Qwen4 (mantissa.py QWEN4_CONTEXTS), up to the 1M it was trained for. */
const QWEN4_CONTEXTS = [16_384, 32_768, 65_536, 131_072, 262_144, 524_288, 1_048_576];
/** The most Lumo asks Inkling for, as Mantissa's setup offers it on every card (mantissa.rs MAX_CONTEXT). */
const MAX_CONTEXT = 1_048_576;
/** Automatic: no --context, so the setup offers the one it recommends for this PC's card (or the one it set before). */
const QWEN4_AUTO_CONTEXT = 0;

/** "16K", "256K", "1M": a context as people say it. */
function size(tokens: number): string {
  return tokens % 1_048_576 === 0 ? `${tokens / 1_048_576}M` : `${Math.round(tokens / 1024)}K`;
}

/** This PC's graphics card in GB, as the folder's last check read it (mantissa.rs card_gb). */
let cardGb: number | null = null;
/** The card's memory a full card needs, as mantissa.rs FULL_CARD_GB. */
const FULL_CARD_GB = 23;
/** Below this, Mantissa's setup asks before it sets Qwen4 up (5.5 GiB of VRAM): Inkling suits the card better. */
const QWEN4_MIN_CARD_GB = 6;
/** The cards Settings offers; "" is Automatic. */
const CARDS = ["", "24", "16", "12", "8"];

/** Whether Inkling has the card to itself (mantissa.rs full_card): 24 GB or more as picked, or on Automatic as this PC's card is. */
function fullCard(): boolean {
  const vram = CARDS.includes(settings.mantissaVram) ? settings.mantissaVram : "";
  if (vram === "") return cardGb !== null && cardGb >= FULL_CARD_GB;
  return vram === "24";
}

/** The longest context the card holds for Inkling, its context when none is picked (mantissa.rs fits_context). */
function fitsContext(): number {
  if (!fullCard()) return 131_072;
  return settings.mantissaDrafter ? 262_144 : 344_064;
}

/** The contexts offered Inkling, up to 1M as Mantissa's setup offers them: past what the card holds, it says so. */
function contexts(): [number, string][] {
  const fits = fitsContext();
  // (no speeds beside them: on an 8 GB card they hang on the desktop's share of
  //  the card and the chat's length more than on the context)
  const all = fullCard() ? [32_768, 65_536, 131_072, 262_144, 344_064, 524_288, MAX_CONTEXT] : [16_384, 32_768, 65_536, 131_072, 262_144, 524_288, MAX_CONTEXT];
  return all
    .filter((n) => n !== 344_064 || fits === 344_064)
    .map((n) => [n, n > fits ? t(STRINGS.contextPast, { size: size(n), fits: size(fits) }) : size(n)]);
}

/** The context picked, up to 1M (mantissa.rs context): unpicked, the most the card holds. */
function pickedContext(): number {
  const offered = contexts().map(([n]) => n);
  const picked = Math.min(settings.mantissaContext || fitsContext(), MAX_CONTEXT);
  return offered.find((n) => n >= picked) ?? MAX_CONTEXT;
}

/** The model the chat runs on Mantissa: the one picked, else the first ready, else Inkling (mantissa.rs picked). */
function pickedModel(install: MantissaInstall | null): string {
  const chosen = settings.chatModels.mantissa;
  if (chosen === MANTISSA_INKLING || chosen === MANTISSA_QWEN4) return chosen;
  return install?.models.find((m) => m.ready)?.id ?? MANTISSA_INKLING;
}

/** Mantissa's block under Unsloth Studio: its folder, or once connected its models, settings and state. */
export function mantissaBlock(redrawAll: () => void): HTMLElement {
  const p = providerDef("mantissa");
  const block = h("div", { class: "setting-block engine" });
  const label = () => h("span", { class: "with-dot" }, accentDot(p.accent), "Mantissa");

  if (!settings.mantissaUrl) {
    const input = h("input", {
      type: "text",
      placeholder: t(STRINGS.folderPlaceholder),
      style: "flex:1 1 auto;min-width:0",
      spellcheck: "false",
      autocomplete: "off",
    }) as HTMLInputElement;
    input.value = settings.mantissaDir;
    // None named yet: one in the usual places (a clone in the home folder, the release's installer).
    if (!input.value) void Bridge.mantissaFind().then((dir) => { if (dir && !input.value) input.value = dir; });
    const choose = h("button", { text: t(STRINGS.choose) }) as HTMLButtonElement;
    const connect = h("button", { class: "primary", text: CHAT_STRINGS.connect }) as HTMLButtonElement;
    const status = h("div", {});
    choose.addEventListener("click", async () => {
      const dir = await Bridge.pickFolder();
      if (dir) input.value = dir;
    });
    connect.addEventListener("click", async () => {
      connect.disabled = true;
      clear(status);
      try {
        const server = await Bridge.localConnect("mantissa", input.value.trim());
        settings.mantissaDir = input.value.trim();
        settings.mantissaUrl = server.url;
        settings.chatModels = { ...settings.chatModels, mantissa: server.models[0] ?? MANTISSA_INKLING };
        await save();
        redrawAll();
        return;
      } catch (err) {
        status.append(h("div", { class: "notice err", text: errorText(err) }));
      }
      connect.disabled = false;
    });
    const get = h("button", { text: t(STRINGS.get) });
    get.addEventListener("click", () => void Bridge.openUrl(RELEASES));
    block.append(
      wideSetting(label(), null, input, choose, connect),
      status,
      h("div", { class: "row" }, h("span", { class: "hint", text: t(STRINGS.folderHint) }), h("span", { class: "spacer" }), get),
    );
    return block;
  }

  // ── Connected ──
  const inUse = settings.chatProvider === "mantissa";
  const use = h("button", { class: inUse ? "" : "primary", text: inUse ? CHAT_STRINGS.inUse : CHAT_STRINGS.useInChat }) as HTMLButtonElement;
  use.disabled = inUse;
  use.addEventListener("click", () => {
    settings.chatProvider = "mantissa";
    settings.chatModels = { ...settings.chatModels, mantissa: pickedModel(install) };
    void save().then(redrawAll);
  });
  const disconnect = h("button", { class: "danger", text: CHAT_STRINGS.disconnect });
  disconnect.addEventListener("click", async () => {
    await Bridge.mantissaStop().catch(() => false);
    settings.mantissaUrl = "";
    if (settings.chatProvider === "mantissa") settings.chatProvider = "anthropic";
    await save();
    redrawAll();
  });
  const missing = h("div", {});
  // Green once connected; red when the folder no longer holds what the server needs.
  let dot = statusDot(true);
  // The head: the folder, and under it what is in memory; Start, Restart or Stop beside In use.
  const head = setting(h("span", { class: "with-dot" }, label(), dot), h("span", { class: "path", text: settings.mantissaDir }), use, disconnect);
  const memory = h("div", {});
  block.append(head, missing, memory);

  const models = h("div", {});
  const running = h("div", {});
  const options = h("div", {});
  block.append(h("div", { class: "engine-options" }, models));
  let install: MantissaInstall | null = null;
  /** The quant and the context Qwen4's setup is run with. */
  let quant = "";
  let qwenContext = QWEN4_AUTO_CONTEXT;
  let qwenPicked = false;
  /** Once Qwen4 is set up: its context now, and whether a change reloads it (mantissa.rs qwen_context). */
  let qwenNow: MantissaQwenContext | null = null;
  /** Mantissa's state as last drawn: the context can't change while it starts or reloads. */
  let state: MantissaServer["state"] = "off";
  /** Under Qwen4's context: why a change didn't go through. */
  const contextNote = h("div", {});
  contextNote.hidden = true;

  /** A change that the next start of Mantissa takes: saved, the rows drawn again, the state asked again. */
  const changed = () => void save().then(() => { drawModels(); drawOptions(); void refresh(); });

  /** Mantissa's own tools, in a window of their own: what runs is said under the models. */
  async function runSetup(b: HTMLButtonElement, model: string, note: string) {
    b.disabled = true;
    clear(running);
    try {
      await Bridge.mantissaSetup(model, model === MANTISSA_QWEN4 ? quant : undefined, model === MANTISSA_QWEN4 ? qwenContext : undefined);
      const again = h("button", { text: t(STRINGS.checkAgain) });
      again.addEventListener("click", () => void look());
      running.append(h("div", { class: "row" }, h("span", { class: "notice", text: t(note) }), h("span", { class: "spacer" }), again));
    } catch (err) {
      running.append(h("div", { class: "notice err", text: errorText(err) }));
    }
    b.disabled = false;
  }

  /** The model shown: the one the chat runs, until another is picked in the menu. */
  let shownModel = "";

  /** One menu whatever the model: a tab per model on top, then the one shown: its name and state, what makes it ready, its own settings. */
  function drawModels() {
    clear(models);
    // Its folder is gone, or isn't Mantissa's: no models, and the notice above says why.
    if (!install?.models.length) return;
    const all = install.models;
    if (!all.some((m) => m.id === shownModel)) shownModel = pickedModel(install);
    const m = all.find((x) => x.id === shownModel) ?? all[0];
    const chat = pickedModel(install);
    const accent = `--model-accent:${p.accent}`;

    // The tabs: a model that is ready becomes the chat's when picked; one that isn't is only shown.
    const tabs = h("div", { class: "model-tabs", role: "tablist" });
    for (const x of all) {
      const tab = h("button", { class: `model-tab${x.id === m.id ? " on" : ""}`, role: "tab", "aria-selected": String(x.id === m.id), style: accent },
        h("i", { class: `model-tab-dot${x.ready ? " ready" : ""}` }),
        x.label.split(" · ")[0]);
      tab.addEventListener("click", () => {
        shownModel = x.id;
        if (x.ready && chat !== x.id) {
          settings.chatModels = { ...settings.chatModels, mantissa: x.id };
          changed();
        } else drawModels();
      });
      tabs.append(tab);
    }

    // The model's head: its name, its state and details, and what gets it ready (or sets it up again).
    const tags: HTMLElement[] = [h("span", { class: `model-tag ${m.ready ? "ready" : "missing"}`, text: t(m.ready ? STRINGS.ready : STRINGS.notReady) })];
    if (m.quant) tags.push(h("span", { class: "model-tag", text: m.quant }));
    let action: HTMLButtonElement | null = null;
    if (m.id === MANTISSA_INKLING && !m.ready && install.download) {
      const b = h("button", { class: "primary", text: t(STRINGS.download) }) as HTMLButtonElement;
      b.addEventListener("click", () => void runSetup(b, MANTISSA_INKLING, STRINGS.downloadRunning));
      action = b;
    } else if (m.id === MANTISSA_QWEN4 && install.setup && install.quants.length > 0) {
      const b = h("button", { class: m.ready ? "" : "primary", text: t(m.ready ? STRINGS.setupAgain : STRINGS.setup) }) as HTMLButtonElement;
      b.addEventListener("click", () => void runSetup(b, MANTISSA_QWEN4, STRINGS.setupRunning));
      action = b;
    }
    const note = m.ready ? (m.id === MANTISSA_INKLING ? t(STRINGS.inklingReady) : "") : m.missing;
    const panel = h("div", { class: "model-panel" },
      h("div", { class: "model-bar" }, h("span", { class: "setting-label", text: t(STRINGS.model) }), tabs),
      h("div", { class: "model-head" },
        h("div", { class: "model-head-text" },
          h("span", { class: "model-name", text: m.label.split(" · ")[0] }),
          h("div", { class: "model-tags" }, ...tags),
          note ? h("span", { class: "setting-hint", text: note }) : null),
        action),
      ...(m.id === MANTISSA_QWEN4 ? qwenRows() : inklingRows()));
    // Starting and stopping go in the panel too: one card for all of Mantissa's models.
    panel.append(running, options);
    models.append(panel);
  }

  /** Qwen4's rows: its setup's files and context (Set up is in the head), then its Drafting. */
  function qwenRows(): HTMLElement[] {
    return [...qwenSetupRows(), ...draftingRows()];
  }

  /** Qwen4's Drafting, as Mantissa's Models page has it: what this PC has, DFlash 2 downloaded on a click when it lacks it. */
  function draftingRows(): HTMLElement[] {
    const d = install?.drafting;
    if (!d) return [];
    const names: Record<MantissaDraft, string> = { dflash2: "DFlash 2", auto: t(STRINGS.draftAuto), mtp: "MTP", none: t(STRINGS.draftOff) };
    const menu = select(d.choices.map((c): [string, string] => [c, names[c]]), d.draft, async (v) => {
      menu.disabled = true;
      clear(running);
      try {
        await Bridge.mantissaDrafting(v as MantissaDraft);
      } catch (err) {
        running.append(h("div", { class: "notice err", text: errorText(err) }));
      }
      await look();
    });
    const controls: HTMLElement[] = [menu];
    if (d.download) {
      const b = h("button", { text: t(STRINGS.download) }) as HTMLButtonElement;
      b.addEventListener("click", async () => {
        b.disabled = true;
        clear(running);
        try {
          await Bridge.mantissaDflash2Download();
          const again = h("button", { text: t(STRINGS.checkAgain) });
          again.addEventListener("click", () => void look());
          running.append(h("div", { class: "row" }, h("span", { class: "notice", text: t(STRINGS.downloadRunning) }), h("span", { class: "spacer" }), again));
        } catch (err) {
          running.append(h("div", { class: "notice err", text: errorText(err) }));
        }
        b.disabled = false;
      });
      controls.unshift(b);
    }
    return [setting(t(STRINGS.drafting), t(d.download ? STRINGS.dflash2Missing : STRINGS.draftingHint), ...controls)];
  }

  /** Qwen4's setup: which of unsloth's files, and how much context. */
  function qwenSetupRows(): HTMLElement[] {
    if (!install?.setup || install.quants.length === 0) return [];
    const qwen = install.models.find((m) => m.id === MANTISSA_QWEN4);
    const now = install.quants.find((q) => q.quant === qwen?.quant) ?? install.quants.find((q) => q.key === "qwen4-35b") ?? install.quants[0];
    if (!install.quants.some((q) => q.key === quant)) quant = now.key;
    // Set up again: the context it has now, unless another was picked.
    if (!qwenPicked && qwen?.ready && QWEN4_CONTEXTS.includes(qwen.context)) qwenContext = qwen.context;
    const files = select(install.quants.map((q) => [q.key, t(STRINGS.quantOption, { quant: q.quant, gb: q.gb.toFixed(1) })]), quant, (v) => { quant = v; });
    const hint = cardGb !== null && cardGb < QWEN4_MIN_CARD_GB ? t(STRINGS.qwenSmallCard, { gb: cardGb }) : t(STRINGS.qwenFilesHint);
    const rows = [setting(t(STRINGS.qwenFiles), hint, files)];
    if (qwen?.ready && qwenNow && qwenNow.context > 0) {
      // Set up: the context changes on its own, Mantissa reloading Qwen4 with it when it runs; Set up again keeps it.
      const now = qwenNow.context;
      qwenContext = now;
      const sizes = QWEN4_CONTEXTS.includes(now) ? QWEN4_CONTEXTS : [...QWEN4_CONTEXTS, now].sort((a, b) => a - b);
      const context = select(sizes.map((n): [string, string] => [String(n), size(n)]), String(now), (v) => void changeContext(context, Number(v)));
      context.disabled = state === "starting" || state === "reloading";
      const live = qwenNow.running
        ? qwenNow.loadSeconds > 0
          ? t(STRINGS.qwenContextLive, { time: durationText(Math.max(10, Math.round(qwenNow.loadSeconds / 10) * 10) * 1000) })
          : t(STRINGS.qwenContextReload)
        : t(STRINGS.qwenContextNext);
      rows.push(setting(t(STRINGS.context), live, context), contextNote);
      return rows;
    }
    const context = select([[String(QWEN4_AUTO_CONTEXT), t(STRINGS.cardAuto)], ...QWEN4_CONTEXTS.map((n): [string, string] => [String(n), size(n)])], String(qwenContext), (v) => { qwenContext = Number(v); qwenPicked = true; });
    rows.push(setting(t(STRINGS.context), t(STRINGS.qwenContextHint), context));
    return rows;
  }

  /** Qwen4's context picked: reloaded now when it runs (the events draw it), else saved for its next start. */
  async function changeContext(picker: HTMLSelectElement, context: number) {
    picker.disabled = true;
    clear(contextNote);
    contextNote.hidden = true;
    try {
      const reloads = await Bridge.mantissaSetQwenContext(context);
      if (!reloads) await lookQwen();
    } catch (err) {
      if (qwenNow) picker.value = String(qwenNow.context);
      picker.disabled = false;
      contextNote.append(h("div", { class: "notice err", text: errorText(err) }));
      contextNote.hidden = false;
    }
  }

  /** Qwen4's context asked again, and its rows drawn with it. */
  async function lookQwen() {
    const qwen = install?.models.find((m) => m.id === MANTISSA_QWEN4);
    qwenNow = qwen?.ready ? await Bridge.mantissaQwenContext() : null;
    if (block.isConnected) drawModels();
  }

  /** Inkling's own settings, which Lumo writes in its config: the card, the context, pictures, the drafter. */
  function inklingRows(): HTMLElement[] {
    // Without its files a switch is off and can't be turned on: Lumo leaves it out of the config (mantissa.rs inkling_config).
    const visionMissing = install !== null && !install.vision;
    const drafterMissing = install !== null && !install.drafter;
    // On a smaller card the drafter is left out too (mantissa.rs inkling_config): its checks run more experts on the processor.
    const drafterOff = drafterMissing || !fullCard();
    const vision = toggle(settings.mantissaVision && !visionMissing, (on) => { settings.mantissaVision = on; changed(); });
    const drafter = toggle(settings.mantissaDrafter && !drafterOff, (on) => { settings.mantissaDrafter = on; changed(); });
    (vision as HTMLButtonElement).disabled = visionMissing;
    (drafter as HTMLButtonElement).disabled = drafterOff;
    return [
      setting(t(STRINGS.card), t(STRINGS.cardHint),
        select([["", cardGb ? t(STRINGS.cardAutoGb, { gb: cardGb }) : t(STRINGS.cardAuto)], ["24", t(STRINGS.card24)], ["16", "16 GB"], ["12", "12 GB"], ["8", "8 GB"]],
          CARDS.includes(settings.mantissaVram) ? settings.mantissaVram : "", (v) => { settings.mantissaVram = v; settings.mantissaContext = 0; changed(); })),
      setting(t(STRINGS.context), t(STRINGS.contextHint),
        select(contexts().map(([n, text]) => [String(n), text]), String(pickedContext()), (v) => { settings.mantissaContext = Number(v); changed(); })),
      setting(t(STRINGS.vision), t(visionMissing ? STRINGS.visionMissing : install?.visionCard ? STRINGS.visionCardHint : STRINGS.visionHint), vision),
      setting(t(STRINGS.drafter), t(drafterMissing ? STRINGS.drafterMissing : fullCard() ? STRINGS.drafterHint : STRINGS.drafterSmallCard), drafter),
    ];
  }

  /** What holds for Mantissa whichever model runs: its answers' characters, starting and stopping it. */
  function drawOptions() {
    clear(options);
    options.append(
      // (sent with each request, so it applies at once, without starting Mantissa again)
      setting(t(STRINGS.blockCjk), t(STRINGS.blockCjkHint),
        toggle(settings.mantissaBlockCjk === true, (on) => { settings.mantissaBlockCjk = on; void save(); })),
      setting(t(STRINGS.autoStart), t(STRINGS.autoStartHint),
        toggle(settings.mantissaAutoStart !== false, (on) => { settings.mantissaAutoStart = on; void save().then(() => void refresh()); })),
      setting(t(STRINGS.stopAfter), t(STRINGS.stopAfterHint),
        select([
          ["5", t(STRINGS.minutes5)],
          ["15", t(STRINGS.minutes15)],
          ["60", t(STRINGS.hour)],
          ["exit", t(STRINGS.exit)],
          ["never", t(STRINGS.never)],
        ], settings.mantissaStopAfter || "15", (v) => { settings.mantissaStopAfter = v; void save(); })),
    );
  }

  // ── In memory ──
  const line = h("div", { class: "hint", text: t(STRINGS.checking) });
  const startNow = h("button", { text: t(STRINGS.start) }) as HTMLButtonElement;
  const restart = h("button", { text: t(STRINGS.restart) }) as HTMLButtonElement;
  const stopNow = h("button", { class: "danger", text: t(STRINGS.stop) }) as HTMLButtonElement;
  const below = h("div", {});
  head.querySelector(".setting-control")?.prepend(startNow, restart, stopNow);
  memory.append(line, below);
  const buttons = (shown: HTMLButtonElement[]) => {
    for (const b of [startNow, restart, stopNow]) {
      b.hidden = !shown.includes(b);
      b.disabled = false;
    }
  };
  /** A model as Settings names it. */
  const labelOf = (id: string) => install?.models.find((m) => m.id === id)?.label ?? id;

  function drawStarting(s: MantissaServer) {
    drawing++;
    clear(below);
    line.textContent = "";
    buttons([]);
    below.append(
      h("div", { class: "row" },
        h("span", { class: "hint", text: t(STRINGS.starting) }),
        h("span", { class: "spacer" }),
        h("span", { class: "hint", text: s.seconds >= 2 ? durationText(s.seconds * 1000) : "" }),
      ),
      h("div", { class: "progress busy" }, h("i", {})),
    );
  }

  function drawReloading(s: MantissaServer) {
    drawing++;
    clear(below);
    line.textContent = "";
    buttons([]);
    below.append(
      h("div", { class: "row" },
        h("span", { class: "hint", text: t(STRINGS.reloading, { size: size(s.reloadTo ?? 0) }) }),
        h("span", { class: "spacer" }),
        h("span", { class: "hint", text: s.seconds >= 2 ? durationText(s.seconds * 1000) : "" }),
      ),
      h("div", { class: "progress busy" }, h("i", {})),
    );
  }

  /** A new state: Qwen4's context is asked again (another after a reload, whether a change reloads it), its menu off while Mantissa starts or reloads. */
  function follow(s: MantissaServer) {
    const was = state;
    state = s.state;
    if (was !== state && install?.models.some((m) => m.id === MANTISSA_QWEN4 && m.ready)) void lookQwen();
  }

  // Draws can overlap (the first refresh, a click's and the event's): only
  // the latest one writes, and it clears after its wait, so the row is never
  // drawn twice.
  let drawing = 0;
  async function draw(s: MantissaServer | null) {
    const mine = ++drawing;
    if (!s) return;
    follow(s);
    if (s.state === "starting") {
      drawStarting(s);
      return;
    }
    if (s.state === "reloading") {
      drawReloading(s);
      return;
    }
    const failed = s.error ? h("div", { class: "notice err", text: s.error }) : null;
    if (s.state === "off") {
      clear(below);
      line.textContent = t(settings.mantissaAutoStart !== false ? STRINGS.off : STRINGS.offPlain);
      if (failed) below.append(failed);
      buttons(s.installed ? [startNow] : []);
      return;
    }
    const model = s.model || pickedModel(install);
    const caps = await Bridge.localCaps("mantissa", model).catch(() => null);
    if (mine !== drawing) return;
    clear(below);
    line.textContent = caps?.loadedContext ? t(STRINGS.loaded, { model: labelOf(model), size: size(caps.loadedContext) }) : labelOf(model);
    if (failed) below.append(failed);
    if (!s.owned) {
      below.append(h("div", { class: "hint", text: t(STRINGS.theirs) }));
      buttons([]);
      return;
    }
    const after = settings.mantissaStopAfter || "15";
    below.append(h("div", { class: "hint", text: after === "exit" ? t(STRINGS.ownedExit) : after === "never" ? t(STRINGS.ownedNever) : t(STRINGS.ownedAfter, { minutes: after }) }));
    if (s.outdated) below.append(h("div", { class: "notice warn", text: t(STRINGS.outdated) }));
    buttons(s.outdated ? [restart, stopNow] : [stopNow]);
  }

  async function refresh() {
    await draw(await Bridge.mantissaStatus());
  }

  const begin = async (b: HTMLButtonElement) => {
    b.disabled = true;
    try {
      await Bridge.mantissaStart();
    } catch (err) {
      await refresh();
      below.append(h("div", { class: "notice err", text: errorText(err) }));
      return;
    }
    await refresh();
  };
  startNow.addEventListener("click", () => void begin(startNow));
  restart.addEventListener("click", async () => {
    restart.disabled = true;
    await Bridge.mantissaStop().catch(() => false);
    await begin(restart);
  });
  stopNow.addEventListener("click", async () => {
    stopNow.disabled = true;
    await Bridge.mantissaStop().catch(() => false);
    await refresh();
  });

  /** The folder looked at again: its models, the switches its files allow, the state. */
  async function look() {
    const found = await Bridge.mantissaInstall("");
    if (!block.isConnected) return;
    install = found;
    cardGb = found?.cardGb ?? null;
    clear(missing);
    const ok = !found || found.ready;
    if (found && !found.ready) missing.append(h("div", { class: "notice err", text: found.missing }));
    const next = statusDot(ok);
    dot.replaceWith(next);
    dot = next;
    // A setup that ended since: its note goes once the model it set up is ready.
    if (found?.models.length && found.models.every((m) => m.ready)) clear(running);
    qwenNow = found?.models.some((m) => m.id === MANTISSA_QWEN4 && m.ready) ? await Bridge.mantissaQwenContext() : null;
    if (!block.isConnected) return;
    drawModels();
    drawOptions();
    void refresh();
    // Inkling's files looked for on the PC: asked again until the search ends.
    if (found?.searching) setTimeout(() => { if (block.isConnected) void look(); }, 3000);
  }

  listen();
  shown = (s) => {
    if (!block.isConnected) return;
    if (s.state === "starting") {
      follow(s);
      drawStarting(s);
    } else if (s.state === "reloading") {
      follow(s);
      drawReloading(s);
    } else void refresh();
  };
  buttons([]);
  drawOptions();
  void look();
  // Back from Mantissa's setup or the download, in their own window: the folder is looked at again.
  whileShown(block, "focus", () => void look());
  return block;
}

/** The Mantissa block on screen, told each step of a start or a stop. */
let shown: ((s: MantissaServer) => void) | null = null;
let listening = false;

function listen() {
  if (listening) return;
  listening = true;
  void onEvent<MantissaServer>(MANTISSA_EVENT, (s) => shown?.(s));
}
