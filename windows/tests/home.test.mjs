// Tests for the new look's Home left-hand "In progress" list: active chats,
// GitHub CI / PRs / review requests, and active watches.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();

const { State, DEFAULT_SETTINGS } = await import("../src/core/state.ts");
const {
  buildHome, homeActiveChats, homeGitHubItems, homeInProgressCount,
} = await import("../src/views/home.ts");

function emptyActivities() {
  return {
    timers: [],
    media: null,
    calendar: { configured: false, events: [], link: "" },
    mail: { on: false, messages: [] },
  };
}

function resetState() {
  State.settings = { ...DEFAULT_SETTINGS };
  State.tasks = [
    {
      id: "integration_claude",
      name: "VS Code",
      color: "#F5F6F8",
      state: "idle",
      stepIndex: 0,
      steps: [],
      source: "claudeCode",
      isIntegration: true,
    },
    {
      id: "integration_github",
      name: "GitHub",
      color: "#F4505E",
      state: "idle",
      stepIndex: 0,
      steps: [],
      source: "n8n",
      isIntegration: true,
    },
  ];
  State.pendingApproval = null;
  State.approvalQueue = [];
  State.plans = [];
  State.activeChats = [];
  State.integrations = {};
  State.listening = [];
}

function makeHome(extra = {}) {
  const openedChats = [];
  const openedUrls = [];
  const openedSessions = [];
  const openedLists = [];
  const home = buildHome({
    openSession: (id) => openedSessions.push(id),
    openGitHubPRs: () => openedLists.push("myPRs"),
    openRequest: () => {},
    decide: () => {},
    openChat: () => {},
    openPlan: () => {},
    openChatPlan: (chatId) => openedChats.push(chatId),
    openUrl: (url) => openedUrls.push(url),
    makeTool: () => {},
    activityData: emptyActivities,
    activity: () => {},
    blip: () => {},
    ...extra,
  }, (task) => task.state === "working" || task.state === "thinking");
  return { home, openedChats, openedUrls, openedSessions, openedLists };
}

beforeEach(resetState);

test("home shows the empty box only when no session, chat, GitHub item or watch is active", () => {
  const { home } = makeHome();
  home.sync();
  assert.equal(homeInProgressCount(0), 0);
  const empty = home.el.querySelector(".home-empty");
  assert.ok(empty, "expected .home-empty when nothing is running");
  assert.match(empty.textContent, /Nothing running right now/);
});

test("active chats writing or thinking appear in Home In progress and open on click, deduplicated against plans", () => {
  const { home, openedChats } = makeHome();
  State.activeChats = [
    {
      chatId: "chat-1",
      who: "Unsloth Studio",
      color: "#34D399",
      title: "Spiegami le PR aperte",
      line: "Writes…",
    },
    {
      chatId: "chat-2",
      who: "Claude Code",
      color: "#E07950",
      title: "Refactor home view",
      line: "Reading home.ts",
    },
  ];
  // chat-2 also has an active AgentPlan: it should appear once (as its plan row), not twice.
  State.plans = [
    {
      key: "chat|chat-2",
      pillId: "chat",
      agent: "Claude Code",
      color: "#E07950",
      project: "Refactor home view",
      updatedAt: 100,
      steps: [
        { text: "Inspect home.ts", status: "done" },
        { text: "Wire active chats", status: "active" },
      ],
    },
  ];

  assert.equal(homeActiveChats().length, 1);
  assert.equal(homeActiveChats()[0].chatId, "chat-1");
  assert.equal(homeInProgressCount(0), 2);

  home.sync();
  assert.equal(home.el.querySelector(".home-empty"), null);
  const rows = home.el.find(".home-row");
  assert.equal(rows.length, 2);
  assert.match(rows[0].textContent, /Claude Code/);
  assert.match(rows[0].textContent, /Wire active chats/);
  assert.match(rows[1].textContent, /Unsloth Studio/);
  assert.match(rows[1].textContent, /Spiegami le PR aperte/);
  assert.match(rows[1].textContent, /Writes…/);

  rows[1].fire("click");
  assert.deepEqual(openedChats, ["chat-1"]);

  // When a chat finishes, its row stays briefly with "Done" (.home-line.ok).
  State.activeChats = [
    {
      chatId: "chat-1",
      who: "Unsloth Studio",
      color: "#34D399",
      title: "Spiegami le PR aperte",
      line: "Done",
      done: true,
    },
  ];
  State.plans = [];
  home.sync();
  const doneLine = home.el.querySelector(".ok");
  assert.ok(doneLine, "expected .home-line.ok when a chat just finished");
  assert.equal(doneLine.textContent, "Done");
});

test("GitHub CI runs, review requests, open PRs and watches populate Home In progress and open their links", () => {
  const { home, openedUrls, openedChats } = makeHome();
  State.integrations["integration_github"] = {
    configured: true,
    loaded: true,
    error: null,
    data: {
      pulse: {
        login: "Rccrd12",
        fetchedAt: Date.now(),
        mainCI: [
          { repo: "Rccrd12/Lumo", url: "https://github.com/Rccrd12/Lumo", branch: "main", ci: "pending", headSha: "abc" },
          { repo: "Rccrd12/GreenRepo", url: "https://github.com/Rccrd12/GreenRepo", branch: "main", ci: "success", headSha: "def" },
        ],
        toReview: [
          {
            id: "Rccrd12/Lumo#18",
            title: "Add Unsloth tools",
            url: "https://github.com/Rccrd12/Lumo/pull/18",
            repo: "Rccrd12/Lumo",
            number: 18,
            isDraft: false,
            ci: "success",
            review: "pending",
            headSha: "111",
          },
        ],
        myPRs: [
          {
            id: "Rccrd12/Lumo#21",
            title: "Improve Home box",
            url: "https://github.com/Rccrd12/Lumo/pull/21",
            repo: "Rccrd12/Lumo",
            number: 21,
            isDraft: false,
            ci: "failure",
            review: "pending",
            headSha: "222",
          },
        ],
      },
    },
  };
  State.listening = [
    {
      id: 1,
      source: "github.pr",
      repo: "Rccrd12/Lumo",
      number: 21,
      until: "green",
      task: "avvisami",
      chatId: "chat-watch",
      startedAt: Date.now(),
    },
  ];

  const ghItems = homeGitHubItems();
  // Green default-branch CI stays quiet; pending CI + 1 review PR + 1 open PR = 3 GitHub rows, plus 1 active watch = 4 rows.
  assert.equal(ghItems.length, 3);
  assert.equal(homeInProgressCount(0), 4);

  home.sync();
  assert.equal(home.el.querySelector(".home-empty"), null);
  const rows = home.el.find(".home-row");
  assert.equal(rows.length, 4);
  assert.match(rows[0].textContent, /Lumo \(main\)/);
  assert.match(rows[0].textContent, /Default branch CI · running/);
  assert.match(rows[1].textContent, /Lumo#18/);
  assert.match(rows[1].textContent, /To review/);
  assert.match(rows[2].textContent, /Lumo#21/);
  assert.match(rows[2].textContent, /Improve Home box/);
  assert.match(rows[3].textContent, /Listening/);

  rows[0].fire("click");
  rows[2].fire("click");
  rows[3].fire("click");
  assert.deepEqual(openedUrls, [
    "https://github.com/Rccrd12/Lumo/actions",
    "https://github.com/Rccrd12/Lumo/pull/21",
  ]);
  assert.deepEqual(openedChats, ["chat-watch"]);
});

test("my PRs that only wait (checks passed, no checks, draft) share one Home row; running and failing ones keep theirs", () => {
  const { home, openedUrls, openedSessions, openedLists } = makeHome();
  const pr = (repo, number, ci, isDraft = false) => ({
    id: `${repo}#${number}`,
    title: `PR ${number}`,
    url: `https://github.com/${repo}/pull/${number}`,
    repo,
    number,
    isDraft,
    ci,
    review: "pending",
    headSha: String(number),
  });
  const pulse = (myPRs) => ({
    configured: true,
    loaded: true,
    data: { pulse: { login: "Rccrd12", fetchedAt: 1, toReview: [], mainCI: [], myPRs } },
  });
  State.integrations["integration_github"] = pulse([
    pr("Rccrd12/Lumo", 160, "pending"),
    pr("Rccrd12/Lumo", 159, "success"),
    pr("Rccrd12/Easy-Uninstaller", 8, "unknown"),
    pr("Rccrd12/Easy-Uninstaller", 6, "unknown", true),
    pr("Rccrd12/Lumo", 150, "failure"),
  ]);

  // 1 failing + 1 running, each on its own row, then the 3 that wait in one.
  assert.equal(homeGitHubItems().length, 3);
  assert.equal(homeInProgressCount(0), 3);
  home.sync();
  const rows = home.el.find(".home-row");
  assert.equal(rows.length, 3);
  assert.match(rows[0].textContent, /Lumo#150/);
  assert.match(rows[0].textContent, /failing/);
  assert.match(rows[1].textContent, /Lumo#160/);
  assert.match(rows[1].textContent, /running/);
  assert.match(rows[2].textContent, /3 open PRs/);
  assert.match(rows[2].textContent, /Lumo#159 · Easy-Uninstaller#8 · Easy-Uninstaller#6/);
  assert.match(rows[2].textContent, /My PRs/);

  // The shared row opens the GitHub card's list of my PRs, not a pull request.
  rows[2].fire("click");
  assert.deepEqual(openedUrls, []);
  assert.deepEqual(openedSessions, []);
  assert.deepEqual(openedLists, ["myPRs"]);

  // A single PR that waits keeps its own row, as before.
  State.integrations["integration_github"] = pulse([
    pr("Rccrd12/Lumo", 160, "pending"),
    pr("Rccrd12/Lumo", 159, "success"),
  ]);
  home.sync();
  const two = home.el.find(".home-row");
  assert.equal(two.length, 2);
  assert.match(two[1].textContent, /Lumo#159/);
  assert.match(two[1].textContent, /passing/);
  assert.doesNotMatch(home.el.textContent, /open PR/);
});

test("the list is called In progress only while every session in it is at work", () => {
  const home = buildHome({
    openSession: () => {}, openGitHubPRs: () => {}, openRequest: () => {}, decide: () => {}, openChat: () => {},
    openPlan: () => {}, openChatPlan: () => {}, openUrl: () => {}, makeTool: () => {},
    activityData: emptyActivities, activity: () => {}, blip: () => {},
  }, (task) => task.id.startsWith("agent_"));
  const session = (id, state) => ({ id, name: id.slice(6), color: "#fff", state, stepIndex: 0, steps: ["Reads app.ts"], source: "agent", isIntegration: false });
  State.tasks = [session("agent_api", "working"), session("agent_web", "thinking")];
  home.sync();
  assert.match(home.el.textContent, /In progress/);
  assert.doesNotMatch(home.el.textContent, /Sessions/);

  State.tasks = [session("agent_api", "working"), { ...session("agent_web", "finished"), finalLine: "Tests green" }];
  home.sync();
  assert.match(home.el.textContent, /Sessions/);
  assert.doesNotMatch(home.el.textContent, /In progress/);
  assert.match(home.el.textContent, /Tests green/);
});

function homeWith(calendar, asked = []) {
  const home = buildHome({
    openSession: () => {}, openGitHubPRs: () => {}, openRequest: () => {}, decide: () => {}, openChat: () => {},
    openPlan: () => {}, openChatPlan: () => {}, openUrl: () => {}, makeTool: () => {},
    activityData: () => ({ ...emptyActivities(), calendar }), activity: (a) => asked.push(a), blip: () => {},
  }, () => false);
  home.sync();
  return home;
}

test("a calendar set up but never read stays on the home with why, and opens its Settings", () => {
  const asked = [];
  const home = homeWith({ configured: true, error: "The calendar address answered 404.", events: [] }, asked);
  const tiles = home.el.find(".home-tile");
  const cal = tiles.find((x) => /Calendar/.test(x.textContent));
  assert.ok(cal, "expected the calendar's tile");
  assert.match(cal.textContent, /Can't read it/);
  assert.match(cal.textContent, /answered 404/);
  cal.fire("click");
  assert.deepEqual(asked, [{ kind: "settings" }]);
});

test("no calendar address: no calendar tile; an empty calendar read fine says nothing is coming", () => {
  assert.ok(!homeWith({ configured: false, error: null, events: [] }).el.find(".home-tile").some((x) => /Calendar/.test(x.textContent)));
  const quiet = homeWith({ configured: true, error: null, events: [] }).el.find(".home-tile").find((x) => /Calendar/.test(x.textContent));
  assert.match(quiet.textContent, /Nothing in the next days/);
  assert.doesNotMatch(quiet.textContent, /Can't read it/);
});

test("the calendar's tile shows what is under way or coming, never yesterday's events", () => {
  const hour = 3_600_000;
  const now = Date.now();
  const ev = (title, start, end) => ({ title, start, end, allDay: false, location: "" });
  const cal = homeWith({
    configured: true, error: null,
    events: [
      // Yesterday's afternoon, read with the day before (the AI's calendar access sees it).
      ev("Algoritmi e strutture dati", now - 23 * hour, now - 21.5 * hour),
      ev("Elettromagnetismo", now - 21.5 * hour, now - 18.5 * hour),
      ev("Analisi matematica II", now - 2 * hour, now + hour),
      ev("Fisica", now + 20 * hour, now + 23 * hour),
    ],
  }).el.find(".home-tile").find((x) => /Analisi/.test(x.textContent));
  assert.ok(cal, "expected the event under way on the calendar's tile");
  assert.match(cal.textContent, /Fisica/);
  assert.doesNotMatch(cal.textContent, /Algoritmi|Elettromagnetismo/);
});

test("an event begun on an earlier day and still under way says its day, not a bare hour", async () => {
  const { eventWhen } = await import("../src/views/activities-view.ts");
  const now = new Date(2026, 10, 12, 13, 35).getTime();
  const ev = (start) => ({ title: "x", start, end: now + 3_600_000, allDay: false, location: "" });
  assert.doesNotMatch(eventWhen(ev(new Date(2026, 10, 11, 20, 0).getTime()), now, "en"), /^\d{1,2}:\d{2}/);
  assert.match(eventWhen(ev(new Date(2026, 10, 12, 11, 30).getTime()), now, "en"), /^11:30/);
});

test("a request one line can't say is opened from the home, never allowed there", () => {
  let opened = 0;
  const { home } = makeHome({ openRequest: () => opened++ });
  const buttons = (extra) => {
    State.pendingApproval = { requestId: "r1", sessionId: "s1", pillId: "integration_claude", tool: "Bash", command: "Bash · npm test", ...extra };
    home.sync();
    return home.el.find("BUTTON").filter((b) => b.classList.contains("home-btn"));
  };
  const words = (extra) => buttons(extra).map((b) => b.textContent);
  assert.deepEqual(words({}), ["N", "Y"]);
  for (const [what, extra] of Object.entries({
    email: { email: { from: "me@x.it", to: ["a@b.it"], cc: [], subject: "Hi", body: "Body", attachments: [] } },
    question: { questions: [{ question: "Which one?", options: [] }] },
    "changed email": { change: true, reason: "Moves it to the bin" },
    plan: { plan: [{ text: "First", status: "pending" }] },
    click: { computerAt: [10, 20] },
    "a local model's command": { terminal: { internet: true } },
    "cut short": { cut: true },
    unread: { unread: true },
  })) {
    assert.deepEqual(words(extra), ["Open"], what);
  }
  buttons({ cut: true })[0].fire("click");
  assert.equal(opened, 1);
  State.pendingApproval = null;
});
