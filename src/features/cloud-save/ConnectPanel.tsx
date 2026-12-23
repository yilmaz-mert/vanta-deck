import { ExternalLink, LogIn, RotateCcw, X } from "lucide-react";
import type { ReactNode } from "react";
import { cancelConnect, connectDrive, reopenConsent, useCloud } from "@/app/cloud";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { ConnectPhase } from "@/lib/tauri";
import { type ConnectView, lostText } from "./connect-view";

/**
 * Connecting Drive for someone who never did it: what it is for, the three
 * steps and one button. The steps stay while Google's page is open. A
 * connection Google ended is told here too, with the button to renew it.
 */
export function ConnectPanel({ view }: { view: ConnectView }) {
  const t = useT();
  const c = t.cloud.connect;
  const lost = useCloud((s) => (s.status ? lostText(s.status.settings) : "lostKept"));
  const usesStored = useCloud((s) => s.status !== null && s.status.builtInClient && s.status.clientConfigured);
  const failure = useCloud((s) => (s.connectFailure?.from === "page" ? s.connectFailure : null));
  const first = view.panel === "first";

  return (
    <Panel className="mt-6">
      <PanelHeader title={first ? c.title : c.lostTitle} />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[64ch] text-[13px] leading-relaxed text-muted-foreground">{first ? c.body : c[lost]}</p>
        {view.button === null ? null : (
          <>
            <ol className="mt-4 flex flex-col gap-2.5">
              {c.quickSteps.map((step, i) => (
                <Step key={step} n={i + 1}>
                  <p className="text-[13px] text-foreground">{step}</p>
                </Step>
              ))}
            </ol>
            {view.waiting ? (
              <WaitingForGoogle phase={view.waiting} className="mt-5" />
            ) : (
              <>
                {failure ? (
                  <p role="alert" className="mt-4 max-w-[64ch] text-[13px] leading-relaxed text-destructive">
                    {describeError(failure.message, failure.coded, t)}
                  </p>
                ) : null}
                <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2">
                  <Button variant="primary" onClick={() => void connectDrive("page")}>
                    {view.button === "retry" ? <RotateCcw /> : <LogIn />}
                    {{ connect: c.withGoogle, retry: t.common.retry, reconnect: c.reconnect }[view.button]}
                  </Button>
                  {usesStored ? <span className="text-[12px] text-faint">{c.usesStored}</span> : null}
                </div>
              </>
            )}
          </>
        )}
      </div>
    </Panel>
  );
}

/** One of a real sequence of steps, with its number. */
export function Step({ n, children }: { n: number; children: ReactNode }) {
  return (
    <li className="flex gap-3.5">
      <span className="tabular-nums grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-elevated text-[12px] text-muted-foreground">{n}</span>
      <div className="min-w-0 pt-0.5">{children}</div>
    </li>
  );
}

/**
 * Google's page is open in the browser: the way back to it, and out. Once
 * Google answered there is no way back; the button stays in its place, so
 * nothing moves under the pointer.
 */
export function WaitingForGoogle({ phase, className }: { phase: ConnectPhase; className?: string }) {
  const c = useT().cloud.connect;
  const finishing = phase === "finishing";
  return (
    <div className={className}>
      <div role="status" className="flex items-start gap-3">
        <VantaLoader size={16} className="mt-0.5 shrink-0" />
        <div className="min-w-0">
          <p className="text-[13px] font-medium text-foreground">{finishing ? c.finishing : c.waiting}</p>
          <p className="mt-0.5 max-w-[60ch] text-[13px] leading-relaxed text-muted-foreground">{finishing ? c.finishingHint : c.waitingHint}</p>
        </div>
      </div>
      <div className="mt-4 flex flex-wrap gap-2">
        <Button title={c.reopenHint} disabled={phase !== "waiting"} onClick={() => void reopenConsent()}>
          <ExternalLink />
          {c.reopen}
        </Button>
        <Button variant="ghost" onClick={cancelConnect}>
          <X />
          {c.cancel}
        </Button>
      </div>
    </div>
  );
}
