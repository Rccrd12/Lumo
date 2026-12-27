// A photo waiting in the attachments is read by Mantissa while its question
// is still being typed (photos_ahead.rs): with an image encoder on the
// processor that takes 10 to 60 seconds, which the answer waited for.
//
// The chat says which pictures wait each time that changes; one taken out is
// no longer read. Nothing is said for any other provider, and Rust says
// nothing to a Mantissa that isn't on this computer or doesn't read ahead.

import { Bridge } from "./bridge";

/** The pictures a chat sends as they are (openai_compat.rs file_part). */
const READ_AHEAD = /\.(png|jpe?g|gif|webp)$/i;

/** The pictures last said to wait, one path a line. */
let said = "";

/** The pictures that would go to `provider` with the next question: the files and the screenshots waiting. */
export function picturesFor(provider: string, files: readonly { path: string }[], shots: readonly { path: string }[]): string[] {
  if (provider !== "mantissa") return [];
  return [...files, ...shots].map((f) => f.path).filter((p) => READ_AHEAD.test(p));
}

/** What waits now; said to Mantissa only when it changed. */
export function picturesWaiting(paths: string[]) {
  const now = paths.join("\n");
  if (now === said) return;
  said = now;
  void Bridge.mantissaPictures(paths, false);
}

/** The question takes them: they leave the attachments, and their reading goes on. */
export function picturesGo() {
  if (!said) return;
  said = "";
  void Bridge.mantissaPictures([], true);
}
