// WebView2 as Windows Sandbox has it: its files on the disk, the registry
// naming a version that isn't there. WebView2's own loader then finds nothing;
// Lumo looks on the disk (src-tauri/src/webview_runtime.rs) and starts.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after } from "node:test";

import { Lumo } from "./lib/app.mjs";
import { flow, keepShot, step } from "./lib/flow.mjs";

const RUNTIME = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const EDGE_UPDATE = "HKLM\\SOFTWARE\\Microsoft\\EdgeUpdate";
// What the installers read, and what the loader opens.
const PV = [`${EDGE_UPDATE}\\Clients\\${RUNTIME}`, "pv"];
const FOLDER = [`${EDGE_UPDATE}\\ClientState\\${RUNTIME}`, "EBWebView"];

function reg(...args) {
  const run = spawnSync("reg", [...args, "/reg:32"], { encoding: "utf8" });
  assert.equal(run.status, 0, `reg ${args.join(" ")}: ${run.stderr}`);
  return run.stdout;
}
const read = ([key, name]) => reg("query", key, "/v", name).match(/REG_SZ\s+(.+?)\s*$/m)[1];
const write = ([key, name], value) => reg("add", key, "/v", name, "/t", "REG_SZ", "/d", value, "/f");

const app = new Lumo("webview-runtime");
let real = null;
after(async () => {
  if (real) {
    write(PV, real.pv);
    write(FOLDER, real.folder);
  }
  await app.close();
});

// It changes the machine's own registry: on the CI machine only.
if (process.env.GITHUB_ACTIONS === "true") {
  flow("WebView2", "The registry names a version that isn't on the disk: Lumo starts with the one that is", app, async () => {
    real = { pv: read(PV), folder: read(FOLDER) };
    step(`the registry: ${real.pv}, ${real.folder}`);
    const gone = "100.0.1185.36";
    write(PV, gone);
    write(FOLDER, real.folder.replace(/[^\\]+$/, gone));
    step(`now it says ${read(FOLDER)}`);

    await app.launch();
    await app.open();
    keepShot("webview2 not where the registry says");
    const log = readFileSync(join(app.profile, "local", "com.rccrd12.lumo", "lumo.log"), "utf8");
    const line = log.split("\n").find((l) => l.includes("webview2:"));
    step(`lumo.log: ${line ?? "(nothing about WebView2)"}`);
    assert.match(line ?? "", /not where the registry says, using \d+\./, "the loader had to fail by itself first");
  });
}
