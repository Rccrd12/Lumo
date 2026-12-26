// Where the page is: its address, and the way back.

export type Route = { name: "home" | "new" } | { name: "chat" | "screen" | "agent"; id: string } | { name: "request"; id: string } | { name: "file"; id: string; file: string };

export function routeOf(hash: string): Route {
  const [, name, id, file] = hash.split("/");
  if (id) {
    try {
      const at = decodeURIComponent(id);
      if (name === "chat" || name === "screen" || name === "request" || name === "agent") return { name, id: at };
      if (name === "file" && file) return { name, id: at, file: decodeURIComponent(file) };
    } catch {
      return { name: "home" };
    }
  }
  return { name: name === "new" ? "new" : "home" };
}

export const here = () => routeOf(location.hash);

/** How the page moved: further in, back, or nowhere the eye should follow. */
export type Way = "in" | "out" | "still";

/** A swipe from the side of the screen is iOS's own Back, which it draws by itself. */
const EDGE_PX = 32;
const SWIPE_MS = 1200;

let moved: (way: Way) => void = () => {};
/** Hears each move, the browser's own Back included. */
export function onMoved(fn: (way: Way) => void) {
  moved = fn;
  let swiped = -Infinity;
  window.addEventListener("touchstart", (e) => {
    const x = e.touches[0]?.clientX ?? 0;
    if (x < EDGE_PX || x > window.innerWidth - EDGE_PX) swiped = e.timeStamp;
  }, { passive: true });
  window.addEventListener("popstate", (e) => {
    const was = depth;
    depth = deep();
    const drawn = (e as PopStateEvent & { hasUAVisualTransition?: boolean }).hasUAVisualTransition || e.timeStamp - swiped < SWIPE_MS;
    fn(drawn ? "still" : depth < was ? "out" : "in");
  });
}

/** How many views deep this one is: Back in the page is the browser's while there is one. */
const deep = () => (history.state as { deep?: number } | null)?.deep ?? 0;
let depth = 0;

export function go(to: string) {
  if (location.hash === to) return;
  depth = deep() + 1;
  history.pushState({ deep: depth }, "", to);
  moved("in");
}

export function back() {
  if (deep() > 0) return history.back();
  history.replaceState(null, "", "#/");
  moved("out");
}

/** The same place under another address: a new chat that got its own. */
export function become(to: string) {
  history.replaceState(history.state, "", to);
  moved("still");
}
