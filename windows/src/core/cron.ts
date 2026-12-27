// The cron expressions of the tasks an agent runs on a timer (Antigravity
// CLI's `schedule`, Claude Code's CronCreate and /loop): how often one runs,
// and when it runs next, for the Agents card (views/agents-card.ts
// scheduleText). Pure: no DOM, the time passed in. Five fields (minute, hour,
// day of the month, month, day of the week), in the computer's own time, as
// the CLIs read them; what this can't read gives null, never a wrong time.

/**
 * The values a cron field names, between `min` and `max`: `*`, `*\/n`, `a`,
 * `a-b`, `a-b/n` and lists of them. `last`: the highest that can be named,
 * when it is past `max` (a week's 7).
 */
export function cronValues(field: string, min: number, max: number, last = max): number[] | null {
  const out = new Set<number>();
  for (const part of field.split(",")) {
    const m = /^(\*|(\d+)(?:-(\d+))?)(?:\/(\d+))?$/.exec(part.trim());
    if (!m) return null;
    const step = m[4] ? Number(m[4]) : 1;
    if (step < 1) return null;
    let from = min;
    let to = max;
    if (m[1] !== "*") {
      from = Number(m[2]);
      // "5/15" is 5, 20, 35, 50, as cron reads it.
      to = m[3] != null ? Number(m[3]) : m[4] ? Math.max(max, from) : from;
    }
    if (from < min || to > last || from > to) return null;
    for (let v = from; v <= to; v += step) out.add(v);
  }
  return [...out].sort((a, b) => a - b);
}

/** The days of the week a cron field names, 0 (Sunday) to 6; 7 is Sunday too, alone or at a range's end (`5-7`). */
export function cronWeekdays(field: string): number[] | null {
  const days = cronValues(field, 0, 6, 7);
  return days && [...new Set(days.map((d) => d % 7))].sort((a, b) => a - b);
}

/** Every `n` minutes, when the minutes of an hour are evenly spaced all round it (`*\/15`, `7,22,37,52`). */
export function everyMinutes(field: string): number | null {
  const v = cronValues(field, 0, 59);
  if (!v || v.length < 2) return null;
  const gap = v[1] - v[0];
  if (60 % gap !== 0 || v.length !== 60 / gap) return null;
  return v.every((x, i) => i === 0 || x - v[i - 1] === gap) ? gap : null;
}

/** Epoch ms of the first minute after `after` the expression matches, within two days; null past them or unread. */
export function nextRun(cron: string | undefined, after: number): number | null {
  const f = (cron ?? "").trim().split(/\s+/);
  if (f.length !== 5) return null;
  const minutes = cronValues(f[0], 0, 59);
  const hours = cronValues(f[1], 0, 23);
  const days = cronValues(f[2], 1, 31);
  const months = cronValues(f[3], 1, 12);
  const weekdays = cronWeekdays(f[4]);
  if (!minutes || !hours || !days || !months || !weekdays) return null;
  const d = new Date(after);
  d.setSeconds(0, 0);
  for (let i = 0; i < 2 * 24 * 60; i++) {
    d.setMinutes(d.getMinutes() + 1);
    // Both day fields named: either may match, as cron has it.
    const dayOk = f[2] !== "*" && f[4] !== "*"
      ? days.includes(d.getDate()) || weekdays.includes(d.getDay())
      : days.includes(d.getDate()) && weekdays.includes(d.getDay());
    if (minutes.includes(d.getMinutes()) && hours.includes(d.getHours()) && dayOk && months.includes(d.getMonth() + 1)) return d.getTime();
  }
  return null;
}
