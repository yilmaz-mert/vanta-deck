import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";
import { Panel, PanelHeader } from "./panel";
import { StatusDot, type StatusTone } from "./status-dot";

export interface ServiceFact {
  term: string;
  value: string;
  /** On hover. */
  hint?: string;
  /** The value is a phrase, not a version: in the interface face. */
  words?: boolean;
}

/**
 * A Windows service of ours in the settings: how it is, what is installed, and
 * below, divided by a line each, its settings and what can be done with it.
 */
export function ServiceCard({
  icon,
  title,
  status,
  problem = null,
  facts = [],
  children,
  actions,
}: {
  icon: LucideIcon;
  title: string;
  status: { tone: StatusTone; text: string };
  problem?: string | null;
  facts?: readonly ServiceFact[];
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <Panel>
      <PanelHeader
        icon={icon}
        title={title}
        aside={
          <span role="status" className="flex items-center gap-2.5 text-[13px] text-muted-foreground">
            <StatusDot tone={status.tone} />
            {status.text}
          </span>
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-2 pb-4">
        {problem === null ? null : (
          <p role="alert" className="max-w-[76ch] text-[13px] leading-relaxed text-destructive select-text">
            {problem}
          </p>
        )}
        {facts.length === 0 ? null : (
          <dl className="flex flex-wrap gap-x-10 gap-y-3">
            {facts.map(({ term, value, hint, words = false }) => (
              <div key={term} title={hint}>
                <dt className="text-[12px] text-faint">{term}</dt>
                <dd className={cn("mt-1 text-[13px] text-foreground", !words && "numeric")}>{value}</dd>
              </div>
            ))}
          </dl>
        )}
        {children === undefined ? null : <div className={cn((problem !== null || facts.length > 0) && "border-t border-hairline pt-4")}>{children}</div>}
        {actions === undefined ? null : <div className="flex flex-wrap items-center gap-2 border-t border-hairline pt-3.5">{actions}</div>}
      </div>
    </Panel>
  );
}
