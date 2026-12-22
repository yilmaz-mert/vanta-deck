/**
 * Which of the service's problems the page shows (0.2.2). Pure: tested in
 * `scripts/steady-problems.test.mjs`.
 *
 * Some problems come and go with every measurement: while a game runs, an
 * overlay or a monitoring program holds the hardware bus for a moment, and
 * the next second it is free. Drawn as they came, their strip opened and
 * closed above the cards every second and the whole page jumped up and down.
 * So a problem shows once it has lasted `SHOW_AFTER_MS` (gaps shorter than
 * `HIDE_AFTER_MS` do not start it anew) and goes once it has been gone for
 * `HIDE_AFTER_MS`. The critical temperature shows at once.
 */

export const SHOW_AFTER_MS = 3000;
export const HIDE_AFTER_MS = 6000;
/** One warns of danger; the other does not come and go, so it is not to push the page down later. */
const AT_ONCE: ReadonlySet<string> = new Set(["hardware.critical", "hardware.alreadyFixed"]);

export interface Seen<P extends { code: string }> {
  problem: P;
  /** First seen, gaps shorter than `HIDE_AFTER_MS` included. */
  since: number;
  /** Last seen. */
  last: number;
  present: boolean;
  shown: boolean;
}

export interface Steady<P extends { code: string }> {
  seen: Map<string, Seen<P>>;
  /** In the order the service gave them; the gone ones that still show after them. */
  shown: P[];
  /** Milliseconds until the answer can change by time alone; `null`: only a new measurement changes it. */
  wake: number | null;
}

export function steady<P extends { code: string }>(before: ReadonlyMap<string, Seen<P>>, current: readonly P[], now: number): Steady<P> {
  const seen = new Map<string, Seen<P>>();
  for (const problem of current) {
    const old = before.get(problem.code);
    const since = old === undefined ? now : old.since;
    const shown = (old?.shown ?? false) || AT_ONCE.has(problem.code) || now - since >= SHOW_AFTER_MS;
    seen.set(problem.code, { problem, since, last: now, present: true, shown });
  }
  for (const [code, old] of before) {
    if (seen.has(code) || now - old.last >= HIDE_AFTER_MS) continue;
    seen.set(code, { ...old, present: false });
  }
  let wake: number | null = null;
  const soonest = (at: number) => {
    const left = Math.max(0, at - now);
    wake = wake === null ? left : Math.min(wake, left);
  };
  for (const entry of seen.values()) {
    if (entry.present && !entry.shown) soonest(entry.since + SHOW_AFTER_MS);
    if (!entry.present) soonest(entry.last + HIDE_AFTER_MS);
  }
  const shown = [...seen.values()].filter((entry) => entry.shown).map((entry) => entry.problem);
  return { seen, shown, wake };
}
