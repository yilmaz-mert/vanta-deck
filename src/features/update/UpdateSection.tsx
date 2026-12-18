import { ArrowDownToLine, ExternalLink, RefreshCw } from "lucide-react";
import { useEffect } from "react";
import { formatAgo } from "@/app/cloud";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { checkForUpdate, installUpdate, openUpdateNotes, setAutoCheck, startUpdates, useUpdate } from "./store";
import { updateLine } from "./update-view";

/** Settings → system: the version, "Check now", what is new and the automatic check. */
export function UpdateSection() {
  const status = useUpdate((s) => s.status);
  const t = useT().settings.update;

  useEffect(startUpdates, []);
  // A quick answer changes nothing on screen until it is in.
  const checking = useSteady(status?.checking ?? false);

  const line = status ? updateLine({ ...status, checking }) : null;
  const text =
    line === null
      ? "…"
      : {
          checking: t.checking,
          never: t.never,
          unreachable: t.unreachable,
          upToDate: line.kind === "upToDate" ? t.upToDate(formatAgo(line.at)) : "",
          offered: line.kind === "offered" ? t.offered(line.version) : "",
        }[line.kind];
  const offered = status?.phase.state === "available" || status?.phase.state === "failed";

  return (
    <Panel data-setting="update">
      <PanelHeader title={t.title} />
      <div className="flex flex-col gap-4 px-5 pt-2 pb-5">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">
              {t.version} <span className="numeric">{status ? `v${status.current}` : "…"}</span>
            </p>
            <p className={cn("mt-0.5 text-[12px] leading-relaxed", line?.kind === "unreachable" ? "text-warning" : "text-muted-foreground")}>
              {text}
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            {offered ? (
              <Button size="sm" variant="primary" onClick={() => void installUpdate()}>
                <ArrowDownToLine />
                {t.install}
              </Button>
            ) : null}
            <Button size="sm" disabled={!status || status.checking} onClick={() => void checkForUpdate()}>
              {/* The label stays put while it asks; only the icon turns. */}
              <RefreshCw className={cn(checking && "animate-spin")} />
              {t.checkNow}
            </Button>
            <Button size="sm" variant="ghost" onClick={openUpdateNotes}>
              <ExternalLink />
              {t.notes}
            </Button>
          </div>
        </div>
        <div className="flex items-start gap-4 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">{t.auto}</p>
            <p className="mt-0.5 max-w-[68ch] text-[12px] leading-relaxed text-muted-foreground">{t.autoHint}</p>
          </div>
          <Switch
            checked={status?.autoCheck ?? false}
            disabled={!status}
            aria-label={t.auto}
            // Hidden until Rust has answered: it does not slide from off to on.
            className={cn("mt-0.5", !status && "invisible")}
            onCheckedChange={(on) => void setAutoCheck(on)}
          />
        </div>
      </div>
    </Panel>
  );
}
