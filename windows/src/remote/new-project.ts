// New project from a device: what the form on the PC asks (views/projects.ts),
// but for its folder, since a device never says where something is on the PC,
// and for its icon. It ends in the coordinator's chat, where the work is asked.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { newMember, type RemoteModel, type RemoteNewProject, type RemoteRepos } from "../core/remote";
import { GOAL_MAX } from "../core/orchestra-bridge";
import { ORCHESTRA_STRINGS as S } from "../views/orchestra-strings";
import { t } from "../i18n/i18n";
import { ask } from "./link";
import { pickModel } from "./models";
import { dot, icon, sheet, toast, whyOf } from "./ui";

/** The most characters a project's name holds (orchestra.rs TITLE_MAX). */
const NAME_MAX = 60;
/** The most repositories (orchestra.rs repos_of). */
const REPOS_MAX = 8;
/** GitHub answers page by page. */
const REPOS_MS = 40_000;
/** The rows of the repositories' list: the others are found by typing. */
const REPOS_SHOWN = 60;

interface Draft {
  title: string;
  goal: string;
  coordinator: RemoteModel | null;
  thread: RemoteModel | null;
  repos: string[];
}
const blank = (): Draft => ({ title: "", goal: "", coordinator: null, thread: null, repos: [] });
/** What was written stays when the panel is closed, by a tap beside it too, until the project is made. */
let draft = blank();

/** One of the form's choices: what it is, and what is picked. */
function choice(name: string, open: () => void) {
  const says = h("small");
  const mark = h("i", { class: "rm-choice-dot", hidden: true });
  const el = h("button", { type: "button", class: "rm-option rm-set", onclick: open }, h("span", {}, h("b", { text: name }), h("span", { class: "rm-set-now" }, mark, says)), icon.next()) as HTMLButtonElement;
  return {
    el,
    draw(text: string, color = "") {
      says.textContent = text;
      mark.hidden = !color;
      mark.replaceChildren(...(color ? [dot(color)] : []));
    },
  };
}

export function newProject(go: (to: string) => void) {
  const name = h("input", { type: "text", class: "rm-name-in", maxlength: String(NAME_MAX), enterkeyhint: "next", autocomplete: "off", placeholder: t(S.namePlaceholder), "aria-label": t(S.namePlaceholder) }) as HTMLInputElement;
  const goal = h("textarea", { class: "rm-name-in rm-goal", rows: 3, maxlength: String(GOAL_MAX), placeholder: t(S.goalQuestion), "aria-label": t(S.goalQuestion) }) as HTMLTextAreaElement;
  const yes = h("button", { type: "submit", class: "rm-bt yes", text: t(S.create) }) as HTMLButtonElement;
  let start: RemoteNewProject | null = null;
  let making = false;

  const model = (role: "coordinator" | "thread") => pickModel(draft[role] ?? start?.[role] ?? null, newMember(role), (m) => {
    draft[role] = m;
    draw();
  });
  const coordinator = choice(t(S.coordinator), () => model("coordinator"));
  const thread = choice(t(S.threads), () => model("thread"));
  const repos = choice(t(S.environment), () => pickRepos(draw));
  const form = h("form", { class: "rm-name rm-new-project" }, name, goal, h("div", { class: "rm-options" }, coordinator.el, thread.el, repos.el), yes);
  const { close } = sheet(t(S.newProject), form);

  function draw() {
    const says = (m: RemoteModel | null | undefined) => (m ? [m.name, m.effortName].filter(Boolean).join(" · ") : t("Loading models…"));
    const [lead, rest] = [draft.coordinator ?? start?.coordinator, draft.thread ?? start?.thread];
    coordinator.draw(says(lead), lead?.color);
    // One session of Antigravity CLI leads and carries out: no threads' model to pick.
    const led = start?.led === true && lead?.provider === "antigravity-cli";
    thread.el.disabled = led || !start;
    coordinator.el.disabled = !start;
    if (led) thread.draw(t(S.agyExecutor));
    else thread.draw(says(rest), rest?.color);
    repos.el.disabled = !start?.github;
    repos.draw(start && !start.github ? t(S.connectGithub) : draft.repos.join(", ") || t(S.environmentNote));
    yes.disabled = making || !start || !name.value.trim();
  }

  name.value = draft.title;
  goal.value = draft.goal;
  name.addEventListener("input", () => {
    draft.title = name.value;
    draw();
  });
  goal.addEventListener("input", () => (draft.goal = goal.value));
  // Enter goes on to the goal: the project is made from its button alone.
  name.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing) return;
    e.preventDefault();
    goal.focus();
  });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (yes.disabled) return;
    making = true;
    draw();
    const { title, goal: wants, repos: chosen } = draft;
    const pick = (m: RemoteModel | null) => (m ? { provider: m.provider, model: m.model, effort: m.effort ?? "" } : null);
    try {
      const { chat } = await ask<{ chat: string }>("create", { title: title.trim(), goal: wants.trim(), repos: chosen, coordinator: pick(draft.coordinator), thread: pick(draft.thread) });
      draft = blank();
      close();
      go(`#/chat/${encodeURIComponent(chat)}`);
    } catch (err) {
      making = false;
      draw();
      toast(whyOf(err));
    }
  });

  async function begin() {
    try {
      start = await ask<RemoteNewProject>("project", {});
    } catch (err) {
      close();
      return toast(whyOf(err));
    }
    draw();
  }
  draw();
  void begin();
  // Within the tap: iOS brings the keyboard up only then.
  name.focus();
}

/** The user's GitHub repositories, by name: a tap puts one in the project, or takes it out. */
function pickRepos(changed: () => void) {
  const words = h("input", { type: "search", class: "rm-name-in", enterkeyhint: "search", autocomplete: "off", placeholder: t(S.searchRepos), "aria-label": t(S.searchRepos) }) as HTMLInputElement;
  const list = h("div", { class: "rm-options" });
  sheet(t(S.environment), h("div", { class: "rm-models rm-repos" }, words, list), t("Done"));
  let all: RemoteRepos["repos"] | null = null;
  const say = (text: string, again?: () => void) => {
    list.replaceChildren(h("p", { class: "rm-empty", text }), ...(again ? [h("button", { type: "button", class: "rm-option more", text: t("Try again"), onclick: again })] : []));
  };
  function draw() {
    if (!all) return;
    const looked = words.value.trim().toLowerCase();
    // Those already in come first, whatever is looked for.
    const rows = [...all.filter((r) => draft.repos.includes(r.name)), ...all.filter((r) => !draft.repos.includes(r.name) && r.name.toLowerCase().includes(looked))].slice(0, REPOS_SHOWN);
    if (!rows.length) return say(t(S.noRepos));
    list.replaceChildren(...rows.map((r) => {
      const on = draft.repos.includes(r.name);
      const el = h("button", { type: "button", class: on ? "rm-option on" : "rm-option", role: "checkbox", "aria-checked": String(on) },
        h("span", {}, h("b", { text: r.name }), r.private ? h("small", { text: t(S.privateRepo) }) : null), h("i", { class: "rm-tick" }, svg(ICONS.check, 14, { stroke: 3 }))) as HTMLButtonElement;
      el.disabled = !on && draft.repos.length >= REPOS_MAX;
      el.addEventListener("click", () => {
        draft.repos = on ? draft.repos.filter((x) => x !== r.name) : [...draft.repos, r.name];
        changed();
        draw();
      });
      return el;
    }));
  }
  async function load() {
    say(t("Loading…"));
    try {
      all = (await ask<RemoteRepos>("repos", {}, REPOS_MS)).repos;
      draw();
    } catch (err) {
      say(whyOf(err), () => void load());
    }
  }
  words.addEventListener("input", draw);
  void load();
}
