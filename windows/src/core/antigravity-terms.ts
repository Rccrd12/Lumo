/**
 * Whether Lumo runs Antigravity CLI headless with the user's Google sign-in
 * (`agy -p`: the chats' names, the plan's usage, the voice's helper):
 * antigravity_cli.rs HEADLESS_WITH_ACCOUNT, off while Google's terms don't
 * allow it. Off, the island chat talks to agy over ACP and the page hides
 * what would need agy headless. Asked of Rust once; off until it answers.
 */
import { Bridge } from "./bridge";

let headless = false;
let asked: Promise<boolean> | null = null;

/** The answer so far: off until Rust said otherwise. */
export function agyHeadless(): boolean {
  return headless;
}

/** Asks Rust once, and keeps the answer. */
export function loadAgyHeadless(): Promise<boolean> {
  asked ??= Bridge.antigravityHeadless()
    .then((on) => setAgyHeadless(on === true))
    .catch(() => headless);
  return asked;
}

/** Keeps `on` as the answer (tests set it themselves). */
export function setAgyHeadless(on: boolean): boolean {
  headless = on;
  return on;
}

/**
 * The helper that takes what Gemini Live can't do: Antigravity CLI only
 * while Lumo may run it headless, Claude Code otherwise (live.rs Helper::of).
 */
export function liveHelperOf(picked: string | undefined): string | undefined {
  return picked === "antigravity-cli" && !headless ? "claude-code" : picked;
}
