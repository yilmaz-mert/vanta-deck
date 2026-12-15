import { ExternalLink, KeyRound, LogIn, ShieldCheck, X } from "lucide-react";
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

/** A real sequence: the user does these steps in this order in Google Cloud Console. */
export function ConnectGuide() {
  const c = useT().cloud.connect;
  return (
    <div className="mt-7 grid grid-cols-12 gap-3">
      <Panel className="col-span-12 @4xl:col-span-7">
        <PanelHeader icon={KeyRound} title={c.ownClient} />
        <p className="max-w-[64ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
          <Rich text={c.ownClientBody} values={{ scope: <span className="numeric text-foreground">drive.file</span> }} />
        </p>
        <ol className="flex flex-col gap-4 px-5 pt-4 pb-5">
          {c.steps.map((step, i) => (
            <li key={step.title} className="flex gap-3.5">
              <span className="numeric grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-elevated text-[12px] text-muted-foreground">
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
  const status = useCloud((s) => s.status);
  const setStatus = useCloud((s) => s.setStatus);
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const stored = status?.clientConfigured ?? false;
  const waiting = busy || (status?.connecting ?? false);

  const connect = async (useStored: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const next = await ipc.cloud.connect(useStored ? "" : clientId, useStored ? "" : secret);
      setStatus(next);
      setClientId("");
      setSecret("");
      notify({ tone: "success", title: getT().cloud.connect.connected, message: next.accountEmail ?? undefined });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void connect(false);
  };

  return (
    <Panel className="col-span-12 @4xl:col-span-5">
      <PanelHeader icon={ShieldCheck} title={c.title} />
      {waiting ? (
        <div className="flex flex-1 flex-col px-5 pt-2 pb-5" aria-live="polite">
          <div className="flex items-center gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3.5">
            <VantaLoader size={16} className="shrink-0" />
            <div className="min-w-0">
              <p className="text-[13px] font-medium text-foreground">{c.waiting}</p>
              <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
                {c.waitingHint}
              </p>
            </div>
          </div>
          <Button className="mt-4 self-start" onClick={() => void ipc.cloud.cancelConnect().catch(() => {})}>
            <X />
            {c.cancel}
          </Button>
        </div>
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
          <p className="text-[12px] leading-relaxed text-faint">
            {c.stored}
          </p>
          <div className="mt-auto flex flex-wrap items-center gap-2 pt-2">
            <Button type="submit" variant="primary" disabled={clientId.trim() === "" || secret.trim() === ""}>
              <ExternalLink />
              {c.inBrowser}
            </Button>
            {stored ? (
              <Button onClick={() => void connect(true)}>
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
