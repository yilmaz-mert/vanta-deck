import { ChevronDown, ExternalLink, LogIn } from "lucide-react";
import { type FormEvent, useState } from "react";
import { type ConnectFailure, connectDrive, useCloud } from "@/app/cloud";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { describeError } from "@/lib/error-text";
import type { ConnectPhase } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { Step, WaitingForGoogle } from "./ConnectPanel";

const SCOPE = <span className="numeric text-foreground">drive.file</span>;

const useFormFailure = (): ConnectFailure | null => useCloud((s) => (s.connectFailure?.from === "form" ? s.connectFailure : null));

/** The way with an own Google client, folded at the bottom of the page. */
export function AdvancedConnect({ waiting }: { waiting: ConnectPhase | null }) {
  const c = useT().cloud.connect;
  const failure = useFormFailure();
  const [open, setOpen] = useState(false);
  // Its form's failure opens it, also after the page was left meanwhile.
  const [seen, setSeen] = useState<ConnectFailure | null>(null);
  if (failure !== seen) {
    setSeen(failure);
    if (failure) setOpen(true);
  }
  return (
    <>
      <Button size="sm" variant="ghost" className="mt-6 ml-2 self-start" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        {c.advanced}
        <ChevronDown className={cn("transition-transform", open && "rotate-180")} />
      </Button>
      {open ? <OwnClientGuide className="mt-2" waiting={waiting} folded /> : null}
    </>
  );
}

/**
 * A real sequence: the user does these steps in this order in Google Cloud
 * Console. `folded`: the page's own panel above it has the main button and
 * says that Google is waited for.
 */
export function OwnClientGuide({ className, waiting, folded = false }: { className: string; waiting: ConnectPhase | null; folded?: boolean }) {
  const c = useT().cloud.connect;
  return (
    <div className={cn("grid grid-cols-12 gap-3", className)}>
      <Panel className="col-span-12 @4xl:col-span-7">
        <PanelHeader title={c.ownClient} />
        <p className="max-w-[64ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
          <Rich text={c.ownClientBody} values={{ scope: SCOPE }} />
        </p>
        <ol className="flex flex-col gap-4 px-5 pt-4 pb-5">
          {c.steps.map((step, i) => (
            <Step key={step.title} n={i + 1}>
              <p className="text-[13px] font-medium text-foreground">{step.title}</p>
              <p className="mt-0.5 max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{step.detail}</p>
            </Step>
          ))}
        </ol>
      </Panel>
      <ConnectForm waiting={waiting} folded={folded} />
    </div>
  );
}

function ConnectForm({ waiting, folded }: { waiting: ConnectPhase | null; folded: boolean }) {
  const t = useT();
  const c = t.cloud.connect;
  const stored = useCloud((s) => s.status?.clientConfigured ?? false);
  const failure = useFormFailure();
  const error = failure && describeError(failure.message, failure.coded, t);
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  // Folded, the page's own button already uses a stored client.
  const offersStored = stored && !folded;
  // One filled button: the stored client's, until something is typed.
  const storedFirst = offersStored && clientId.trim() === "" && secret.trim() === "";

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void connectDrive("form", clientId, secret);
  };

  return (
    <Panel className="col-span-12 @4xl:col-span-5">
      <PanelHeader title={c.ownFormTitle} />
      {waiting && !folded ? (
        <WaitingForGoogle phase={waiting} className="px-5 pt-2 pb-5" />
      ) : (
        <form onSubmit={submit} className="flex flex-1 flex-col gap-3 px-5 pt-2 pb-5">
          <Field id="cloud-client-id" label="Client ID">
            <Input
              id="cloud-client-id"
              autoComplete="off"
              spellCheck={false}
              value={clientId}
              onChange={(e) => setClientId(e.target.value)}
              placeholder="1234-abc.apps.googleusercontent.com"
              className="numeric"
            />
          </Field>
          <Field id="cloud-client-secret" label="Client Secret" error={error}>
            <Input
              id="cloud-client-secret"
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder="GOCSPX-…"
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? "cloud-client-secret-error" : undefined}
              className="numeric"
            />
          </Field>
          <p className="text-[12px] leading-relaxed text-faint">{c.stored}</p>
          <div className="mt-auto flex flex-wrap items-center gap-2 pt-2">
            {offersStored ? (
              <Button variant={storedFirst ? "primary" : "secondary"} onClick={() => void connectDrive("form")}>
                <LogIn />
                {c.withStored}
              </Button>
            ) : null}
            <Button type="submit" variant={folded || storedFirst ? "secondary" : "primary"} disabled={waiting !== null || clientId.trim() === "" || secret.trim() === ""}>
              <ExternalLink />
              {c.inBrowser}
            </Button>
          </div>
        </form>
      )}
    </Panel>
  );
}
