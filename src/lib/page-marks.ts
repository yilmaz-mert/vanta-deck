/**
 * When this page's first drawing got where, for the app's log: sent with
 * `main_ready` and `tray_widget_ready`. Milliseconds since the page began
 * (`performance.now()`), never a clock time, a name or a path. A moment that
 * did not come is left out; Rust takes whatever arrives.
 *
 * No React, no Tauri: `scripts/page-marks.test.mjs` imports this file.
 */
import type { PageMarks } from "./tauri";

/** Its script ran, its interface was in the page, everything it asks for was answered. */
type Moment = Exclude<keyof PageMarks, "sent">;

const reached: Partial<Record<Moment, number>> = {};

/** Only the first time counts. */
export function mark(moment: Moment): void {
  reached[moment] ??= performance.now();
}

/** What to send: the moments so far, and now. */
export function pageMarks(): PageMarks {
  return { ...reached, sent: performance.now() };
}
