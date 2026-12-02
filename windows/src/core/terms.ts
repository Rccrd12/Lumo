/**
 * What Lumo keeps off while the provider's terms don't allow it, the code kept
 * whole behind a switch in Rust to turn back on if they do:
 *
 * - `agyHeadless`: Lumo runs Antigravity CLI headless with the user's Google
 *   sign-in (`agy -p`: the chat, the plan's usage, the voice's helper, a
 *   project's threads), as Google's terms allow since December 1, 2026:
 *   antigravity_cli.rs HEADLESS_WITH_ACCOUNT. The chat's name comes in agy's
 *   first answer either way. Off, the island chat talks to agy over ACP and
 *   the page hides the rest.
 * - `claudeToken`: Lumo reads Claude Code's sign-in to ask Anthropic for the
 *   plan's usage (Settings → Agents → Ask Anthropic): plan_usage.rs
 *   READ_CLAUDE_TOKEN. Off, the option is hidden and never asks.
 *
 * Asked of Rust once; both off until it answers.
 */
import { Bridge } from "./bridge";

let headless = false;
let token = false;
let asked: Promise<void> | null = null;

/** The answer so far: off until Rust said otherwise. */
export function agyHeadless(): boolean {
  return headless;
}

/** Lumo may read Claude Code's sign-in for the plan's usage: off until Rust said otherwise. */
export function claudeToken(): boolean {
  return token;
}

/** Asks Rust once, and keeps the answers. */
export function loadTerms(): Promise<void> {
  asked ??= Promise.all([
    Bridge.antigravityHeadless().then((on) => setAgyHeadless(on === true)).catch(() => headless),
    Bridge.claudeTokenAllowed().then((on) => setClaudeToken(on === true)).catch(() => token),
  ]).then(() => undefined);
  return asked;
}

/** Keeps `on` as the answer (tests set it themselves). */
export function setAgyHeadless(on: boolean): boolean {
  headless = on;
  return on;
}

/** Keeps `on` as the answer (tests set it themselves). */
export function setClaudeToken(on: boolean): boolean {
  token = on;
  return on;
}

/** Settings → Ask Anthropic, as it counts: on, and allowed. */
export function askAnthropicOn(settings: { planUsageOnline?: boolean }): boolean {
  return settings.planUsageOnline === true && token;
}

/**
 * The helper that takes what Gemini Live can't do: Antigravity CLI only
 * while Lumo may run it headless, Claude Code otherwise (live.rs Helper::of).
 */
export function liveHelperOf(picked: string | undefined): string | undefined {
  return picked === "antigravity-cli" && !headless ? "claude-code" : picked;
}
