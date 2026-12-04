// The home's Music tile (views/home.ts, island/activities.ts): with nothing
// playing it opens the music app installed, or a menu of them; playing, it
// shows the player's own icon.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();

const { buildHome } = await import("../src/views/home.ts");
const { musicChoice } = await import("../src/island/activities.ts");

function homeWith(media, musicApps, asked = []) {
  const home = buildHome({
    openSession: () => {}, openGitHubPRs: () => {}, openRequest: () => {}, decide: () => {}, openChat: () => {},
    openPlan: () => {}, openChatPlan: () => {}, openUrl: () => {}, makeTool: () => {},
    activityData: () => ({
      timers: [], media, musicApps,
      calendar: { configured: false, events: [], link: "" }, mail: { on: false, messages: [] },
    }),
    activity: (a) => asked.push(a), blip: () => {},
  }, () => false);
  home.sync();
  return home.el.find(".home-tile").find((x) => /Music|Spotify/.test(x.textContent));
}

const spotify = { id: "Spotify.exe", name: "Spotify", icon: "data:image/png;base64,AA==" };
const apple = { id: "AppleInc.AppleMusicWin_nzyj5cx40ttak!App", name: "Apple Music", icon: "" };

test("nothing playing: a click on the Music tile asks for the music app, under the tile", () => {
  const asked = [];
  const tile = homeWith(null, [spotify], asked);
  assert.match(tile.textContent, /Nothing playing/);
  assert.equal(tile.getAttribute("title"), "Open Spotify");
  tile.fire("click");
  assert.equal(asked.length, 1);
  assert.equal(asked[0].kind, "musicApp");
  assert.equal(typeof asked[0].x, "number");
  assert.equal(homeWith(null, [spotify, apple]).getAttribute("title"), "Choose a music app");
  assert.equal(homeWith(null, []).getAttribute("title"), "Play");
});

test("one music app opens, several make a menu, none plays the last player", () => {
  assert.deepEqual(musicChoice([spotify]), { kind: "open", app: spotify });
  assert.deepEqual(musicChoice([apple, spotify]), { kind: "menu", apps: [apple, spotify] });
  assert.deepEqual(musicChoice([]), { kind: "toggle" });
});

test("playing: the player's own icon, the green dot where it has none", () => {
  const playing = { title: "Midnight City", artist: "M83", app: "Spotify", playing: true };
  const withIcon = homeWith({ ...playing, icon: spotify.icon }, []);
  const img = withIcon.find(".tile-app-icon")[0];
  assert.ok(img, "expected the player's icon");
  assert.equal(img.getAttribute("src"), spotify.icon);
  const without = homeWith({ ...playing, icon: "" }, []);
  assert.equal(without.find(".tile-app-icon").length, 0);
  assert.match(without.textContent, /Spotify/);
});
