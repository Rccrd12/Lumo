// What the pages kept under the app's old name, moved to Lumo's keys once
// (the folders and the keychain are moved by src-tauri/src/migrate.rs, the only
// other place the old name is written). Each page imports this module first,
// before anything reads its storage; a key Lumo already has is never replaced.
// The chats saved on the local engine by its name before (its provider's id up
// to 0.24.1) take its name of now here too, as the settings do in migrate.rs.

export const OLD_PREFIX = "coucou.";
const KEYS = ["chats.v1", "settings.page", "claudePlanUsage"];

export function moveOldStorage(storage: Storage | null = typeof window === "undefined" ? null : window.localStorage) {
  if (!storage) return;
  for (const key of KEYS) {
    try {
      const old = storage.getItem(OLD_PREFIX + key);
      if (old == null) continue;
      if (storage.getItem(`lumo.${key}`) == null) storage.setItem(`lumo.${key}`, old);
      storage.removeItem(OLD_PREFIX + key);
    } catch {
      // Storage refused: what was there stays where it was.
    }
  }
}

/** The local engine's provider id before, and of now (src/core/providers.ts). */
const OLD_ENGINE = "maya";
const ENGINE = "mantissa";
const CHATS = "lumo.chats.v1";

/**
 * The saved chats' provider (and their agents' `source`) by the engine's id of
 * now, wherever a chat names the one before. Anything else, the chats' text
 * included, is left as it is; nothing is written when nothing names it.
 */
export function renameOldEngine(storage: Storage | null = typeof window === "undefined" ? null : window.localStorage) {
  if (!storage) return;
  try {
    const raw = storage.getItem(CHATS);
    if (!raw || !raw.includes(`"${OLD_ENGINE}"`)) return;
    let changed = false;
    const walk = (v: unknown): unknown => {
      if (Array.isArray(v)) return v.map(walk);
      if (!v || typeof v !== "object") return v;
      const out: Record<string, unknown> = {};
      for (const [k, x] of Object.entries(v as Record<string, unknown>)) {
        if ((k === "provider" || k === "source") && x === OLD_ENGINE) {
          out[k] = ENGINE;
          changed = true;
        } else {
          out[k] = walk(x);
        }
      }
      return out;
    };
    const next = walk(JSON.parse(raw));
    if (changed) storage.setItem(CHATS, JSON.stringify(next));
  } catch {
    // Storage refused, or the chats can't be read: they stay as they were.
  }
}

// Imported first by each page, so this runs before any module reads its storage.
moveOldStorage();
renameOldEngine();
