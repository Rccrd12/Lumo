// Where the page keeps the chats with their files while the PC is off
// (Settings → Other devices → Chat with the PC off): the browser's own
// database, which holds far more than localStorage (keep.ts). A browser that
// refuses it (a private window) has them for as long as the page is open.

/** `index`: a line for each chat; `chats`: each one whole; `own`: what was said here; `files`: their bytes; `facts`: the rest. */
export type Box = "index" | "chats" | "own" | "files" | "facts";
const BOXES: Box[] = ["index", "chats", "own", "files", "facts"];
/** `value` undefined: it goes. */
export type Change = [box: Box, key: string, value?: unknown];

const NAME = "lumo-chats";
/** iOS may never answer an opening asked as it wakes the page up. */
const PATIENCE_MS = 4000;

const memory = new Map<Box, Map<string, unknown>>(BOXES.map((b) => [b, new Map()]));
let opened: Promise<IDBDatabase | null> | null = null;

function database(): Promise<IDBDatabase | null> {
  opened ??= new Promise<IDBDatabase | null>((done) => {
    if (typeof indexedDB === "undefined") return done(null);
    const late = setTimeout(() => done(null), PATIENCE_MS);
    try {
      const ask = indexedDB.open(NAME, 1);
      ask.onupgradeneeded = () => {
        for (const b of BOXES) ask.result.createObjectStore(b);
      };
      ask.onsuccess = () => {
        clearTimeout(late);
        // iOS closes it by itself now and then: opened again when next asked.
        ask.result.onclose = () => (opened = null);
        done(ask.result);
      };
      ask.onerror = () => done(null);
    } catch {
      done(null);
    }
  });
  return opened;
}

/** `run` over the database; `otherwise` where there is none. */
async function within<T>(run: (db: IDBDatabase) => Promise<T>, otherwise: () => T): Promise<T> {
  const db = await database();
  if (!db) return otherwise();
  try {
    return await run(db);
  } catch (err) {
    // Closed under us, as iOS does while the page is off screen: once more, open again.
    if (!(err instanceof DOMException) || err.name !== "InvalidStateError") throw err;
    opened = null;
    const again = await database();
    return again ? run(again) : otherwise();
  }
}

const read = <T>(run: (db: IDBDatabase) => IDBRequest<T>, otherwise: () => T) =>
  within((db) => new Promise<T>((done, failed) => {
    const ask = run(db);
    ask.onsuccess = () => done(ask.result);
    ask.onerror = () => failed(ask.error);
  }), otherwise);

const write = (boxes: Box[], run: (step: IDBTransaction) => void, otherwise: () => void) =>
  within((db) => new Promise<void>((done, failed) => {
    const step = db.transaction(boxes, "readwrite");
    step.oncomplete = () => done();
    step.onerror = step.onabort = () => failed(step.error);
    run(step);
  }), otherwise);

export const Shelf = {
  get: <T>(box: Box, key: string) =>
    read<T | undefined>((db) => db.transaction(box).objectStore(box).get(key), () => memory.get(box)!.get(key) as T | undefined),
  keys: (box: Box) =>
    read<IDBValidKey[]>((db) => db.transaction(box).objectStore(box).getAllKeys(), () => [...memory.get(box)!.keys()]) as Promise<string[]>,
  all: <T>(box: Box) =>
    read<T[]>((db) => db.transaction(box).objectStore(box).getAll(), () => [...memory.get(box)!.values()] as T[]),
  /** All of them or none; says no when there is no more room. */
  async change(...changes: Change[]): Promise<void> {
    if (!changes.length) return;
    await write([...new Set(changes.map(([box]) => box))], (step) => {
      for (const [box, key, value] of changes) {
        if (value === undefined) step.objectStore(box).delete(key);
        else step.objectStore(box).put(value, key);
      }
    }, () => {
      for (const [box, key, value] of changes) {
        if (value === undefined) memory.get(box)!.delete(key);
        else memory.get(box)!.set(key, value);
      }
    });
  },
  /** Nothing stays. */
  async clear(): Promise<void> {
    for (const b of BOXES) memory.get(b)!.clear();
    await write(BOXES, (step) => {
      for (const b of BOXES) step.objectStore(b).clear();
    }, () => {}).catch(() => {});
  },
};
