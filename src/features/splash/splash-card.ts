/**
 * The opening animation as an element: a sheet of paper in the theme's
 * `--canvas` with the ink stage and the wordmark. The `splash` window and the
 * preview in Settings both play this one. It takes its colours from the tokens
 * in force where it is put, and needs no React.
 */
import type { SplashFinish } from "@/lib/tauri";
import { inkPalette, type Rgb } from "./ink";
import { prepare, TIMELINE } from "./splash-scene";
import "./splash.css";

/** The wordmark's font is in the package; if it is not there by then, the animation goes without it. */
const FONT_WAIT_MS = 120;
/** A frame that took longer is not skipped over: the animation goes on from where it was. */
const LONGEST_FRAME = 0.05;
/** How long `leave` takes (`splash.css`). */
export const LEAVE_MS = 200;

export interface SplashCard {
  /** Plays it once; `onOver` follows when the finished mark has stood for its moment. Returns a stop. */
  play: (onOver: () => void) => () => void;
  /** Fades the card out. */
  leave: () => void;
}

export const wantsNoMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function child<K extends keyof HTMLElementTagNameMap>(parent: HTMLElement, tag: K, className: string, text?: string): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  if (text !== undefined) element.textContent = text;
  parent.append(element);
  return element;
}

/** What a colour token comes down to on `on`, whatever notation it is written in. */
function shownColor(token: string, probe: CanvasRenderingContext2D, on: HTMLElement): Rgb {
  on.style.color = `var(${token})`;
  probe.fillStyle = getComputedStyle(on).color;
  probe.fillRect(0, 0, 1, 1);
  const [r = 0, g = 0, b = 0] = probe.getImageData(0, 0, 1, 1).data;
  on.style.color = "";
  return [r, g, b];
}

/** Puts the card into `host`, with everything slow about the animation done. */
export async function prepareCard(host: HTMLElement, finish: SplashFinish): Promise<SplashCard> {
  const card = child(host, "div", "splash-card");
  const dark = getComputedStyle(card).colorScheme !== "light";
  card.toggleAttribute("data-dark", dark);
  card.setAttribute("role", "img");
  card.setAttribute("aria-label", "Vanta Deck");
  const grain = child(card, "canvas", "splash-grain");
  const stage = child(card, "canvas", "splash-stage");
  const wordmark = child(card, "p", "splash-wordmark");
  child(wordmark, "span", "splash-vanta", "VANTA");
  child(wordmark, "span", "splash-deck", "DECK");

  const probe = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!probe) throw new Error("no 2d canvas");
  const color = (token: string) => shownColor(token, probe, stage);
  const scene = prepare(stage, inkPalette(color("--ink-stroke"), color("--ink-dot"), color("--canvas"), dark), finish === "wet");

  grain.width = grain.clientWidth;
  grain.height = grain.clientHeight;
  const sheet = grain.getContext("2d");
  const pattern = sheet?.createPattern(scene.grain, "repeat");
  if (sheet && pattern) {
    sheet.fillStyle = pattern;
    sheet.fillRect(0, 0, grain.width, grain.height);
  }

  const font = document.fonts.load(`600 15px ${getComputedStyle(wordmark).fontFamily}`).catch(() => []);
  await Promise.race([font, new Promise((resolve) => setTimeout(resolve, FONT_WAIT_MS))]);

  return {
    play: (onOver) => {
      let elapsed = 0;
      let last: number | null = null;
      let timer = 0;
      let request = 0;
      const frame = (now: number) => {
        elapsed += last === null ? 0 : Math.min((now - last) / 1000, LONGEST_FRAME);
        last = now;
        scene.draw(Math.min(elapsed, TIMELINE.end));
        if (elapsed >= TIMELINE.wordmark) wordmark.dataset.shown = "";
        if (elapsed < TIMELINE.end) request = requestAnimationFrame(frame);
        else timer = window.setTimeout(onOver, TIMELINE.hold * 1000);
      };
      request = requestAnimationFrame(frame);
      return () => {
        cancelAnimationFrame(request);
        clearTimeout(timer);
      };
    },
    leave: () => {
      card.dataset.leaving = "";
    },
  };
}
