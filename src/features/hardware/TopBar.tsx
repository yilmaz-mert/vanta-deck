import { Ellipsis, Gauge, Play, ServerCog, Square, Undo2, Wrench } from "lucide-react";
import { useId } from "react";
import { useHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Menu, MenuItem, MenuSeparator } from "@/components/ui/menu";
import { Panel } from "@/components/ui/panel";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import type { HardwareState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { profileName } from "./fan-text";
import { boost, calibrate, canUndo, resetProfile, setProfile, startHardware, stopHardware, undoFan, useHardwarePage, useLive } from "./hardware-store";
import { BOARD, calibratable, FAN_PROFILES, type FanRow, profileOf, type Situation, situationOf } from "./hardware-view";

const TONES: Record<Situation, StatusTone> = {
  stopped: "idle",
  starting: "idle",
  silent: "warn",
  critical: "warn",
  boost: "ok",
  calibrating: "ok",
  paused: "idle",
  held: "ok",
  board: "idle",
  profile: "ok",
};

/** Who runs the fans and which profile they follow. Two lines that never wrap or move. */
export function TopBar({ state, rows }: { state: HardwareState; rows: readonly FanRow[] }) {
  const t = useT().hardware;
  return (
    <Panel className="gap-3 px-5 py-4">
      <div className="flex h-8 items-center gap-2">
        <Sentence state={state} />
        <CalibrationStop />
        <BoostButton running={state.status.state === "running"} />
        <ServiceMenu state={state} rows={rows} />
      </div>
      <div className="flex h-9 items-center gap-3">
        <ProfilePicker state={state} label={t.profile} />
        <ProfileDefault state={state} />
      </div>
    </Panel>
  );
}

function Sentence({ state }: { state: HardwareState }) {
  const m = useT();
  const t = m.hardware;
  const answer = useHardware((s) => s.answer);
  const stale = useHardware((s) => s.stale);
  const { situation, number, total } = useLive((telemetry) => {
    const live = telemetry?.service ?? null;
    const run = live?.engine.calibration;
    return { situation: situationOf(state, live, answer), number: run?.number ?? 1, total: run?.total ?? 1 };
  });
  const used = profileName(m, profileOf(state, state.heldProfile ?? state.activeProfile));
  const text =
    stale && situation !== "stopped"
      ? t.stale
      : situation === "calibrating"
        ? t.situations.calibrating(number, total)
        : situation === "held" || situation === "profile"
          ? t.situations[situation](used)
          : t.situations[situation];
  return (
    <p role="status" className="flex min-w-0 flex-1 items-center gap-2.5 text-[14px] font-medium text-foreground">
      <StatusDot tone={stale && situation !== "stopped" ? "warn" : TONES[situation]} />
      <span className="truncate">{text}</span>
    </p>
  );
}

/** Wherever the user is on the page: a calibration stops fans. Only the sentence makes room for it. */
function CalibrationStop() {
  const t = useT().hardware.calibration;
  const telling = useHardwarePage((s) => s.telling === "calibrate");
  const running = useLive((telemetry) => (telemetry?.service?.engine.calibration ?? null) !== null);
  if (!running) return null;
  return (
    <Button size="sm" disabled={telling} onClick={() => void calibrate([])}>
      <Square aria-hidden />
      {t.cancel}
    </Button>
  );
}

/** One group of radios: the motherboard on its own, then the profiles of ours from quiet to loud. */
function ProfilePicker({ state, label }: { state: HardwareState; label: string }) {
  const m = useT();
  const name = useId();
  // A pause comes from an older version; picking a profile ends it.
  const paused = useLive((telemetry) => telemetry?.service?.engine.paused === true);
  const chosen = paused ? BOARD : state.activeProfile;
  const option = (id: string) => {
    const profile = profileOf(state, id);
    const changed = profile !== null && Object.keys(profile.fans).length > 0;
    return (
      <label
        key={id}
        title={changed ? m.hardware.changed : undefined}
        className={cn(
          "relative flex h-7 cursor-pointer items-center rounded-md px-3 text-[13px] whitespace-nowrap transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
          chosen === id ? "bg-brand-strong text-primary-foreground" : "text-muted-foreground hover:text-foreground",
        )}
      >
        <input type="radio" name={name} className="sr-only" checked={chosen === id} onChange={() => setProfile(id)} />
        {profileName(m, profile, id)}
        {changed ? <span aria-hidden className="absolute top-1 right-1 size-[5px] rounded-full bg-current opacity-80" /> : null}
        {changed ? <span className="sr-only">, {m.hardware.changed}</span> : null}
      </label>
    );
  };
  const group = "flex h-9 items-center gap-0.5 rounded-lg border border-hairline bg-canvas p-[3px]";
  return (
    <div role="radiogroup" aria-label={label} className="flex shrink-0 items-center gap-2.5">
      <div className={group}>{option(BOARD)}</div>
      <div className={group}>{FAN_PROFILES.filter((id) => id !== BOARD).map(option)}</div>
    </div>
  );
}

/** Takes the user's own fan settings out of the profile, and back in right after. Its place stays empty otherwise. */
function ProfileDefault({ state }: { state: HardwareState }) {
  const t = useT().hardware;
  const id = state.activeProfile;
  const history = useHardwarePage((s) => s.history[id]);
  const last = useHardwarePage((s) => s.reset[id]);
  const changed = Object.keys(profileOf(state, id)?.fans ?? {}).length > 0;
  const undoable = !changed && last !== undefined && canUndo(state, history, last);
  if (!changed && !undoable) return null;
  return (
    <Button size="sm" variant="ghost" className="ml-auto" title={changed ? t.resetProfileHint : undefined} onClick={() => (changed || last === undefined ? resetProfile(id) : undoFan(id, last))}>
      <Undo2 aria-hidden />
      {changed ? t.resetProfile : t.undo}
    </Button>
  );
}

function BoostButton({ running }: { running: boolean }) {
  const t = useT().hardware;
  const telling = useHardwarePage((s) => s.telling === "boost");
  const { answers, left, calibrating } = useLive((telemetry) => ({
    answers: (telemetry?.service ?? null) !== null,
    left: telemetry?.service?.engine.boostSecsLeft ?? 0,
    calibrating: (telemetry?.service?.engine.calibration ?? null) !== null,
  }));
  const hint = !running ? t.needsRunning : calibrating ? t.boost.endsCalibration : t.boost.hint;
  return (
    <Button size="sm" className="min-w-[170px]" disabled={!running || !answers || telling} title={hint} onClick={() => void boost(left === 0)}>
      <Gauge aria-hidden />
      <span className="numeric font-sans">{left > 0 ? t.boost.off(left) : t.boost.on}</span>
    </Button>
  );
}

function ServiceMenu({ state, rows }: { state: HardwareState; rows: readonly FanRow[] }) {
  const m = useT();
  const t = m.hardware;
  const busy = useHardwarePage((s) => s.busy);
  const ask = useHardwarePage((s) => s.ask);
  const openSettings = useUiStore((s) => s.openSettings);
  const quiet = useLive((telemetry) => {
    const engine = telemetry?.service?.engine;
    return engine !== undefined && engine.calibration === null && engine.boostSecsLeft === 0;
  });
  const running = state.status.state === "running";
  const fans = calibratable(rows);
  return (
    <Menu
      trigger={
        <Button size="icon" variant="ghost" className="-mr-1.5" aria-label={t.menu} title={t.menu}>
          {busy === "start" || busy === "stop" ? <VantaLoader size={16} tone="mono" /> : <Ellipsis aria-hidden />}
        </Button>
      }
    >
      <MenuItem icon={Wrench} disabled={!running || !quiet || fans.length === 0} onSelect={() => ask({ what: "calibrate", fans })}>
        {t.fans.calibrateAll}…
      </MenuItem>
      <MenuSeparator />
      {running ? (
        <MenuItem icon={Square} disabled={busy !== null} onSelect={() => void stopHardware()}>
          {t.commands.stop}
        </MenuItem>
      ) : (
        <MenuItem icon={Play} disabled={busy !== null} onSelect={() => void startHardware()}>
          {t.commands.start}
        </MenuItem>
      )}
      <MenuItem icon={ServerCog} onSelect={() => openSettings("services")}>
        {m.settings.services.open}
      </MenuItem>
    </Menu>
  );
}
