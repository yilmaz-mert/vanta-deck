import { upper, useT } from "@/i18n";
import { sourceName, sourceShort } from "@/lib/stores";
import type { Source } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Where a copy of a game is from, its store or who packed it: one faint mono word, no logo. The cover stays clean. */
export function StoreMark({ source, className }: { source: Source; className?: string }) {
  const other = useT().library.otherSource;
  return (
    <span title={sourceName(source, other)} className={cn("numeric shrink-0 text-[11px] leading-none tracking-[0.06em] text-faint", className)}>
      {sourceShort(source, upper(other))}
    </span>
  );
}
