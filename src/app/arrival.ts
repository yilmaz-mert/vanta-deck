/**
 * `main` coming up behind the opening animation. Rust starts it hidden with
 * `<html data-arriving="wait">` (content at opacity 0 on the theme's canvas);
 * when the splash makes way the content fades in, in the same moment.
 * `main_ready` waits for the first page's data (at most 1.5 s).
 */
import { mark, pageMarks } from "@/lib/page-marks";
import { events, ipc } from "@/lib/tauri";
import { useCloud } from "./cloud";
import { useLibrary } from "./library";

const FADE_MS = 240;
/** Rust shows the window after 5 s at the latest. */
const LONGEST_MS = 6000;
/** The first page waits no longer than this for its data. */
const DATA_MS = 1500;
/** Nor this for its fonts (bundled, so they are usually there at once). */
const FONTS_MS = 400;

/**
 * The fonts the first page uses: shown before them, its text would be drawn in the
 * fallback font and then jump to the real one (`font-display: swap`).
 */
function fontsSettled(): Promise<void> {
  return Promise.race([document.fonts.ready.then(() => undefined), new Promise<void>((resolve) => window.setTimeout(resolve, FONTS_MS))]);
}

/**
 * The overview's first look needs the library and the cloud status: before
 * them it would say "no games", "0" and "not connected", and a moment later
 * the truth. The page counts as ready once both have answered (or failed).
 * The log's `data` mark is set only then, not when the wait ran out.
 */
function dataSettled(): Promise<void> {
  const settled = () => useLibrary.getState().load !== "loading" && useCloud.getState().load !== "loading";
  if (settled()) {
    mark("data");
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    const offs: Array<() => void> = [];
    const done = () => {
      window.clearTimeout(timer);
      for (const off of offs) off();
      resolve();
    };
    const timer = window.setTimeout(done, DATA_MS);
    const check = () => {
      if (!settled()) return;
      mark("data");
      done();
    };
    offs.push(useLibrary.subscribe(check), useCloud.subscribe(check));
  });
}

let announced = false;

/** Once, as soon as the shell has rendered. */
export function announceMain(): void {
  if (announced) return;
  announced = true;
  const root = document.documentElement;
  const arrive = () => {
    if (root.dataset.arriving !== "wait") return;
    root.dataset.arriving = "now";
    window.setTimeout(() => delete root.dataset.arriving, FADE_MS);
  };
  window.setTimeout(arrive, LONGEST_MS);
  void events
    .onSplashOver(arrive)
    .then(dataSettled)
    .then(fontsSettled)
    .then(() => ipc.mainReady(pageMarks()))
    .then((waiting) => {
      // No splash, or a page loaded again long after it.
      if (!waiting) arrive();
    })
    .catch(arrive);
}
