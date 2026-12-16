import { ShieldCheck, Trash2 } from "lucide-react";
import { useCoreStatus } from "@/app/core-status";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { SERVICE_TONES } from "@/components/network/DpiBadge";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ServiceCard } from "@/components/ui/service-card";
import { ToggleRow } from "@/components/ui/toggle-row";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import { type DpiState, errorMessage } from "@/lib/tauri";
import { Failure, RepairButton } from "./DpiNotices";
import { changeSettings, loadDpi, uninstallDpi, useDpi, useFreshDpi } from "./dpi-store";
import { dpiDiagnosis, WINDIVERT_VERSION } from "./dpi-view";
import { openNetwork } from "./network-store";

/** The DPI engine in Settings → System Services. Installing it is the page's own card: there it says what it brings. */
export function DpiServiceSection() {
  const m = useT();
  const t = m.network.dpi;
  const s = m.settings.services;
  useFreshDpi();
  const state = useDpi((d) => d.state);
  const loadError = useDpi((d) => d.loadError);
  const busy = useDpi((d) => d.busy !== null);

  if (state === null) {
    return (
      <ServiceCard
        icon={ShieldCheck}
        title={t.title}
        status={{ tone: loadError === null ? "idle" : "warn", text: loadError === null ? "…" : t.loadFailed }}
        problem={loadError}
        {...(loadError === null
          ? {}
          : {
              actions: (
                <Button size="sm" onClick={() => void loadDpi()}>
                  {m.common.retry}
                </Button>
              ),
            })}
      />
    );
  }
  const { status, warning } = state;
  const shown = { tone: SERVICE_TONES[status.state], text: m.network.states[status.state] };
  if (status.state === "notInstalled") {
    return (
      <ServiceCard
        icon={ShieldCheck}
        title={t.title}
        status={shown}
        actions={
          <Button size="sm" onClick={() => openNetwork("dpi")}>
            <ShieldCheck aria-hidden />
            {m.network.commands.dpi}
          </Button>
        }
      >
        <p className="max-w-[76ch] text-[13px] leading-relaxed text-muted-foreground">{s.absent.dpi}</p>
      </ServiceCard>
    );
  }
  return (
    <>
      <Failure />
      <ServiceCard
        icon={ShieldCheck}
        title={t.title}
        status={shown}
        problem={status.state === "error" ? describeError(status.message, { code: status.code, params: {} }, m) : warning === null ? null : describeError(warning.code, warning, m)}
        facts={[
          { term: s.version, value: state.updateAvailable ? s.outdated : state.serviceVersion },
          { term: s.windivert, value: WINDIVERT_VERSION, hint: s.windivertHint },
        ]}
        actions={<Actions state={state} />}
      >
        <ToggleRow title={s.startOnBoot} hint={s.startOnBootHint.dpi} checked={state.settings.startOnBoot} disabled={busy} onChange={(startOnBoot) => void changeSettings({ startOnBoot })} />
      </ServiceCard>
      <RemoveDialog />
    </>
  );
}

function Actions({ state }: { state: DpiState }) {
  const m = useT();
  const s = m.settings.services;
  const busy = useDpi((d) => d.busy);
  const ask = useDpi((d) => d.ask);
  const version = useCoreStatus((c) => (c.snapshot.state === "ready" ? c.snapshot.info.version : "?"));
  return (
    <>
      <RepairButton label={state.updateAvailable ? m.network.dpi.setup.update : m.network.dpi.setup.repair} />
      <CopyButton
        label={s.copyInfo}
        hint={s.copyInfoHint.dpi}
        text={() => Promise.resolve(dpiDiagnosis(version, state))}
        onFail={(e) => notify({ tone: "error", title: s.copyFailed, message: errorMessage(e) })}
      />
      <Button size="sm" variant="ghost" className="ml-auto text-destructive" disabled={busy !== null} onClick={() => ask("uninstall")}>
        {busy === "uninstall" ? <VantaLoader size={16} tone="mono" /> : <Trash2 aria-hidden />}
        {busy === "uninstall" ? m.network.dpi.remove.running : s.remove}
      </Button>
    </>
  );
}

function RemoveDialog() {
  const m = useT();
  const t = m.network.dpi.remove;
  const open = useDpi((d) => d.asking === "uninstall");
  const ask = useDpi((d) => d.ask);
  return (
    <Dialog open={open} onOpenChange={(on) => ask(on ? "uninstall" : null)}>
      <DialogContent size="sm" title={t.title} description={t.body}>
        <DialogBody>
          <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[13px] leading-relaxed text-muted-foreground">
            {t.points.map((point) => (
              <li key={point}>{point}</li>
            ))}
          </ul>
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="ghost">{m.common.cancel}</Button>
          </DialogClose>
          <Button className="text-destructive" onClick={() => void uninstallDpi()}>
            <Trash2 aria-hidden />
            {t.action}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
