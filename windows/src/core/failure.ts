// Why an agent's turn stopped on an error, in words: on the error card
// (views/views.ts) and on the user's other devices (island/remote.ts).

import { toOneLine } from "./diff";
import { N_, t } from "../i18n/i18n";

/** Claude Code's StopFailure `error`, said plainly (code.claude.com/docs/en/hooks). */
const FAILURE_TEXT: Record<string, string> = {
  rate_limit: N_("Usage limit reached"),
  overloaded: N_("Claude's servers are overloaded"),
  authentication_failed: N_("Sign-in failed"),
  oauth_org_not_allowed: N_("Sign-in failed"),
  cloud_credential_error: N_("Sign-in failed"),
  account_on_hold: N_("The account is on hold"),
  billing_error: N_("A billing problem on the account"),
  invalid_request: N_("The request was refused"),
  model_not_found: N_("Model not found"),
  server_error: N_("Server error"),
  max_output_tokens: N_("The answer hit its length limit"),
};

/**
 * Why a turn stopped, for the error card: Claude Code's reason in words, with
 * its code beside it; else what it said about it; else what the agent sent.
 */
export function failureWords(failure: { code: string; details: string } | null | undefined): { text: string; code: string } | null {
  if (!failure) return null;
  const known = FAILURE_TEXT[failure.code];
  if (known) return { text: t(known), code: failure.code };
  const text = failure.details || toOneLine(failure.code);
  return text ? { text, code: "" } : null;
}
