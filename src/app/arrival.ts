/**
 * `main` coming up behind the opening animation. Rust starts it hidden with
 * `<html data-arriving="wait">` (content at opacity 0 on the theme's canvas);
 * when the splash makes way the content fades in, in the same moment.
 */
import { events, ipc } from "@/lib/tauri";

const FADE_MS = 240;
/** Rust shows the window after 5 s at the latest. */
const LONGEST_MS = 6000;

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
    .then(() => ipc.mainReady())
    .then((waiting) => {
      // No splash, or a page loaded again long after it.
      if (!waiting) arrive();
    })
    .catch(arrive);
}
