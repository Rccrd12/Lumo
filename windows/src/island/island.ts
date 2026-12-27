// The island: DOM shell, sizing animation, Lumo placement, mouse handling.

import { Tracked, Spring, clamp } from "../core/anim";
import { Bridge, IS_TAURI, isDialogOpen, onDialogsChanged, onDragDrop, onEvent } from "../core/bridge";
import {
  CHAT_FORGE, CHAT_LISTENING, compactWidth, computerCompact, CHAT_PANEL_OPEN, EXPANDED_CORNER, edgeGap, NOTCH_W,
  ROUNDED_CORNER, VIEW_LAYOUTS, NEW_LOOK_BOT, botGlowColor, botGlowOpacity, botPosition, edgeLightColor, newLookBot, NEW_LOOK_COMPACT_DIAMETER, NEW_LOOK_HEIGHT, homeWidth, browserViewHeight, NEW_LOOK_HOME_MIN_SHARED, NEW_LOOK_PLAN_CARD_H, NEW_LOOK_GH_LIST_H, newLookBackgroundHeight, questionsHeight, NEW_LOOK_SESSION_ALLOW_H, planAskExtra, errorCardHeight, finishedCardHeight, chatAutoHeight, toolsViewHeight,
  GRIPS, cornerOf, gripFactors, isUpright, islandSize, pickedHeight, parseDock, parseEdgeLight, sizeSlot, viewShape, type Dock, type Grip, type IslandShape,
  QUESTION_PICKER_H,
  pinnedRect, type ResizePin,
  EMAIL_CARD_H,
  APPROVAL_MAX_H,
  type BotEmoteName, type IslandMode, type IslandViewName,
  onLumo, zoomStep,
} from "../core/layout";
import { Sound } from "../core/sound";
import { NEUTRAL_PILL } from "../core/pill-colors";
import { State, motionAmount, parseCloseMode, planAskInChat } from "../core/state";
import { BotEngine, hexToRGB } from "../character/engine";
import { LOOK_IDLE } from "../character/looks";
import { Greeting, LIGHT_GREET_SMILE, lightGreetFrame } from "../character/greeting";
import { syncMiniBotStates, tickMiniBots } from "../character/minibots";
import { parseComputerCursor } from "../character/wardrobe";
import { UploadCanvas } from "../upload/canvas";
import { dropName } from "../upload/files";
import { buildPicture } from "../views/picture";
import { UploadMeter } from "../upload/meter";
import { USC, UploadSeq } from "../upload/sequence";
import { closePlanCard, openPlanColor, planCardOpen, visiblePlanKinds } from "../views/usage";
import { buildHeader, buildViews, errorHasLastStep, finishedText, hasSessionTicker, overviewDetailFor, type ViewActions, type ViewHost } from "../views/views";
import { toolsListRows } from "../views/tools";
import { onSettingsFieldChanged, settingsHold } from "../views/settings-frame";
import { cardsFollowDrag } from "../views/rich/resize";
import { DockEase } from "./dock-ease";
import { CLOSE_MIN_S, EdgeClose, closeDuration, closingFade, closingRect } from "./edge-close";
import { gitHubListSection } from "../views/github";
import { backgroundRows } from "../views/background";
import { homeHeight, homeInProgressCount, homeLists, homeTilesInARow } from "../views/home";
import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { IslandStateMachine, type LeaveHold } from "./fsm";
import { CompactStrip } from "./compact";
import { IslandActivities } from "./activities";
import type { IngestProgress, MailMessage } from "../core/bridge";
import { refreshConfigured, refreshHookPills } from "./integrations";
import { ContextMenu, textEntries, type MenuEntry } from "../views/context-menu";
import { ownEntries } from "../views/own-menu";
import { MENU_ITEMS, MENU_TEXT, pickedItems } from "../core/context-menu";
import { Feed, UPLOADED_TEXT, compactNotice, compactTimer, setCompactNewsHandler } from "../core/compact";
import { agentPlanWanted, refreshAntigravityPlanUsage, refreshClaudePlanOnline, refreshCodexPlanUsage } from "../views/usage";
import { reloadRecap } from "../views/integrations";
import { isHookPill, pillDefinition } from "../core/pills";
import { isComputerTool, islandHoldsClicks } from "../core/computer";
import type { ComputerState } from "../core/computer-use";
import { ComputerPill, clearComputerReveal, computerShowing, setComputerReveal } from "../views/computer-plan";
import { type PlanSpot, afterCard, pausedPlanWaits, planLeave, planMove } from "../core/computer-plan";
import { N_, t } from "../i18n/i18n";
import { Calendar } from "./activities";
import { IslandPlan } from "./plan";
import { Live } from "../live/session";
// The plan's steps in the chat's strip (views/plan-strip.ts) wear the look
// of the Plan island they came from: its stylesheet, here where it always was.
import "../views/plan.css";
import { presentApproval } from "./hooks";
import { DOZE_DISTANCE, SAVER_FPS, STILL_AFTER_MS, distanceTo } from "../core/energy";
import { heldByWindowMove } from "./window-move";
import { keepUnscrolled } from "./clip-still";

/** Saving energy, the wait before each frame of the closed island: about SAVER_FPS a second. */
const SPARING_FRAME_MS = 1000 / SAVER_FPS - 8;

/** A view change this soon after a click or shortcut counts as asked for (ms). */
const GESTURE_WINDOW = 1500;
/** How far a press on the island's top travels before it moves the island. */
const MOVE_THRESHOLD = 4;
/** The spring (s, critically damped) the island's size follows a dragged grip on: close behind the mouse. */
const RESIZE_FOLLOW = 0.1;
/** The open island's top bar (8 pt inset + 34 pt header): pressing there can move it. */
const TOP_BAR_H = 42;
/** "Close when the mouse leaves": a short grace, so brushing past the edge doesn't fold it (s). */
const LEAVE_CLOSE_DELAY = 0.6;
/**
 * With the cursor in the chat's empty field or the drop menu open, the mouse
 * leaving folds the island only after this long (s); a message being written
 * keeps it open.
 */
const LINGER_CLOSE_DELAY = 10;
/** After the button is let go, how long a drop has to show up before the drag counts as gone elsewhere (ms). */
const STRAY_DRAG_MS = 300;
/**
 * After a shortcut opened the island (open the island, open the chat, a
 * sharing one…), how long it stays open with the mouse elsewhere (s); each
 * key typed in it gives it this long again.
 */
const SHARE_GRACE = 10;
/**
 * An alert that opens the island on its own ("finished", an error, the recap…)
 * finds the mouse elsewhere: it stays open this long, so it can be read, even
 * set to close as soon as the mouse leaves (s). The mouse coming onto it ends
 * the wait; leaving it then closes it as usual.
 */
const NOTICE_GRACE = 8;
/** How close a dragged file comes to the island before it opens for the drop (page px; island.rs DRAG_NEAR). */
const DRAG_NEAR = 120;
/** "Open on hover": how long the mouse rests on the closed island before it opens (ms). */
const HOVER_OPEN_DELAY = 350;

/** Buttons, fields and links keep their own press: they never start a move. */
function isControl(target: EventTarget | null): boolean {
  return target instanceof Element &&
    target.closest("button, input, textarea, select, a, [contenteditable], .edge, .picker") != null;
}

const BOT_OVERHANG = 40;
const CLAUDE_DESKTOP_ID = "agent_claude-desktop";
/** Extra canvas on each side of Lumo, for the witch hat's brim and the Santa hat's tip. */
const BOT_SIDE = 24;
/** Same margin as the Rust hit test (src-tauri/src/island.rs). */
const HIT_MARGIN = 14;

/** The two views the drop sequence owns; leaving them stops the engine. */
const UPLOAD_VIEWS: ReadonlySet<IslandViewName> = new Set(["upload", "uploading"]);

/** Seconds between the drop and the moment the progress bar starts filling. */
const PRE_PROGRESS = USC.T_PROG_START - USC.T_DROP;
/** Seconds after the bar is full until the file is in the chat: the ✓ pops and the bar flashes. */
const UPLOAD_SETTLE = 0.45;
/** How long the chat says the file was uploaded. */
const UPLOADED_NOTE_MS = 2600;
const UPLOAD_COLOR = "#34D399";

/**
 * A hidden island pauses every CSS animation in the page (style.css,
 * `.island-hidden`): an infinite one left running in a closed island's piece (a
 * shimmer, a ping) would keep the webview repainting with nothing to see.
 */
const markHidden = () => document.documentElement.classList.toggle("island-hidden", State.mode === "hidden");
const modeOrder = (m: IslandMode) => (m === "hidden" ? 0 : m === "compact" ? 1 : 2);

export class Island {
  readonly fsm = new IslandStateMachine();

  private root: HTMLElement;
  private islandEl!: HTMLElement;
  private clipEl!: HTMLElement;
  private contentEl!: HTMLElement;
  private viewsEl!: HTMLElement;
  private botCanvas!: HTMLCanvasElement;
  private botGlow!: HTMLElement;
  private countdown!: HTMLElement;
  /** What the closed island says next to Lumo (island/compact.ts). */
  private compact!: CompactStrip;
  /** The leaf at the closed island's right end while it saves energy (Settings → General → Energy). */
  private leafEl = h("div", { id: "energy-leaf" }, svg(ICONS.leaf, 13, { stroke: 1.9 }));
  /** When the cursor last moved (performance.now()), for Energy's "at rest". */
  private mouseMovedAt = 0;
  /** Lumo dozes on the closed island, the mouse away, saving energy. */
  private dozing = false;
  /**
   * Saving energy with the mouse away, Lumo held still (dozing, or showing an
   * agent finished or failed): a mouse moving far away draws nothing.
   */
  private restingAway = false;
  /** Lumo's own right-click menu (views/context-menu.ts). */
  private menu!: ContextMenu;
  /** The live activities, the home's tiles (island/activities.ts). */
  private activities!: IslandActivities;
  /** The plans agents follow, in the chat's strip and on the home (island/plan.ts). */
  plan!: IslandPlan;
  private wakeStrip!: HTMLElement;
  /** Grips on the island's free edges and corners: dragging them resizes it. */
  private grips: { el: HTMLElement; grip: Grip }[] = [];
  private resizing = false;
  /**
   * While a grip is dragged, and until Rust says where the island is drawn in
   * the window it left bigger (onResizeEnd): it stays where it was on the
   * screen (layout.ts pinnedRect).
   */
  private resizePin: ResizePin | null = null;
  private resizePinTimer: number | null = null;
  /** Moving and resizing follow the global cursor, which the browser preview does not give. */
  private canResize = true;
  private lastShape = "";
  /** A press on the island's top that becomes a move once the mouse travels. */
  private pendingMove: { x: number; y: number; click: boolean } | null = null;
  /** Between picking the island up and it settling on an edge. */
  private moving = false;
  /** When the user last pressed on the island or used a shortcut: what lets the chat take the keyboard. */
  private lastGesture = 0;
  /** Lifted while carried: a little bigger, springing back when put down. */
  private lift = new Tracked(1);
  /** Between the island and its edge of the screen, eased when Settings changes it. */
  private gap = new Tracked(edgeGap(undefined));
  /** The gap Settings asked for last; null before the first settings arrived. */
  private gapTarget: number | null = null;
  /** The closed island width last applied (Settings → Island). */
  private lastCompactW = compactWidth(undefined);
  /** Puts a moved island down should Rust never say where it went. */
  private settleTimer: number | null = null;
  /** Opens the closed island once the mouse has rested on it (Settings → Island). */
  private hoverOpenTimer: number | null = null;
  /** The cursor is carrying a window moved or sized over the island (window-move.ts). */
  private windowMoveHold = false;
  /** The mouse is on the closed island's own buttons. */
  private onControls = false;
  /** Page pixels the island is drawn off its usual place (a floating island, island.rs shift). */
  private shift = { x: 0, y: 0 };
  /** Let go after a move: drawn where it was, then eased to its new place in the window (dock-ease.ts). */
  private dockEase = new DockEase();
  /** The page's size at the last frame, to notice the window resized under a settling island. */
  private viewport = { w: 0, h: 0 };
  /** The edge last drawn, to notice when Settings or the tray move it. */
  private lastDock: Dock | null = null;
  /** The edge of the screen nearest to the island, the one it hides into (island.rs hide_edge). */
  private hideEdge: Dock = "top";
  /** Going into that edge and coming back out of it (edge-close.ts). */
  private edgeClose = new EdgeClose();
  /** What the island was when it went: drawn as that while it closes. */
  private closedFrom: IslandMode = "compact";
  /** How long it took to go (s), and so to come back. */
  private closeS = CLOSE_MIN_S;
  /** How much of what the island holds shows while it closes (1: all of it). */
  private closingFade = 1;

  private header!: ViewHost;
  /** The colour last given to the new look's edge light. */
  private edgeLight = "";
  /** The new look's open size as last set (sync), and the look as last applied. */
  private newLookSize = "";
  /** The island was still moving at the last frame (frame: a permission card is measured again when it stops). */
  private wasSettling = false;
  private views!: Map<IslandViewName, ViewHost>;
  private uploadCanvas!: UploadCanvas;
  /** A picture of the chat's previews, opened big over the whole island (views/picture.ts). */
  private picture = buildPicture();

  private width = new Tracked(NOTCH_W);
  private height = new Tracked(0);
  private radius = new Tracked(ROUNDED_CORNER);
  /**
   * The new look: 1 when the island touches its edge of the screen (no gap,
   * not floating, not picked up), so the corners on that side are square, as
   * if it came out of the edge; 0 off it, rounded all round. Eases between.
   */
  private flat = new Tracked(0);
  private flatGoal: number | null = null;
  private botCx = new Spring(46);
  private botCy = new Spring(16);
  private botSize = new Spring(10);

  private engine = new BotEngine();
  private greeting = new Greeting();
  private greetingShown = false;
  /** The new look's opening has smiled (LIGHT_GREET_SMILE). */
  private greetSmiled = false;

  private running = false;
  private lastFrame = 0;
  private dirty = true;
  private canvasPx = 0;
  /** The display scale the bot canvases were sized for. */
  private canvasDpr = 0;

  // Rust starts the window at full size so the launch greeting has room.
  private collapsed = false;
  private collapseTimer: number | null = null;
  private wasInIsland = false;
  /**
   * The drop zone a file drag opened, and the view the island showed before
   * (null: it was closed). Cleared once the file is dropped on it.
   */
  private dragOpened: { view: IslandViewName | null } | null = null;
  private strayTimer: number | null = null;
  /** The button was let go: the drag is over, whatever the cursor does next. */
  private strayReleased = false;
  /** Last shape handed to Rust for the click-through test. */
  private pushedRect = { x: -1, y: -1, w: -1, h: -1 };

  // Bot hover → love (IslandWindowController.botHoverIn)
  private botHovering = false;
  private botHoverTimer: number | null = null;
  private lastLoveTime = 0;
  private botHoverStart = { x: 0, y: 0 };

  private lastSyncedView: IslandViewName | null = null;

  /** The closed island's line while an agent uses the computer with a plan (views/computer-plan.ts). */
  private computerPill = new ComputerPill();
  /** The plan opened a moment (computer use starting, a step done): when it closes again. */
  private computerTimer: number | null = null;

  /** The launch greeting ended, or the island came out of hidden — two of the
   *  moments the Monday recap may open (see src/recap/recap.ts). */
  onGreetingDone: (() => void) | null = null;
  onWake: (() => void) | null = null;

  /**
   * Drop bookkeeping: when the file was dropped (performance.now(), null once
   * it is in the chat), how far its copies are, the last step and the last
   * tick played, and when the bar filled (the ✓). The upload runs on its own
   * clock, so closing the island does not stop it: the closed island carries
   * the bar on.
   */
  private uploadAt: number | null = null;
  private uploadMeter: UploadMeter | null = null;
  private uploadStepAt: number | null = null;
  private uploadTens = 0;
  private uploadFullAt: number | null = null;
  /** The upload just handed over to the chat: Lumo is already in his place there, no slide. */
  private snapBot = false;

  constructor(root: HTMLElement) {
    this.root = root;
    this.build();
    this.wireFsm();
    this.wireInput();
    this.greeting.onComplete = () => {
      this.fsm.greetComplete();
      this.onGreetingDone?.();
    };
    // News for the closed island (a note, an email): out it comes.
    setCompactNewsHandler(() => {
      if (State.mode === "hidden" && !State.paused) this.reveal();
      State.notify();
    });
    State.subscribe(() => {
      // Redrawn first, whatever the countdown below does.
      this.dirty = true;
      this.ensureRunning();
      this.fsm.held = State.liveActive || State.computerActive;
      this.fsm.holdChanged();
    });
  }

  /**
   * The request has its answer: the card goes and the session carries on, or
   * the next request in line comes up.
   */
  private closeApproval() {
    const fromChat = State.pendingApproval?.fromChat ?? false;
    State.endApproval();
    this.fsm.pinned = State.isPinned;
    if (State.pendingApproval) {
      presentApproval(this);
      return;
    }
    // Computer use paused with Esc meanwhile: back to the plan, whoever asked.
    if (this.reopenPausedPlan()) return;
    // Claude is using the computer: back to Lumo's ring, out of its way.
    // The chat asked: back to the chat, where the answer is still coming.
    // Gemini's helper asked: back to the call.
    const next = afterCard(fromChat, State.computerActive, State.liveActive);
    if (next === "collapse") this.collapse();
    else this.setView(next === "agents" ? State.agentsView() : next);
  }

  /**
   * Folds a card that is waiting for an answer down to the compact island,
   * without answering it. Nothing is decided: the request keeps
   * waiting, the island stays on screen, and opening it shows the card again.
   */
  foldApproval() {
    if (!State.pendingApproval || State.mode !== "expanded") return;
    State.isPinned = true;
    this.fsm.pinned = true;
    this.fsm.forcePetit();
  }

  /**
   * A simple request (core/approvals.ts) is answered on the closed island: it
   * comes out of its edge and stays, with Deny and Allow next to Lumo. False
   * when the closed island cannot show it (open, greeting, upright on a side,
   * paused): the full card comes up instead.
   */
  quickApproval(): boolean {
    const state = this.fsm.state;
    if ((state !== "hidden" && state !== "petit") || isUpright(this.dock) || State.paused) return false;
    this.fsm.pinned = true;
    if (state === "hidden") this.fsm.reveal();
    State.notify();
    return true;
  }

  /** Deny or Allow clicked on the closed island: answered, and it stays closed. */
  private decideClosed(d: "allow" | "deny", requestId: string) {
    const req = State.pendingApproval;
    void Bridge.log(`decide ${d} req=${req?.requestId ?? "none"} (closed island)`);
    // A click meant for a request that is no longer the one waiting answers nothing.
    if (!req || req.requestId !== requestId) return;
    Sound.play(d === "deny" ? "blip" : "approve");
    void Bridge.approvalDecision(req.requestId, d);
    this.answered();
  }

  /** The request waiting has its answer, from the closed island or another device: open or closed, the island stays as it is. */
  answered() {
    if (State.mode === "expanded") {
      this.closeApproval();
      return;
    }
    State.endApproval();
    this.dropPin();
    // The next request in line, if any, comes up in its turn; none, and
    // computer use is paused: the plan, where Stop, Ask and Resume are.
    presentApproval(this);
    this.reopenPausedPlan();
    State.notify();
  }

  // ── DOM ─────────────────────────────────────────────────────────────────────

  private build() {
    const actions: ViewActions = {
      setView: (v) => this.setView(v),
      collapse: () => this.collapse(),
      closeSettings: () => {
        // As Escape in the island: a pinned island stays open (a waiting card is folded).
        if (State.isPinned && !State.pendingApproval) return;
        this.collapse();
        State.settingsLeftOpen = false;
      },
      moreMenu: (x, y) => this.openMoreMenu(x, y),
      activityData: () => this.activities.data(),
      activity: (a) => this.activities.act(a),
      foldApproval: () => this.foldApproval(),
      setFocus: (id) => {
        State.setFocus(id);
        Sound.play("blip");
        // A pill with a waiting request opens on its card: going back to it
        // after looking at another pill brings the card up again.
        const req = State.pendingApproval;
        if (req?.pillId === id) this.setView(State.requestView(req));
      },
      openTerminal: () => {
        const task = State.focusTask;
        // Sessions from the Claude desktop app live there, not in a terminal.
        if (task?.id === CLAUDE_DESKTOP_ID) void Bridge.openClaudeDesktop();
        else void Bridge.openSession(task?.sessionId ?? null, task?.sessionCwd ?? null);
      },
      // The ↗ button: the session's window, its folder or its app.
      openTarget: () => {
        const task = State.focusTask;
        if (!task) return;
        const urls: Record<string, string> = {
          integration_resend: "https://resend.com/emails",
          integration_vercel: "https://vercel.com/dashboard",
          integration_github: "https://github.com/pulls",
          integration_stripe: "https://dashboard.stripe.com/payments",
          integration_notion: "https://notion.so",
          integration_calcom: "https://app.cal.com/bookings",
        };
        if (task.id === CLAUDE_DESKTOP_ID) void Bridge.openClaudeDesktop();
        else if (task.id === "integration_claude" || task.sessionId) {
          void Bridge.openSession(task.sessionId ?? null, task.sessionCwd ?? null);
        } else if (task.id === "integration_n8n") void Bridge.openN8n();
        else if (urls[task.id]) void Bridge.openUrl(urls[task.id]);
      },
      openUrl: (url) => {
        if (url) void Bridge.openUrl(url);
      },
      decide: (d, requestId) => {
        const req = State.pendingApproval;
        void Bridge.log(`decide ${d} req=${req?.requestId ?? "none"}`);
        if (!req || req.requestId !== requestId) return;
        Sound.play(d === "deny" ? "blip" : "approve");
        void Bridge.approvalDecision(req.requestId, d);
        // A click or a key Claude is about to do on another window: the chat
        // must not take the keyboard back when the card goes (computer.rs).
        if (isComputerTool(req.tool)) this.lastGesture = 0;
        this.closeApproval();
      },
      sendMail: (revised, requestId) => {
        const req = State.pendingApproval;
        void Bridge.log(`decide send (changed) req=${req?.requestId ?? "none"}`);
        if (!req || req.requestId !== requestId || !req.email) return;
        Sound.play("approve");
        void Bridge.approvalMailSend(req.requestId, revised);
        this.closeApproval();
      },
      takeKeyboard: () => this.takeKeyboard(),
      answer: (answers, requestId) => {
        const req = State.pendingApproval;
        if (!req || req.requestId !== requestId) return;
        Sound.play("approve");
        void Bridge.approvalAnswer(req.requestId, answers);
        this.closeApproval();
      },
      answerInTerminal: () => {
        const req = State.pendingApproval;
        if (!req) return;
        Sound.play("blip");
        void Bridge.approvalDecline(req.requestId);
        this.closeApproval();
      },
      setVolume: (v) => {
        State.settings.soundVolume = v;
        Sound.setVolume(v);
        void Bridge.saveSettings(State.settings);
        State.notify();
      },
      openSettingsWindow: () => void Bridge.openSettingsWindow(),
      openSettingsAt: (page) => this.openSettingsAt(page),
      blip: () => Sound.play("blip"),
      chooseComputerCursor: (cursor) => {
        if (parseComputerCursor(State.settings.computerCursor) === cursor) return;
        State.settings.computerCursor = cursor;
        void Bridge.saveSettings(State.settings);
        Sound.play("pop");
        State.notify();
      },
      setComputerAim: (on) => {
        State.settings.computerAim = on;
        void Bridge.saveSettings(State.settings);
        Sound.play("pop");
        State.notify();
      },
      showPlan: () => this.plan.toggle(),
      forgetChatPlan: (chatId) => this.plan.forgetChat(chatId),
      restartChatPlan: (chatId) => this.plan.restartChat(chatId),
    };

    this.wakeStrip = h("div", { id: "wake-strip" });
    this.botGlow = h("div", { id: "bot-glow" });
    this.botCanvas = h("canvas", { id: "bot-canvas" });
    this.countdown = h("div", { id: "countdown" });
    this.compact = new CompactStrip({
      reveal: () => this.reveal(),
      openChat: () => {
        State.useSlot("chat");
        this.alert("prompt");
        this.takeKeyboard();
      },
      changed: () => State.notify(),
      decide: (d, requestId) => this.decideClosed(d, requestId),
    });

    this.header = buildHeader(actions);
    this.views = buildViews(actions, () => this.animateGeometry(false));
    this.viewsEl = h("div", { id: "views" });
    for (const v of this.views.values()) this.viewsEl.append(v.el);
    this.contentEl = h("div", { id: "content" }, this.header.el, this.viewsEl);

    // The drop sequence draws the card, the bar and its own Lumo. It sits under
    // the header, which stays visible on top of it.
    this.uploadCanvas = new UploadCanvas();

    this.clipEl = h(
      "div",
      { id: "island-clip" },
      this.uploadCanvas.el,
      this.contentEl,
      this.compact.el,
      this.computerPill.el,
      this.leafEl,
      this.picture.el,
    );
    // It never scrolls: a field focused out of sight would slide the closed
    // island's words out of it (clip-still.ts).
    keepUnscrolled(this.clipEl);
    this.grips = GRIPS.map((grip) => ({ el: h("div", { class: `edge edge-${grip}` }), grip }));
    this.islandEl = h(
      "div",
      { id: "island" },
      this.clipEl,
      this.botGlow,
      this.botCanvas,
      this.countdown,
      ...this.grips.map((g) => g.el),
    );

    this.activities = new IslandActivities({
      openSettings: () => this.openSettingsAt(null),
      changed: () => State.notify(),
      openMenu: (x, y, entries) => this.menu.open(x, y, entries),
    });
    this.plan = new IslandPlan({ changed: () => State.notify() });

    this.root.append(this.wakeStrip, this.islandEl);
    this.applyGeometry();
  }

  // ── FSM ─────────────────────────────────────────────────────────────────────

  private wireFsm() {
    this.applyBehaviour();
    this.fsm.lingerDelay = LINGER_CLOSE_DELAY;
    this.fsm.leaveHold = () => this.leaveHold();
    // Typing, the chat's field taking or losing the cursor, the island losing
    // the keyboard to another app: the countdown follows.
    const changed = () => this.fsm.holdChanged();
    onDialogsChanged(changed);
    onSettingsFieldChanged(changed);
    for (const type of ["input", "focusin", "focusout"]) document.addEventListener(type, changed, true);
    window.addEventListener("focus", changed);
    window.addEventListener("blur", changed);
    this.fsm.onTransition = (from, to) => {
      switch (to) {
        case "hidden":
          // A call goes on only where it can be seen: the compact island
          // stays up for it (fsm.held), so only a pause or the – hides it.
          // Hidden, the microphone would stay open with nothing on screen.
          if (Live.active) Live.end();
          this.setMode("hidden");
          break;
        case "petit":
          // Settings folded away come back on the next opening (closeSettings: not after Escape).
          if (from === "home") State.settingsLeftOpen = State.view === "settings";
          if (from === "greeting") this.greeting.interrupt();
          else if (from === "hidden") Sound.play("peek");
          this.setMode("compact");
          if (from === "greeting") State.view = State.defaultView();
          if (!this.wasInIsland) this.fsm.mouseLeft();
          break;
        case "home":
          this.expand(State.openingView());
          if (!this.wasInIsland) this.fsm.mouseLeft();
          // Hooks may have been installed in a terminal since: the idle cards
          // say so on the next open, without polling while the island is shut.
          void refreshHookPills();
          break;
        case "greeting":
          this.greetSmiled = false;
          this.expand("greeting");
          this.greeting.start();
          break;
      }
      State.notify();
      if (from === "hidden") this.onWake?.();
    };
  }

  launch() {
    this.fsm.launch();
  }

  // ── Mode / view ─────────────────────────────────────────────────────────────

  private setMode(mode: IslandMode) {
    const prev = State.mode;
    if (mode === prev) return;
    this.menu?.close();
    State.mode = mode;
    markHidden();
    if (mode === "expanded") Sound.play("open");
    if (prev === "expanded") {
      Sound.play("close");
      // A folded card is still waiting: it keeps the island pinned, and the
      // user's own pin goes once it is answered, as it would have gone now.
      if (!State.pendingApproval) State.isPinned = false;
      else State.pinnedBeforeApproval = false;
      void Bridge.focusWindow(false);
    }
    if (mode !== "expanded") {
      closePlanCard();
      this.engine.resetMorph();
      // Nothing can be seen of the sequence once the island is shut, and leaving
      // it running would keep the frame loop awake — the island must cost
      // nothing while hidden.
      UploadSeq.deactivate();
    }
    if (mode === "hidden") this.closeIntoEdge(prev);
    // (Not at launch: the greeting grows from nothing as it always has.)
    else if (prev === "hidden" && this.edgeClose.value > 0) this.openFromEdge();
    else this.animateGeometry(modeOrder(mode) < modeOrder(prev));
    this.updateWindowCollapsed();
    State.notify();
  }

  /**
   * Hidden: its two ends close toward each other and toward the edge of the
   * screen nearest to it, and meet there (edge-close.ts). It keeps the size
   * it had meanwhile.
   */
  private closeIntoEdge(from: IslandMode) {
    this.closedFrom = from;
    for (const t of [this.width, this.height, this.radius]) t.jump(t.value);
    this.closeS = closeDuration(this.islandRect(), this.hideEdge, window.innerWidth, window.innerHeight);
    this.edgeClose.close(performance.now(), this.closeS);
    this.ensureRunning();
  }

  /** Back: at its size at once, unseen past the edge, its ends open from there to its place. */
  private openFromEdge() {
    const { w, h, r } = this.targetSize();
    this.width.jump(w);
    this.height.jump(h);
    this.radius.jump(r);
    // The window is still the wake strip: it comes back as it went.
    this.edgeClose.open(performance.now(), this.closeS);
    this.ensureRunning();
  }

  /** True while the drop sequence owns the island body. */
  private get uploadActive(): boolean {
    return State.mode === "expanded" && UploadSeq.isActive && UPLOAD_VIEWS.has(State.view);
  }

  /** Navigating out of the drop flow ends the sequence. */
  private stopSequenceIfLeaving(view: IslandViewName) {
    if (UploadSeq.isActive && !UPLOAD_VIEWS.has(view)) UploadSeq.deactivate();
  }

  expand(view: IslandViewName) {
    this.noteComputerShowing(view);
    this.stopSequenceIfLeaving(view);
    if (view !== "overview") closePlanCard();
    State.view = view;
    if (State.mode !== "expanded") this.setMode("expanded");
    else this.animateGeometry(false);
    State.notify();
  }

  setView(view: IslandViewName) {
    this.noteComputerShowing(view);
    this.stopSequenceIfLeaving(view);
    if (view !== "overview") closePlanCard();
    if (State.mode !== "expanded") {
      this.fsm.forceHome();
      State.view = view;
      this.animateGeometry(false);
      State.notify();
      return;
    }
    const grew = VIEW_LAYOUTS[view].height >= VIEW_LAYOUTS[State.view].height;
    State.view = view;
    this.animateGeometry(!grew);
    State.notify();
  }

  /** The computer use plan comes on screen afresh (any way it opens): what changed is counted from its last showing. */
  private noteComputerShowing(view: IslandViewName) {
    if (view === "computer" && !(State.mode === "expanded" && State.view === "computer")) computerShowing();
  }

  collapse() {
    // A waiting card is only ever folded, never dropped by a close.
    if (State.pendingApproval) {
      this.foldApproval();
      return;
    }
    State.isPinned = false;
    this.fsm.pinned = false;
    // Drive the state machine rather than the mode: setting the mode behind its
    // back left it thinking the island was still open, and a click on the compact
    // island then did nothing — the island could never be reopened.
    this.fsm.forcePetit();
  }

  /**
   * The header's –: the island slips into the edge of the screen it hangs
   * from, as Hide when unused does, and the mouse on that piece of the edge
   * brings it back (the wake strip, island.rs). A request waiting for an
   * answer is folded instead, so it is never out of sight.
   */
  hideInEdge() {
    if (State.pendingApproval) {
      this.foldApproval();
      return;
    }
    State.isPinned = false;
    this.fsm.pinned = false;
    Sound.play("pop");
    this.fsm.forceHidden();
  }

  /** Alert from the hook server: open on this view. Pinned alerts never auto-close. */
  alert(view: IslandViewName) {
    this.fsm.pinned = State.isPinned;
    this.giveReadingTime();
    this.fsm.forceHome();
    this.expand(view);
  }

  /**
   * Something came up on the island while the mouse is elsewhere: it stays
   * open NOTICE_GRACE, so the countdown of an island set to close as the
   * mouse leaves does not fold it before it is read. A shortcut gives its own
   * grace on top (holdOpen).
   */
  giveReadingTime() {
    if (this.wasInIsland || this.fsm.pinned) return;
    this.fsm.holdOpen(NOTICE_GRACE, false);
  }

  reveal() {
    this.fsm.reveal();
  }

  /** The chat closed the island for computer use: it reopens on the chat afterwards. */
  private foldedForComputer = false;

  /**
   * Claude starts using the computer (computer.rs): the island closes to its
   * compact form, Lumo's ring, and stays on screen until Claude is done; a card
   * waiting for an answer is left as it is. Afterwards the chat it closed
   * comes back, with Claude's answer.
   */
  onComputer(on: boolean) {
    if (State.computerActive === on) return;
    State.computerActive = on;
    if (!on) {
      // The plan goes with it (computer-state may come after this).
      State.computer = null;
      this.leaveComputerPlan(false);
    }
    if (on) {
      // The plan already opened for it (computer-state came first, over the
      // chat it noted as folded): it stays, and closes by itself.
      if (!(State.mode === "expanded" && State.view === "computer")) {
        this.foldedForComputer = false;
        if (!State.pendingApproval && State.mode === "expanded") {
          this.foldedForComputer = State.view === "prompt";
          this.collapse();
        } else if (State.mode === "hidden" && !State.paused) {
          this.reveal();
        }
      }
    } else if (this.foldedForComputer) {
      this.foldedForComputer = false;
      if (this.fsm.state === "petit" && !State.pendingApproval) this.setView("prompt");
    }
    // Closed already: to the short pill with Lumo in its middle, or back.
    if (State.mode === "compact") this.animateGeometry(on);
    State.notify();
  }

  /**
   * Rust says how computer use goes (computer.rs `computer-state`): the plan
   * opens a moment as it starts and each time a step is done, then the
   * island closes again by itself (the agent goes on meanwhile); paused with
   * Esc it stays open on the plan until it is resumed or stopped. A
   * permission card waiting wins: the plan does not cover it; nor does a
   * step done take over a view the user opened meanwhile (planMove).
   */
  onComputerState(s: ComputerState) {
    const was = State.computer;
    const move = planMove(was, s, this.planSpot());
    State.computer = s.engaged ? s : null;
    if (move === "leave") {
      this.leaveComputerPlan(false);
    } else if (move === "pause") {
      this.endComputerReveal();
      if (!State.pendingApproval) this.openComputerPlan();
    } else if (move === "resume") {
      // Resumed: back to the closed island, out of the agent's way, whatever was open.
      this.leaveComputerPlan(true);
    } else if (move === "reveal" && s.reveal) {
      const ms = Number.isFinite(s.revealMs) && (s.revealMs ?? 0) > 0 ? s.revealMs! : 2000;
      setComputerReveal(s.reveal, ms);
      this.openComputerPlan();
      if (this.computerTimer != null) window.clearTimeout(this.computerTimer);
      this.computerTimer = window.setTimeout(() => {
        this.computerTimer = null;
        clearComputerReveal();
        if (State.computer?.paused || State.pendingApproval) return;
        if (State.mode === "expanded" && State.view === "computer") this.collapse();
        else this.releasePlanHold();
        State.notify();
      }, ms);
    }
    // The closed island's line follows the plan (and its width with it).
    State.notify();
  }

  /**
   * Opens the island on the plan, held open (the mouse is the agent's, so
   * leaving it means nothing): its own timer, or Resume and Stop, close it.
   * Never takes the keyboard: only a click in it does (views/computer-plan.ts).
   */
  private openComputerPlan() {
    if (State.paused || !State.computer) return;
    this.fsm.pinned = true;
    if (State.mode === "expanded" && State.view === "computer") {
      this.fsm.cancelTimers();
      return;
    }
    // Over the chat: the chat comes back when computer use is over.
    if (State.mode === "expanded" && State.view === "prompt") this.foldedForComputer = true;
    this.fsm.forceHome();
    this.expand("computer");
  }

  private endComputerReveal() {
    if (this.computerTimer != null) window.clearTimeout(this.computerTimer);
    this.computerTimer = null;
    clearComputerReveal();
  }

  /**
   * The plan has nothing more to show (resumed, stopped, over): the island
   * closes again if it is on it. Resumed, it closes on any view the user
   * moved to meanwhile: the mouse is the agent's again, so nothing could
   * reach it (a chat closed so comes back when computer use is over).
   */
  private leaveComputerPlan(resumed: boolean) {
    this.endComputerReveal();
    switch (planLeave(resumed, this.planSpot())) {
      case "fold-chat":
        this.foldedForComputer = true;
        this.collapse();
        break;
      case "collapse":
        this.collapse();
        break;
      case "release":
        this.releasePlanHold();
        break;
      case "keep":
        break;
    }
  }

  /** The plan's hold goes: the island closes as it would have, the countdown the pin held back starting now (dropPin). */
  private releasePlanHold() {
    this.fsm.pinned = State.isPinned;
    if (!State.isPinned && !this.wasInIsland && this.fsm.state === "home") this.fsm.mouseLeft();
  }

  /** Where the island is, for what computer use does to it (core/computer-plan.ts). */
  private planSpot(): PlanSpot {
    return { mode: State.mode, view: State.view, card: !!State.pendingApproval, appPaused: State.paused };
  }

  /**
   * A card left (answered, withdrawn, expired) while computer use is paused
   * with Esc: back to the plan, where Stop, Ask and Resume are. False when it
   * is not paused or another card came up.
   */
  reopenPausedPlan(): boolean {
    if (State.pendingApproval || !pausedPlanWaits(State.computerActive, State.computer)) return false;
    this.openComputerPlan();
    return true;
  }

  // ── The right-click menu ────────────────────────────────────────────────────

  /** Opens Lumo's menu at (x, y): the text actions, Refresh, the items picked in Settings. */
  openMenu(x: number, y: number, target: EventTarget | null) {
    // A chat's file: what can be done with it, alone (views/chat.ts).
    const own = ownEntries(target);
    if (own) return this.menu.open(x, y, own);
    const entries: MenuEntry[] = [...textEntries(target), { kind: "sep" }];
    entries.push({ kind: "item", label: t(MENU_TEXT.refresh), title: t(MENU_TEXT.refreshHint), shortcut: "Ctrl+R", run: () => void this.refreshAll() });
    entries.push({ kind: "sep" });
    for (const item of pickedItems(State.settings.contextMenu)) {
      entries.push({ kind: "item", label: t(item.label), checked: item.toggle ? this.menuChecked(item.id) : undefined, run: () => this.menuAction(item.id) });
    }
    entries.push({ kind: "sep" }, { kind: "item", label: t(MENU_TEXT.customize), run: () => this.openSettingsAt("general") });
    this.menu.open(x, y, entries);
  }

  /** The new look's "⋯": what the top bar's right end used to hold, and a few of the right-click menu's items. */
  openMoreMenu(x: number, y: number) {
    const item = (id: string): MenuEntry => {
      const def = MENU_ITEMS.find((i) => i.id === id)!;
      return { kind: "item", label: t(def.label), checked: def.toggle ? this.menuChecked(id) : undefined, run: () => this.menuAction(id) };
    };
    // Its right edge under the button's.
    this.menu.open(x - 220, y, [
      { kind: "item", label: t(N_("Tools")), run: () => this.setView("tools") },
      item("activities"),
      { kind: "sep" },
      item("settings"),
      item("sound"),
      item("pin"),
      item("wardrobe"),
      { kind: "sep" },
      { kind: "item", label: t(N_("Hide in the edge of the screen")), run: () => this.hideInEdge() },
      item("quit"),
    ]);
  }

  private menuChecked(id: string): boolean {
    switch (id) {
      case "pin": return State.isPinned;
      case "sound": return State.settings.soundEnabled !== false;
      case "activities":
        return State.settings.homeActivities !== false;
      default: return false;
    }
  }

  private menuAction(id: string) {
    switch (id) {
      case "newChat":
        // An answer still being written goes on in its own chat.
        State.useSlot("chat");
        State.startChat();
        State.droppedFile = null;
        State.promptContext = null;
        void Bridge.chatReset(State.chatId);
        this.setView("prompt");
        this.takeKeyboard();
        break;
      case "timer":
        compactTimer(5 * 60_000, "");
        Sound.play("blip");
        break;
      case "pin":
        this.setPinned(!State.isPinned);
        break;
      case "sound":
        State.settings = { ...State.settings, soundEnabled: State.settings.soundEnabled === false };
        Sound.setEnabled(State.settings.soundEnabled);
        void Bridge.saveSettings(State.settings);
        break;
      case "activities":
        // The home's tiles, on their own.
        State.settings = { ...State.settings, homeActivities: State.settings.homeActivities === false };
        void Bridge.saveSettings(State.settings);
        break;
      case "center":
        void Bridge.islandRecenter();
        break;
      case "wardrobe":
        this.toggleWardrobe();
        break;
      case "settings":
        this.openSettingsAt(null);
        break;
      case "quit":
        void Bridge.quit();
        break;
    }
    State.notify();
  }

  /**
   * Settings inside the island, as the gear in its top right opens them, on
   * one of its pages (null: the one it was left on). The page in the frame
   * hears the change of page (a storage event, settings/main.ts).
   */
  private openSettingsAt(page: string | null) {
    if (page) {
      try {
        window.localStorage.setItem("lumo.settings.page", page);
      } catch {
        // No storage: it opens on the page it was on.
      }
    }
    Sound.play("blip");
    this.setView("settings");
  }

  private refreshing = false;

  /**
   * Refresh: everything that can be shown asked again at once — the agents'
   * hooks and sessions, each service's server (email included), the
   * calendar, the plan usage (when Lumo asks Anthropic, and Codex's when its
   * pill shows) and the weekly recap. Never while paused.
   */
  async refreshAll() {
    if (this.refreshing || State.paused) return;
    this.refreshing = true;
    Sound.play("blip");
    const services = State.settings.activeIntegrations.filter((id) => {
      const def = pillDefinition(id);
      return def && !isHookPill(id) && def.category !== "ai" && (State.integrations[id]?.configured ?? false);
    });
    refreshClaudePlanOnline(true);
    if (agentPlanWanted("codex")) refreshCodexPlanUsage(true);
    if (agentPlanWanted("antigravity")) refreshAntigravityPlanUsage(true);
    await Promise.allSettled([
      refreshConfigured(),
      refreshHookPills(),
      reloadRecap(),
      Calendar.refresh(),
      ...services.map((id) => Bridge.refreshIntegration(id)),
    ]);
    this.refreshing = false;
    compactNotice(t(MENU_TEXT.refreshed), "#22c55e");
    State.notify();
  }

  /** Right-click on Lumo: wardrobe open ↔ back to the usual view. */
  toggleWardrobe() {
    if (State.paused || State.mode === "hidden") return;
    // The greeting and the drop sequence draw a Lumo of their own.
    if (State.mode === "expanded" && (State.view === "greeting" || this.uploadActive)) return;
    if (State.mode === "expanded" && State.view === "wardrobe") this.setView(State.defaultView());
    else this.setView("wardrobe");
  }

  /**
   * The wardrobe from any state — compact or hidden island included — or back
   * to the usual view if it is already open. The wardrobe shortcut
   * (`open-wardrobe`) lands here.
   */
  wardrobeAnywhere() {
    if (State.mode === "expanded" && State.view === "wardrobe") {
      this.setView(State.defaultView());
      return;
    }
    if (State.paused) return;
    this.alert("wardrobe");
  }

  // ── How the island opens and closes on its own (Settings → Island) ─────────

  /** The close mode, the auto-close delay and auto-hide, into the state machine. */
  private applyBehaviour() {
    const s = State.settings;
    const mode = parseCloseMode(s.islandClose);
    // Every view follows the close mode, Settings included.
    this.fsm.closeOnLeave = mode === "timer" || mode === "leave";
    this.fsm.homeToPetitDelay = mode === "leave" ? LEAVE_CLOSE_DELAY : s.autoCloseInterval;
    this.fsm.autoHide = s.islandAutoHide === true;
  }

  /**
   * What a mouse leave must wait for (fsm.ts LeaveHold): a message being
   * written in the chat or in a field of Settings, or a Windows box asked from
   * Settings, keeps the island open; the cursor in an empty field, a list of
   * Settings opened, or the drop menu opened from its tab, give it
   * LINGER_CLOSE_DELAY.
   */
  private leaveHold(): LeaveHold {
    if (State.mode !== "expanded") return "none";
    // Windows' own box confirming a write asked from Settings (hooks, status
    // line): the cursor is on it, and the island waits for the answer.
    if (isDialogOpen()) return "keep";
    // Opened by a drag passing by: that one closes as the drag goes (followDrag).
    if (State.view === "upload" && !this.dragOpened) return "linger";
    // Something being written in Settings (a key pasted, a name typed),
    // with the mouse slipping off: as for the chat's field.
    if (State.view === "settings") return settingsHold();
    const field = document.activeElement;
    if (State.view === "prompt" && document.hasFocus() &&
        field instanceof HTMLTextAreaElement && field.classList.contains("chat-input")) {
      return field.value.trim() !== "" ? "keep" : "linger";
    }
    return "none";
  }

  /** The mouse came to rest on the closed island: open it, when that is asked for. */
  private scheduleHoverOpen() {
    this.cancelHoverOpen();
    if (!State.settings.islandHoverOpen || this.fsm.state !== "petit" || State.paused) return;
    // An email or a request is showing: the mouse goes to its buttons, not to open the island.
    if (this.compact.mail || this.compact.approval) return;
    this.hoverOpenTimer = window.setTimeout(() => {
      this.hoverOpenTimer = null;
      // Still there, not on one of its own buttons, and not picking the island up to move it.
      if (this.compact.overControls(State.mouse.x, State.mouse.y)) return;
      if (this.wasInIsland && this.fsm.state === "petit" && !this.moving && !this.pendingMove) this.fsm.click();
    }, HOVER_OPEN_DELAY);
  }

  private cancelHoverOpen() {
    if (this.hoverOpenTimer != null) window.clearTimeout(this.hoverOpenTimer);
    this.hoverOpenTimer = null;
  }

  /**
   * A press somewhere else on the screen (island.rs), or the island losing the
   * keyboard where there is no cursor poll: closes the open island when it is
   * set to close on a click elsewhere. Never while a card waits for an answer,
   * the island is pinned, a file picker of ours is open, or it is being moved.
   */
  onOutsidePress() {
    // While a sharing shortcut holds it open, a click elsewhere closes it in
    // any mode: that is how the user says they are done.
    if (parseCloseMode(State.settings.islandClose) !== "click" && !this.fsm.clickEndsGrace) return;
    if (State.mode !== "expanded" || this.fsm.state !== "home") return;
    if (this.fsm.pinned || State.isPinned || State.pendingApproval || isDialogOpen()) return;
    if (this.moving || this.resizing || this.uploadActive) return;
    this.collapse();
  }

  /** An alert stopped waiting for an answer: let the island auto-close again, unless the user pinned it. */
  dropPin() {
    this.fsm.pinned = State.isPinned;
    // The countdown the pin held back starts now, if the mouse is elsewhere.
    if (!State.isPinned && !this.wasInIsland) this.fsm.mouseLeft();
  }

  /** New emails from the Email pill (mail.rs): the closed island shows the newest. */
  newMail(messages: MailMessage[]) {
    this.compact.newMail(messages);
  }

  // ── Keyboard shortcuts (island/shortcuts.ts) ────────────────────────────────

  emote(name: BotEmoteName) {
    this.engine.triggerEmote(name);
    this.ensureRunning();
  }

  /** Ctrl+P: keep the open island from folding away, or let it fold again. */
  setPinned(on: boolean) {
    State.isPinned = on;
    this.fsm.pinned = on;
    if (on) {
      // The countdown bar reads the state machine's deadline, cleared with it.
      this.fsm.cancelTimers();
    } else if (!this.wasInIsland && this.fsm.state === "home") {
      this.fsm.mouseLeft();
    }
    State.notify();
  }

  /** The island takes the keyboard, so its own shortcuts work.
   *  It gives it back when it closes, or when the chat is left. */
  /** A shortcut opened the island: it waits for the user, the mouse being elsewhere (SHARE_GRACE). */
  holdOpen() {
    this.fsm.holdOpen(SHARE_GRACE);
  }

  /**
   * While the computer is in use, a click on the island must not bring it to
   * the front: what the agent opened would close (core/computer.ts,
   * click_hold.rs). Not while the island has the keyboard anyway (its Ask
   * field, given on purpose).
   */
  private syncHeldClicks() {
    const card = State.pendingApproval;
    const hold = islandHoldsClicks(card?.tool ?? null, State.computer, State.computerActive) && !document.hasFocus();
    void Bridge.holdClicks(hold);
  }

  takeKeyboard() {
    this.lastGesture = performance.now();
    void Bridge.focusWindow(true);
  }

  /** The keyboard to the island and the cursor in the chat's field. */
  private focusChat() {
    void Bridge.focusWindow(true);
    window.setTimeout(() => this.views.get("prompt")?.focus?.(), 120);
  }

  // ── File drop ───────────────────────────────────────────────────────────────

  private onDragDrop(e: { type: string; paths?: string[]; client?: { x: number; y: number } }) {
    if (e.type !== "over") void Bridge.log(`drag ${e.type} ${e.paths?.length ?? 0} file(s)`);
    if (State.paused) return;
    switch (e.type) {
      case "enter":
      case "over": {
        // WebView2's drag events say where the cursor is; the cursor poll
        // feeds the sequence too, but a drag's own position never lags.
        if (e.client) {
          const rect = this.islandRect();
          State.mouseInIsland = { x: e.client.x - rect.x, y: e.client.y - rect.y };
        }
        const at = this.uploadCanvas.toScene(State.mouseInIsland.x, State.mouseInIsland.y);
        // Already following this drag: Lumo just watches the file.
        if (State.fileDragOver && UploadSeq.isActive && !UploadSeq.dropped) {
          UploadSeq.updateCursor(at.x, at.y);
          return;
        }
        // Back on the island after going off it: the same scene carries on,
        // Lumo opens up again where he is instead of starting over.
        if (UploadSeq.isActive && !UploadSeq.dropped && this.uploadActive) {
          State.fileDragOver = true;
          this.engine.animateMorph(1);
          UploadSeq.updateCursor(at.x, at.y);
          UploadSeq.setOver(true);
          State.notify();
          return;
        }
        // A drag left half-way (the sequence ended under it) starts again.
        if (!this.dragOpened && !(State.mode === "expanded" && UPLOAD_VIEWS.has(State.view))) {
          this.dragOpened = { view: State.mode === "expanded" ? State.view : null };
        }
        State.fileDragOver = true;
        this.engine.animateMorph(1);
        // enterZone must run before the island expands, so the sequence is
        // already active by the time the view becomes `upload`.
        UploadSeq.enterZone(at.x, at.y);
        this.alert("upload");
        break;
      }
      case "leave": {
        if (!State.fileDragOver) return;
        State.fileDragOver = false;
        this.engine.animateMorph(0);
        UploadSeq.setOver(false);
        // The island deliberately stays open: the drag session is still alive.
        State.notify();
        break;
      }
      case "dropping":
        // The file is ours: the drag ends with the drop, not as a stray.
        this.forgetDrag();
        break;
      case "drop": {
        this.forgetDrag();
        State.fileDragOver = false;
        // Every file let go together, once each: dropping several at once used to keep the first only.
        const paths = [...new Set((e.paths ?? []).filter(Boolean))];
        if (paths.length === 0) {
          this.engine.animateMorph(0);
          this.setView(State.defaultView());
          return;
        }
        this.swallow(paths);
        break;
      }
    }
  }

  /**
   * The left button was let go somewhere on the screen (island.rs). A drag
   * that opened the drop zone and was cancelled, or dropped somewhere else,
   * never tells the page it ended when it did not end over the window: the
   * drop zone closes here, unless the drop itself shows up meanwhile.
   */
  onLeftUp() {
    if (!this.dragOpened) return;
    this.strayReleased = true;
    this.scheduleStrayClose(STRAY_DRAG_MS);
  }

  /** The cursor, mid-drag: carried away from the window, the drop zone it opened closes, as on a mouse leave. */
  private followDrag(x: number, y: number) {
    if (!this.dragOpened || this.strayReleased) return;
    const away = x < 0 || y < 0 || x > window.innerWidth || y > window.innerHeight;
    if (away && this.strayTimer == null) this.scheduleStrayClose(LEAVE_CLOSE_DELAY * 1000);
    else if (!away && this.strayTimer != null) {
      window.clearTimeout(this.strayTimer);
      this.strayTimer = null;
    }
  }

  private scheduleStrayClose(ms: number) {
    if (this.strayTimer != null) window.clearTimeout(this.strayTimer);
    this.strayTimer = window.setTimeout(() => {
      this.strayTimer = null;
      this.closeStrayDrag();
    }, ms);
  }

  private forgetDrag() {
    if (this.strayTimer != null) window.clearTimeout(this.strayTimer);
    this.strayTimer = null;
    this.strayReleased = false;
    this.dragOpened = null;
  }

  /** The drag that opened the drop zone went elsewhere: the island goes back to what it was. */
  private closeStrayDrag() {
    const opened = this.dragOpened;
    this.forgetDrag();
    // A file being eaten, or one already eaten, is not a stray drag.
    if (!opened || UploadSeq.dropped || this.uploadAt != null) return;
    State.fileDragOver = false;
    this.engine.animateMorph(0);
    if (State.mode !== "expanded" || !UPLOAD_VIEWS.has(State.view)) {
      State.notify();
      return;
    }
    if (opened.view == null) this.collapse();
    else this.setView(opened.view);
  }

  /**
   * Lumo eats the files, all of them in one gulp. Nothing here waits on the
   * file system: each copy into the inbox runs in the background and swaps its
   * path in when it lands, so a slow disk can never stall the animation.
   */
  private swallow(paths: string[]) {
    const nameOf = (p: string) => p.split(/[\\/]/).pop() || "file";
    const dropped = paths.map((path) => ({ name: nameOf(path), path }));
    const [first, ...rest] = dropped;
    // Files still waiting to be asked about: these join them. Either way they
    // go into the chat open now, with the next question asked there.
    const waiting = State.droppedFile && !State.droppedFile.sent ? [State.droppedFile, ...State.moreFiles] : [];
    // Put back if every copy fails: the next question goes with what was there.
    const before = { file: State.droppedFile, more: State.moreFiles, context: State.promptContext };
    State.droppedFile = { ...first };
    State.promptContext = { kind: "file", name: first.name, path: first.path };
    State.moreFiles = [
      ...rest,
      ...waiting.filter((f) => !paths.includes(f.path)).map((f) => ({ name: f.name, path: f.path })),
    ];

    UploadSeq.performDrop(dropped.length > 1 ? USC.BAR_Y_MANY : USC.BAR_Y);
    // The new look: the file flies up to his eyes, which are glad of it.
    if (this.engine.eyesOnly) window.setTimeout(() => this.engine.triggerEmote("happy"), 380);
    // The bar follows these copies (their `ingest-progress`), and fills when they land.
    const meter = new UploadMeter(dropped.map((f) => ({ name: f.name, source: f.path })));
    this.uploadMeter = meter;
    this.uploadAt = performance.now();
    this.uploadStepAt = null;
    this.uploadTens = 0;
    this.uploadFullAt = null;
    State.uploadNames = meter.names;
    State.uploadParts = dropped.map(() => 0);
    Feed.upload = { name: dropName(State.uploadNames) };

    this.engine.gulp();
    Sound.play("approve");
    this.engine.triggerEmote("happy");
    this.engine.animateMorph(0);

    State.uploadProgress = 0;
    this.setView("uploading");
    this.ensureRunning();

    /** Still waiting in the chat under the path it was dropped with (not cancelled or replaced). */
    const holds = (path: string) => State.droppedFile?.path === path || State.moreFiles.some((f) => f.path === path);
    let failed = 0;
    let lastError = "";
    for (const { path } of dropped) {
      void Bridge.ingestFile(path)
        .then((file) => {
          meter.land(path);
          // Taken out (its ×, another drop) before its copy landed: the copy
          // waits for nobody, and leaves the inbox at once.
          if (!holds(path)) {
            void Bridge.inboxRelease([file.path], []);
            return;
          }
          const landed = { name: file.name, path: file.path };
          if (State.droppedFile?.path === path) {
            State.droppedFile = landed;
            State.promptContext = { kind: "file", ...landed };
          } else {
            State.moreFiles = State.moreFiles.map((f) => (f.path === path ? landed : f));
          }
          State.notify();
        })
        .catch((err) => {
          failed++;
          lastError = String(err).replace(/^Error:\s*/, "");
          // Some of the drop may still land: the bar no longer waits for this one.
          const others = failed < dropped.length;
          if (others) meter.remove(path);
          const current = this.uploadMeter === meter;
          if (current) {
            State.uploadNames = meter.names;
            if (Feed.upload) Feed.upload = { name: dropName(State.uploadNames) };
          }
          if (!holds(path)) return;
          if (others || !current) {
            // Only this one could not be copied (or a later drop has the bar): the others still go.
            if (State.droppedFile?.path === path) {
              const [next, ...following] = State.moreFiles;
              State.droppedFile = next ? { ...next } : null;
              State.moreFiles = following;
              State.promptContext = next ? { kind: "file", name: next.name, path: next.path } : null;
            } else {
              State.moreFiles = State.moreFiles.filter((f) => f.path !== path);
            }
            State.notify();
            return;
          }
          State.droppedFile = before.file;
          State.moreFiles = before.more;
          State.promptContext = before.context;
          UploadSeq.deactivate();
          this.uploadAt = null;
          this.uploadMeter = null;
          Feed.upload = null;
          State.noteMessage = lastError;
          this.engine.animateMorph(0);
          this.setView("note");
          Sound.play("error");
          window.setTimeout(() => {
            if (State.view === "note") this.setView(State.defaultView());
          }, 2400);
        });
    }
  }

  /**
   * The bar follows the copies into the inbox (upload/meter.ts): a `tick`
   * every 10 %, the ✓ chime once every copy has landed, then the file goes
   * into the chat once the ✓ has popped. Runs open or closed: the closed
   * island shows the bar.
   */
  private stepUpload(nowMs: number) {
    if (this.uploadAt == null || !this.uploadMeter) return;
    const since = (nowMs - this.uploadAt) / 1000;
    const dt = this.uploadStepAt == null ? 0 : (nowMs - this.uploadStepAt) / 1000;
    this.uploadStepAt = nowMs;
    const { total: p, each } = this.uploadMeter.step(since - PRE_PROGRESS, dt);
    State.uploadProgress = p;
    State.uploadParts = each;
    UploadSeq.setProgress(p);

    const tens = Math.floor(p * 10);
    if (tens > this.uploadTens && tens < 10) {
      this.uploadTens = tens;
      Sound.play("tick");
    }

    if (this.uploadFullAt == null && p >= 1) {
      this.uploadFullAt = nowMs;
      Sound.play("approve");
      this.engine.triggerEmote("happy");
    }

    // Open on the bar without the canvas (opened again half-way): the plain view follows.
    if (State.mode === "expanded" && State.view === "uploading" && !this.uploadActive) {
      this.views.get("uploading")?.sync();
    }
    this.compact.progress(p);

    if (this.uploadFullAt != null && nowMs - this.uploadFullAt >= UPLOAD_SETTLE * 1000) this.uploadFinished();
  }

  /** The bar is full: the file waits in the chat, which says so for a moment. */
  private uploadFinished() {
    this.uploadAt = null;
    this.uploadMeter = null;
    Feed.upload = null;
    State.uploadProgress = 1;
    const name = State.uploadNames.length > 1 ? dropName(State.uploadNames) : State.droppedFile?.name ?? t("file");
    if (State.mode === "expanded") {
      State.uploadedNote = { name, until: Date.now() + UPLOADED_NOTE_MS };
      window.setTimeout(() => State.notify(), UPLOADED_NOTE_MS + 20);
      if (UPLOAD_VIEWS.has(State.view)) {
        // The drop canvas fades out over the chat: Lumo appears in his place
        // there rather than sliding in from the end of the bar.
        this.snapBot = true;
        this.setView("prompt");
        this.focusChat();
      }
    } else {
      // Closed meanwhile: the closed island says it, and the chat has the file when opened.
      if (UPLOAD_VIEWS.has(State.view)) State.view = "prompt";
      // The chat holds the file now: that is where the island reopens.
      State.noteTab("prompt");
      compactNotice(t(UPLOADED_TEXT), UPLOAD_COLOR);
    }
    State.notify();
  }

  // ── Geometry ────────────────────────────────────────────────────────────────

  /** The mode the island is drawn in: going into its edge, still the one it went from. */
  private get drawnMode(): IslandMode {
    return State.mode === "hidden" && this.edgeClose.value < 1 ? this.closedFrom : State.mode;
  }

  /**
   * An agent is using the computer and the island is closed: it is Lumo
   * alone in a short pill, or, with a plan, Lumo and the step under way
   * (computerCompact, ComputerPill). A request answered on the closed island
   * still gets the room it needs.
   */
  private get onlyLumo(): boolean {
    return State.computerActive && State.mode === "compact" && !State.pendingApproval;
  }

  /**
   * The closed island says what is going on next to Lumo. Standing upright on
   * a side there is no room for it, nor in the short pill of computer use.
   */
  private get compactOn(): boolean {
    return State.mode === "compact" && !isUpright(this.dock) && !this.onlyLumo;
  }

  private targetSize(): { w: number; h: number; r: number } {
    if (this.onlyLumo) {
      const { w, h } = computerCompact(this.dock, this.computerPill.width);
      return { w, h, r: ROUNDED_CORNER };
    }
    let { w, h } = islandSize(State.mode, State.view, this.chatCount, this.shape, this.dock, this.compact.size,
      compactWidth(State.settings.islandCompactWidth));
    // A long answer: the chat grows for it (up to CHAT_AUTO_MAX_H), unless a height was picked or a list fills it.
    if (State.mode === "expanded" && State.view === "prompt" && this.chatCount === State.chatHistory.length && !pickedHeight(this.shape)) {
      h = Math.max(h, chatAutoHeight(State.chatHistory, w));
    }
    if (State.mode === "expanded" && State.view === "question" && State.pendingApproval?.questions) {
      h = QUESTION_PICKER_H;
    }
    if (State.mode === "expanded" && State.view === "approval" && State.pendingApproval?.email) {
      h = Math.max(h, EMAIL_CARD_H);
    }
    // The agents' browser: as wide as it asks, within the island's window, as the home.
    if (State.mode === "expanded" && State.view === "browser") {
      w = Math.min(w, window.innerWidth - 40);
      // As tall as its whole page needs at that width, within the window (on a small screen, the page smaller).
      h = Math.max(h, Math.min(browserViewHeight(w), window.innerHeight - 40));
    }
    // The home: wider than the other views by as much as it needs
    // to stay low, so its grips move it as theirs do (Rust grows the shared
    // width, islandWidth); as tall as what it lists, or as the height picked.
    if (State.mode === "expanded" && State.view === "home") {
      const data = this.activities.data();
      const { sessions, others } = homeLists(hasSessionTicker, data);
      w = Math.min(homeWidth(this.shape, homeTilesInARow(data)), window.innerWidth - 40);
      h = Math.max(homeHeight(homeInProgressCount(sessions.length), State.pendingApproval != null, data, others.length + visiblePlanKinds().length),
        pickedHeight(this.shape));
    }
    const asked = State.pendingApproval?.questions?.[0];
    if (State.mode === "expanded" && State.view === "question" && asked) {
      h = questionsHeight(State.pendingApproval?.questions ?? [asked]);
    } else if (State.mode === "expanded" && !(State.view === "approval" && State.pendingApproval?.email)) {
      // Only the email card itself is sized above: with one waiting, the other views keep theirs.
      const planSteps = State.view === "approval" ? State.pendingApproval?.plan?.length ?? 0 : 0;
      // A plan asking to start: its steps take the place of the command and of what it is for.
      const extra = planSteps ? planAskExtra(planSteps) + (State.pendingApproval?.fromChat ? 0 : NEW_LOOK_SESSION_ALLOW_H)
        : State.view === "approval" && (State.pendingApproval?.sessionAllow === true || !!State.pendingApproval?.answerIn || State.pendingApproval?.remembered === true) ? NEW_LOOK_SESSION_ALLOW_H
        : 0;
      // The Tools tab: as tall as its list, not 372 with a gap under three tools.
      if (State.view === "tools") h = Math.max(toolsViewHeight(toolsListRows()), pickedHeight(this.shape));
      else h = Math.max(h, (NEW_LOOK_HEIGHT[State.view] ?? 0) + extra);
      if (State.view === "error") h = Math.max(h, errorCardHeight(errorHasLastStep(State.focusTask)));
      if (State.view === "finished") h = Math.max(h, finishedCardHeight(finishedText(State.focusTask), w));
      // A permission card holding more than its usual height (a command on
      // several lines): as tall as it needs, so who asks and its buttons stay on it.
      if (State.view === "approval" && State.pendingApproval) {
        const fit = this.views.get("approval")?.fitHeight?.(w, this.islandEl.offsetWidth, this.islandEl.offsetHeight);
        if (fit != null) h = Math.max(h, Math.min(APPROVAL_MAX_H, fit));
      }
      // The computer use plan: as tall as its steps and what is under them
      // (layout.ts computerViewHeight), never the height dragged for the other
      // views, which would leave an empty box over the screen the agent works on.
      if (State.view === "computer") {
        const fit = this.views.get("computer")?.fitHeight?.(w, this.islandEl.offsetWidth, this.islandEl.offsetHeight);
        if (fit != null) h = fit;
      }
      if (State.view === "overview" && planCardOpen()) h = Math.max(h, NEW_LOOK_PLAN_CARD_H);
      // A terminal session's agents: room for their card under its steps.
      if (State.view === "overview") {
        const fit = this.views.get("overview")?.fitHeight?.(w, this.islandEl.offsetWidth, this.islandEl.offsetHeight);
        if (fit != null) h = Math.max(h, fit);
      }
      if (State.view === "overview" && overviewDetailFor() === "integration_github" && gitHubListSection()) h = Math.max(h, NEW_LOOK_GH_LIST_H);
      const background = State.view === "overview" ? State.focusTask?.background : null;
      if (background) h = Math.max(h, newLookBackgroundHeight(backgroundRows(background)));
    }
    const r = State.mode === "expanded" ? EXPANDED_CORNER : ROUNDED_CORNER;
    return { w, h, r };
  }

  /** The island's size again, as render() does: a change resizes it. */
  private refit() {
    const size = this.targetSize();
    const key = `${size.w}x${size.h}`;
    // The size can have been noted while another move took the island
    // elsewhere (the opening from the closed island, measured before the card
    // had its room): where the island is really going decides.
    if (key === this.newLookSize && this.width.target === size.w && this.height.target === size.h) return;
    this.newLookSize = key;
    this.animateGeometry(false);
  }

  private animateGeometry(shrinking: boolean) {
    // Hidden, it keeps the size it went with: edgeClose draws it going.
    if (State.mode === "hidden") {
      this.ensureRunning();
      return;
    }
    const { w, h, r } = this.targetSize();
    if (shrinking) {
      this.width.curveTowards(w);
      this.height.curveTowards(h);
      this.radius.curveTowards(r);
    } else {
      this.width.springTo(w);
      this.height.springTo(h);
      this.radius.springTo(r);
    }
    this.ensureRunning();
  }

  private applyGeometry() {
    const w = this.width.value;
    const hh = this.height.value;
    this.followViewport();
    // Going into its edge or coming back out of it (edge-close.ts): drawn
    // there, from the place it has.
    const s = this.edgeClose.value;
    const closing = s > 0
      ? closingRect(this.islandRect(), this.radius.value, this.hideEdge, window.innerWidth, window.innerHeight, s)
      : null;
    const at = closing?.rect ?? this.islandRect();
    const r = closing?.radius ?? this.radius.value;
    this.islandEl.style.width = `${at.w}px`;
    this.islandEl.style.height = `${at.h}px`;
    // What it holds goes as it closes: an open island's at once, the closed
    // island's (Lumo's eyes, what it says) on the last part of the way.
    this.closingFade = !closing ? 1 : this.drawnMode === "expanded" ? Math.max(0, 1 - s / 0.3) : closingFade(s);
    this.clipEl.style.opacity = closing ? String(this.closingFade) : "";
    // Rounded all round, a little off the edge of the screen. The new look,
    // against the edge: square on that side (flatTarget), rounding as it goes into it.
    const goal = this.flatTarget();
    if (goal !== this.flatGoal) {
      if (this.flatGoal == null) this.flat.jump(goal);
      else this.flat.springTo(goal, 0.4, 1);
      this.flatGoal = goal;
    }
    const flat = this.flat.value * (1 - s);
    if (flat > 0.001) {
      const e = `${Math.max(0, r * (1 - flat))}px`;
      const o = `${r}px`;
      const d = this.dock;
      // top-left, top-right, bottom-right, bottom-left
      const c = [
        d === "top" || d === "left" ? e : o,
        d === "top" || d === "right" ? e : o,
        d === "bottom" || d === "right" ? e : o,
        d === "bottom" || d === "left" ? e : o,
      ];
      this.islandEl.style.borderRadius = c.join(" ");
    } else {
      this.islandEl.style.borderRadius = `${r}px`;
    }
    this.islandEl.style.left = `${at.x}px`;
    this.islandEl.style.top = `${at.y}px`;
    const lift = this.lift.value;
    this.islandEl.style.transform = Math.abs(lift - 1) > 0.001 ? `scale(${lift})` : "";
    // The drop sequence covers the island, whatever size it was given.
    const stage = this.uploadCanvas.place(w, hh);
    UploadSeq.reachX = stage.reachX;
    UploadSeq.reachY = stage.reachY;

    const rect = this.hitRect();
    const p = this.pushedRect;
    if (
      Math.abs(p.x - rect.x) > 0.5 || Math.abs(p.y - rect.y) > 0.5 ||
      Math.abs(p.w - rect.w) > 0.5 || Math.abs(p.h - rect.h) > 0.5
    ) {
      this.pushedRect = rect;
      void Bridge.setIslandRect(rect.x, rect.y, rect.w, rect.h);
    }
  }

  /** What takes the mouse: the island, and the right-click menu. Nothing while it goes into its edge. */
  private hitRect(): { x: number; y: number; w: number; h: number } {
    if (State.mode === "hidden") return { x: -10_000, y: -10_000, w: 0, h: 0 };
    const rect = this.islandRect();
    const menu = this.menu?.rect();
    return menu ? union(rect, menu) : rect;
  }

  /**
   * Island rect in window coordinates, as drawn: its anchored place, and the
   * ease of an island just let go after a move (dock-ease.ts).
   */
  private islandRect(): { x: number; y: number; w: number; h: number } {
    const at = this.anchoredRect();
    const off = this.dockEase.offset;
    return { x: at.x + off.x, y: at.y + off.y, w: at.w, h: at.h };
  }

  /**
   * Island rect in window coordinates: a gap off its edge of the window,
   * centred along it, moved by the shift of a floating island (or one moved
   * far along its edge) — and kept inside the window, so an island floating
   * low still opens whole. Along its edge it keeps the same gap from the end
   * of the window, which is then the end of the display: pushed into a corner
   * (or toward one), it stops that gap from the side, as from its own edge.
   */
  private anchoredRect(vw = window.innerWidth, vh = window.innerHeight): { x: number; y: number; w: number; h: number } {
    const w = this.width.value;
    const hh = this.height.value;
    // A grip being dragged: where it was on the screen, whatever the window does.
    if (this.resizePin) return pinnedRect(this.resizePin, w, hh);
    const { x: sx, y: sy } = this.shift;
    const gap = this.gap.value;
    let x: number;
    let y: number;
    switch (this.dock) {
      case "bottom": x = (vw - w) / 2 + sx; y = vh - gap - hh + sy; break;
      case "left": x = gap; y = (vh - hh) / 2 + sy; break;
      case "right": x = vw - gap - w; y = (vh - hh) / 2 + sy; break;
      default: x = (vw - w) / 2 + sx; y = gap + sy;
    }
    const upright = this.dock === "left" || this.dock === "right";
    const gx = upright ? 0 : Math.min(gap, Math.max((vw - w) / 2, 0));
    const gy = upright ? Math.min(gap, Math.max((vh - hh) / 2, 0)) : 0;
    x = Math.min(Math.max(x, gx), Math.max(vw - w - gx, 0));
    y = Math.min(Math.max(y, gy), Math.max(vh - hh - gy, 0));
    return { x, y, w, h: hh };
  }

  /** A page point on the island itself (where a file can be dropped), or within `margin` of it. */
  private overIsland(x: number, y: number, margin = 0): boolean {
    const r = this.islandRect();
    return x >= r.x - margin && x <= r.x + r.w + margin && y >= r.y - margin && y <= r.y + r.h + margin;
  }

  /** The corner of its edge the island was put in, if any (layout.ts cornerOf). */
  private get corner() {
    return this.canResize ? cornerOf(State.settings.islandOffset) : null;
  }

  /** The edge the island hangs from: always the top where it cannot be moved. */
  private get dock(): Dock {
    return this.canResize ? parseDock(State.settings.islandDock) : "top";
  }

  // ── Window collapse (hidden → tiny wake strip, zero polling) ────────────────

  private updateWindowCollapsed() {
    if (this.collapseTimer != null) {
      window.clearTimeout(this.collapseTimer);
      this.collapseTimer = null;
    }
    if (State.mode === "hidden") {
      // Let the island finish going into its edge, then drop the window to the
      // wake strip: from there the OS delivers no cursor events, so nothing
      // polls at all.
      this.collapseTimer = window.setTimeout(() => {
        this.collapseTimer = null;
        if (State.mode !== "hidden") return;
        this.collapsed = true;
        void Bridge.setCollapsed(true);
      }, this.closeS * 1000 + 40);
    } else if (this.collapsed) {
      // Grow the window back before the island animates open.
      this.collapsed = false;
      void Bridge.setCollapsed(false);
    }
  }

  /**
   * Moved to a display with another scale (or zoomed), the page may keep its
   * size and get no resize: a frame still has to run, so the canvases are
   * sized again for the new scale (drawBot, the greeting, the mini Lumos).
   */
  private watchScale() {
    if (typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    query.addEventListener(
      "change",
      () => {
        this.dirty = true;
        this.ensureRunning();
        this.watchScale();
      },
      { once: true },
    );
  }

  // ── Input ───────────────────────────────────────────────────────────────────

  private wireInput() {
    // The wake strip is the only thing the OS can hit while the island is hidden.
    this.wakeStrip.addEventListener("mouseenter", () => {
      Sound.resume();
      if (State.mode === "hidden") this.fsm.mouseEntered();
    });

    // The grips resize the island; Rust follows the mouse.
    for (const { el, grip } of this.grips) {
      el.addEventListener("mousedown", (e) => {
        e.stopPropagation();
        const f = gripFactors(grip, this.dock, this.corner);
        if (e.button !== 0 || e.altKey || !f) return;
        e.preventDefault();
        this.resizing = true;
        cardsFollowDrag(true);
        this.pinForResize(f.fx, f.fy);
        // The home goes narrower than the other views, but not with three tiles in a row.
        const home = State.view === "home" && !homeTilesInARow(this.activities.data());
        // Only the view being shown takes the new size: the chat made big leaves the home small.
        void Bridge.islandResize(f.fx, f.fy, this.height.value, home ? NEW_LOOK_HOME_MIN_SHARED : null, sizeSlot(State.view));
      });
      el.addEventListener("dblclick", (e) => {
        e.stopPropagation();
        const f = gripFactors(grip, this.dock, this.corner);
        if (f) void Bridge.islandResetSize(f.fx !== 0, f.fy !== 0, sizeSlot(State.view));
      });
    }
    window.addEventListener("mouseup", () => {
      if (this.resizing) this.unpinLater();
      this.resizing = false;
      cardsFollowDrag(false);
      // Rust says where a moved island went; should it never say, put it down anyway.
      if (this.moving) {
        this.clearSettleTimer();
        this.settleTimer = window.setTimeout(() => this.settleMove(), 2500);
      }
      // A press on the closed island that never moved is a click.
      const press = this.pendingMove;
      this.pendingMove = null;
      if (press?.click) this.fsm.click();
    });
    window.addEventListener("mousemove", (e) => {
      if (!(e.buttons & 1)) {
        if (this.resizing) this.unpinLater();
        this.resizing = false;
        cardsFollowDrag(false);
        this.pendingMove = null;
        return;
      }
      const press = this.pendingMove;
      if (press && Math.hypot(e.clientX - press.x, e.clientY - press.y) > MOVE_THRESHOLD) {
        this.pendingMove = null;
        this.startMove();
      }
    });
    // The window grows and shrinks around the island: its rect moves with it.
    window.addEventListener("resize", () => this.ensureRunning());
    // Its clicks are held only while the island hasn't the keyboard (syncHeldClicks).
    window.addEventListener("focus", () => this.syncHeldClicks());
    window.addEventListener("blur", () => this.syncHeldClicks());
    this.watchScale();

    this.islandEl.addEventListener("mousedown", (e) => {
      Sound.resume();
      this.lastGesture = performance.now();
      // The chat came up on its own: the first click in it brings the keyboard.
      if (State.mode === "expanded" && (State.view === "prompt" || State.view === "live") && e.button === 0 && !document.hasFocus()) {
        void Bridge.focusWindow(true);
        const target = e.target as Element | null;
        if (target?.closest(".chat-input")) window.setTimeout(() => (target as HTMLElement).focus(), 60);
      }
      // Alt + drag moves the island; Rust follows the mouse until it is let go.
      if (e.button === 0 && e.altKey) {
        e.preventDefault();
        this.startMove();
        return;
      }
      // So does a drag from its top (or anywhere on the closed island), once
      // the mouse has moved a little: a plain click stays a click.
      const movable = e.button === 0 && this.canResize && !this.isBotHit(e.clientX, e.clientY) &&
        !isControl(e.target) && (State.mode !== "expanded" || this.onTopBar(e.clientY));
      if (movable && State.mode !== "expanded") {
        this.pendingMove = { x: e.clientX, y: e.clientY, click: true };
        return;
      }
      if (movable) this.pendingMove = { x: e.clientX, y: e.clientY, click: false };
      // Right-click on Lumo opens the wardrobe, and closes it again.
      if (e.button === 2 && this.isBotHit(e.clientX, e.clientY)) {
        this.cancelBotHover();
        this.toggleWardrobe();
        return;
      }
      if (State.mode !== "expanded") {
        // The closed island's own buttons (an email's, the music's) keep their click.
        if (!isControl(e.target)) this.fsm.click();
        return;
      }
      if (this.isBotHit(e.clientX, e.clientY)) {
        this.cancelBotHover();
        this.engine.slap();
      }
    });

    // Never the webview's menu: Lumo's own (Refresh, the text actions, the
    // items picked in Settings). Over Lumo the right click is the wardrobe.
    this.menu = new ContextMenu();
    this.menu.onChange = () => {
      this.dirty = true;
      this.ensureRunning();
    };
    document.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      if (State.mode === "hidden" || this.isBotHit(e.clientX, e.clientY)) return;
      this.openMenu(e.clientX, e.clientY, e.target);
    });

    // Typing the question keeps a shortcut's grace going (capture phase: the
    // chat field stops its own keys from bubbling).
    window.addEventListener("keydown", () => {
      if (this.fsm.inGrace) this.fsm.holdOpen(SHARE_GRACE);
    }, true);

    // Only keys typed into the island itself land here, never Escape typed in
    // a terminal — so it may fold a waiting card away.
    window.addEventListener("keydown", (e) => {
      // Ctrl + / Ctrl − / Ctrl 0: a bigger or smaller island, or the usual size.
      const zoom = e.ctrlKey && !e.altKey ? zoomStep(e.key, State.settings.islandZoom) : null;
      if (zoom != null) {
        e.preventDefault();
        State.settings = { ...State.settings, islandZoom: zoom };
        void Bridge.saveSettings(State.settings);
        return;
      }
      // Ctrl+R and F5 ask everything again, rather than reloading the page.
      if ((e.ctrlKey && !e.altKey && e.key.toLowerCase() === "r") || e.key === "F5") {
        e.preventDefault();
        void this.refreshAll();
        return;
      }
      if (e.key === "Escape" && State.mode === "expanded") {
        if (State.pendingApproval) this.foldApproval();
        // On the computer use plan Esc never closes the island nor resumes:
        // only Resume does (the open field's Esc, its own, closes the field).
        else if (State.view === "computer") return;
        else if (!State.isPinned) {
          this.collapse();
          // Escape is "done": Settings closed with it do not come back on the next opening.
          State.settingsLeftOpen = false;
        }
      }
    });

    // How far the dropped files' copies are: the upload bar follows them.
    void onEvent<IngestProgress>("ingest-progress", (e) => this.uploadMeter?.progress(e.source, e.done, e.total));

    // A file dragged near the island opens it; it is taken only with the
    // cursor on the island itself.
    void onDragDrop(
      (e) => this.onDragDrop(e),
      (x, y) => this.overIsland(x, y),
      (x, y) => this.overIsland(x, y, DRAG_NEAR),
    );

    // Outside Tauri (plain browser) drive the cursor from DOM events so the
    // island can be inspected with `npm run dev`.
    if (!IS_TAURI) this.followPageCursor();
  }

  /**
   * Takes the cursor from the page's own mouse events instead of Rust's poll,
   * in the browser preview: the events only fire while the pointer is over the
   * island, so leaving the window is reported as a cursor far away, which is
   * what the poll would have said.
   */
  followPageCursor() {
    this.canResize = false;
    // No global mouse here: a click elsewhere shows as the island losing the
    // keyboard (not to the settings frame inside it, which keeps it ours).
    window.addEventListener("blur", () => {
      window.setTimeout(() => {
        if (document.activeElement?.tagName !== "IFRAME") this.onOutsidePress();
      }, 0);
    });
    this.applyDock();
    window.addEventListener("mousemove", (e) => this.onCursor(e.clientX, e.clientY));
    window.addEventListener("mouseout", (e) => {
      if (e.relatedTarget == null) this.onCursor(-10_000, -10_000);
    });
  }

  /**
   * Cursor in window-logical coordinates. `windowMoving`: Windows is moving or
   * sizing a window (island.rs), so passing over the island is not a hover.
   */
  onCursor(x: number, y: number, windowMoving = false) {
    if (x !== State.mouse.x || y !== State.mouse.y) this.mouseMovedAt = performance.now();
    State.mouse = { x, y };
    const rect = this.islandRect();
    State.mouseInIsland = { x: x - rect.x, y: y - rect.y };
    this.followDrag(x, y);

    // Windows sends no cursor position with an OLE drag, so the drop sequence is
    // fed from the Win32 cursor poll instead — it runs throughout the drag.
    if (UploadSeq.isActive && !UploadSeq.dropped) {
      const at = this.uploadCanvas.toScene(State.mouseInIsland.x, State.mouseInIsland.y);
      UploadSeq.updateCursor(at.x, at.y);
    }

    const hit = this.hitRect();
    // While Claude uses the computer the mouse is Claude's (computer.rs): passing
    // over the island never opens it. A card hands it back to the user.
    // Paused with Esc it is the user's again: the plan's buttons are for clicking.
    const claudes = State.computerActive && !State.pendingApproval && !State.computer?.paused;
    const over =
      x >= hit.x - HIT_MARGIN && x <= hit.x + hit.w + HIT_MARGIN &&
      y >= hit.y - HIT_MARGIN && y <= hit.y + hit.h + HIT_MARGIN;
    // A window dragged or resized across the island carries the cursor over
    // it: that never opens the island, nor does letting go of it there.
    this.windowMoveHold = heldByWindowMove(this.windowMoveHold, windowMoving, over);
    const inIsland = !claudes && !this.windowMoveHold && over;

    // Mid-resize the cursor rides the edge, a little in or out: not a leave.
    if (!this.resizing && !this.moving) {
      if (inIsland && !this.wasInIsland) {
        this.fsm.mouseEntered();
        this.scheduleHoverOpen();
        this.compact.pointer(true);
      }
      if (!inIsland && this.wasInIsland) {
        this.cancelHoverOpen();
        this.fsm.mouseLeft();
        this.compact.pointer(false);
      }
      // The closed island's own buttons (the music, a timer) are for clicking:
      // resting on them never opens it; leaving them for the rest of it does.
      if (inIsland && this.fsm.state === "petit") {
        const onControls = this.compact.overControls(x, y);
        if (onControls) this.cancelHoverOpen();
        else if (this.onControls) this.scheduleHoverOpen();
        this.onControls = onControls;
      } else {
        this.onControls = false;
      }
      this.wasInIsland = inIsland;
    }

    // Bot hover → love
    const overBot = !claudes && !this.windowMoveHold && State.mode === "expanded" && State.stateOverride == null && this.isBotHit(x, y);
    if (overBot && !this.botHovering) this.botHoverIn(x, y);
    if (!overBot && this.botHovering) this.cancelBotHover();
    this.botHovering = overBot;
    if (this.botHovering) {
      const d = Math.hypot(x - this.botHoverStart.x, y - this.botHoverStart.y);
      if (d > 40) {
        this.botHoverStart = { x, y };
        this.scheduleLove();
      }
    }

    // Still while saving energy, a mouse moving far away draws nothing: only
    // its coming back near wakes him.
    const stillAway = this.restingAway && State.effort === "saver" && State.mode === "compact" &&
      distanceTo(x, y, hit) > DOZE_DISTANCE;
    if (!stillAway) this.ensureRunning();
  }

  private isBotHit(x: number, y: number): boolean {
    const rect = this.islandRect();
    // On the open island he is his eyes alone, and only they are him.
    return onLumo(x - rect.x, y - rect.y,
      { cx: this.botCx.value, cy: this.botCy.value, size: this.botSize.value },
      State.mode === "expanded" && this.engine.eyesOnly);
  }

  private botHoverIn(x: number, y: number) {
    if (performance.now() / 1000 - this.lastLoveTime < 6) return;
    this.botHoverStart = { x, y };
    this.engine.blink();
    this.engine.tgEs = 1.08;
    Sound.play("hover");
    this.scheduleLove();
  }

  private scheduleLove() {
    if (this.botHoverTimer != null) window.clearTimeout(this.botHoverTimer);
    this.botHoverTimer = window.setTimeout(() => {
      this.botHoverTimer = null;
      if (!this.botHovering || State.stateOverride != null) return;
      if (performance.now() / 1000 - this.lastLoveTime < 6) return;
      this.lastLoveTime = performance.now() / 1000;
      this.engine.triggerEmote("love");
      Sound.play("love");
    }, 1900);
  }

  private cancelBotHover() {
    if (this.botHoverTimer != null) window.clearTimeout(this.botHoverTimer);
    this.botHoverTimer = null;
    this.engine.tgEs = 1;
  }

  // ── Frame loop ──────────────────────────────────────────────────────────────

  ensureRunning() {
    if (this.running) return;
    this.running = true;
    this.lastFrame = performance.now();
    requestAnimationFrame(this.frame);
  }

  private frame = (nowMs: number) => {
    const dt = Math.min(0.05, (nowMs - this.lastFrame) / 1000);
    this.lastFrame = nowMs;

    // The new look's opening is the island itself: its size follows the frame.
    if (this.lightGreeting) {
      const f = lightGreetFrame(this.greeting.elapsed, compactWidth(State.settings.islandCompactWidth));
      this.width.jump(f.w);
      this.height.jump(f.h);
      this.radius.jump(f.r);
      this.islandEl.style.setProperty("--greet", f.spark.toFixed(3));
      if (!this.greetSmiled && this.greeting.elapsed >= LIGHT_GREET_SMILE) {
        this.greetSmiled = true;
        this.engine.triggerEmote("happy");
      }
    }
    this.width.step(dt, nowMs);
    this.height.step(dt, nowMs);
    this.radius.step(dt, nowMs);
    this.lift.step(dt, nowMs);
    this.gap.step(dt, nowMs);
    this.flat.step(dt, nowMs);
    this.dockEase.tick(nowMs);
    this.edgeClose.tick(nowMs);
    this.applyGeometry();

    // The closed island shows what it was measured for: a change it did not
    // hear of (its strip still hidden as on the open island, the island
    // already as wide as what the strip says) is caught up on here.
    if (this.compact.onScreen !== this.compactOn) this.dirty = true;
    if (this.dirty) {
      this.dirty = false;
      // A view that fails to draw must not stop the frames: the island would
      // stay as it is, open or closed, whatever happens next.
      try {
        this.syncDom();
      } catch (err) {
        console.error("[lumo] the island failed to draw", err);
      }
    }

    this.updateBotTargets();
    this.botCx.step(dt);
    this.botCy.step(dt);
    this.botSize.step(dt);

    // Kept running even while the drop canvas is up, so the island's own Lumo
    // is already in the right place the moment the canvas fades out.
    this.applyEnergy(nowMs);
    this.drawBot(dt);

    const uploadActive = this.uploadActive;
    if (uploadActive) this.uploadCanvas.draw(UploadSeq.frame(), nowMs / 1000);
    this.uploadCanvas.el.classList.toggle("on", uploadActive);
    this.viewsEl.classList.toggle("hidden-by-upload", uploadActive);
    const resizable = this.canResize && State.mode === "expanded" && !uploadActive && State.view !== "greeting";
    for (const { el, grip } of this.grips) {
      el.classList.toggle("on", resizable && gripFactors(grip, this.dock, this.corner) != null);
    }

    // The pills' little bots are only on the open overview.
    if (State.mode === "expanded" && State.view === "overview") tickMiniBots(dt);
    // A ticker scroll that loses its frames freezes mid-way, rows overlapping.
    const viewAnimating = this.views.get(State.view)?.tick?.(nowMs) === true;
    this.stepUpload(nowMs);
    this.updateCountdown(nowMs);

    // Nothing is drawn while the island is hidden, so nothing may keep the loop
    // alive either. This used to read `... || this.engine.busy || State.mode !==
    // "hidden"`, and engine.busy is permanently true for any state with a
    // looping animation — breathing, ratelimit sweat, sleeping z's, the search
    // sweep — so a hidden island went on burning frames in exactly the states it
    // spends most of its life in. Geometry still has to finish retracting.
    const settling =
      this.width.animating || this.height.animating || this.radius.animating || this.gap.animating
      || this.flat.animating || this.dockEase.active || this.edgeClose.active;
    // A permission card that opened from the closed island was measured
    // before it had its room: once the island stops, it is measured again.
    if (this.wasSettling && !settling && State.mode === "expanded" && State.view === "approval") this.refit();
    this.wasSettling = settling;
    const busy = State.mode === "hidden"
      ? settling
      : settling ||
        !this.botCx.settled || !this.botCy.settled || !this.botSize.settled ||
        this.lightGreeting || this.engine.busy || UploadSeq.isActive || this.uploadAt != null || viewAnimating;

    // Saving energy (Settings → General → Energy), the closed island draws
    // 15 frames a second; it still opens and closes at the display's rate.
    const sparing = State.mode === "compact" && State.effort === "saver" && !settling;
    if (State.screenLocked) {
      // The session is locked (island.rs): nobody sees the island, so nothing
      // is drawn until it is unlocked, whatever is still moving.
      this.running = false;
      Sound.idle();
    } else if (busy && !sparing) {
      requestAnimationFrame(this.frame);
    } else if (busy || (State.mode !== "hidden" && this.engine.ambientActive)) {
      // Only Lumo's own motion is left: about 30 frames a second is plenty, and
      // it stops with everything else once the island hides.
      window.setTimeout(() => requestAnimationFrame(this.frame), sparing ? SPARING_FRAME_MS : 22);
      if (!busy) Sound.idle();
    } else {
      this.running = false;
      Sound.idle();
    }
  };

  private updateBotTargets() {
    // Going into its edge, he stays as he was on it until he fades.
    const mode = this.drawnMode;
    const notch = this.lightGreeting
      ? this.lightGreetBot()
      : mode === "expanded" && !this.onlyLumo
        ? newLookBot(State.view, this.width.value)
        : null;
    const p = notch ?? (this.onlyLumo
      ? computerCompact("top", this.computerPill.width).bot
      : botPosition(mode, State.view, this.height.value, State.uploadProgress, this.width.value,
        State.uploadNames.length > 1));
    // Only his eyes, open or closed island alike (the island is his body),
    // and in the short pill while Claude uses the computer, in its middle.
    this.engine.eyesOnly = mode !== "hidden" && (notch != null || mode === "compact");
    if (this.engine.eyesOnly && mode === "compact") {
      p.diameter = NEW_LOOK_COMPACT_DIAMETER;
      if (!this.onlyLumo) p.cx += 4;
    }
    // The new look's light along the island's edge (look-new.css), in Lumo's colour.
    const light = State.mode === "hidden" ? "transparent" : edgeLightColor(State.shownState);
    if (light !== this.edgeLight) {
      this.edgeLight = light;
      this.islandEl.style.setProperty("--lumo-light", light);
    }
    // How that light is drawn: the one picked, or tried on in the wardrobe.
    const edge = State.edgePreview ?? parseEdgeLight(State.settings.islandEdgeLight);
    if (document.documentElement.dataset.edge !== edge) document.documentElement.dataset.edge = edge;
    // Upright on a side, the closed island has Lumo at its top end.
    const turned = isUpright(this.dock) && mode !== "expanded";
    this.botCx.target = turned ? p.cy : p.cx;
    this.botCy.target = turned ? p.cx : p.cy;
    this.botSize.target = p.diameter / 0.6;
    // The new look's opening: his eyes stay in the middle of the island as it
    // grows; folding up, they glide from there to their place.
    if (this.snapBot || this.lightGreeting) {
      this.snapBot = false;
      this.botCx.set(this.botCx.target);
      this.botCy.set(this.botCy.target);
      this.botSize.set(this.botSize.target);
    }

    const greetingActive = State.mode === "expanded" && State.view === "greeting";
    // The drop canvas draws its own Lumo; two of them would overlap.
    // The big picture fills the island: Lumo steps out of its way meanwhile.
    const picture = State.picture != null;
    // The Listening panel takes the whole chat, Lumo's place too.
    const listening = State.listeningOpen && State.view === "prompt" && State.chatSlot === "chat";
    // (The new look's drop leaves him in the top bar: the file goes to him there.)
    const ownLumo = !this.uploadActive || this.engine.eyesOnly;
    const visible = p.opacity > 0 && (!greetingActive || this.lightGreeting) && ownLumo && !picture && !listening;
    this.botCanvas.style.opacity = visible ? String(this.closingFade) : "0";

    if (State.mode === "expanded" && State.view !== "uploading" && !greetingActive && !this.uploadActive && !picture && !listening
      && !this.engine.eyesOnly) {
      const d = p.diameter;
      const color = botGlowColor(State.shownState);
      this.botGlow.style.display = "block";
      this.botGlow.style.width = `${d * 2.2}px`;
      this.botGlow.style.height = `${d * 2.2}px`;
      this.botGlow.style.left = `${this.botCx.value - d * 1.1}px`;
      this.botGlow.style.top = `${this.botCy.value - d * 1.1}px`;
      this.botGlow.style.background = `radial-gradient(circle, ${color} 0%, transparent 62%)`;
      this.botGlow.style.opacity = String(botGlowOpacity(State.shownState));
    } else {
      this.botGlow.style.display = "none";
    }
  }

  private drawBot(dt: number) {
    const size = this.botSize.value;
    const w = Math.max(1, Math.round(size));
    const hCss = w + BOT_OVERHANG;
    const wCss = w + BOT_SIDE * 2;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    if (this.canvasPx !== w || this.canvasDpr !== dpr) {
      this.canvasPx = w;
      this.canvasDpr = dpr;
      this.botCanvas.width = Math.round(wCss * dpr);
      this.botCanvas.height = Math.round(hCss * dpr);
      this.botCanvas.style.width = `${wCss}px`;
      this.botCanvas.style.height = `${hCss}px`;
    }
    this.botCanvas.style.left = `${this.botCx.value - wCss / 2}px`;
    this.botCanvas.style.top = `${this.botCy.value - BOT_OVERHANG / 2 - hCss / 2}px`;

    const ctx = this.botCanvas.getContext("2d");
    if (!ctx) return;

    // While a plan card is open Lumo wears the plan's colour, like its pill. A
    // white pill leaves him in his own butter yellow. An integration in front
    // keeps its own colours on its pill and card, and Lumo stays his own.
    const wear = planCardOpen() ? openPlanColor() : null;
    // Dozing, he is his sleeping grey whatever pill is in front.
    this.engine.bodyColor = wear && !this.dozing && wear.toUpperCase() !== NEUTRAL_PILL ? hexToRGB(wear) : null;
    // While Claude uses the computer he is his own yellow, whatever the chat is doing.
    if (this.onlyLumo) this.engine.bodyColor = LOOK_IDLE;
    this.engine.particleOverhang = BOT_OVERHANG;
    this.engine.lookX = this.lookX();
    this.engine.lookY = this.lookY();
    if (this.engine.morph > 0.3) {
      this.engine.slotHTarget = State.fileDragOver ? 0.2 : 0;
    } else {
      this.engine.slotHTarget = 0;
      if (this.engine.morph < 0.05) {
        this.engine.slotH = 0;
        this.engine.slotHVel = 0;
      }
    }
    this.engine.update(dt);
    ctx.setTransform(dpr, 0, 0, dpr, BOT_SIDE * dpr, 0);
    ctx.clearRect(-BOT_SIDE, 0, wCss, hCss);
    this.engine.draw(ctx, w, hCss);
  }

  /** BotCanvasView.lookX / lookY — tanh of the distance to the bot. */
  private lookX(): number {
    const rect = this.islandRect();
    const botScreenX = rect.x + this.botCx.value;
    return Math.tanh((State.mouse.x - botScreenX) / 260);
  }

  private lookY(): number {
    return -Math.tanh((State.mouse.y - this.botCy.value) / 200);
  }

  private updateCountdown(nowMs: number) {
    // The state machine's own deadline, so the bar follows an auto-close delay
    // edited while the countdown runs.
    const dueAt = this.fsm.homeCollapseDueAt;
    if (State.mode !== "expanded" || State.isPinned || dueAt == null) {
      this.countdown.style.width = "0px";
      return;
    }
    // A grace longer than the delay (an alert waiting to be read) counts down over its own length.
    const autoClose = this.fsm.homeCollapseSpan ?? this.fsm.homeToPetitDelay;
    const windowS = Math.min(10, autoClose * 0.6);
    const remaining = (dueAt - nowMs) / 1000;
    this.countdown.style.width =
      remaining < windowS ? `${Math.max(0, clamp(remaining / windowS, 0, 1) * 160)}px` : "0px";
  }

  // ── DOM sync ────────────────────────────────────────────────────────────────

  private syncDom() {
    const expanded = State.mode === "expanded";
    const greetingActive = expanded && State.view === "greeting";

    const live = expanded && !greetingActive;
    this.contentEl.style.opacity = live ? "1" : "0";
    // While the drop sequence owns the body its buttons are painted on the canvas
    // underneath, so only the header may keep taking clicks up here.
    this.contentEl.style.pointerEvents = live && !this.uploadActive ? "auto" : "none";
    this.header.el.style.pointerEvents = live ? "auto" : "none";
    // The opening has no canvas of its own: the island is the light.
    this.islandEl.classList.toggle("greet-light", greetingActive);

    // Leaving the greeting, however it ends, lets its sound fade out.
    if (this.greetingShown && !greetingActive) this.greeting.leave();
    this.greetingShown = greetingActive;
    // A wardrobe try-on never outlives the wardrobe.
    if (State.edgePreview && !(expanded && State.view === "wardrobe")) State.edgePreview = null;

    this.header.sync();
    // The big picture belongs to the open chat: anywhere else it closes.
    this.picture.sync(expanded && State.view === "prompt" && !this.uploadActive);
    for (const [name, view] of this.views) {
      const on = name === State.view;
      const wasOn = view.el.classList.contains("on");
      view.el.classList.toggle("on", on);
      // Settings leaving for another tab note it too: back with the gear,
      // the page is told to show what changed meanwhile (settings-frame.ts).
      if (!on && !(wasOn && name === "settings")) continue;
      // One view failing never keeps the others, and the closed island below, from being drawn.
      try {
        view.sync();
      } catch (err) {
        console.error(`[lumo] the ${name} view failed to draw`, err);
      }
    }

    // The chat is the only view with a text field, so it is the only time the
    // island is allowed to take keyboard focus — and, now that it is home, only
    // when you just asked for it (a click, a shortcut). Opened by anything else
    // (a card going away, a session ending) it waits for a click, so typing in
    // another app is never cut off.
    // Settings have fields too, and are only ever opened on purpose.
    // Only a tab seen on the open island counts: the view the app starts on
    // (State.view's "overview") or one set while folded is not where you left it.
    if (expanded) State.noteTab(State.view);
    // The sizes hang on more than the view (a request waiting, the column
    // inside, a question's options): when they change, so does the island.
    if (expanded) {
      const size = this.targetSize();
      const key = `${size.w}x${size.h}`;
      if (key !== this.newLookSize) {
        const resize = this.newLookSize !== "";
        this.newLookSize = key;
        if (resize) this.animateGeometry(false);
      }
    } else {
      this.newLookSize = "";
    }
    this.syncHeldClicks();
    if (this.lastSyncedView !== State.view) {
      // A permission card can have taken the keyboard too, for Y and N.
      const wasTyping = this.lastSyncedView === "prompt" || this.lastSyncedView === "settings" || this.lastSyncedView === "live"
        || this.lastSyncedView === "approval" || this.lastSyncedView === "computer";
      this.lastSyncedView = State.view;
      // The home has the calendar in a tile: fetched again when older than 5 minutes.
      if (State.view === "home" && State.settings.homeActivities !== false) Calendar.refreshIfStale();
      this.applyBehaviour();
      if (State.view === "prompt" && performance.now() - this.lastGesture < GESTURE_WINDOW) {
        this.focusChat();
      } else if (State.view === "settings" && expanded) {
        void Bridge.focusWindow(true);
      } else if (wasTyping) {
        void Bridge.focusWindow(false);
      }
    }

    // What the closed island says next to Lumo. Standing upright on a side
    // there is no room for it. A change of what it shows resizes the island.
    const compactOn = this.compactOn;
    const resized = this.compact.sync(compactOn);
    // Saving energy, a leaf at the right end, opposite Lumo; an email or a
    // request filling the closed island has the corner to itself. Asked after
    // sync(), which is what decides an email or a request is shown: before it,
    // the email that just came was not there yet and the leaf stayed under its X.
    this.leafEl.classList.toggle("on",
      compactOn && State.effort === "saver" && this.compact.mail == null && this.compact.approval == null);
    if (resized && State.mode === "compact") {
      this.animateGeometry(this.compact.size == null);
    }
    // While an agent uses the computer with a plan: its step, segments and Esc
    // beside Lumo, on the top or bottom edge (upright, the short pill stays).
    const pillOn = this.onlyLumo && !isUpright(this.dock);
    const pillResized = this.computerPill.sync(pillOn ? State.computer : null);
    if (pillResized && this.onlyLumo) this.animateGeometry(false);

    // The compact island shows Lumo alone: the other pills' mini Lumos are
    // only in the open island.
    syncMiniBotStates(State.tasks);
    this.applyEnergy(performance.now());
  }

  /**
   * Settings → General → Energy, while saving energy on the closed island:
   * with the mouse away Lumo dozes (eyes shut, grey, still), and with the
   * mouse at rest a moment he stops moving. Never while something waits for
   * the user (a permission, a question): that one keeps calling. An agent
   * finished or failed is not slept through either: he shows it, still, in
   * its colour, until the mouse comes back.
   */
  private applyEnergy(nowMs: number) {
    const shown = State.shownState;
    const saving = State.effort === "saver" && State.mode === "compact";
    const waiting = shown === "approval" || shown === "question";
    const tells = shown === "finished" || shown === "error";
    const away = saving && !waiting && distanceTo(State.mouse.x, State.mouse.y, this.hitRect()) > DOZE_DISTANCE;
    this.restingAway = away;
    this.dozing = away && !tells;
    this.engine.setState(this.dozing ? "sleeping" : shown);
    this.engine.still = saving && !waiting && (away || nowMs - this.mouseMovedAt > STILL_AFTER_MS);
  }

  /** The session locked or unlocked (island.rs): nothing is drawn while locked. */
  onScreenLocked(locked: boolean) {
    if (State.screenLocked === locked) return;
    State.screenLocked = locked;
    State.notify();
  }

  /** Applies settings coming from Rust at boot. */
  applySettings() {
    // A new distance from the edge eases in; the first one is simply taken.
    const gap = edgeGap(State.settings.islandEdgeGap);
    if (this.gapTarget == null) this.gap.jump(gap);
    else if (gap !== this.gapTarget) this.gap.springTo(gap, 0.55, 1);
    this.gapTarget = gap;
    this.engine.ambient = motionAmount(State.settings.lumoMotion);
    this.ensureRunning();
    Sound.setEnabled(State.settings.soundEnabled);
    Sound.setVolume(State.settings.soundVolume);
    this.applyBehaviour();
    document.documentElement.style.setProperty("--icon-scale", String(State.settings.iconScale || 1));
    // The island's look (look-new.css) hangs on this class.
    document.documentElement.classList.add("look-new");
    markHidden();
    this.applyDock();
    // A resize saved or undone with a double click, or the island sent back to
    // the top (Settings, tray), or a new closed island width: grow, shrink or
    // turn to it.
    const shape = JSON.stringify(this.shape);
    const compactW = compactWidth(State.settings.islandCompactWidth);
    if (shape !== this.lastShape || this.dock !== this.lastDock || compactW !== this.lastCompactW) {
      this.lastShape = shape;
      this.lastDock = this.dock;
      this.lastCompactW = compactW;
      this.animateGeometry(false);
    }
    State.notify();
  }

  /** A new size while a grip is dragged: followed closely, on a stiff spring. */
  onResize(size: { width: number; height: number; slot?: string | null; movedX?: number; movedY?: number }) {
    if (this.resizePin) {
      this.resizePin.moved = {
        x: Number.isFinite(size.movedX) ? size.movedX as number : 0,
        y: Number.isFinite(size.movedY) ? size.movedY as number : 0,
      };
    }
    const kept = { width: size.width, height: size.height };
    State.settings = size.slot
      ? { ...State.settings, islandSizes: { ...State.settings.islandSizes, [size.slot]: kept } }
      : { ...State.settings, islandWidth: kept.width, islandHeight: kept.height };
    this.lastShape = JSON.stringify(this.shape);
    const { w, h } = this.targetSize();
    // Close behind the mouse: it trailed it by up to 50 px on a 0.22 s spring.
    this.width.springTo(w, RESIZE_FOLLOW, 1);
    this.height.springTo(h, RESIZE_FOLLOW, 1);
    this.ensureRunning();
  }

  /** Pressed on a grip: the island stays where it is on the screen while the window grows around it. */
  private pinForResize(fx: number, fy: number) {
    this.clearResizePinTimer();
    const from = this.anchoredRect();
    this.resizePin = { fx, fy, dock: this.dock, from, moved: { x: 0, y: 0 } };
  }

  /**
   * The grip let go (island.rs resize): where the island is drawn in the
   * window, which kept the room the drag gave it. Placed from there again, it
   * is where it was kept; should it not quite be, it glides there.
   */
  onResizeEnd(shift: { x: number; y: number; edge?: string }) {
    if (!this.resizePin) {
      this.onShift(shift);
      return;
    }
    const drawn = this.islandRect();
    this.clearResizePinTimer();
    this.resizePin = null;
    this.setHideEdge(shift.edge);
    if (Number.isFinite(shift.x) && Number.isFinite(shift.y)) this.shift = { x: shift.x, y: shift.y };
    this.settleFromPin(drawn);
  }

  /** Rust never said (no cursor poll, or its answer was lost): placed as usual again, gliding there. */
  private unpinLater() {
    this.clearResizePinTimer();
    this.resizePinTimer = window.setTimeout(() => {
      this.resizePinTimer = null;
      if (!this.resizePin) return;
      const drawn = this.islandRect();
      this.resizePin = null;
      this.settleFromPin(drawn);
    }, 1500);
  }

  private settleFromPin(drawn: { x: number; y: number }) {
    const anchored = this.anchoredRect();
    if (Math.abs(drawn.x - anchored.x) > 0.5 || Math.abs(drawn.y - anchored.y) > 0.5) {
      const now = performance.now();
      this.dockEase.start(drawn, anchored, now, now);
    }
    this.ensureRunning();
  }

  private clearResizePinTimer() {
    if (this.resizePinTimer != null) window.clearTimeout(this.resizePinTimer);
    this.resizePinTimer = null;
  }

  /** Picked up: Rust carries the window; the island lifts and Lumo notices. */
  private startMove() {
    if (this.moving || !this.canResize) return;
    this.clearSettleTimer();
    this.moving = true;
    // Picked up while still settling: it stays where it is drawn.
    this.dockEase.hold();
    this.cancelBotHover();
    this.lift.springTo(1.04, 0.3, 0.6);
    this.engine.triggerEmote("surprised");
    Sound.play("blip");
    this.ensureRunning();
    const at = this.islandRect();
    void Bridge.islandDrag([at.x, at.y, at.w, at.h]);
  }

  /**
   * Let go: Rust says which edge it is going to before the window bounces
   * there. The island re-anchors, turns upright on a side, and settles with a
   * bounce of its own.
   */
  onDock(place: { dock: string; offset: number; float?: number; shiftX?: number; shiftY?: number; edge?: string; startAt?: number }) {
    // Where it is drawn now: re-anchored, it starts from there (dock-ease.ts),
    // while Rust springs the window to its place.
    const drawn = this.islandRect();
    State.settings = {
      ...State.settings, islandDock: place.dock, islandOffset: place.offset, islandFloat: place.float ?? 0,
    };
    this.shift = { x: place.shiftX ?? 0, y: place.shiftY ?? 0 };
    this.setHideEdge(place.edge);
    this.lastDock = this.dock;
    this.clearSettleTimer();
    this.applyDock();
    // The window starts its spring at startAt (ms since 1970): so does the island's.
    const now = performance.now();
    const startAt = now + (Number.isFinite(place.startAt) ? (place.startAt as number) - Date.now() : 0);
    this.dockEase.start(drawn, this.anchoredRect(), startAt, now);
    // Turned upright (or back), the closed island morphs into its new shape.
    const { w, h, r } = this.targetSize();
    this.width.springTo(w, 0.45, 0.6);
    this.height.springTo(h, 0.45, 0.6);
    this.radius.springTo(r);
    this.lift.springTo(1, 0.45, 0.45);
    this.moving = false;
    this.engine.triggerEmote("happy");
    Sound.play("pop");
    this.ensureRunning();
  }

  /**
   * The new look's island against its edge of the screen: no distance asked
   * for in Settings, not left floating off it, and not being carried.
   */
  private flatTarget(): number {
    if (this.moving) return 0;
    if (edgeGap(State.settings.islandEdgeGap) !== 0) return 0;
    if (!isUpright(this.dock) && (State.settings.islandFloat ?? 0) > 0) return 0;
    return 1;
  }

  /** The new look's opening is playing (greeting.ts lightGreetFrame). */
  private get lightGreeting(): boolean {
    return State.mode === "expanded" && State.view === "greeting";
  }

  /** Lumo's eyes in the new look's opening: the middle of the island, opening wide. */
  private lightGreetBot() {
    const f = lightGreetFrame(this.greeting.elapsed, compactWidth(State.settings.islandCompactWidth));
    return {
      cx: this.width.value / 2,
      cy: this.height.value / 2,
      diameter: Math.max(1, NEW_LOOK_BOT.diameter * 1.15 * f.eyes),
      opacity: f.eyes > 0.02 ? 1 : 0,
    };
  }

  /** Where Rust put the window: the island is drawn this far off its usual place, and hides into that edge. */
  onShift(shift: { x: number; y: number; edge?: string }) {
    this.setHideEdge(shift.edge);
    if (!Number.isFinite(shift.x) || !Number.isFinite(shift.y)) return;
    if (shift.x === this.shift.x && shift.y === this.shift.y) return;
    this.shift = { x: shift.x, y: shift.y };
    this.ensureRunning();
  }

  /** The edge the island hides into (island.rs hide_edge): the wake strip is drawn on it. */
  private setHideEdge(edge: string | undefined) {
    if (edge == null) return;
    const next = parseDock(edge);
    if (next === this.hideEdge) return;
    this.hideEdge = next;
    this.applyDock();
  }

  private clearSettleTimer() {
    if (this.settleTimer != null) window.clearTimeout(this.settleTimer);
    this.settleTimer = null;
  }

  /** Ends a move that never reported where it went. */
  private settleMove() {
    this.settleTimer = null;
    if (!this.moving) return;
    this.moving = false;
    this.dockEase.resume(performance.now());
    this.lift.springTo(1, 0.45, 0.45);
    this.ensureRunning();
  }

  /**
   * The window resized under an island being carried or settling (island.rs
   * drag sets the new edge's size from its top-left corner): an island anchored
   * to the bottom or a side would follow the new size at once, so it is kept
   * where it is on screen and eased to its place instead.
   */
  private followViewport() {
    const w = window.innerWidth;
    const h = window.innerHeight;
    const was = this.viewport;
    this.viewport = { w, h };
    if (was.w === 0 || (was.w === w && was.h === h)) return;
    if (!this.moving && !this.dockEase.active) return;
    this.dockEase.keepPlace(this.anchoredRect(was.w, was.h), this.anchoredRect(w, h), performance.now());
  }

  /** The dock as classes, for the CSS that anchors the island and the wake strip. */
  private applyDock() {
    const dock = this.dock;
    for (const d of ["top", "bottom", "left", "right"] as const) {
      this.root.classList.toggle(`dock-${d}`, d === dock);
      this.root.classList.toggle(`hide-${d}`, d === this.hideEdge);
    }
    this.root.classList.toggle("movable", this.canResize);
    this.ensureRunning();
  }

  /** What the grips were dragged to, for the view being shown (each keeps its own). */
  private get shape(): IslandShape {
    return viewShape(State.settings, State.view);
  }

  /** The bar at the top of the open island: tabs, settings, sound. */
  private onTopBar(clientY: number): boolean {
    return clientY - this.islandRect().y < TOP_BAR_H;
  }

  /** What the chat's height follows: its messages, or the most room while a list (or the tool workshop) is open. */
  private get chatCount(): number {
    if (State.chatSlot === "forge") return CHAT_FORGE;
    // The projects (views/orchestra.ts): their list, a form, a project's rail and conversation want the workshop's room.
    if (State.settings.orchestraMode) return CHAT_FORGE;
    if (State.chatPanelOpen) return State.listeningOpen || State.chatPanelTall ? CHAT_LISTENING : CHAT_PANEL_OPEN;
    // A plan asking to start over the field (concept C1): room for it and the chat above.
    if (planAskInChat(State.pendingApproval)) return CHAT_LISTENING;
    return State.chatHistory.length;
  }
}

/** The smallest rectangle holding both. */
function union(a: { x: number; y: number; w: number; h: number }, b: { x: number; y: number; w: number; h: number }) {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
}
