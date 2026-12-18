import { STORE_NAME, STORE_SHORT } from "@/lib/stores";
import type { Store } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** The store a game came from: one faint mono word, no logo. The cover stays clean. */
export function StoreMark({ store, className }: { store: Store; className?: string }) {
  return (
    <span title={STORE_NAME[store]} className={cn("numeric shrink-0 text-[11px] leading-none tracking-[0.06em] text-faint", className)}>
      {STORE_SHORT[store]}
    </span>
  );
}
