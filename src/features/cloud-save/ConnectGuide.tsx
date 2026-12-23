import { Check, ChevronDown, ExternalLink, LogIn, X } from "lucide-react";
import { type FormEvent, useState } from "react";
import { useCloud } from "@/app/cloud";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const SCOPE = <span className="numeric text-foreground">drive.file</span>;

/**
 * A release carries Vanta Deck's own Google client (Step 16.26): one button.
 * The user's own client stays under "Advanced"; dev builds and forks have
 * only that.
 */
export function ConnectGuide() {
  const builtIn = useCloud((s) => s.status?.builtInClient ?? false);
  return builtIn ? <QuickConnect /> : <OwnClientGuide className="mt-6" />;
}

/** One consent flow at a time; `status.connecting` also covers a flow another panel started. */
function useConnect() {
  const connecting = useCloud((s) => s.status?.connecting ?? false);
  const setStatus = useCloud((s) => s.setStatus);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  /** Empty id and secret: the stored own client, else the built-in one. */
  const connect = async (clientId: string, secret: string): Promise<boolean> => {
    setBusy(true);
    setError(null);
    try {
      const next = await ipc.cloud.connect(clientId, secret);
      setStatus(next);
      notify({ tone: "success", title: getT().cloud.connect.connected, message: next.accountEmail ?? undefined });
      return true;
    } catch (e) {
      setError(errorMessage(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  return { connect, error, waiting: busy || connecting };
}

function Waiting() {
  const c = useT().cloud.connect;
  return (
    <div className="flex flex-1 flex-col px-5 pt-2 pb-5" aria-live="polite">
      <div className="flex items-center gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3.5">
        <VantaLoader size={16} className="shrink-0" />
        <div className="min-w-0">
          <p className="text-[13px] font-medium text-foreground">{c.waiting}</p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{c.waitingHint}</p>
        </div>
      </div>
      <Button className="mt-4 self-start" onClick={() => void ipc.cloud.cancelConnect().catch(() => {})}>
        <X />
        {c.cancel}
      </Button>
    </div>
  );
}

function QuickConnect() {
  const c = useT().cloud.connect;
  const ownStored = useCloud((s) => s.status?.clientConfigured ?? false);
  const { connect, error, waiting } = useConnect();
  const [advanced, setAdvanced] = useState(false);

  return (
    <>
      <Panel className="mt-6">
        <PanelHeader title={c.title} />
        {waiting ? (
          <Waiting />
        ) : (
          <div className="px-5 pt-1 pb-5">
            <p className="max-w-[64ch] text-[13px] leading-relaxed text-muted-foreground">{c.quickBody}</p>
            <ul className="mt-3 flex flex-col gap-1.5">
              {c.quickPoints.map((point) => (
                <li key={point} className="flex gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
                  <Check className="mt-1 size-3.5 shrink-0 text-faint" aria-hidden />
                  <span>
                    <Rich text={point} values={{ scope: SCOPE }} />
                  </span>
                </li>
              ))}
            </ul>
            {error ? (
              <p role="alert" className="mt-3 text-[13px] text-destructive">
                {error}
              </p>
            ) : null}
            <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2">
              <Button variant="primary" onClick={() => void connect("", "")}>
                <LogIn />
                {c.withGoogle}
              </Button>
              {ownStored ? <span className="text-[12px] text-faint">{c.usesStored}</span> : null}
            </div>
          </div>
        )}
      </Panel>
      <Button size="sm" variant="ghost" className="mt-3 self-start" aria-expanded={advanced} onClick={() => setAdvanced((v) => !v)}>
        {c.advanced}
        <ChevronDown className={cn("transition-transform", advanced && "rotate-180")} />
      </Button>
      {advanced ? <OwnClientGuide className="mt-2" /> : null}
    </>
  );
}

/** A real sequence: the user does these steps in this order in Google Cloud Console. */
function OwnClientGuide({ className }: { className: string }) {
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
            <li key={step.title} className="flex gap-3.5">
              <span className="tabular-nums grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-elevated text-[12px] text-muted-foreground">
                {i + 1}
              </span>
              <div className="min-w-0 pt-0.5">
                <p className="text-[13px] font-medium text-foreground">{step.title}</p>
                <p className="mt-0.5 max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{step.detail}</p>
              </div>
            </li>
          ))}
        </ol>
      </Panel>
      <ConnectForm />
    </div>
  );
}

function ConnectForm() {
  const c = useT().cloud.connect;
  const stored = useCloud((s) => s.status?.clientConfigured ?? false);
  const { connect, error, waiting } = useConnect();
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (await connect(clientId, secret)) {
      setClientId("");
      setSecret("");
    }
  };

  return (
    <Panel className="col-span-12 @4xl:col-span-5">
      <PanelHeader title={c.ownFormTitle} />
      {waiting ? (
        <Waiting />
      ) : (
        <form onSubmit={(e) => void submit(e)} className="flex flex-1 flex-col gap-3 px-5 pt-2 pb-5">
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
            <Button type="submit" variant="primary" disabled={clientId.trim() === "" || secret.trim() === ""}>
              <ExternalLink />
              {c.inBrowser}
            </Button>
            {stored ? (
              <Button onClick={() => void connect("", "")}>
                <LogIn />
                {c.withStored}
              </Button>
            ) : null}
          </div>
        </form>
      )}
    </Panel>
  );
}
