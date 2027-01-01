/**
 * Step 16 D4: the cover a game (or a film) is opened from glides to where it
 * stands on its page, and back to its card when the page is left.
 *
 * A stand-in (the "ghost") is put over the clicked cover at once, before
 * React renders anything, and moves to the cover's new place as soon as that
 * place exists. The real cover there stays hidden until the ghost is on it.
 * Only `transform` and `opacity` change; with "reduce motion" nothing moves
 * and the pages simply change. A landing place that does not appear within
 * `PATIENCE`, or cannot be seen, gets no flight: the ghost fades where it is.
 */
import { type Box, flightFrom, inView } from "./flight-geometry";
import { CSS_EASE } from "@/lib/motion";

/**
 * Even, then settling: the peak speed is about twice the average. A sharper
 * curve (`0.2, 0, 0, 1`: four times the average early, then half the time for
 * the last eighth of the way) made the cover look snatched and then sucked in.
 */
const EASE = CSS_EASE.soft;
const TO_PAGE_MS = 320;
const TO_GRID_MS = 240;
/**
 * The share of the glide in which the cover takes its new size; it keeps
 * moving after that. While a layer is being scaled, the browser draws its
 * picture from a copy made at the largest scale of the animation and keeps that
 * copy until the layer is painted again: a card larger than the page's cover
 * arrived as a shrunken copy, softer than the cover the page draws, and the
 * swap at the end showed as a "click" (measured in a wide window: up to 17/255
 * mean difference, half the sharpness, at 100, 125 and 150 % alike). Once the
 * scale has stopped, the copy is drawn again at the cover's own size, while it
 * is still moving; it lands identical to the real cover.
 */
const SIZE_SHARE = 0.7;
const PATIENCE = 500;

const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

let current: (() => void) | null = null;

/**
 * Call on the click, just before the page opens (`openGame`, `openTitle`). `from` is the element whose box
 * is the cover (border included); its first child is the picture.
 */
export function flyToPage(id: string, from: HTMLElement): void {
  const picture = from.firstElementChild;
  if (picture instanceof HTMLElement) launch(id, from, picture, "page");
}

/**
 * A game opened from something that is not its cover (the overview's "Details"):
 * no stand-in flies, but the page opens the same way, its cover rising with the
 * title row. Call just before `openGame`.
 */
export function openStageOf(id: string): void {
  if (still()) return;
  current?.();
  const observer = new MutationObserver(() => {
    const cover = landingOf(id, "page");
    if (!cover) return;
    end();
    openStage(cover, false);
  });
  const timer = window.setTimeout(() => end(), PATIENCE);
  const end = () => {
    observer.disconnect();
    clearTimeout(timer);
  };
  const root = document.querySelector<HTMLElement>("[data-scroll-root]");
  if (root) observer.observe(root, { childList: true, subtree: true });
  else end();
}

/** Call on "back", just before `closeGame` or `closeTitle`. */
export function flyToGrid(id: string): void {
  const cover = document.querySelector(`[data-cover-slot="${CSS.escape(id)}"]`)?.firstElementChild;
  if (cover instanceof HTMLElement) launch(id, cover, cover, "grid");
}

/** The page's cover, or the card in the grid. */
function landingOf(id: string, to: "page" | "grid"): HTMLElement | null {
  if (to === "grid") return document.querySelector<HTMLElement>(`[data-cover-id="${CSS.escape(id)}"]`);
  const cover = document.querySelector(`[data-cover-slot="${CSS.escape(id)}"]`)?.firstElementChild;
  return cover instanceof HTMLElement ? cover : null;
}

function launch(id: string, from: HTMLElement, picture: HTMLElement, to: "page" | "grid"): void {
  if (still()) return;
  current?.();
  const start = from.getBoundingClientRect();
  if (start.width === 0) return;
  const root = document.querySelector<HTMLElement>("[data-scroll-root]");
  if (!root) return;

  const ghost = document.createElement("div");
  ghost.setAttribute("aria-hidden", "");
  ghost.dataset.coverFlight = to;
  ghost.className = "pointer-events-none fixed z-40";
  place(ghost, start);
  // The page's cover has a shadow, the card has none: it arrives (or leaves) by opacity alone.
  const shadow = document.createElement("div");
  shadow.className = "absolute inset-0 rounded-[12px] shadow-2xl shadow-black/60";
  shadow.style.opacity = to === "page" ? "0" : "1";
  const frame = document.createElement("div");
  frame.className = "absolute inset-0 overflow-hidden rounded-[12px] border border-transparent bg-elevated";
  const copy = picture.cloneNode(true);
  if (copy instanceof HTMLElement) {
    copy.style.cssText = "position:absolute;inset:0;width:100%;height:100%;border:0;border-radius:0;box-shadow:none;opacity:1";
    // A copied picture has no `data-loaded` of its own yet: it is already decoded.
    copy.querySelectorAll("img").forEach((img) => (img.style.opacity = "1"));
    frame.append(copy);
  }
  // The ghost moves, `body` inside it takes the size: see `SIZE_SHARE`.
  const body = document.createElement("div");
  body.className = "absolute inset-0 origin-top-left";
  // The edge it leaves with, and the one it lands with: the grid's card has a
  // fainter border than the page's cover (stronger only under the mouse), and
  // the ghost had the page's on both ways, so the card's edge changed colour as
  // it landed. Read from the two elements themselves, crossed by opacity alone.
  const leaving = edge(borderOf(from));
  const arriving = edge("transparent");
  arriving.style.opacity = "0";
  body.append(shadow, frame, leaving, arriving);
  ghost.append(body);
  document.body.append(ghost);

  let landed: HTMLElement | null = null;
  let done = false;
  const observer = new MutationObserver(() => tryLand());
  const timer = window.setTimeout(() => fade(), PATIENCE);

  const stop = () => {
    if (done) return;
    done = true;
    observer.disconnect();
    clearTimeout(timer);
    for (const a of ghost.getAnimations({ subtree: true })) a.cancel();
    ghost.remove();
    if (landed) show(landed);
    if (current === stop) current = null;
  };
  const fade = () => {
    if (done) return;
    observer.disconnect();
    clearTimeout(timer);
    if (landed) show(landed);
    landed = null;
    ghost.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 160, easing: CSS_EASE.out, fill: "forwards" }).finished.then(stop, stop);
  };

  function tryLand() {
    if (landed || done) return;
    const target = landingOf(id, to);
    if (!target) return;
    landed = target;
    observer.disconnect();
    clearTimeout(timer);
    // Hidden before this frame is painted; shown again once the ghost is on it.
    hide(target);
    // The shell puts the page's scroll back in a layout effect that runs after
    // the page's own: measure once every effect of this render has run.
    queueMicrotask(() => fly(target));
  }

  function fly(target: HTMLElement) {
    if (done) return;
    const end = settledRect(target);
    if (!inView(end, root?.getBoundingClientRect() ?? end)) return fade();
    const now = ghost.getBoundingClientRect();
    place(ghost, end);
    const duration = to === "page" ? TO_PAGE_MS : TO_GRID_MS;
    const { move, size } = flightFrom(now, end);
    const glide = ghost.animate([{ transform: move }, { transform: "none" }], { duration, easing: EASE });
    body.animate([{ transform: size }, { transform: "none" }], { duration: duration * SIZE_SHARE, easing: EASE });
    shadow.animate([{ opacity: to === "page" ? 0 : 1 }, { opacity: to === "page" ? 1 : 0 }], { duration, easing: CSS_EASE.out, fill: "forwards" });
    arriving.style.borderColor = borderOf(target);
    if (arriving.style.borderColor !== leaving.style.borderColor) {
      leaving.animate([{ opacity: 1 }, { opacity: 0 }], { duration, easing: CSS_EASE.out, fill: "forwards" });
      arriving.animate([{ opacity: 0 }, { opacity: 1 }], { duration, easing: CSS_EASE.out, fill: "forwards" });
    } else {
      leaving.remove();
      arriving.style.opacity = "";
    }
    if (to === "page") openStage(target, true);
    glide.finished.then(() => handOver(target), stop);
  }

  /**
   * The real cover takes the ghost's place in the very frame the glide stops,
   * with its picture fully there: they stand on the same pixels and, the size
   * having settled first (`SIZE_SHARE`), look the same (measured), so nothing
   * moves. No cross-fade: while it is being scaled, the browser draws the
   * ghost's large picture scaled down a shade softer than the page draws the
   * cover, and a fade let that difference show as the cover "settling" for 90 ms.
   * Swapped as the motion ends, it is not seen.
   */
  async function handOver(target: HTMLElement) {
    if (done) return;
    await ready(target);
    if (done) return;
    show(target);
    stop();
  }


  current = stop;
  observer.observe(root, { childList: true, subtree: true });
}

/**
 * A landing cover is hidden, and its picture's own fade-in (`GameCover`, 200 ms
 * when it loads) is switched off meanwhile: a picture that arrived during the
 * flight would otherwise still be half transparent when the ghost leaves, and
 * the page would show through it.
 */
function hide(cover: HTMLElement) {
  cover.style.opacity = "0";
  for (const img of cover.querySelectorAll("img")) img.style.transition = "none";
}

function show(cover: HTMLElement) {
  cover.style.opacity = "";
  for (const img of cover.querySelectorAll("img")) img.style.transition = "";
}

/** One that is already decoded is marked loaded at once; one still on its way is waited for, briefly. */
async function ready(cover: HTMLElement): Promise<void> {
  const waits = [...cover.querySelectorAll("img")].map(async (img) => {
    if (!img.complete) await Promise.race([img.decode().catch(() => undefined), new Promise((r) => setTimeout(r, 250))]);
    if (img.complete && img.naturalWidth > 0) img.dataset.loaded = "";
  });
  await Promise.all(waits);
}

/**
 * Where `el` will stand once the page has come in: its box now, less the
 * movement of any ancestor still being animated (the page's own `page-in`
 * rises 5 px). Measured with it, the ghost landed that much low and then
 * jumped up when the real cover took over: the "shake" at the end.
 */
function settledRect(el: HTMLElement): Box {
  const r = el.getBoundingClientRect();
  let dx = 0;
  let dy = 0;
  for (let node = el.parentElement; node && !node.matches("[data-scroll-root]"); node = node.parentElement) {
    if (node.getAnimations().length === 0) continue;
    const m = new DOMMatrixReadOnly(getComputedStyle(node).transform);
    dx += m.e;
    dy += m.f;
  }
  return { left: r.left - dx, top: r.top - dy, width: r.width, height: r.height };
}

/** The colour of an element's border as it is drawn now (hover included). */
function borderOf(el: HTMLElement): string {
  return getComputedStyle(el).borderTopColor;
}

/** A border alone, laid over the ghost's frame. */
function edge(color: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "pointer-events-none absolute inset-0 rounded-[12px] border";
  el.style.borderColor = color;
  return el;
}

function place(el: HTMLElement, r: Box) {
  el.style.left = `${r.left}px`;
  el.style.top = `${r.top}px`;
  el.style.width = `${r.width}px`;
  el.style.height = `${r.height}px`;
}

/**
 * The rest of the game page opens around the landing cover instead of fading
 * in as a whole: the picture comes up, the title row follows, the panels last.
 */
function openStage(cover: HTMLElement, flown: boolean) {
  const page = cover.closest<HTMLElement>(".page-in");
  if (!page) return;
  for (const a of page.getAnimations()) a.cancel();
  const part = (name: string) => page.querySelector<HTMLElement>(`[data-part="${name}"]`);
  // Opacity only: the picture's frame does not move.
  part("hero")?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: TO_PAGE_MS, easing: CSS_EASE.out, fill: "backwards" });
  // The title and its buttons wait until the cover has nearly arrived (it crosses
  // them when it comes from the right), the panels a little longer. Only the title
  // column moves, never the row that holds the cover: the real cover is shown there.
  const rise = (el: HTMLElement | null, delay: number) =>
    el?.animate(
      [
        { opacity: 0, transform: "translateY(8px)" },
        { opacity: 1, transform: "none" },
      ],
      { duration: 220, delay, easing: EASE, fill: "backwards" },
    );
  // Opened without a flight ("Details"): the cover rises on its own, first.
  if (!flown) rise(cover, 70);
  for (const [name, delay] of [
    ["back", 0],
    ["title", 200],
    ["body", 260],
  ] as const) {
    rise(part(name), delay);
  }
}
