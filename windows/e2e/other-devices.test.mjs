// Lumo from another device (Settings → Other devices): the page this PC
// serves, asked for as a browser would. Connected with the number Settings
// shows, a device sees an agent's request, answers it, and is let in no more
// once disconnected.

import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before } from "node:test";

import { Lumo } from "./lib/app.mjs";
import { sleep } from "./lib/driver.mjs";
import { flow, step } from "./lib/flow.mjs";
import { behavior } from "./lib/hook.mjs";

const G = "Other devices";
const PORT = 4870;
const PAGE = `http://127.0.0.1:${PORT}`;
const app = new Lumo("other-devices");
const d = app.d;

before(() => app.launch({ settings: { remoteOn: true, remotePort: PORT, remoteAwake: false } }));
after(() => app.close());

let cookie = "";
async function get(path) {
  return fetch(`${PAGE}${path}`, { headers: { Cookie: cookie } });
}
async function post(path, body) {
  const answer = await fetch(`${PAGE}/api/${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Origin: PAGE, Cookie: cookie },
    body: JSON.stringify(body),
  });
  return { status: answer.status, said: await answer.json(), cookie: answer.headers.get("set-cookie") };
}

/** The stream of a page: `next(name, fits)` waits for an event. */
async function page() {
  const over = new AbortController();
  const answer = await fetch(`${PAGE}/api/events`, { headers: { Cookie: cookie }, signal: over.signal });
  assert.equal(answer.status, 200);
  const reader = answer.body.pipeThrough(new TextDecoderStream()).getReader();
  let text = "";
  let closed = false;
  return {
    async next(names, fits = () => true, ms = 15_000) {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        for (let cut; (cut = text.indexOf("\n\n")) >= 0; ) {
          const piece = text.slice(0, cut);
          text = text.slice(cut + 2);
          const name = /^event: (.*)$/m.exec(piece)?.[1];
          const data = JSON.parse(/^data: (.*)$/m.exec(piece)?.[1] ?? "null");
          if (names.includes(name) && fits(data)) return data;
        }
        const read = await Promise.race([reader.read(), sleep(Math.max(1, end - Date.now()))]);
        if (read?.done) throw new Error("the stream closed");
        text += read?.value ?? "";
      }
      throw new Error(`no ${names.join(" or ")} event in ${ms} ms`);
    },
    /** Whether the PC closed it. */
    async gone(ms = 5_000) {
      const end = Date.now() + ms;
      while (!closed && Date.now() < end) closed = (await Promise.race([reader.read(), sleep(ms)]).catch(() => ({ done: true })))?.done === true;
      return closed;
    },
    close: () => over.abort(),
  };
}

let settings;

flow(G, "A device gets in with the number Settings shows, and only with it", app, async () => {
  step("the page, before connecting");
  let up = null;
  for (let i = 0; !up && i < 50; i++) {
    up = await get("/api/hello").catch(() => null);
    if (!up) await sleep(200);
  }
  assert.ok(up, "nothing answers on the port");
  assert.equal((await up.json()).paired, false);
  assert.match(await (await get("/")).text(), /<title>Lumo<\/title>/);
  assert.equal((await get("/api/events")).status, 401);
  assert.equal((await get("/settings.html")).status, 404);

  step("Settings → Other devices");
  await d.js(`localStorage.setItem("lumo.settings.page", "devices"); window.__TAURI_INTERNALS__.invoke("open_settings_window"); return true;`);
  for (let i = 0; !settings; i++) {
    if (i > 50) throw new Error("the Settings window did not come up");
    await sleep(200);
    settings = (await d.windows()).settings;
  }
  await d.switchTo(settings);
  await d.until("return (document.querySelector('.device-digits')?.textContent ?? '').length === 6", 20_000, "the number");
  const digits = await d.js("return document.querySelector('.device-digits').textContent");
  const wrong = await post("pair", { code: digits === "000000" ? "111111" : "000000", name: "e2e phone" });
  assert.equal(wrong.status, 403);

  const right = await post("pair", { code: digits, name: "e2e phone" });
  assert.equal(right.status, 200);
  cookie = right.cookie.split(";")[0];
  assert.equal((await (await get("/api/hello")).json()).paired, true);
  await d.until("return [...document.querySelectorAll('.devices-section .setting-label')].some((e) => e.textContent === 'e2e phone')", 10_000, "the device in Settings");
});

flow(G, "Allow tapped on a device reaches Claude Code", app, async () => {
  const open = await page();
  // The island may still be starting: then "wait" comes first.
  await open.next(["whole"], () => true, 30_000);
  const agent = app.agent("device-allow");
  await agent.start();
  const req = agent.permission("Bash", { command: "npm test", description: "Run the tests" });
  try {
    const home = await open.next(["home"], (h) => h.requests.some((r) => r.command === "npm test"));
    const asked = home.requests.find((r) => r.command === "npm test");
    step(`the device is shown: ${JSON.stringify(asked).slice(0, 200)}`);
    assert.equal(req.settled, false);
    const { status, said } = await post("decide", { request: asked.id, decision: "allow" });
    assert.equal(status, 200, JSON.stringify(said));
    assert.equal(behavior(await req.result(5_000)), "allow");
    await open.next(["home"], (h) => !h.requests.length);
    step("the same tap again finds nothing to answer");
    assert.equal((await post("decide", { request: asked.id, decision: "allow" })).status, 409);
  } finally {
    req.kill();
    open.close();
  }
});

flow(G, "A photo from a device lands in Lumo's own folder, and goes when it is taken off", app, async () => {
  const bytes = Buffer.alloc(700_000, "photo");
  const upload = (as) => fetch(`${PAGE}/api/file?name=${encodeURIComponent("..\\my photo.jpg")}`, { method: "POST", headers: { Origin: PAGE, Cookie: as }, body: bytes });
  assert.equal((await upload("lumo=nobody")).status, 401);
  const answer = await upload(cookie);
  assert.equal(answer.status, 200);
  const { file, name } = await answer.json();
  assert.equal(name, "my photo.jpg");
  const kept = () => readdirSync(join(app.profile, "local"), { recursive: true }).map(String).filter((p) => p.endsWith("my photo.jpg"));
  step(`on the PC: ${kept().join(", ")}`);
  assert.equal(kept().length, 1);
  assert.ok(readFileSync(join(app.profile, "local", kept()[0])).equals(bytes));
  assert.equal((await post("discard", { file })).status, 200);
  for (let i = 0; kept().length && i < 25; i++) await sleep(200);
  assert.deepEqual(kept(), []);
});

flow(G, "Disconnect in Settings closes the device's page and lets it in no more", app, async () => {
  const open = await page();
  await open.next(["whole"]);
  await d.switchTo(settings);
  await d.js("document.querySelector('.devices-section .setting-control button.danger').click(); return true;");
  assert.equal(await open.gone(), true);
  assert.equal((await post("send", { text: "Hi" })).status, 401);
  assert.equal((await (await get("/api/hello")).json()).paired, false);
  await d.switchTo(app.handles.island);
});
