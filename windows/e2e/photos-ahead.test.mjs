// A photo attached while Mantissa answers the chat is read by it before it is
// sent (photos_ahead.rs, core/photos-ahead.ts), against a Mantissa of the
// test's own on Lumo's port: told of the photo with the bytes its question
// carries later, told when it is taken out, and not when it was sent.

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { after, before } from "node:test";
import { deflateSync, crc32 } from "node:zlib";

import { Lumo } from "./lib/app.mjs";
import { sleep } from "./lib/driver.mjs";
import { flow, step } from "./lib/flow.mjs";

const G = "Mantissa";
const app = new Lumo("photos-ahead");
const d = app.d;

/** What Lumo asked of Mantissa, oldest first: { path, body }. */
const asked = [];
const json = (res, body) => {
  res.writeHead(200, { "Content-Type": "application/json" });
  res.end(JSON.stringify(body));
};
const mantissa = createServer((req, res) => {
  let text = "";
  req.on("data", (part) => (text += part));
  req.on("end", () => {
    const path = req.url.split("?")[0];
    if (req.method === "POST") asked.push({ path, body: JSON.parse(text || "{}") });
    if (path === "/health") return json(res, { status: "ok", model: "qwen4-35b-a3b", max_context: 32768, images: true, read_ahead: true });
    if (path === "/v1/models") return json(res, { object: "list", data: [{ id: "qwen4-35b-a3b", object: "model" }] });
    if (path === "/api/pictures") return json(res, { state: "reading" });
    if (path === "/v1/chat/completions") {
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      const piece = (delta, finish_reason = null) => `data: ${JSON.stringify({ choices: [{ index: 0, delta, finish_reason }] })}\n\n`;
      return res.end(`${piece({ role: "assistant", content: "A red square." })}${piece({}, "stop")}data: [DONE]\n\n`);
    }
    res.writeHead(404).end();
  });
});

before(async () => {
  await new Promise((ready, failed) => mantissa.once("error", failed).listen(18000, "127.0.0.1", ready));
  await app.launch({
    settings: {
      chatProvider: "mantissa",
      chatModels: { mantissa: "qwen4-35b-a3b" },
      mantissaDir: "C:\\lumo-e2e-no-mantissa",
      mantissaUrl: "http://127.0.0.1:18000",
      mantissaAutoStart: false,
    },
  });
});
after(async () => {
  await app.close();
  mantissa.closeAllConnections();
  mantissa.close();
});

/** A red square of 64 pixels, as a PNG. */
function png() {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const head = Buffer.from([0, 0, 0, 64, 0, 0, 0, 64, 8, 2, 0, 0, 0]);
  const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(64 * 3, Buffer.from([220, 30, 30]))]);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", head), chunk("IDAT", deflateSync(Buffer.concat(Array(64).fill(row)))), chunk("IEND", Buffer.alloc(0)),
  ]).toString("base64");
}
const PHOTO = png();

/** Ctrl+V of the photo in the chat's field, as the page gets it. */
const paste = () => d.js(`
  const bytes = Uint8Array.from(atob(arguments[0]), (c) => c.charCodeAt(0));
  const data = new DataTransfer();
  data.items.add(new File([bytes], "square.png", { type: "image/png" }));
  document.querySelector('.chat-input').dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));`, PHOTO);

const pictures = () => asked.filter((a) => a.path === "/api/pictures").map((a) => a.body);
async function until(what, ready, ms = 15_000) {
  const end = Date.now() + ms;
  while (!ready()) {
    if (Date.now() > end) throw new Error(`Mantissa wasn't told in ${ms} ms: ${what}. It was asked ${JSON.stringify(asked.map((a) => [a.path, Object.keys(a.body)]))}`);
    await sleep(100);
  }
}

flow(G, "A photo in the attachments is read by Mantissa before it is sent, and no longer once taken out", app, async () => {
  await app.open();
  await app.click(await d.visible(".home-field", 8_000, "the home's Ask me anything field"));
  const field = await d.visible(".chat-input", 5_000, "the chat's field");

  step("pastes a photo");
  await paste();
  await until("a photo was attached", () => pictures().length === 1);
  const [first] = pictures();
  assert.equal(first.url, `data:image/png;base64,${PHOTO}`, "the photo as it is");
  assert.ok(first.id);

  step("takes it out with its ×");
  await d.js("document.querySelector('.files-list .attach-remove').click();");
  await until("the photo was taken out", () => pictures().length === 2);
  assert.deepEqual(pictures()[1], { drop: [first.id] });

  step("pastes it again and sends it with a question");
  await paste();
  await until("the photo was attached again", () => pictures().length === 3);
  assert.notEqual(pictures()[2].id, first.id);
  await d.js("const f = arguments[0]; f.value = arguments[1]; f.dispatchEvent(new Event('input', { bubbles: true }));", d.ref(field), "What is it?");
  await app.click(await d.visible(".send-btn", 5_000, "the send button"));
  const question = () => asked.find((a) => a.path === "/v1/chat/completions" && JSON.stringify(a.body).includes(PHOTO));
  await until("the question with its photo", () => question() != null, 30_000);
  const content = question().body.messages.at(-1).content;
  assert.equal(content.find((p) => p.type === "image_url").image_url.url, pictures()[2].url, "the same bytes Mantissa read");
  await sleep(1_000);
  assert.equal(pictures().length, 3, "a photo that was sent is not taken back");
});
