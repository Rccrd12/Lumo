// Settings → Chat: the cloud providers the island's chat can use, and the
// remaining usage it shows.

import { Bridge, type ChatBackup, type ChatBackups } from "../../core/bridge";
import { loadChats, restoreChat, type SavedChat } from "../../core/chats";
import { providerDef } from "../../core/providers";
import { formatSize } from "../../core/screen";
import { h } from "../../views/dom";
import { accentDot, errorText, sectionHead, setting, statusDot, wideSetting } from "../parts";
import { language, t, tn } from "../../i18n/i18n";
import { save, select, settings, toggle } from "../store";

// ── Chat providers section ────────────────────────────────────────────────────

export const CHAT_STRINGS = {
  get providersTitle() { return t("Chat providers"); },
  get providersHint() { return t("Chat with Google AI, OpenAI or OpenRouter: add a key here, then pick the model above the chat box. Keys stay in the system keychain. These providers can only answer, never act on this computer."); },
  get stored() { return `••••••••  ${t("(stored)")}`; },
  get save() { return t("Save"); },
  get remove() { return t("Remove"); },
  get localTitle() { return t("Local models"); },
  get localHint() { return t("Chat with a model you run yourself: Ollama, LM Studio or any OpenAI-compatible server (vLLM, llama.cpp…). Leave the address empty for the usual one on this computer."); },
  get connect() { return t("Connect"); },
  get connecting() { return t("Connecting…"); },
  get disconnect() { return t("Disconnect"); },
  get useInChat() { return t("Use in chat"); },
  get inUse() { return t("In use"); },
  get keyOptional() { return t("API key (optional)"); },
  get localOnly() { return t("Nothing leaves your PC: the server runs on this computer."); },
  get remote() { return t("This address is another machine: what you ask is sent to it."); },
  get remoteHttp() { return t("This address is another machine, over plain http: what you ask travels unencrypted."); },
  get keyOverHttp() { return t("Warning: the key would be sent unencrypted (http://) to another machine. Use https://, or a server on this computer."); },
  get invalid() { return t("Not a valid http:// or https:// address."); },
  noModels: (name: string) => t("No models yet. Download one in {name} first.", { name }),
  models: (n: number) => tn("{count} model", "{count} models", n),
};

interface CloudDef {
  id: "google" | "openai" | "openrouter";
  name: string;
  placeholder: string;
  where: string;
}

export const CLOUD: CloudDef[] = [
  { id: "google", name: "Google AI", placeholder: "AIza…", where: "aistudio.google.com" },
  { id: "openai", name: "OpenAI", placeholder: "sk-…", where: "platform.openai.com" },
  { id: "openrouter", name: "OpenRouter", placeholder: "sk-or-…", where: "openrouter.ai/keys" },
];

export function chatProvidersSection(
  present: Record<string, boolean>,
  keyChanged: (key: string, on: boolean) => void,
): HTMLElement {
  const list = h("div", {});
  for (const def of CLOUD) {
    const p = providerDef(def.id);
    const key = p.key!;
    const input = h("input", {
      type: "password",
      placeholder: present[key] ? CHAT_STRINGS.stored : def.placeholder,
      autocomplete: "off",
      spellcheck: "false",
      style: "flex:1 1 auto;min-width:0",
    }) as HTMLInputElement;
    const dotEl = statusDot(present[key] ?? false);
    const saveBtn = h("button", { text: CHAT_STRINGS.save });
    const removeBtn = h("button", { class: "danger", text: CHAT_STRINGS.remove });
    const refresh = () => {
      input.placeholder = present[key] ? CHAT_STRINGS.stored : def.placeholder;
      dotEl.style.background = present[key] ? "#22c55e" : "#f4505e";
      removeBtn.style.display = present[key] ? "" : "none";
    };
    saveBtn.addEventListener("click", async () => {
      const value = input.value.trim();
      if (!value) return;
      try {
        await Bridge.secretSet(key, value);
        present[key] = true;
        input.value = "";
        keyChanged(key, true);
      } catch {
        dotEl.style.background = "#f5a524";
        return;
      }
      refresh();
    });
    removeBtn.addEventListener("click", async () => {
      try {
        await Bridge.secretClear(key);
        present[key] = false;
        keyChanged(key, false);
      } catch {
        dotEl.style.background = "#f5a524";
        return;
      }
      refresh();
    });
    refresh();
    list.append(
      wideSetting(h("span", { class: "with-dot" }, accentDot(p.accent), def.name, dotEl),
        t("Key from {site}", { site: def.where }),
        input, saveBtn, removeBtn),
    );
  }
  return h(
    "section",
    {},
    ...sectionHead(CHAT_STRINGS.providersTitle, CHAT_STRINGS.providersHint),
    ...list.children,
  );
}

// ── Chat names ────────────────────────────────────────────────────────────────

/**
 * Who names the chats: their own AI once the first answer is in
 * (chat_title.rs), with the provider's lightest model or the chat's; off,
 * the start of the first question, as before. On by default.
 */
export function chatNamesSection(): HTMLElement {
  const model = select(
    [["light", t("The provider's lightest")], ["chat", t("The chat's own")]],
    settings.chatTitleModel === "chat" ? "chat" : "light",
    (v) => {
      settings.chatTitleModel = v === "chat" ? "chat" : "light";
      void save();
    },
  );
  model.disabled = settings.chatAiTitles === false;
  return h(
    "section",
    {},
    ...sectionHead(t("Chat names")),
    setting(t("The AI names the chats"),
      t("After the first answer, the chat's AI picks a name of a few words. Off, the name is the start of the first question, as before. A chat you rename yourself keeps its name."),
      toggle(settings.chatAiTitles !== false, (on) => {
        settings.chatAiTitles = on;
        model.disabled = !on;
        void save();
      }),
    ),
    setting(t("Model for names"), t("Only the chat's provider is asked."), model),
  );
}

// ── Remaining usage in the chat ───────────────────────────────────────────────

/** The quiet line next to the chat's model picker (core/chat-usage.ts). Off until turned on. */
export function chatUsageSection(): HTMLElement {
  return h(
    "section",
    {},
    ...sectionHead(t("Remaining usage")),
    setting(t("Show remaining usage in the chat"),
      t("A ring next to the past chats shows how much the provider in use has used; a click shows each limit and when it resets. For Claude Code it needs the relay from {path}. Nothing is shown for Google or the local models.", { path: `${t("Agents")} → ${t("Plan usage")}` }),
      toggle(settings.chatShowUsage, (on) => {
        settings.chatShowUsage = on;
        void save();
      }),
    ),
  );
}

// ── Chat files and their backups ─────────────────────────────────────────────

/** The chat's folder name for its id, as backup.rs and workspace.rs name it (safe_id). */
export function folderOf(id: string): string {
  const safe = [...id].slice(0, 80).map((c) => (/[A-Za-z0-9_-]/.test(c) ? c : "_")).join("");
  return safe || "chat";
}

/** The chat a backup holds, as it was saved; null when only its files were. */
function savedChat(b: ChatBackup): SavedChat | null {
  try {
    const chat = b.chat ? JSON.parse(b.chat)?.chat : null;
    return chat && typeof chat.id === "string" && typeof chat.title === "string" ? chat : null;
  } catch {
    return null;
  }
}

/**
 * Whether a backup has something to restore: files its chat's folder lost,
 * or a chat no longer in Past chats. `inHistory`: the folders of the chats there.
 */
export function restorable(b: ChatBackup, inHistory: ReadonlySet<string>): boolean {
  if (b.missing > 0) return true;
  return !inHistory.has(b.folder) && b.chat !== null;
}

const backups: { current: Promise<ChatBackups | null> | null } = { current: null };

function loadBackups(): Promise<ChatBackups | null> {
  backups.current = Bridge.backupList();
  return backups.current;
}

/** Settings → Chat → Chat files: the backup of the chats, and where a deleted chat's folder goes. */
export function chatFilesSection(): HTMLElement {
  const intro = h("p", { class: "section-intro" });
  const folderHint = h("span", {});
  const showFolder = (list: ChatBackups | null) => {
    if (!list) return;
    intro.textContent = t("The chats' folders are in {path}.", { path: list.chatsDir });
    folderHint.textContent = t("{path} · one folder per chat · {size} more on the disk", { path: list.root, size: formatSize(list.onDisk) || "0 B" });
  };
  void loadBackups().then(showFolder);
  const change = h("button", { text: t("Change…") });
  change.addEventListener("click", async () => {
    const picked = await Bridge.pickFolder();
    if (!picked) return;
    try {
      settings.chatBackupDir = await Bridge.backupMove(picked);
      await save();
      showFolder(await loadBackups());
    } catch (err) {
      folderHint.textContent = errorText(err);
    }
  });
  const open = h("button", { text: t("Open") });
  open.addEventListener("click", () => void Bridge.backupReveal());
  const keep = select(
    [["7", t("7 days")], ["30", t("30 days")], ["90", t("90 days")], ["0", t("Always")]],
    String([7, 30, 90, 0].includes(settings.chatBackupKeepDays) ? settings.chatBackupKeepDays : 30),
    (v) => {
      settings.chatBackupKeepDays = Number(v);
      void save();
    },
  );
  return h(
    "section",
    {},
    h("h2", {}, h("span", { text: t("The chats' files") })),
    intro,
    setting(t("Real-time backup"),
      t("At each message Lumo saves the chat (the conversation, the model, its files) in the backup folder, and each file as soon as it comes into the chat's folder or changes. What is taken out of the chat stays in the backup. On the same drive, the files take no extra space."),
      toggle(settings.chatBackup !== false, (on) => {
        settings.chatBackup = on;
        void save();
      }),
    ),
    setting(t("Backup folder"), folderHint, open, change),
    setting(t("After you delete a chat"),
      t("Its backup, conversation and files, is kept for these days, then goes to the Windows Recycle Bin."),
      keep,
    ),
    setting(t("Deleted chats"),
      t("The folder of a chat you delete, or that leaves Past chats, goes to the Windows Recycle Bin, never deleted for good."),
      toggle(settings.chatTrashFolders !== false, (on) => {
        settings.chatTrashFolders = on;
        void save();
      }),
    ),
  );
}

/** "Backup updated at 10:45" today, "Backup of 25/11 at 08:25" another day. */
function savedWhen(ms: number): string {
  const d = new Date(ms);
  const lang = language();
  const time = d.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === new Date().toDateString()) return t("Backup updated at {time}", { time });
  return t("Backup of {date} at {time}", { date: d.toLocaleDateString(lang, { day: "numeric", month: "numeric" }), time });
}

/** What a backup holds and what Restore would do, on one line. */
function backupHint(b: ChatBackup, inHistory: boolean): string {
  const held = b.chat !== null
    ? tn("conversation and {count} file", "conversation and {count} files", b.files)
    : tn("{count} file", "{count} files", b.files);
  const parts = [savedWhen(b.savedAt), b.bytes > 0 ? `${held}, ${formatSize(b.bytes)}` : held];
  if (!inHistory && b.chat !== null) {
    parts.push(b.deletedAt
      ? t("chat deleted on {date}: Restore puts it back in Past chats", { date: new Date(b.deletedAt).toLocaleDateString(language(), { day: "numeric", month: "numeric" }) })
      : t("not in Past chats: Restore puts it back there"));
  }
  if (b.missing > 0) parts.push(tn("the chat's folder is missing {count} file", "the chat's folder is missing {count} files", b.missing));
  return parts.join(" · ");
}

function backupRow(b: ChatBackup, history: SavedChat[]): HTMLElement {
  const inHistory = history.find((c) => folderOf(c.id) === b.folder);
  const title = inHistory?.title || savedChat(b)?.title || b.folder;
  const hint = h("span", { text: backupHint(b, !!inHistory) });
  const restore = h("button", { text: t("Restore") }) as HTMLButtonElement;
  const open = h("button", { text: t("Open backup") });
  open.addEventListener("click", () => void Bridge.backupReveal(b.folder));
  restore.addEventListener("click", async () => {
    restore.disabled = true;
    try {
      const done = await Bridge.backupRestore(b.folder);
      const back = !inHistory && done.chat !== null && restoreChat(done.chat);
      const said = [tn("{count} file is back in its folder.", "{count} files are back in its folder.", done.files)];
      if (back) said.push(t("The chat is back in Past chats."));
      hint.textContent = said.join(" ");
      restore.remove();
    } catch (err) {
      hint.textContent = errorText(err);
      restore.disabled = false;
    }
  });
  return setting(title, hint, restore, open);
}

/** Settings → Chat → Chat backups: the chats whose backup has something to give back. */
export function chatBackupsSection(): HTMLElement {
  const section = h("section", {}, ...sectionHead(t("Chat backups"), t("Every chat and its files, saved in case one is deleted by mistake.")));
  void (backups.current ?? loadBackups()).then((list) => {
    const history = loadChats();
    const folders = new Set(history.map((c) => folderOf(c.id)));
    const rows = (list?.chats ?? []).filter((b) => restorable(b, folders));
    if (rows.length === 0) {
      section.append(setting(t("Nothing to restore"), t("Every chat and its files are where they should be.")));
      return;
    }
    for (const b of rows) section.append(backupRow(b, history));
  });
  return section;
}
