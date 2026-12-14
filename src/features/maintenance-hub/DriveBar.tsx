import { HardDrive, TriangleAlert } from "lucide-react";
import { formatBytes } from "@/app/library";
import type { Drive } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { isCrowded, usedPercent } from "./disk";

/** `C:\` → `C:` */
export function mountLabel(mount: string): string {
  return mount.replace(/\\$/, "");
}

/** Segment colours; the free space is the bar's own track. */
const SEGMENTS = [
  { key: "gamesBytes", label: "Oyunlar", swatch: "bg-brand" },
  { key: "downloadsBytes", label: "Vanta Deck indirmeleri", swatch: "bg-brand-alt" },
  { key: "appDataBytes", label: "Cloud Save & uygulama verisi", swatch: "bg-warning" },
  { key: "otherBytes", label: "Diğer", swatch: "bg-faint/55" },
] as const;

const percent = (part: number, whole: number) => (whole > 0 ? (part / whole) * 100 : 0);

function driveName(drive: Drive): string {
  return drive.label ? `${drive.label} (${mountLabel(drive.mount)})` : mountLabel(drive.mount);
}

/** The used part of a drive in parts; empty parts are left out. */
function usedParts(drive: Drive) {
  const used = drive.totalBytes - drive.freeBytes;
  const parts = drive.breakdown
    ? SEGMENTS.map((s) => ({ ...s, bytes: drive.breakdown?.[s.key] ?? 0 }))
    : [{ key: "used", label: "Kullanılan", swatch: "bg-faint/55", bytes: used }];
  return parts.filter((p) => p.bytes > 0);
}

function UsageStrip({ drive, className }: { drive: Drive; className: string }) {
  const used = drive.totalBytes - drive.freeBytes;
  const name = driveName(drive);
  return (
    <div
      role="img"
      aria-label={`${name}: ${formatBytes(used)} kullanılıyor, ${formatBytes(drive.freeBytes)} boş`}
      className={cn("flex w-full overflow-hidden rounded-full bg-elevated ring-1 ring-hairline ring-inset", className)}
    >
      {usedParts(drive).map((p) => (
        <span
          key={p.key}
          className={cn("h-full border-r border-canvas/70 last:border-r-0", p.swatch)}
          style={{ width: `${percent(p.bytes, drive.totalBytes)}%` }}
        />
      ))}
    </div>
  );
}

/** One drive as a slim row: its name, free space and a usage strip. For the overview. */
export function DriveBar({ drive, compact = false }: { drive: Drive; compact?: boolean }) {
  const crowded = isCrowded(drive);
  const parts = usedParts(drive);

  return (
    <div className="min-w-0">
      <div className="flex items-baseline gap-2">
        <HardDrive className="size-4 shrink-0 self-center text-muted-foreground" aria-hidden />
        <span className="truncate text-[13px] font-medium text-foreground">{driveName(drive)}</span>
        {drive.isSystem ? <span className="text-[12px] text-faint">sistem</span> : null}
        {crowded ? (
          <span className="numeric inline-flex items-center gap-1 text-[12px] text-warning">
            <TriangleAlert className="size-3.5 self-center" aria-hidden />%{usedPercent(drive)} dolu
          </span>
        ) : null}
        <span className="ml-auto shrink-0 text-[12px] text-muted-foreground">
          <span className={cn("numeric", crowded ? "text-warning" : "text-foreground")}>{formatBytes(drive.freeBytes)}</span> boş /{" "}
          <span className="numeric">{formatBytes(drive.totalBytes)}</span>
        </span>
      </div>
      <UsageStrip drive={drive} className={cn("mt-2", compact ? "h-2" : "h-3")} />
      {!compact && drive.breakdown ? (
        <ul className="mt-2.5 flex flex-wrap gap-x-5 gap-y-1.5 text-[12px] text-muted-foreground">
          {parts.map((p) => (
            <li key={p.key} className="flex items-center gap-1.5">
              <span aria-hidden className={cn("size-2 rounded-[3px]", p.swatch)} />
              {p.label}
              <span className="numeric text-foreground">{formatBytes(p.bytes)}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

/**
 * One drive as a Bento card: the free space as the headline, a thick
 * segmented bar and a legend of what is not empty. With `onSelect` the card
 * is a toggle button (the storage tab picks the drive whose folders show);
 * `selected` draws the highlight frame.
 */
export function DriveCard({ drive, selected = false, onSelect }: { drive: Drive; selected?: boolean; onSelect?: () => void }) {
  const crowded = isCrowded(drive);
  const parts = usedParts(drive);
  const selectable = onSelect !== undefined;

  return (
    <article
      {...(selectable
        ? {
            role: "button" as const,
            tabIndex: 0,
            "aria-pressed": selected,
            "aria-label": `${driveName(drive)} sürücüsünün klasörlerini göster`,
            onClick: onSelect,
            onKeyDown: (e: React.KeyboardEvent) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                onSelect();
              }
            },
          }
        : {})}
      className={cn(
        "flex min-w-0 flex-col rounded-[14px] border bg-surface p-5 transition-colors duration-150",
        crowded ? "border-warning/45" : "border-hairline",
        selectable && "cursor-pointer outline-none hover:border-hairline-strong focus-visible:ring-2 focus-visible:ring-ring",
        selected && "border-brand! bg-brand/[0.05] ring-1 ring-brand/60",
      )}
    >
      <header className="flex items-center gap-2">
        <HardDrive className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <h3 className="min-w-0 truncate text-[13px] font-medium text-foreground">{driveName(drive)}</h3>
        {drive.isSystem ? <span className="shrink-0 text-[12px] text-faint">sistem</span> : null}
        {crowded ? (
          <span className="numeric ml-auto inline-flex h-6 shrink-0 items-center gap-1.5 rounded-md border border-warning/40 bg-warning/10 px-2 text-[12px] font-medium text-warning">
            <TriangleAlert className="size-3.5" aria-hidden />%{usedPercent(drive)} dolu
          </span>
        ) : (
          <span className="numeric ml-auto shrink-0 text-[12px] text-muted-foreground">%{usedPercent(drive)} dolu</span>
        )}
      </header>

      <p className="mt-4 text-[12px] text-faint">Boş alan</p>
      <p className="mt-0.5 flex flex-wrap items-baseline gap-x-2">
        <span className={cn("numeric text-[28px] leading-none font-semibold tracking-[-0.02em]", crowded ? "text-warning" : "text-foreground")}>
          {formatBytes(drive.freeBytes)}
        </span>
        <span className="numeric text-[12px] text-muted-foreground">/ {formatBytes(drive.totalBytes)}</span>
      </p>

      <UsageStrip drive={drive} className="mt-4 h-3.5" />

      {drive.breakdown ? (
        <ul className="mt-3.5 flex flex-wrap gap-x-4 gap-y-1.5 text-[12px] text-muted-foreground">
          {parts.map((p) => (
            <li key={p.key} className="flex items-center gap-1.5">
              <span aria-hidden className={cn("size-2 shrink-0 rounded-[3px]", p.swatch)} />
              {p.label}
              <span className="numeric text-foreground">{formatBytes(p.bytes)}</span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="mt-3.5 text-[12px] text-faint">Dağılım ölçülüyor…</p>
      )}
    </article>
  );
}
