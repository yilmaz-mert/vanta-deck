import { Gauge, Pause, Play, RefreshCw, RotateCcw, Square } from "lucide-react";
import type { ReactNode } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { SERVICE_TONES } from "@/components/network/DpiBadge";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { StatusDot } from "@/components/ui/status-dot";
import { Strip } from "@/components/ui/strip";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { HardwareState, LiveHardwareService } from "@/lib/tauri";
import { boost, type HardwareAction, installHardware, pauseFans, setProfile, startHardware, stopHardware, useHardwarePage } from "./hardware-store";
import { type HardwareStrip, problems, strips } from "./hardware-view";

/** What the service is, which profile the fans follow, and the few things that act on all of them. */
export function ControlPanel({ state, live }: { state: HardwareState; live: LiveHardwareService | null }) {
  const m = useT();
  const t = m.hardware;
  const busy = useHardwarePage((s) => s.busy);
  const { status, activeProfile, heldProfile } = state;
  const running = status.state === "running";
  const paused = live?.engine.paused === true;
  const boosting = live?.engine.boostSecsLeft ?? 0;
  const used = heldProfile ?? activeProfile;
  const names: Partial<Record<string, string>> = t.profiles;
  const problem = status.state === "error" ? describeError(status.message, { code: status.code, params: {} }, m) : null;

  return (
    <Panel className="px-5 py-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
        <div className="min-w-0 flex-1 basis-[260px]" role="status">
          <p className="flex items-center gap-2.5 text-[14px] font-medium text-foreground">
            <StatusDot tone={SERVICE_TONES[status.state]} />
            {t.service}: {m.network.states[status.state]}
          </p>
          <p className="mt-1 text-[12px] text-muted-foreground">
            {!running ? t.status.stopped : paused ? t.status.paused : used === "bios" ? t.status.runningBios : t.status.running(names[used] ?? used)}
          </p>
        </div>
        {running ? (
          <Act action="stop" busy={busy} icon={<Square aria-hidden />} label={busy === "stop" ? t.stopping : t.stop} onClick={() => void stopHardware()} />
        ) : (
          <Act action="start" busy={busy} primary icon={<Play aria-hidden />} label={busy === "start" ? t.starting : t.start} onClick={() => void startHardware()} />
        )}
      </div>

      {problem !== null ? (
        <p role="alert" className="mt-3 text-[13px] leading-relaxed text-destructive">
          {problem}
        </p>
      ) : null}

      <div className="mt-4 flex flex-wrap items-end gap-x-6 gap-y-3 border-t border-hairline pt-4">
        <div>
          <p className="mb-2 text-[12px] text-faint">{t.profile}</p>
          <Segmented label={t.profile} options={t.profiles} value={activeProfile as keyof typeof t.profiles} disabled={busy !== null} onChange={(id) => void setProfile(id)} />
        </div>
        <div className="flex flex-wrap items-center gap-2 pb-0.5">
          <Act
            action="boost"
            busy={busy}
            disabled={!running}
            title={running ? t.boost.hint : t.needsRunning}
            icon={<Gauge aria-hidden />}
            label={boosting > 0 ? t.boost.off(boosting) : t.boost.on}
            onClick={() => void boost(boosting === 0)}
          />
          <Act
            action="pause"
            busy={busy}
            disabled={!running || (!paused && used === "bios")}
            title={!running ? t.needsRunning : !paused && used === "bios" ? t.pause.already : t.pause.hint}
            icon={paused ? <RotateCcw aria-hidden /> : <Pause aria-hidden />}
            label={paused ? t.pause.off : t.pause.on}
            onClick={() => void pauseFans(!paused)}
          />
        </div>
      </div>
      {running ? null : <p className="mt-2.5 text-[12px] text-faint">{t.profileNeedsService}</p>}
    </Panel>
  );
}

function Act({
  action,
  busy,
  icon,
  label,
  onClick,
  title,
  disabled = false,
  primary = false,
}: {
  action: HardwareAction;
  busy: HardwareAction | null;
  icon: ReactNode;
  label: string;
  onClick: () => void;
  title?: string;
  disabled?: boolean;
  primary?: boolean;
}) {
  return (
    <Button size="sm" variant={primary ? "primary" : "secondary"} disabled={disabled || busy !== null} title={title} onClick={onClick}>
      {busy === action ? <VantaLoader size={16} tone="mono" /> : icon}
      {label}
    </Button>
  );
}

// ── Strips ────────────────────────────────────────────────────────────────

function RepairButton({ label }: { label: string }) {
  const t = useT().hardware.setup;
  const busy = useHardwarePage((s) => s.busy);
  return (
    <Button size="sm" disabled={busy !== null} title={t.repairHint} onClick={() => void installHardware()}>
      {busy === "install" ? <VantaLoader size={16} tone="mono" /> : <RefreshCw aria-hidden />}
      {busy === "install" ? t.installing : label}
    </Button>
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

export function Strips({ state, live }: { state: HardwareState; live: LiveHardwareService | null }) {
  const m = useT();
  return (
    <>
      {problems(live).map((p) => (
        <Strip key={p.code} tone={p.code === "hardware.critical" ? "error" : "warning"}>
          {describeError(p.message, { code: p.code, params: {} }, m)}
        </Strip>
      ))}
      {strips(state, live).map((id) => (
        <StateStrip key={id} id={id} state={state} />
      ))}
    </>
  );
}

function StateStrip({ id, state }: { id: HardwareStrip; state: HardwareState }) {
  const t = useT().hardware;
  const names: Partial<Record<string, string>> = t.profiles;
  const name = (profile: string) => names[profile] ?? profile;
  switch (id) {
    case "repair":
      return (
        <Strip tone="warning" action={<RepairButton label={t.setup.repair} />}>
          {t.strips.repair}
        </Strip>
      );
    case "paused":
      return <Strip tone="info">{t.strips.paused}</Strip>;
    case "held":
      return <Strip tone="info">{t.strips.held(name(state.heldProfile ?? ""), name(state.activeProfile))}</Strip>;
    case "update":
      return (
        <Strip tone="info" action={<RepairButton label={t.setup.update} />}>
          {t.strips.update}
        </Strip>
      );
  }
}
