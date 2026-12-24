import { ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** What only a few need, one click away. */
export function Disclosure({ label, open = false, className, children }: { label: string; open?: boolean; className?: string; children: ReactNode }) {
  return (
    <details open={open} className={cn("group", className)}>
      <summary className="flex w-fit cursor-pointer list-none items-center gap-1 rounded outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <ChevronRight className="size-3.5 shrink-0 transition-transform duration-150 group-open:rotate-90" aria-hidden />
        {label}
      </summary>
      {children}
    </details>
  );
}
