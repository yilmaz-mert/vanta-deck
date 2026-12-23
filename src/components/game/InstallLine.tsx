import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatEta, formatPercent } from "@/lib/format";
import type { InstallProgress } from "@/lib/tauri";
import { installBarState, installRatio } from "@/lib/torrent-summary";
import { cn } from "@/lib/utils";

/**
 * A running install in two lines: the bar of the whole install, then percent,
 * what it is doing and the time left. The same on its download's card, the
 * overview and the tray widget. The repack's own wizard tells nobody how far
 * it is: its bar sweeps.
 */
export function InstallLine({ install, className }: { install: InstallProgress; className?: string }) {
  const t = useT().torrent;
  const e = t.install.engine;
  const ratio = installRatio(install);
  const doing = install.cancelRequested ? e.stopping : install.engine === "wizard" ? t.install.wizardOpen : e.stages[install.stage ?? "preparing"];
  return (
    <div className={cn("min-w-0", className)}>
      <ProgressBar label={e.progressOf(install.name)} value={ratio} state={installBarState(install)} work="install" />
      <p className="mt-1.5 flex min-w-0 items-baseline gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
        {ratio !== null ? <span className="numeric min-w-[6ch] shrink-0 text-foreground">{formatPercent(ratio)}</span> : null}
        <span className="min-w-0 truncate">{doing}</span>
        {install.etaSecs !== null && !install.cancelRequested ? <span className="ml-auto shrink-0"><Rich text={t.eta.left("{eta}")} values={{ eta: <span className="numeric">{formatEta(install.etaSecs)}</span> }} /></span> : null}
      </p>
    </div>
  );
}
