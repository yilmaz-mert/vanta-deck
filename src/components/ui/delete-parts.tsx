import { FolderOpen, ListX, type LucideIcon, ShieldCheck } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";
import { Figure } from "./figure";
import { Button } from "./button";

/**
 * The parts every "delete" dialog is built from: what goes (rows with their
 * sizes), what stands in the way or needs a look (one note), what stays (one
 * quiet line). Only what can be ticked wears a frame, and only a possible loss
 * the amber one; everything else stands free in the same two columns: icons
 * at `ICON`, words 28 px after them, under the title.
 */
const ICON = "pl-[45px]";

/** `ticks`: its rows can be ticked, so it wears the frame. Without it the rows stay where they were. */
export function DeleteList({ label, ticks = false, children }: { label: string; ticks?: boolean; children: ReactNode }) {
  return (
    <ul aria-label={label} className={cn("rounded-xl border", ticks ? "divide-y divide-hairline border-card-border" : "border-transparent")}>
      {children}
    </ul>
  );
}

export interface DeleteRowProps {
  icon?: LucideIcon;
  /** Stands in the icon's place (a loader). */
  mark?: ReactNode;
  title: ReactNode;
  note?: ReactNode;
  /** The note is a path: mono; a long one is cut before its last part, which says what goes. */
  path?: string;
  size?: ReactNode;
  /** With it the row is a tick box. */
  checked?: boolean;
  onChange?: (checked: boolean) => void;
  /** Its box cannot be ticked now; a note under the list says why. */
  disabled?: boolean;
  open?: { label: string; run: () => void };
}

export function DeleteRow({ icon: Icon, mark, title, note, path, size, checked, onChange, disabled = false, open }: DeleteRowProps) {
  const ticks = checked !== undefined;
  const Box = ticks ? "label" : "div";
  const tail = path === undefined ? 0 : Math.max(path.lastIndexOf("\\"), 0);
  return (
    <li className={cn("flex items-center gap-1", ticks ? "pl-4" : "pl-[44px]", open ? "pr-2" : ticks ? "pr-4" : "pr-11")}>
      <Box className={cn("flex min-w-0 flex-1 items-center gap-3 py-3", ticks && (disabled ? "cursor-not-allowed" : "cursor-pointer"))}>
        {ticks ? <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange?.(e.target.checked)} className="size-4 shrink-0 accent-brand-control" /> : null}
        {mark ?? (Icon ? <Icon className={cn("size-4 shrink-0 text-muted-foreground transition-opacity duration-150", ticks && !checked && "opacity-55")} aria-hidden /> : null)}
        <span className="min-w-0 flex-1">
          <span className={cn("block text-[13px] font-medium transition-colors duration-150", ticks && !checked ? "text-muted-foreground" : "text-foreground")}>{title}</span>
          {path ? (
            <span className="numeric mt-0.5 flex text-[12px] text-muted-foreground" title={path}>
              <span className="min-w-0 truncate">{path.slice(0, tail)}</span>
              <span className="max-w-full shrink-0 truncate">{path.slice(tail)}</span>
            </span>
          ) : note ? (
            <span className="mt-0.5 block text-[12px] leading-relaxed text-muted-foreground">{note}</span>
          ) : null}
        </span>
        {size !== undefined ? (
          <span className={cn("numeric shrink-0 text-right text-[13px] transition-colors duration-150", ticks && !checked ? "text-faint" : "text-foreground")}>{typeof size === "string" ? <Figure>{size}</Figure> : size}</span>
        ) : null}
      </Box>
      {open ? (
        <Button size="icon" variant="ghost" aria-label={open.label} title={open.label} onClick={open.run}>
          <FolderOpen aria-hidden />
        </Button>
      ) : null}
    </li>
  );
}

/** One thing to know before the button works. Its height does not follow its state (`tall`: two lines under the title). */
export function DeleteNote({ tone = "plain", mark, title, children, action, tall = false }: { tone?: "plain" | "warning"; tall?: boolean; mark: ReactNode; title: ReactNode; children?: ReactNode; action?: ReactNode }) {
  return (
    <div role="status" className={cn("flex items-center gap-3 rounded-xl border py-3 pl-[44px]", tall ? "min-h-[86px]" : "min-h-[67px]", tone === "warning" ? "border-warning/40 bg-warning/10 pr-4" : "border-transparent pr-11")}>
      <span className="grid size-4 shrink-0 place-items-center [&_svg]:size-4">{mark}</span>
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        {children ? <p className={cn("mt-0.5 text-[12px] leading-relaxed", tone === "warning" ? "text-foreground" : "text-muted-foreground")}>{children}</p> : null}
      </div>
      {action}
    </div>
  );
}

/** Everything a folder holds, for a note: all of it can be read, in three lines that scroll. */
export function AllNames({ names }: { names: readonly string[] }) {
  return <span className="block max-h-[3lh] overflow-y-auto break-words">{names.join(" · ")}</span>;
}

/** What is not deleted, or what the choice means (`icon`). */
export function KeptLine({ icon: Icon = ShieldCheck, children }: { icon?: LucideIcon; children: ReactNode }) {
  return (
    <p className={cn("flex items-start gap-3 text-[12px] leading-relaxed text-muted-foreground", ICON)}>
      <Icon className="mt-0.5 size-4 shrink-0" aria-hidden />
      <span className="min-w-0">{children}</span>
    </p>
  );
}

/** The other way out: nothing is deleted. Its icon and words stand in the columns above it. */
export function KeepFiles({ disabled, onClick, children }: { disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <Button size="sm" variant="ghost" className="mt-1.5 ml-[33px] gap-3" disabled={disabled} onClick={onClick}>
      <ListX />
      {children}
    </Button>
  );
}

/** A button's icon and words; as wide as the longest of `widest`, so another choice moves nothing. */
export function DeleteLabel({ icon, text, widest = [] }: { icon: ReactNode; text: string; widest?: readonly string[] }) {
  const line = (words: string) => (
    <>
      <span className="grid size-4 shrink-0 place-items-center">{icon}</span>
      {words}
    </>
  );
  return (
    <span className="grid tabular-nums">
      <span className="col-start-1 row-start-1 flex items-center justify-center gap-2">{line(text)}</span>
      {widest.map((words) => (
        <span key={words} aria-hidden className="invisible col-start-1 row-start-1 flex items-center gap-2">
          {line(words)}
        </span>
      ))}
    </span>
  );
}
