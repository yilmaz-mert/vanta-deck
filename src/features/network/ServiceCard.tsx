import { Check, type LucideIcon } from "lucide-react";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { ServiceStatus } from "@/lib/tauri";

const TONES: Record<ServiceStatus["state"], StatusTone> = {
  notInstalled: "idle",
  stopped: "idle",
  needsElevation: "warn",
  running: "ok",
  error: "warn",
};

/** A Phase 3 component: its state, what it does and what it promises. Nothing to press until it can be installed. */
export function ServiceCard({
  icon,
  copy,
  status,
}: {
  icon: LucideIcon;
  copy: { title: string; summary: string; points: readonly string[]; later: string };
  /** `null` until read. */
  status: ServiceStatus | null;
}) {
  const t = useT();
  return (
    <Panel className="max-w-[760px]">
      <PanelHeader
        icon={icon}
        title={copy.title}
        aside={
          status ? (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={TONES[status.state]} />
              {t.network.states[status.state]}
            </span>
          ) : null
        }
      />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[14px] leading-relaxed text-foreground">{copy.summary}</p>
        {status?.state === "error" ? (
          <p role="alert" className="mt-2 text-[12px] text-destructive">
            {describeError(status.message, { code: status.code, params: {} }, t)}
          </p>
        ) : null}
        <ul className="mt-4 flex flex-col gap-2.5">
          {copy.points.map((point) => (
            <li key={point} className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
              <Check className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
              {point}
            </li>
          ))}
        </ul>
        <p className="mt-5 border-t border-hairline pt-3.5 text-[12px] leading-relaxed text-faint">{copy.later}</p>
      </div>
    </Panel>
  );
}
