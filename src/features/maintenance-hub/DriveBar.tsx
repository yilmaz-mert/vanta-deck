import { ArrowDown, HardDrive, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Figure } from "@/components/ui/figure";
import { ScanBeam } from "@/components/ui/scan-beam";
import { SegmentedStorageBar, type StorageSegment, StorageLegend } from "@/components/ui/segmented-storage-bar";
import { formatWholePercent } from "@/lib/format";
import type { Drive } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { isCrowded, usedPercent } from "./disk";

/** `C:\` → `C:` */
export function mountLabel(mount: string): string {
  return mount.replace(/\\$/, "");
}

/** Accent, the download tone, neutral grey (Cloud Save is not a warning), hatched; the free space is the track. */
const SEGMENTS = [
  { key: "gamesBytes", tone: "brand" },
  { key: "downloadsBytes", tone: "download" },
  { key: "appDataBytes", tone: "neutral" },
  { key: "otherBytes", tone: "hatched" },
] as const;

function driveName(drive: Drive): string {
  return drive.label ? `${drive.label} (${mountLabel(drive.mount)})` : mountLabel(drive.mount);
}

/** The used part of a drive in segments (all four once measured; one neutral "used" before). */
function segmentsOf(drive: Drive): StorageSegment[] {
  const d = getT().maintenance.drive;
  if (!drive.breakdown) return [{ key: "used", label: d.used, value: drive.totalBytes - drive.freeBytes, tone: "neutral" }];
  return SEGMENTS.map((s) => ({ key: s.key, label: d.segments[s.key], value: drive.breakdown?.[s.key] ?? 0, tone: s.tone }));
}

function barLabel(drive: Drive): string {
  return getT().maintenance.drive.barLabel(driveName(drive), formatBytes(drive.totalBytes - drive.freeBytes), formatBytes(drive.freeBytes));
}

/** One drive as a slim row: its name, free space and a usage strip. For the overview. */
export function DriveBar({ drive }: { drive: Drive }) {
  const d = useT().maintenance.drive;
  const crowded = isCrowded(drive);
  return (
    <div className="min-w-0">
      <div className="flex items-baseline gap-2">
        <HardDrive className="size-4 shrink-0 self-center text-muted-foreground" aria-hidden />
        <span className="truncate text-[13px] font-medium text-foreground">{driveName(drive)}</span>
        {drive.isSystem ? <span className="text-[12px] text-faint">{d.system}</span> : null}
        {crowded ? (
          <span className="tabular-nums inline-flex items-center gap-1 text-[12px] text-warning">
            <TriangleAlert className="size-3.5 self-center" aria-hidden />
            <Full drive={drive} />
          </span>
        ) : null}
        <span className="ml-auto shrink-0 text-[12px] text-muted-foreground">
          <Rich
            text={d.freeOfTotal}
            values={{
              free: <span className={cn("numeric", crowded ? "text-warning" : "text-foreground")}><Figure>{formatBytes(drive.freeBytes)}</Figure></span>,
              total: <span className="numeric"><Figure>{formatBytes(drive.totalBytes)}</Figure></span>,
            }}
          />
        </span>
      </div>
      <SegmentedStorageBar segments={segmentsOf(drive)} total={drive.totalBytes} label={barLabel(drive)} className="mt-2" />
    </div>
  );
}

/**
 * One drive as a 01-A card: free space as the headline, the segmented bar
 * and a right-aligned mono legend. From 85 % in use the frame, the chip and
 * the headline turn amber (`action` adds the clean-up strip under the
 * legend). While its folders are measured a ScanBeam runs along the top.
 * With `onSelect` the card is a toggle button (the storage tab picks the
 * drive whose folders show).
 */
export function DriveCard({
  drive,
  measuring = false,
  selected = false,
  onSelect,
  action,
  className,
}: {
  drive: Drive;
  measuring?: boolean;
  selected?: boolean;
  onSelect?: () => void;
  action?: ReactNode;
  className?: string | undefined;
}) {
  const d = useT().maintenance.drive;
  const crowded = isCrowded(drive);
  const selectable = onSelect !== undefined;
  const pending = drive.breakdown === null;

  return (
    <article
      className={cn(
        "card-edge relative flex min-w-0 flex-col rounded-[10px] border bg-surface transition-colors duration-150",
        crowded ? "border-warning/45" : "border-card-border",
        selected && "border-brand! ring-1 ring-brand/50",
        className,
      )}
    >
      <ScanBeam active={measuring && pending} />
      <div
        {...(selectable
          ? {
              role: "button" as const,
              tabIndex: 0,
              "aria-pressed": selected,
              "aria-label": d.showFolders(driveName(drive)),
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
          "group flex flex-1 flex-col rounded-[9px] p-5 outline-none",
          selectable && "cursor-pointer hover:bg-highlight/60 focus-visible:ring-2 focus-visible:ring-ring",
        )}
      >
        {/* As high as the badge, so that the cards beside a crowded drive line up with it. */}
        <header className="flex min-h-6 items-center gap-2">
          <HardDrive className="size-4 shrink-0 text-muted-foreground" aria-hidden />
          <h3 className="min-w-0 truncate text-[13px] font-semibold text-foreground">{driveName(drive)}</h3>
          {drive.isSystem ? <span className="shrink-0 text-[12px] text-faint">{d.system}</span> : null}
          {crowded ? (
            <Badge tone="warning" className="tabular-nums ml-auto">
              <TriangleAlert aria-hidden />
              <Full drive={drive} />
            </Badge>
          ) : (
            <span className="tabular-nums ml-auto shrink-0 text-[12px] text-muted-foreground"><Full drive={drive} /></span>
          )}
        </header>

        <div className="mt-4 flex items-baseline justify-between gap-3 text-[12px]">
          <p className="text-faint">{d.freeSpace}</p>
          {selectable ? (
            <span aria-hidden className="flex items-center gap-1 text-muted-foreground transition-colors duration-150 group-hover:text-foreground">
              {d.folders}
              <ArrowDown className="size-3.5" />
            </span>
          ) : null}
        </div>
        <p className="mt-0.5 flex flex-wrap items-baseline gap-x-2">
          <span className={cn("numeric text-[28px] leading-none font-semibold tracking-[-0.025em]", crowded ? "text-warning" : "text-foreground")}>
            <Figure unit={15}>{formatBytes(drive.freeBytes)}</Figure>
          </span>
          <span className="numeric text-[13px] text-muted-foreground">/ <Figure>{formatBytes(drive.totalBytes)}</Figure></span>
        </p>

        <SegmentedStorageBar segments={segmentsOf(drive)} total={drive.totalBytes} label={barLabel(drive)} className="mt-4" />

        {pending ? (
          <p className="mt-3.5 flex items-center gap-2 text-[12px] text-muted-foreground" aria-live="polite">
            {measuring ? <VantaLoader size={16} /> : null}
            {measuring ? d.measuringBreakdown : d.remeasureForBreakdown}
          </p>
        ) : (
          <StorageLegend segments={segmentsOf(drive)} format={formatBytes} className="mt-3.5" />
        )}
      </div>
      {action ? <div className="px-5 pb-5">{action}</div> : null}
    </article>
  );
}

/** "%91 dolu", only the figure in mono. One element: a flex parent puts no gap inside it. */
function Full({ drive }: { drive: Drive }) {
  const d = useT().maintenance.drive;
  return (
    <span>
      <Rich text={d.full} values={{ percent: <span className="numeric"><Figure>{formatWholePercent(usedPercent(drive))}</Figure></span> }} />
    </span>
  );
}
