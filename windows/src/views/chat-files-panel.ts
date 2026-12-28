// The panel behind the chat's folder button (views/chat.ts): two lists, one at
// a time. "Attachments" is what goes with the next question, which the chat
// draws; "Chat files" beside it, drawn here, the files that went with a
// question of this chat, and those Claude Code or Antigravity CLI read, edited
// or created while answering it (core/chat-files.ts), kept with the chat. They
// cannot be taken back: a click opens one (a picture in its preview), a right
// click offers Open, Open file location and Copy path; the × only takes it out
// of the chat's context.

import { Bridge } from "../core/bridge";
import { chatFiles, filesByKind, removeChatFile, type ChatFile } from "../core/chat-files";
import { filePreview, type PreviewBlock } from "../core/screen";
import { Sound } from "../core/sound";
import { t, tl } from "../i18n/i18n";
import { CHAT_FILE_KINDS, PICTURE_FILE, attachGroup, chatFileRow } from "./chat-attach";
import { STRINGS } from "./chat-strings";
import { clear, h, svg } from "./dom";
import { ICONS } from "./icons";
import { writeClipboard } from "./markdown";

/** Which list the panel shows: what waits, or the chat's files. */
export type FilesTab = "attached" | "chat";

/** The attachments' side of the panel, drawn by the chat: their list, how many wait, and Remove all. */
export interface AttachedSide {
  readonly list: HTMLElement;
  readonly count: HTMLElement;
  readonly removeAll: HTMLElement;
}

/** What the panel needs of the chat it opens over. */
export interface FilesHost {
  /** Whose files it lists: the chat's, or in a project the member's on screen. */
  chat(): string;
  /** Before it opens: the chat's other panels go. */
  closeOthers(): void;
  /** It opened, or closed: it takes the conversation's place, or gives it back. */
  toggled(open: boolean): void;
  /** Shows a picture of the chat's in the preview, which takes the panel's place. */
  preview(blocks: PreviewBlock[]): void;
}

export interface FilesPanel {
  readonly el: HTMLElement;
  readonly isOpen: boolean;
  /** On `tab`, else on the list it was left on. */
  open(tab?: FilesTab): void;
  close(): void;
  /** The chat, or its files, changed: their list as it is now, where it shows. */
  sync(): void;
  /** As `sync`, asking again which of the files are still there. */
  recheck(): void;
  /** A picture of the chat's, read once; null when it can't be shown. */
  picture(path: string): Promise<string | null>;
}

/** `button`: the folder, in the chat's bar. */
export function buildFilesPanel(button: HTMLElement, attached: AttachedSide, host: FilesHost): FilesPanel {
  const attachedTab = h("button", { class: "picker-title files-tab on" }, h("span", { text: tl(STRINGS.attachments) }), attached.count);
  const chatTab = h("button", { class: "picker-title files-tab", text: tl(STRINGS.chatFiles) });
  const chatList = h("div", { class: "picker-list files-list chat-files-list" });
  chatList.style.display = "none";
  const el = h("div", { class: "picker files-panel" },
    h("div", { class: "files-head" }, attachedTab, chatTab, attached.removeAll),
    attached.list, chatList);
  let isOpen = false;
  let tab: FilesTab = "attached";
  /** The kinds the user opened, kept open across redraws. */
  const openKinds = new Set<string>();
  /** The files known to be gone, by path, and the list they were asked for. */
  let missing = new Set<string>();
  let presenceAsked = "";
  /** The chat's pictures, small on their rows and big in their previews. */
  const pictures = new Map<string, Promise<string | null>>();
  const picturesHere = new Map<string, string>();

  function show(next: FilesTab) {
    tab = next;
    attachedTab.classList.toggle("on", tab === "attached");
    chatTab.classList.toggle("on", tab === "chat");
    attached.list.style.display = tab === "attached" ? "" : "none";
    chatList.style.display = tab === "chat" ? "" : "none";
    attached.removeAll.style.display = tab === "attached" ? "" : "none";
    sync();
  }

  function picture(path: string): Promise<string | null> {
    let asked = pictures.get(path);
    if (!asked) {
      asked = Bridge.chatFilePreview(path).catch(() => null);
      pictures.set(path, asked);
      void asked.then((src) => {
        if (!src || pictures.get(path) !== asked) return;
        picturesHere.set(path, src);
        sync();
      });
    }
    return asked;
  }

  /** The chat's files, newest first; asked again each time, so a new one shows at once. */
  function sync() {
    if (tab !== "chat" || !isOpen) return;
    const files = chatFiles(host.chat());
    askPresence(files);
    clear(chatList);
    for (const file of files) {
      if (!missing.has(file.path) && PICTURE_FILE.test(file.name)) void picture(file.path);
    }
    // A folder for each of what happened to them: a file attached and read is in both.
    for (const { kind, files: inKind } of filesByKind(files)) {
      const def = CHAT_FILE_KINDS[kind];
      chatList.append(attachGroup(
        { label: t(def.label), detail: "", tile: `chat-file-${kind}`, icon: def, rows: inKind.map(row) },
        openKinds.has(kind),
        (open) => (open ? openKinds.add(kind) : openKinds.delete(kind)),
      ));
    }
    if (files.length === 0) {
      chatList.append(h("div", { class: "files-empty" },
        h("span", { class: "files-empty-icon" }, svg(ICONS.folder, 16, { stroke: 1.6 })),
        h("div", { class: "files-empty-title", text: t(STRINGS.noChatFiles) }),
        h("div", { class: "files-empty-hint", text: t(STRINGS.chatFilesHint) })));
    }
  }

  /** Which are still there: asked once each time the list or the chat changes. */
  function askPresence(files: readonly ChatFile[]) {
    const paths = files.map((f) => f.path);
    const asking = `${host.chat()}\n${paths.join("\n")}`;
    if (asking === presenceAsked) return;
    presenceAsked = asking;
    void Bridge.chatFilesPresent(paths).then((present) => {
      if (presenceAsked !== asking || !present) return;
      missing = new Set(paths.filter((_, i) => present[i] === false));
      sync();
    });
  }

  function recheck() {
    presenceAsked = "";
    sync();
  }

  function row(file: ChatFile): HTMLElement {
    return chatFileRow(file, missing.has(file.path), picturesHere.get(file.path), () => void openFile(file), () => [
      { kind: "item", label: t(STRINGS.openFile), run: () => void openFile(file) },
      { kind: "item", label: t(STRINGS.openLocation), run: () => void reveal(file) },
      { kind: "sep" },
      { kind: "item", label: t(STRINGS.copyPath), run: () => void writeClipboard(file.path) },
      { kind: "sep" },
      { kind: "item", label: t(STRINGS.removeFromContext), run: () => forget(file) },
    ], () => forget(file));
  }

  /** Its ×: out of the chat's list and context; the AI is told with the next question. */
  function forget(file: ChatFile) {
    removeChatFile(host.chat(), file);
    void Bridge.chatForgetFile(host.chat(), file.name, file.path);
    Sound.play("pop");
    recheck();
  }

  /** Gone since: the row says so. */
  function lost(file: ChatFile) {
    missing.add(file.path);
    Sound.play("error");
    sync();
  }

  /** A picture shows in its preview; any other file opens in its app (a program only in File Explorer). */
  async function openFile(file: ChatFile) {
    if (PICTURE_FILE.test(file.name) && !missing.has(file.path)) {
      const image = await picture(file.path);
      if (image) {
        host.preview(filePreview(file, image));
        return;
      }
    }
    const done = await Bridge.chatFileOpen(file.path);
    if (done === "missing") lost(file);
  }

  async function reveal(file: ChatFile) {
    const done = await Bridge.chatFileReveal(file.path);
    if (done === "missing") lost(file);
  }

  function toggle(open: boolean) {
    isOpen = open;
    button.classList.toggle("open", open);
    host.toggled(open);
  }

  function open(on = tab) {
    host.closeOthers();
    toggle(true);
    show(on);
  }

  function close() {
    if (isOpen) toggle(false);
  }

  button.addEventListener("click", () => {
    if (isOpen) close();
    else open();
  });
  attachedTab.addEventListener("click", () => show("attached"));
  chatTab.addEventListener("click", () => show("chat"));

  return {
    el,
    get isOpen() {
      return isOpen;
    },
    open,
    close,
    sync,
    recheck,
    picture,
  };
}
