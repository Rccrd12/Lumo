// The line a tool call of a session makes in the island's steps and on the
// closed island: what it does, in words, and what it does it on
// ("Runs · npm test", "Reads · main.ts", "Uses github · create issue").
// Every agent names its tools its own way (Claude Code's `Bash`, Copilot's
// `bash`, Codex's `shell`, Antigravity's `run_command`): they all read alike.

import { clipUnits } from "./clip";
import { N_, t } from "../i18n/i18n";

const LABEL = {
  runs: N_("Runs"),
  reads: N_("Reads"),
  writes: N_("Writes"),
  edits: N_("Edits"),
  searches: N_("Searches"),
  web: N_("Searches the web"),
  fetches: N_("Fetches"),
  tasks: N_("Tasks"),
  agent: N_("Agent"),
  lists: N_("Lists"),
  notebook: N_("Notebook"),
  /** A tool of an MCP server: `mcp__github__create_issue` → "Uses github · create issue". */
  mcp: N_("Uses {server}"),
};

/** Each tool's label, by its name in lower case (Claude Code's, Antigravity's and the other agents' common names). */
const TOOL_LABELS: Record<string, string> = {
  bash: LABEL.runs, powershell: LABEL.runs, shell: LABEL.runs, run_command: LABEL.runs, run_shell_command: LABEL.runs,
  exec: LABEL.runs, exec_command: LABEL.runs, local_shell: LABEL.runs, terminal: LABEL.runs,
  read: LABEL.reads, read_file: LABEL.reads, view: LABEL.reads, view_file: LABEL.reads, notebookread: LABEL.reads,
  write: LABEL.writes, write_file: LABEL.writes, write_to_file: LABEL.writes, create: LABEL.writes, create_file: LABEL.writes,
  edit: LABEL.edits, multiedit: LABEL.edits, edit_file: LABEL.edits, replace: LABEL.edits, replace_file_content: LABEL.edits,
  multi_replace_file_content: LABEL.edits, str_replace: LABEL.edits, str_replace_editor: LABEL.edits, apply_patch: LABEL.edits,
  glob: LABEL.searches, grep: LABEL.searches, grep_search: LABEL.searches, find_by_name: LABEL.searches,
  search_files: LABEL.searches, find_files: LABEL.searches, codebase_search: LABEL.searches,
  websearch: LABEL.web, web_search: LABEL.web, search_web: LABEL.web, google_web_search: LABEL.web,
  webfetch: LABEL.fetches, web_fetch: LABEL.fetches, fetch: LABEL.fetches, read_url_content: LABEL.fetches,
  todowrite: LABEL.tasks, task: LABEL.agent, ls: LABEL.lists, list_dir: LABEL.lists, list_directory: LABEL.lists,
  notebookedit: LABEL.notebook,
};

/** Fields that name a file, as each agent calls them (Antigravity's `TargetFile`, `AbsolutePath`…). */
const PATH_FIELDS = ["path", "file_path", "filePath", "TargetFile", "AbsolutePath", "Path"];

/** Longest command or query a step shows; the rest is "…". */
const MAX_SHOWN = 60;

/** `text` cut to `max` units, with "…" when something was cut. */
export function clipped(text: string, max: number): string {
  return text.length <= max ? text : `${clipUnits(text, max - 1).trimEnd()}…`;
}

/** The last part of a path, Windows' or not. */
export function lastPathComponent(p: string): string {
  const cleaned = p.replace(/[\\/]+$/, "");
  const idx = Math.max(cleaned.lastIndexOf("\\"), cleaned.lastIndexOf("/"));
  return idx >= 0 ? cleaned.slice(idx + 1) : cleaned;
}

/** A `cd <folder>` the command starts with, and what joins it to the rest (`;`, `&&`, a new line). */
const LEADING_CD = /^\s*(?:cd|Set-Location|sl|pushd)(?:\s+\/d)?\s+(?:"[^"]*"|'[^']*'|[^\s;&|]+)\s*(?:&&|;|\r?\n)\s*/i;

/**
 * What a command does, without the `cd <folder> &&` it often starts with:
 * where it runs is the session's folder, already said, and the folder pushed
 * the command itself out of sight ("cd /c/Users/genti/maya-qwen4-scripts; ca").
 * On one line.
 */
export function commandShown(command: string): string {
  let rest = command.trim();
  for (let cd = LEADING_CD.exec(rest); cd && cd[0].length < rest.length; cd = LEADING_CD.exec(rest)) rest = rest.slice(cd[0].length);
  return rest.replace(/\s+/g, " ").trim();
}

/**
 * A command given as a list (Codex: `["bash", "-lc", "npm test"]`): the script
 * a shell is asked to run, else the words joined. Null for anything else.
 */
function commandOfList(value: unknown): string | null {
  if (!Array.isArray(value) || !value.length || !value.every((v) => typeof v === "string")) return null;
  const words = value as string[];
  const flag = words.findIndex((w) => /^(-l?c|\/c|-command)$/i.test(w));
  return flag >= 0 && flag < words.length - 1 ? words.slice(flag + 1).join(" ") : words.join(" ");
}

/** An MCP server's tool, as Claude Code names it: its server and its own name. */
export function mcpTool(tool: string): { server: string; name: string } | null {
  const m = /^mcp__(.+?)__(.+)$/.exec(tool);
  return m ? { server: m[1], name: m[2].replace(/[_-]+/g, " ").trim() } : null;
}

/** The step a tool call shows, in the interface language. */
export function stepLabel(tool: string, input: Record<string, unknown>): string {
  const mcp = mcpTool(tool);
  if (mcp) return mcp.name ? `${t(LABEL.mcp, { server: mcp.server })} · ${mcp.name}` : t(LABEL.mcp, { server: mcp.server });
  const known = Object.hasOwn(TOOL_LABELS, tool.toLowerCase()) ? TOOL_LABELS[tool.toLowerCase()] : null;
  const label = known ? t(known) : tool;
  const str = (k: string) => (typeof input[k] === "string" && (input[k] as string).trim() ? (input[k] as string) : null);
  const cmd = str("command") ?? commandOfList(input.command) ?? str("cmd");
  if (cmd) {
    const shown = commandShown(cmd);
    return shown ? `${label} · ${clipped(shown, MAX_SHOWN)}` : label;
  }
  for (const field of PATH_FIELDS) {
    const path = str(field);
    if (path) return `${label} · ${lastPathComponent(path)}`;
  }
  const query = str("query") ?? str("pattern") ?? str("url");
  if (query) return `${label} · ${clipped(query.replace(/\s+/g, " ").trim(), MAX_SHOWN)}`;
  return label;
}
