// What the chat view (views/chat.ts) opens to the user's other devices
// (Settings → Other devices): the chats as it has them, on screen or not, and
// the few things done in them from there. island/remote.ts answers the devices with it.

import type { ChatDot } from "../core/chat-marks";
import type { SavedChat, SavedTurn } from "../core/chats";
import type { RemoteLive, RemoteQueued } from "../core/remote";
import type { ChatMessage, Settings } from "../core/state";

/** A chat as it is now. */
export interface ChatLook {
  title: string;
  messages: readonly (ChatMessage | SavedTurn)[];
  /** Its answer while it is written. */
  run: RemoteLive | null;
  /** The messages that answer hasn't read. */
  queued: RemoteQueued[];
  /** Its last question was typed on a device. */
  device: boolean;
  /** What went wrong with its last answer, when no message says it. */
  problem: string;
}

/** `chats`: Past chats, read once by the caller. */
export interface ChatDoor {
  look(chatId: string, chats: () => SavedChat[]): ChatLook | null;
  dot(chatId: string, chats: () => SavedChat[]): ChatDot | null;
  /** The settings a chat is answered with; null: a new one. */
  settings(chatId: string | null): Settings;
  /** A model by its name for people. */
  modelName(provider: string, model: string): string;
  /** A device shows this chat: its new answer is read. */
  seen(chatId: string): void;
  /** `files`: Lumo's copies of what goes with it, waiting in the inbox (files.rs); with them the text may be empty. */
  send(chatId: string, text: string, files: { name: string; path: string }[]): void;
  stop(chatId: string): void;
  /** `effort` left out: the one the chat has. */
  setModel(chatId: string, provider: string, model: string, effort?: string): void;
  /** False when the name says nothing. */
  rename(chatId: string, title: string): boolean;
  /** Past chats have this one with turns said elsewhere, from its turn `first` on: it shows them if it is on screen. */
  joined(chatId: string, first: number): void;
  /** As its bin in Past chats: the chat goes with all that is its own. */
  remove(chatId: string): void;
}

/** The chat view's, once it is built. */
export let chatDoor: ChatDoor | null = null;

export function lendChats(door: ChatDoor) {
  chatDoor = door;
}
