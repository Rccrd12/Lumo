// Lumo's page on another device: its notifications, and its files kept so it
// opens with the PC off. Only over HTTPS (Tailscale); a browser runs it nowhere else.
// Nothing said in a chat is kept here: what the page keeps is in src/remote/keep.ts.

const FILES = "lumo-files-1";
/** The built files kept, at most: each new Lumo brings its own. */
const MOST = 80;
/** The page is asked of the PC first; after this, the kept one opens. */
const PATIENCE_MS = 2500;

self.addEventListener("install", (e) => {
  self.skipWaiting();
  e.waitUntil(
    caches.open(FILES)
      .then((c) => c.addAll(["/icons/icon-192.png", "/icons/badge-96.png"]))
      .then(() => fetch("/", { cache: "no-store" }))
      .then(keepPage)
      .catch(() => {}),
  );
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys()
      .then((names) => Promise.all(names.filter((n) => n !== FILES).map((n) => caches.delete(n))))
      .then(() => self.clients.claim()),
  );
});

/** The page with the files it names, all of them or none: a page without its files would open blank. */
async function keepPage(answer) {
  if (!answer.ok) return;
  const files = await caches.open(FILES);
  const names = (await answer.clone().text()).match(/\/assets\/[\w.-]+/g) || [];
  await Promise.all([...new Set(names)].map(async (name) => (await files.match(name)) || files.add(name)));
  await files.put("/", answer);
}

/** `answer`: the page that opens. `kept`: the PC's is on the device, for the next time. */
async function page(request) {
  const files = await caches.open(FILES);
  const before = await files.match("/");
  const asked = fetch(request);
  const kept = asked.then((answer) => keepPage(answer.clone())).catch(() => {});
  // With Lumo closed, Tailscale answers for it: 502.
  const answer = asked.then((now) => (before && now.status >= 500 ? before : now));
  if (!before) return { answer, kept };
  const late = new Promise((done) => setTimeout(() => done(before), PATIENCE_MS));
  return { answer: Promise.race([answer.catch(() => before), late]), kept };
}

async function file(request) {
  const files = await caches.open(FILES);
  const kept = await files.match(request);
  if (kept) return kept;
  const answer = await fetch(request);
  if (answer.ok) {
    await files.put(request, answer.clone());
    const all = (await files.keys()).filter((r) => new URL(r.url).pathname.startsWith("/assets/"));
    for (const old of all.slice(0, Math.max(0, all.length - MOST))) void files.delete(old);
  }
  return answer;
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== self.location.origin) return;
  if (e.request.mode === "navigate") {
    // Not a file being saved (/save/…): the browser takes that one itself.
    if (url.pathname !== "/") return;
    const opens = page(e.request);
    e.respondWith(opens.then((page) => page.answer));
    // To its end, also with the one before on screen meanwhile: stopped half way, that one would open again.
    e.waitUntil(opens.then((page) => page.kept));
  }
  // A built file's name changes with what is in it: the kept one is always right.
  else if (url.pathname.startsWith("/assets/") || url.pathname.startsWith("/icons/")) e.respondWith(file(e.request));
});

// The page as the PC gives it now, kept in place of the one before (src/remote/sync.ts).
self.addEventListener("message", (e) => {
  if (e.data !== "page") return;
  e.waitUntil(
    fetch("/", { cache: "no-store" })
      .then(keepPage)
      .catch(() => {})
      .then(() => e.ports[0]?.postMessage("kept")),
  );
});

self.addEventListener("push", (e) => {
  let said = {};
  try {
    said = e.data ? e.data.json() : {};
  } catch {
    // Not one of ours: a browser still wants something shown.
  }
  const waiting = Number(said.waiting) || 0;
  if (self.navigator.setAppBadge) void (waiting ? self.navigator.setAppBadge(waiting) : self.navigator.clearAppBadge()).catch(() => {});
  e.waitUntil(
    self.registration.showNotification(String(said.title || "Lumo"), {
      body: String(said.body || ""),
      tag: String(said.tag || "lumo"),
      icon: "/icons/icon-192.png",
      badge: "/icons/badge-96.png",
      data: { to: typeof said.to === "string" && said.to.startsWith("#/") ? said.to : "#/" },
    }),
  );
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const to = e.notification.data?.to || "#/";
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((open) => {
      const here = open[0];
      if (!here) return self.clients.openWindow(`/${to}`);
      here.postMessage({ to });
      return here.focus();
    }),
  );
});
