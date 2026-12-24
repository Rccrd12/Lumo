// Where the page is: its address, and the way back.

export type Route = { name: "home" | "new" } | { name: "chat" | "request"; id: string };

export function routeOf(hash: string): Route {
  const [, name, id] = hash.split("/");
  if ((name === "chat" || name === "request") && id) {
    try {
      return { name, id: decodeURIComponent(id) };
    } catch {
      return { name: "home" };
    }
  }
  return { name: name === "new" ? "new" : "home" };
}

export const here = () => routeOf(location.hash);

let moved: () => void = () => {};
/** Hears each move, the browser's own Back included. */
export function onMoved(fn: () => void) {
  moved = fn;
  window.addEventListener("popstate", fn);
}

/** How many views deep this one is: Back in the page is the browser's while there is one. */
const deep = () => (history.state as { deep?: number } | null)?.deep ?? 0;

export function go(to: string) {
  if (location.hash === to) return;
  history.pushState({ deep: deep() + 1 }, "", to);
  moved();
}

export function back() {
  if (deep() > 0) return history.back();
  history.replaceState(null, "", "#/");
  moved();
}

/** The same place under another address: a new chat that got its own. */
export function become(to: string) {
  history.replaceState(history.state, "", to);
  moved();
}
