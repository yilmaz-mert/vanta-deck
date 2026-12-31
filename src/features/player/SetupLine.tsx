import { CircleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { usePlayer } from "@/app/player";
import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import { formatPercent } from "@/lib/format";
import { setupShare } from "./player-view";

/** How far the one-time download is, or why it failed; `children` while there is neither. Three lines high whatever it says. */
export function SetupLine({ children }: { children?: ReactNode }) {
  const m = useT();
  const step = usePlayer((s) => s.state?.step ?? null);
  const problem = usePlayer((s) => s.state?.problem ?? null);
  const share = setupShare(step);
  return (
    <div className="min-h-[64px]" aria-live="polite">
      {step !== null ? (
        <>
          <p className="flex items-baseline justify-between text-[13px] text-foreground">
            {m.player.setup.step[step.phase]}
            <span className="numeric text-[12px] text-muted-foreground">{share === null ? null : formatPercent(share)}</span>
          </p>
          <ProgressBar className="mt-2" label={m.player.setup.step[step.phase]} value={share} work="download" />
        </>
      ) : problem !== null ? (
        <p className="flex items-start gap-2 text-[13px] leading-relaxed text-warning">
          <CircleAlert className="mt-[3px] size-4 shrink-0" aria-hidden />
          {describeError(problem.message, problem.code, m)}
        </p>
      ) : (
        children
      )}
    </div>
  );
}
