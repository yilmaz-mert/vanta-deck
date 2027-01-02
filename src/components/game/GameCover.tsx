/**
 * 2:3 cover art. With no cached cover, a monochrome geometric plate derived
 * from the game id stands in — the same game always gets the same plate.
 */
import type { ReactNode } from "react";
import { upper } from "@/i18n";
import type { Game } from "@/lib/tauri";
import { assetUrl } from "@/lib/tauri";
import { cn } from "@/lib/utils";

type CoverGame = Pick<Game, "id" | "title" | "coverPath">;

/** `plate`: what stands in without a picture; the initials plate when none is given. */
export function GameCover({ game, className, eager = false, plate }: { game: CoverGame; className?: string; eager?: boolean; plate?: ReactNode }) {
  const src = assetUrl(game.coverPath);
  return (
    <div className={cn("@container relative aspect-[2/3] overflow-hidden bg-elevated", className)}>
      {src ? (
        <img
          src={src}
          alt=""
          width={600}
          height={900}
          loading={eager ? "eager" : "lazy"}
          decoding="async"
          draggable={false}
          // A cover still on its way fades in; one already decoded (from the cache, or a card the
          // virtual grid mounts again while scrolling) is there at once, so scrolling does not blink.
          ref={(img) => {
            if (img?.complete) img.dataset.loaded = "";
          }}
          onLoad={(e) => {
            e.currentTarget.dataset.loaded = "";
          }}
          className="absolute inset-0 size-full object-cover opacity-0 transition-opacity duration-200 ease-out data-loaded:opacity-100 motion-reduce:transition-none"
        />
      ) : (
        (plate ?? <CoverPlate id={game.id} title={game.title} />)
      )}
    </div>
  );
}

/** 32-bit FNV-1a: a stable seed per game id. */
export function seedOf(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

function initialsOf(title: string): string {
  const words = title.split(/[\s:_\-–—.]+/u).filter((w) => /\p{L}|\p{N}/u.test(w));
  const letters = words.length > 1 ? words.slice(0, 2).map((w) => w[0] ?? "") : [title.slice(0, 2)];
  return upper(letters.join(""));
}

/** Four line-drawn motifs on a 200×300 plate; stroke = currentColor. */
export function Motif({ variant, seed }: { variant: number; seed: number }) {
  const shift = (seed >>> 8) % 60;
  switch (variant) {
    case 0: // concentric rings off-centre
      return (
        <g fill="none">
          {[28, 52, 76, 100, 124, 148].map((r) => (
            <circle key={r} cx={140 - shift / 2} cy={96} r={r} />
          ))}
        </g>
      );
    case 1: // diagonal hatching
      return (
        <g>
          {Array.from({ length: 14 }, (_, i) => (
            <line key={i} x1={-120 + i * 26 + shift} y1={0} x2={80 + i * 26 + shift} y2={300} />
          ))}
        </g>
      );
    case 2: // stepped horizon
      return (
        <g fill="none">
          {Array.from({ length: 9 }, (_, i) => (
            <path key={i} d={`M0 ${70 + i * 16} H${40 + ((i * 37 + shift) % 120)} V${86 + i * 16} H200`} />
          ))}
        </g>
      );
    default: // dot lattice with one solid node
      return (
        <g>
          {Array.from({ length: 8 * 6 }, (_, i) => {
            const x = 24 + (i % 6) * 30;
            const y = 30 + Math.floor(i / 6) * 26;
            return <circle key={i} cx={x} cy={y} r={i === (seed % 48) ? 5 : 1.4} stroke="none" fill="currentColor" />;
          })}
        </g>
      );
  }
}

/** The plate alone; its parent is a positioned `@container`. */
export function CoverPlate({ id, title }: { id: string; title: string }) {
  const seed = seedOf(id);
  return (
    // Small thumbnails (< 5rem wide) show only the centred initials.
    <div className="absolute inset-0 flex flex-col justify-end bg-elevated p-[9%] text-left @max-[5rem]:items-center @max-[5rem]:justify-center @max-[5rem]:p-0">
      <svg
        aria-hidden
        viewBox="0 0 200 300"
        preserveAspectRatio="xMidYMid slice"
        className="absolute inset-0 size-full text-hairline-strong @max-[5rem]:hidden"
        stroke="currentColor"
        strokeWidth={1}
      >
        <Motif variant={seed % 4} seed={seed} />
      </svg>
      <div aria-hidden className="absolute inset-x-0 bottom-0 h-1/2 bg-gradient-to-t from-elevated to-transparent @max-[5rem]:hidden" />
      <span
        aria-hidden
        className="relative text-[clamp(20px,22cqw,44px)] leading-none font-semibold tracking-[-0.04em] text-muted-foreground @max-[5rem]:text-[13px] @max-[5rem]:tracking-normal"
      >
        {initialsOf(title)}
      </span>
      <span className="relative mt-2 line-clamp-2 text-[11px] leading-snug text-faint @max-[5rem]:hidden">{title}</span>
    </div>
  );
}
