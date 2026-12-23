import { type CSSProperties, type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { inkMask } from "@/components/brand/InkArt";
import { cn } from "@/lib/utils";
import { Button } from "./button";
import { CSS_EASE } from "@/lib/motion";

export interface StripTab<T extends string> {
  id: T;
  label: string;
  badge?: ReactNode;
}

/** The look of a tab's live badge; add a border and background tone. */
export const TAB_BADGE = "inline-flex h-5 items-center rounded-md px-1.5 text-[11px] font-medium";

/**
 * The selected tab's "sulu leke": a pale wash of the accent (Step 22, lab 2 "A · Usui"), its shape
 * the baked stain's alpha. Light: the accent at 24 %. Dark: the same tone was almost black on the
 * dark grounds, so the accent is mixed 28 % toward the text tone and laid at 48 %; its lightness
 * stops at oklch 0.8, which keeps the selected label ≥ 4.5:1 on the densest point of the stain in
 * every dark palette and for any picked accent.
 */
const WASH_TONE =
  "light-dark(color-mix(in srgb, var(--brand) 24%, transparent), oklch(from color-mix(in srgb, var(--brand) 72%, var(--foreground)) min(l, 0.8) c h / 0.48))";
const WASH_STYLE: readonly CSSProperties[] = [
  { ...inkMask("tabWashA"), background: WASH_TONE },
  { ...inkMask("tabWashB"), background: WASH_TONE },
];
/** The stain is drawn this wide and scaled to its tab, which it overhangs by `WASH_PAD` on each side. */
const WASH_BOX = 100;
const WASH_PAD = 10;

interface Spot {
  x: number;
  w: number;
}

const place = ({ x, w }: Spot, rise = 1) => `translateX(${x}px) scale(${w / WASH_BOX}, ${rise})`;
const between = (a: Spot, b: Spot, t: number): Spot => ({ x: a.x + (b.x - a.x) * t, w: a.w + (b.w - a.w) * t });

/**
 * Underline-free tabs under a page title: the sections on the left with their
 * badges, the current section's actions on the right end of the same strip.
 * The selected tab sits on a pale ink wash (below) and keeps the stronger
 * label colour, `aria-selected` and the focus ring. Always one line; arrow
 * keys move between tabs. The panel it controls has the id
 * `<idPrefix>-panel` and is labelled by `<idPrefix>-tab-<id>`.
 *
 * The wash is two stains that take turns: on a change the old one drifts a
 * quarter of the way toward the new tab and dries out (240 ms), the new one
 * blooms from a fifth short of its place (320 ms, 40 ms later); with reduced
 * motion they only crossfade (120 ms). Only transform and opacity move.
 */
export function TabStrip<T extends string>({
  idPrefix,
  label,
  tabs,
  value,
  onChange,
  children,
}: {
  idPrefix: string;
  label: string;
  tabs: ReadonlyArray<StripTab<T>>;
  value: T;
  onChange: (id: T) => void;
  /** Actions of the current tab ({@link StripAction}). */
  children?: ReactNode;
}) {
  const refs = useRef(new Map<T, HTMLButtonElement>());
  const listRef = useRef<HTMLDivElement>(null);
  const washes = useRef<Array<HTMLSpanElement | null>>([null, null]);
  /** The tab the wash is under and which of the two stains shows it. */
  const shown = useRef<{ id: T; layer: number } | null>(null);

  const spot = (id: T): Spot | null => {
    const tab = refs.current.get(id);
    return tab ? { x: tab.offsetLeft - WASH_PAD, w: tab.offsetWidth + 2 * WASH_PAD } : null;
  };

  /** Puts the wash under `id` at once: the first paint, a tab that changed width. */
  const settle = (id: T) => {
    const layer = shown.current?.layer ?? 0;
    const at = spot(id);
    washes.current.forEach((el, i) => {
      if (!el) return;
      for (const a of el.getAnimations()) a.cancel();
      el.style.opacity = i === layer && at ? "1" : "0";
      if (i === layer && at) el.style.transform = place(at);
    });
    shown.current = { id, layer };
  };

  useLayoutEffect(() => {
    const from = shown.current;
    const p0 = from ? spot(from.id) : null;
    const p1 = spot(value);
    const out = from ? washes.current[from.layer] : null;
    const inn = from ? washes.current[1 - from.layer] : null;
    if (!from || from.id === value || !p0 || !p1 || !out || !inn) {
      settle(value);
      return;
    }
    // A change during the last one starts from where the leaving stain is now.
    const now = getComputedStyle(out);
    const start: Keyframe = { opacity: now.opacity, transform: now.transform === "none" ? place(p0) : now.transform };
    for (const el of [out, inn]) for (const a of el.getAnimations()) a.cancel();
    shown.current = { id: value, layer: 1 - from.layer };
    out.style.opacity = "0";
    inn.style.opacity = "1";
    inn.style.transform = place(p1);
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      out.animate([start, { opacity: 0 }], { duration: 120, easing: "linear" });
      inn.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, easing: "linear" });
      return;
    }
    out.animate([start, { opacity: 0, transform: place(between(p0, p1, 0.25), 0.94) }], { duration: 240, easing: CSS_EASE.out });
    inn.animate([{ opacity: 0, transform: place(between(p0, p1, 0.8), 0.82) }, { opacity: 0.85, offset: 0.55 }, { opacity: 1, transform: place(p1) }], {
      duration: 320,
      delay: 40,
      easing: CSS_EASE.out,
      fill: "backwards",
    });
    // Only the selected tab moves the wash; `spot` and `settle` read refs.
  }, [value]);

  // A badge that appears, a font that loads, another language: the wash follows its tab at once.
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const observer = new ResizeObserver(() => {
      if (shown.current) settle(shown.current.id);
    });
    observer.observe(list);
    return () => observer.disconnect();
  }, []);

  const move = (e: KeyboardEvent, from: number) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const next = tabs[(from + step + tabs.length) % tabs.length];
    if (next) {
      onChange(next.id);
      refs.current.get(next.id)?.focus();
    }
  };

  return (
    <div className="mt-6 flex items-end justify-between gap-x-4 border-b border-hairline">
      <div ref={listRef} role="tablist" aria-label={label} className="relative isolate -mb-px flex items-end gap-1">
        {WASH_STYLE.map((style, i) => (
          <span
            key={i}
            aria-hidden
            ref={(el) => {
              washes.current[i] = el;
            }}
            style={style}
            className="pointer-events-none absolute bottom-px left-0 h-[38px] w-[100px] origin-bottom-left opacity-0"
          />
        ))}
        {tabs.map((tab, i) => {
          const active = value === tab.id;
          return (
            <button
              key={tab.id}
              ref={(el) => {
                if (el) refs.current.set(tab.id, el);
                else refs.current.delete(tab.id);
              }}
              type="button"
              role="tab"
              id={`${idPrefix}-tab-${tab.id}`}
              aria-selected={active}
              aria-controls={`${idPrefix}-panel`}
              tabIndex={active ? 0 : -1}
              onClick={() => onChange(tab.id)}
              onKeyDown={(e) => move(e, i)}
              className={cn(
                "relative z-10 inline-flex h-10 shrink-0 items-center gap-2 border-b-2 border-transparent px-3 text-[13px] font-medium whitespace-nowrap outline-none transition-colors duration-150 focus-visible:rounded-md focus-visible:ring-2 focus-visible:ring-ring",
                active ? "text-foreground" : "text-muted-foreground hover:text-foreground",
              )}
            >
              {tab.label}
              {tab.badge}
            </button>
          );
        })}
      </div>
      <div className="flex h-10 shrink-0 items-center gap-1 pb-1">{children}</div>
    </div>
  );
}

/** A button of the strip: icon and label, only the icon (label on hover) where the strip is narrow, unless `labelled`. */
export function StripAction({
  label,
  variant,
  disabled = false,
  labelled = false,
  onClick,
  children,
}: {
  label: string;
  variant: "ghost" | "secondary";
  disabled?: boolean;
  /** Keeps its word at every width: the page has no other button for it. */
  labelled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Button size="sm" variant={variant} disabled={disabled} aria-label={label} title={label} onClick={onClick}>
      {children}
      <span className={labelled ? undefined : "hidden @3xl:inline"}>{label}</span>
    </Button>
  );
}
