/**
 * Entry of the `splash` window (`splash.html`): its own small page that renders
 * nothing with React, so it is drawn while `main` is still loading behind it. Rust
 * (`core::splash`) decides when it ends; this page only says that its first
 * frame is there and that the animation has played.
 */
import { prepare, TIMELINE } from "@/features/splash/splash-scene";
import { inkPalette, type Rgb } from "@/features/splash/ink";
import { paintAccent, readAccent } from "@/lib/palette";
import { events, ipc } from "@/lib/tauri";
import "./index.css";
import "./features/splash/splash.css";

/** The wordmark's font is in the package; if it is not there by then, the animation goes without it. */
const FONT_WAIT_MS = 120;
/** A frame that took longer is not skipped over: the animation goes on from where it was. */
const LONGEST_FRAME = 0.05;

const root = document.documentElement;

function element<T extends Element>(selector: string, type: new () => T): T {
  const found = document.querySelector(selector);
  if (!(found instanceof type)) throw new Error(`${selector} missing from splash.html`);
  return found;
}

/** What a colour token comes down to here, whatever notation it is written in. */
function shownColor(token: string, probe: CanvasRenderingContext2D, on: HTMLElement): Rgb {
  on.style.color = `var(${token})`;
  probe.fillStyle = getComputedStyle(on).color;
  probe.fillRect(0, 0, 1, 1);
  const [r = 0, g = 0, b = 0] = probe.getImageData(0, 0, 1, 1).data;
  on.style.color = "";
  return [r, g, b];
}

async function play(): Promise<void> {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    await ipc.splash.done();
    return;
  }
  const given = window.__VANTA_APPEARANCE__;
  const look: Record<string, unknown> = typeof given === "object" && given !== null ? { ...given } : {};
  const dark = getComputedStyle(root).colorScheme !== "light";
  root.toggleAttribute("data-dark", dark);
  paintAccent(root, readAccent(dark ? look.accentDark : look.accentLight, dark ? "dark" : "light"), dark);

  const stage = element(".splash-stage", HTMLCanvasElement);
  const wordmark = element(".splash-wordmark", HTMLElement);
  const probe = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!probe) throw new Error("no 2d canvas");
  const color = (token: string) => shownColor(token, probe, stage);
  const scene = prepare(stage, inkPalette(color("--ink-stroke"), color("--ink-dot"), color("--canvas"), dark), look.splashFinish === "wet");

  const grain = element(".splash-grain", HTMLCanvasElement);
  grain.width = grain.clientWidth;
  grain.height = grain.clientHeight;
  const sheet = grain.getContext("2d");
  const pattern = sheet?.createPattern(scene.grain, "repeat");
  if (sheet && pattern) {
    sheet.fillStyle = pattern;
    sheet.fillRect(0, 0, grain.width, grain.height);
  }

  const font = document.fonts.load(`500 13px ${getComputedStyle(wordmark).fontFamily}`).catch(() => []);
  await Promise.race([font, new Promise((resolve) => setTimeout(resolve, FONT_WAIT_MS))]);
  await events.onSplashOver(() => {
    root.dataset.leaving = "";
  });
  await ipc.splash.show();

  let elapsed = 0;
  let last: number | null = null;
  const frame = (now: number) => {
    elapsed += last === null ? 0 : Math.min((now - last) / 1000, LONGEST_FRAME);
    last = now;
    scene.draw(Math.min(elapsed, TIMELINE.end));
    if (elapsed >= TIMELINE.wordmark) wordmark.dataset.shown = "";
    if (elapsed < TIMELINE.end) requestAnimationFrame(frame);
    else void ipc.splash.done().catch(() => {});
  };
  requestAnimationFrame(frame);
}

// Whatever goes wrong here must not keep the app waiting.
play().catch((e: unknown) => {
  console.error("splash failed", e);
  void ipc.splash.done().catch(() => {});
});
