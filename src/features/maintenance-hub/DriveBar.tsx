import { HardDrive } from "lucide-react";
import { formatBytes } from "@/app/library";
import type { Drive } from "@/lib/tauri";
import { cn } from "@/lib/utils";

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

/** One drive: its name, a segmented usage strip and (with a breakdown) a legend. */
export function DriveBar({ drive, compact = false }: { drive: Drive; compact?: boolean }) {
  const used = drive.totalBytes - drive.freeBytes;
  const parts = drive.breakdown
    ? SEGMENTS.map((s) => ({ ...s, bytes: drive.breakdown?.[s.key] ?? 0 }))
    : [{ key: "used", label: "Kullanılan", swatch: "bg-faint/55", bytes: used }];
  const name = drive.label ? `${drive.label} (${mountLabel(drive.mount)})` : mountLabel(drive.mount);

  return (
    <div className="min-w-0">
      <div className="flex items-baseline gap-2">
        <HardDrive className="size-4 shrink-0 self-center text-muted-foreground" aria-hidden />
        <span className="truncate text-[13px] font-medium text-foreground">{name}</span>
        {drive.isSystem ? <span className="text-[12px] text-faint">sistem</span> : null}
        <span className="ml-auto shrink-0 text-[12px] text-muted-foreground">
          <span className="numeric text-foreground">{formatBytes(drive.freeBytes)}</span> boş /{" "}
          <span className="numeric">{formatBytes(drive.totalBytes)}</span>
        </span>
      </div>
      <div
        role="img"
        aria-label={`${name}: ${formatBytes(used)} kullanılıyor, ${formatBytes(drive.freeBytes)} boş`}
        className={cn("mt-2 flex w-full overflow-hidden rounded-full bg-elevated ring-1 ring-hairline ring-inset", compact ? "h-2" : "h-3")}
      >
        {parts.map((p) =>
          p.bytes > 0 ? (
            <span
              key={p.key}
              className={cn("h-full border-r border-canvas/70 last:border-r-0", p.swatch)}
              style={{ width: `${percent(p.bytes, drive.totalBytes)}%` }}
            />
          ) : null,
        )}
      </div>
      {!compact && drive.breakdown ? (
        <ul className="mt-2.5 flex flex-wrap gap-x-5 gap-y-1.5 text-[12px] text-muted-foreground">
          {parts.map((p) => (
            <li key={p.key} className="flex items-center gap-1.5">
              <span aria-hidden className={cn("size-2 rounded-[3px]", p.swatch)} />
              {p.label}
              <span className="numeric text-foreground">{formatBytes(p.bytes)}</span>
            </li>
          ))}
          <li className="flex items-center gap-1.5">
            <span aria-hidden className="size-2 rounded-[3px] bg-elevated ring-1 ring-hairline-strong ring-inset" />
            Boş
            <span className="numeric text-foreground">{formatBytes(drive.freeBytes)}</span>
          </li>
        </ul>
      ) : null}
    </div>
  );
}
