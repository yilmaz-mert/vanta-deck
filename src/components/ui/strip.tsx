import { ArrowDownToLine, CircleAlert, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * One thing to know about the page below, with at most one thing to do about it.
 * `offer`: something newer is ready (a service update). Not amber, which is only for warnings:
 * the menu's 2 px brand edge and an icon, with the action as the primary button.
 */
export function Strip({
  tone,
  children,
  action,
}: {
  tone: "warning" | "info" | "error" | "offer";
  children: ReactNode;
  action?: ReactNode;
}) {
  const Icon = tone === "error" ? CircleAlert : tone === "offer" ? ArrowDownToLine : TriangleAlert;
  return (
    <div
      role={tone === "info" || tone === "offer" ? "status" : "alert"}
      className={cn(
        "relative flex flex-wrap items-center gap-x-4 gap-y-2.5 rounded-[14px] border px-4 py-3 text-[13px] leading-relaxed text-foreground",
        tone === "warning" ? "border-warning/40" : tone === "error" ? "border-destructive/40" : "border-hairline",
      )}
    >
      {tone === "offer" ? <span aria-hidden className="absolute inset-y-3 left-0 w-[2px] rounded-full bg-brand" /> : null}
      <div className="flex min-w-0 flex-1 basis-[320px] items-start gap-2.5">
        {tone === "info" ? null : (
          <Icon
            className={cn("mt-[3px] size-4 shrink-0", tone === "error" ? "text-destructive" : tone === "warning" ? "text-warning" : "text-foreground")}
            aria-hidden
          />
        )}
        <div className="min-w-0">{children}</div>
      </div>
      {action}
    </div>
  );
}
