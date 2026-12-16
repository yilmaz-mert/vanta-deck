import { CircleAlert, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** One thing to know about the page below, with at most one thing to do about it. */
export function Strip({ tone, children, action }: { tone: "warning" | "info" | "error"; children: ReactNode; action?: ReactNode }) {
  const Icon = tone === "error" ? CircleAlert : TriangleAlert;
  return (
    <div
      role={tone === "info" ? "status" : "alert"}
      className={cn(
        "flex flex-wrap items-center gap-x-4 gap-y-2.5 rounded-[14px] border px-4 py-3 text-[13px] leading-relaxed text-foreground",
        tone === "warning" ? "border-warning/40" : tone === "error" ? "border-destructive/40" : "border-hairline",
      )}
    >
      <div className="flex min-w-0 flex-1 basis-[320px] items-start gap-2.5">
        {tone === "info" ? null : <Icon className={cn("mt-[3px] size-4 shrink-0", tone === "error" ? "text-destructive" : "text-warning")} aria-hidden />}
        <div className="min-w-0">{children}</div>
      </div>
      {action}
    </div>
  );
}
