// Each chat's conversation goes to its backup as it changes (Settings → Chat
// → Chat files, backup.rs): every write of the history is heard
// (chats.ts onChatsStored), and a chat whose conversation, summary or CLI
// sessions changed since it was sent is sent again, a moment later, once.

import { Bridge } from "./bridge";
import { cliOf, compactOf, type SavedChat } from "./chats";

/** A chat's conversation is sent this long after its last change (an answer saved as it streams). */
export const BACKUP_DELAY_MS = 1500;

type Send = (chat: string, data: string) => Promise<unknown>;

/** What a chat's backup holds of it: the chat, its summary, its CLI sessions. */
export function backupOf(chat: SavedChat): string {
  return JSON.stringify({ chat, compact: compactOf(chat.id), cli: cliOf(chat.id) });
}

/** Sends the chats of the history that changed since they were last sent. */
export function chatBackups(send: Send = (chat, data) => Bridge.backupChat(chat, data), delay = BACKUP_DELAY_MS) {
  const sent = new Map<string, string>();
  const waiting = new Map<string, ReturnType<typeof setTimeout>>();
  return (list: readonly SavedChat[]) => {
    for (const chat of list) {
      const id = chat.id;
      const data = backupOf(chat);
      if (sent.get(id) === data) continue;
      sent.set(id, data);
      clearTimeout(waiting.get(id));
      waiting.set(id, setTimeout(() => {
        waiting.delete(id);
        // Not saved: sent again with its next change.
        void send(id, data).catch(() => {
          if (sent.get(id) === data) sent.delete(id);
        });
      }, delay));
    }
  };
}
