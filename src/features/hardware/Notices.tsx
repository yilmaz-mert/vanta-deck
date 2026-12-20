import { RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { BusyButton } from "@/components/ui/busy-button";
import { Strip } from "@/components/ui/strip";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { HardwareProblem, HardwareState } from "@/lib/tauri";
import { installHardware, useHardwarePage, useLive } from "./hardware-store";
import { problems, strips } from "./hardware-view";
import { type Seen, steady } from "./steady";

/** Installs the files and permissions again; also how an update comes. */
export function RepairButton({ label, primary = false }: { label: string; primary?: boolean }) {
  const t = useT().hardware.setup;
  const busy = useHardwarePage((s) => s.busy);
  return (
    <BusyButton busy={busy === "install"} icon={<RefreshCw aria-hidden />} size="sm" variant={primary ? "primary" : "secondary"} disabled={busy !== null} title={t.repairHint} onClick={() => void installHardware()}>
      {label}
    </BusyButton>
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
  const found = useSteady(said);
  return found.map((p) => (
    <Strip key={p.code} tone={p.code === "hardware.critical" ? "error" : "warning"}>
      {describeError(p.message, { code: p.code, params: {} }, m)}
    </Strip>
  ));
}

/** The problems that have lasted (`steady`): one that comes and goes with each measurement does not open and close a strip above the cards. */
function useSteady(said: string): HardwareProblem[] {
  const seen = useRef(new Map<string, Seen<HardwareProblem>>());
  const [shown, setShown] = useState<HardwareProblem[]>([]);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const next = steady(seen.current, JSON.parse(said) as HardwareProblem[], Date.now());
    seen.current = next.seen;
    setShown((before) => (JSON.stringify(before) === JSON.stringify(next.shown) ? before : next.shown));
    if (next.wake === null) return;
    const timer = window.setTimeout(() => setTick((n) => n + 1), next.wake + 50);
    return () => window.clearTimeout(timer);
  }, [said, tick]);
  return shown;
}
