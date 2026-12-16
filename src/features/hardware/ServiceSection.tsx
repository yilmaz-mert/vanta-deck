import { Fan, Trash2 } from "lucide-react";
import { useCoreStatus } from "@/app/core-status";
import { loadHardware, useFreshHardware, useHardware } from "@/app/hardware";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { SERVICE_TONES } from "@/components/network/DpiBadge";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ServiceCard } from "@/components/ui/service-card";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import { errorMessage, type HardwareState, ipc } from "@/lib/tauri";
import { hardwareDiagnosis } from "./diagnosis";
import { uninstallHardware, useHardwarePage } from "./hardware-store";
import { Failure, RepairButton } from "./Notices";
import { StartWithWindows } from "./StartWithWindows";

/** The hardware service in Settings → System Services. Installing it is the page's own card: there it says what it brings. */
export function HardwareServiceSection() {
  const m = useT();
  const t = m.hardware;
  const s = m.settings.services;
  useFreshHardware();
  const state = useHardware((h) => h.state);
  const loadError = useHardware((h) => h.loadError);
  const navigate = useUiStore((u) => u.navigate);

  if (state === null) {
    return (
      <ServiceCard
        icon={Fan}
        title={t.service}
        status={{ tone: loadError === null ? "idle" : "warn", text: loadError === null ? "…" : t.loadFailed }}
        problem={loadError}
        {...(loadError === null
          ? {}
          : {
              actions: (
                <Button size="sm" onClick={() => void loadHardware()}>
                  {m.common.retry}
                </Button>
              ),
            })}
      />
    );
  }
  const { status } = state;
  const shown = { tone: SERVICE_TONES[status.state], text: m.network.states[status.state] };
  if (status.state === "notInstalled") {
    return (
      <ServiceCard
        icon={Fan}
        title={t.service}
        status={shown}
        actions={
          <Button size="sm" onClick={() => navigate("hardware")}>
            <Fan aria-hidden />
            {t.commands.open}
          </Button>
        }
      >
        <p className="max-w-[76ch] text-[13px] leading-relaxed text-muted-foreground">{s.absent.hardware}</p>
      </ServiceCard>
    );
  }
  return (
    <>
      <Failure />
      <ServiceCard
        icon={Fan}
        title={t.service}
        status={shown}
        problem={status.state === "error" ? describeError(status.message, { code: status.code, params: {} }, m) : null}
        facts={[
          { term: s.version, value: state.updateAvailable ? s.outdated : state.serviceVersion },
          { term: s.pawnio, value: state.pawnioVersion ?? s.noDriver, hint: s.pawnioHint },
        ]}
        actions={<Actions state={state} />}
      >
        <StartWithWindows on={state.startOnBoot} />
      </ServiceCard>
      <RemoveDialog />
    </>
  );
}

function Actions({ state }: { state: HardwareState }) {
  const m = useT();
  const s = m.settings.services;
  const busy = useHardwarePage((h) => h.busy);
  const ask = useHardwarePage((h) => h.ask);
  const version = useCoreStatus((c) => (c.snapshot.state === "ready" ? c.snapshot.info.version : "?"));
  return (
    <>
      <RepairButton label={state.updateAvailable ? m.hardware.setup.update : m.hardware.setup.repair} />
      <CopyButton
        label={s.copyInfo}
        hint={s.copyInfoHint.hardware}
        // Nobody may be looking at the measurements: this asks for one.
        text={async () => hardwareDiagnosis(version, state, await ipc.hardware.nextTelemetry(null).catch(() => null))}
        onFail={(e) => notify({ tone: "error", title: s.copyFailed, message: errorMessage(e) })}
      />
      <Button size="sm" variant="ghost" className="ml-auto text-destructive" disabled={busy !== null} onClick={() => ask({ what: "uninstall" })}>
        {busy === "uninstall" ? <VantaLoader size={16} tone="mono" /> : <Trash2 aria-hidden />}
        {busy === "uninstall" ? m.hardware.remove.running : s.remove}
      </Button>
    </>
  );
}

function RemoveDialog() {
  const m = useT();
  const t = m.hardware.remove;
  const open = useHardwarePage((h) => h.asking?.what === "uninstall");
  const ask = useHardwarePage((h) => h.ask);
  return (
    <Dialog open={open} onOpenChange={(on) => ask(on ? { what: "uninstall" } : null)}>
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
          <Button className="text-destructive" onClick={() => void uninstallHardware()}>
            <Trash2 aria-hidden />
            {t.action}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
