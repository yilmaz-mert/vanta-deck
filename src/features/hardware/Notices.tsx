import { RefreshCw } from "lucide-react";
import { useMemo } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Strip } from "@/components/ui/strip";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { HardwareProblem, HardwareState } from "@/lib/tauri";
import { installHardware, useHardwarePage, useLive } from "./hardware-store";
import { problems, strips } from "./hardware-view";

/** Installs the files and permissions again; also how an update comes. */
export function RepairButton({ label, primary = false }: { label: string; primary?: boolean }) {
  const t = useT().hardware.setup;
  const busy = useHardwarePage((s) => s.busy);
  return (
    <Button size="sm" variant={primary ? "primary" : "secondary"} disabled={busy !== null} title={t.repairHint} onClick={() => void installHardware()}>
      {busy === "install" ? <VantaLoader size={16} tone="mono" /> : <RefreshCw aria-hidden />}
      {busy === "install" ? t.installing : label}
    </Button>
  );
}

/** What is wrong or worth knowing above the cards, most pressing first. */
export function Notices({ state }: { state: HardwareState }) {
  const t = useT().hardware;
  return (
    <>
      <Failure />
      <Problems />
      {strips(state).map((id) => (
        <Strip key={id} tone={id === "repair" ? "warning" : "offer"} action={<RepairButton label={t.setup[id]} primary={id === "update"} />}>
          {t.strips[id]}
        </Strip>
      ))}
    </>
  );
}

/** Why the last action failed; stays until the next one. */
export function Failure() {
  const t = useT().hardware.setup;
  const failure = useHardwarePage((s) => s.failure);
  if (failure === null) return null;
  return (
    <Strip tone="error" action={failure.repair ? <RepairButton label={t.repair} /> : undefined}>
      <p className="font-medium">{failure.title}</p>
      <p className="text-muted-foreground select-text">{failure.message}</p>
    </Strip>
  );
}

function Problems() {
  const m = useT();
  // As text, so that the same problems are not drawn again every second.
  const said = useLive((telemetry) => JSON.stringify(problems(telemetry?.service ?? null)));
  const found = useMemo(() => JSON.parse(said) as HardwareProblem[], [said]);
  return found.map((p) => (
    <Strip key={p.code} tone={p.code === "hardware.critical" ? "error" : "warning"}>
      {describeError(p.message, { code: p.code, params: {} }, m)}
    </Strip>
  ));
}
