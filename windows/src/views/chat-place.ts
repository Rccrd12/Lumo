// Where the chat is read, kept (views/chat.ts): stuck to its end or at the
// place read, while the island closes and opens, while a panel takes the log's
// place, and when the log is drawn again. How it is kept is shared with a
// project's conversation (views/log-place.ts); here is whose place it is.

import { State } from "../core/state";
import { holdEnd, holdWidth, pauseAnchoring, whenUserScrolls } from "./log-place";
import { putPlace, readPlace, type ReadPlace } from "./read-place";

/** Within this of the end the log is at its end, and stuck to it. */
const STUCK_PX = 1;

/** Where the chat was read, kept while its log is out of sight: whether it was at its end, or the place. */
interface KeptPlace {
  chatId: string;
  slot: typeof State.chatSlot;
  stuck: boolean;
  place: ReadPlace | null;
}

export interface ChatPlace {
  /** Stuck to its end: down to the end of what is there now. */
  follow(): void;
  /** Another chat comes on screen: drawn, it opens at its end. */
  opened(): void;
  /** The log was drawn again; `kept`: where it was scrolled before. */
  redrawn(kept: number): void;
  /** Before a panel hides the log: where it is read. */
  cover(): void;
  /** The panels all gone: the place back, frame by frame until the log holds its size. */
  uncover(): void;
}

/** `arrow`: over the log, brings it back down to its end. */
export function keepChatPlace(log: HTMLElement, arrow: HTMLElement): ChatPlace {
  const chatOnScreen = () => State.mode === "expanded" && State.view === "prompt";
  let wasOnScreen = chatOnScreen();
  /** A chat just opened shows its end. */
  let justOpened = true;
  /** The place to put back, from the island closing (or a panel going) until it holds its size, open. */
  let readAt: KeptPlace | null = null;
  // A panel (the usage menu, the models, past chats, the files, Listening,
  // the screen, the permissions) takes the log's place: hidden, it is laid
  // out again when the panel goes, and the browser may then put it elsewhere
  // (a card it had not drawn yet takes its real height above the place read,
  // and the scroll that follows let go of the end). So the place read, or
  // being at the end, is kept as the panel opens and put back as it closes,
  // as for the island opening.
  let coveredAt: KeptPlace | null = null;

  const end = holdEnd(log, arrow, {
    within: STUCK_PX,
    // The place goes back at once.
    placing: () => {
      if (!readAt) return false;
      if (wasOnScreen) putBack();
      return true;
    },
  });
  // The place read is put back after each step of the opening (the log's
  // height still changes: the spring going past its size near the end clamped
  // the log, which then held to its end), and once more when the width is let
  // go, in case the island came back at another width.
  const width = holdWidth(log, {
    onScreen: () => wasOnScreen,
    step: putBack,
    settled: () => {
      if (readAt?.place && !readAt.stuck) putPlace(log, readAt.place);
      stopPlacing();
      if (end.stuck) end.follow();
    },
  });
  const anchoringOff = pauseAnchoring(log);

  const placeNow = (): KeptPlace => ({ chatId: State.chatId, slot: State.chatSlot, stuck: end.stuck, place: end.stuck ? null : readPlace(log) });
  function putBack() {
    if (readAt?.place && !readAt.stuck) putPlace(log, readAt.place);
    else if (end.stuck) end.follow();
  }
  /** Stops putting the place back (the user scrolled, another chat came): the width is still let go once the island holds its size. */
  function stopPlacing() {
    if (!readAt) return;
    readAt = null;
    end.drawArrow();
  }
  function closes() {
    width.stop();
    // Closed again while it was still opening: the place kept, and the width, stand.
    // Closed behind a panel: the place it had when the panel opened.
    if (!readAt) readAt = coveredAt ? { ...coveredAt } : placeNow();
    width.hold();
  }
  function opens() {
    // Another chat came on screen meanwhile: it opens at its end (justOpened).
    if (readAt && (readAt.chatId !== State.chatId || readAt.slot !== State.chatSlot)) stopPlacing();
    else if (readAt) end.stuck = readAt.stuck;
    width.start();
  }
  State.subscribe(() => {
    const onScreen = chatOnScreen();
    if (onScreen === wasOnScreen) return;
    wasOnScreen = onScreen;
    if (onScreen) opens();
    else closes();
  });
  whenUserScrolls(log, () => {
    if (readAt && wasOnScreen) stopPlacing();
  });
  arrow.addEventListener("click", () => {
    stopPlacing();
    end.stuck = true;
    end.follow();
  });

  return {
    follow: end.follow,
    opened: () => {
      justOpened = true;
    },
    redrawn(kept) {
      // The chat stays where it was read, or at its end when it is stuck
      // there; one just opened shows its end.
      if (justOpened) {
        stopPlacing();
        end.stuck = true;
      }
      if (!end.stuck && !readAt) anchoringOff();
      log.scrollTop = end.stuck ? log.scrollHeight : kept;
      if (end.stuck) end.put();
      // Drawn again while the island is closed or opening: the place kept, found in the new log.
      if (readAt?.place && !end.stuck) putPlace(log, readAt.place);
      justOpened = false;
      end.drawArrow();
    },
    cover() {
      if (coveredAt || log.clientHeight <= 0) return;
      // Still being put back after the island opened: that place is the one read.
      coveredAt = readAt ? { ...readAt } : placeNow();
    },
    uncover() {
      const at = coveredAt;
      if (!at) return;
      coveredAt = null;
      // The island closed meanwhile: put back as it opens.
      if (!wasOnScreen) {
        if (!readAt?.place) readAt = at;
        return;
      }
      readAt = at;
      opens();
    },
  };
}
