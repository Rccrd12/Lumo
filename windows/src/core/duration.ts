// How long something has lasted, the same in every timer of the island: the
// seconds next to the dots (thinking, reading the prompt, starting a local
// server), the agents' rows, a project thread's time, a command's, computer
// use's recap, a local answer's details. Hours, minutes and seconds, each
// part once the one above it is there: "45 s", "4 min 34 s", "1 h 02 min 09 s".
// What ticks like a clock (a timer's countdown, computer use's plan) keeps
// its clock, "4:34".

import { N_, language, t } from "../i18n/i18n";

export const DURATION_TEXT = {
  seconds: N_("{seconds} s"),
  minutes: N_("{minutes} min {seconds} s"),
  hours: N_("{hours} h {minutes} min {seconds} s"),
};

const two = (n: number) => String(n).padStart(2, "0");

/**
 * `ms` in hours, minutes and seconds, the seconds cut down (a timer never
 * says a second it has not reached). With `tenthsUnder`, a time shorter than
 * that many seconds keeps a tenth: "1.2 s" (a command, a prompt read).
 */
export function durationText(ms: number, { tenthsUnder = 0 }: { tenthsUnder?: number } = {}): string {
  const secs = Math.max(0, Number.isFinite(ms) ? ms : 0) / 1000;
  if (secs < tenthsUnder) {
    const seconds = new Intl.NumberFormat(language(), { maximumFractionDigits: 1 }).format(Math.floor(secs * 10 + 1e-6) / 10);
    return t(DURATION_TEXT.seconds, { seconds });
  }
  const all = Math.floor(secs);
  if (all < 60) return t(DURATION_TEXT.seconds, { seconds: all });
  const hours = Math.floor(all / 3600);
  const minutes = Math.floor((all % 3600) / 60);
  const seconds = two(all % 60);
  return hours
    ? t(DURATION_TEXT.hours, { hours, minutes: two(minutes), seconds })
    : t(DURATION_TEXT.minutes, { minutes, seconds });
}
