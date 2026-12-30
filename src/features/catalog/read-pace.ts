/**
 * How long the first reading still takes, from the pace of its own events (no Tauri/React import, so
 * `pnpm test` can run it under Node). Rounded to minutes, and calm: it goes down with the work and
 * only goes up again when the pace has really changed.
 */

/** Pages read (`posts`) of `total` at a moment (`at`, milliseconds). */
export interface PaceSample {
  at: number;
  posts: number;
  total: number;
}

/** The pace of the last events, about one a second. */
const KEPT = 20;
/** Fewer say too little about the pace. */
const NEEDED = 5;

/** `samples` with one more; the same count again says nothing new, and a smaller one or another total is a reading that began again. */
export function withSample(samples: readonly PaceSample[], sample: PaceSample): readonly PaceSample[] {
  const last = samples.at(-1);
  if (last === undefined || sample.total !== last.total || sample.posts < last.posts) return [sample];
  return sample.posts === last.posts ? samples : [...samples, sample].slice(-KEPT);
}

/** Seconds left; `null` = too early to say, or nothing moves. */
export function secondsLeft(samples: readonly PaceSample[]): number | null {
  const first = samples[0];
  const last = samples.at(-1);
  if (first === undefined || last === undefined || samples.length < NEEDED) return null;
  const read = last.posts - first.posts;
  if (read <= 0) return null;
  return (Math.max(0, last.total - last.posts) * (last.at - first.at)) / read / 1000;
}

/** Whole minutes to show after `shown` (0 = under a minute). */
export function calmMinutes(shown: number | null, seconds: number): number {
  const minutes = seconds < 60 ? 0 : Math.round(seconds / 60);
  return shown === null || minutes < shown || minutes > shown + 1 ? minutes : shown;
}
