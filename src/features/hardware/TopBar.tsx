import { Gauge, Play, ServerCog, Square, Undo2 } from "lucide-react";
import { useId } from "react";
import { useHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { SlidePill } from "@/components/ui/slide-pill";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import { nested, RADIUS } from "@/lib/radius";
import type { HardwareState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { profileName } from "./fan-text";
import { boost, calibrate, canUndo, resetProfile, setProfile, startHardware, stopHardware, undoFan, useHardwarePage, useLive } from "./hardware-store";
import { BOARD, FAN_PROFILES, profileOf, type Situation, situationOf } from "./hardware-view";

/** The border (1) and padding (3) of the profile group lie around the pill. */
const PILL_RADIUS = nested(RADIUS.lg, 4);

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

/**
 * One bar, two groups: what the fans should do (profile, back to default,
 * Boost), and who does it (the service). Beside each other where there is
 * room, else the service on a line above. Nothing in it wraps or moves.
 */
export function TopBar({ state }: { state: HardwareState }) {
  const t = useT().hardware;
  return (
    <Panel className="flex-row flex-wrap items-center gap-x-5 gap-y-3 px-4 py-3 @[1080px]:flex-nowrap">
      <div className="flex min-w-0 shrink-0 items-center gap-2">
        <ProfilePicker state={state} label={t.profile} />
        <ProfileDefault state={state} />
        <BoostButton running={state.status.state === "running"} />
      </div>
      <div className="order-first flex h-9 min-w-0 basis-full items-center gap-2 @[1080px]:order-last @[1080px]:flex-1 @[1080px]:basis-0 @[1080px]:border-l @[1080px]:border-hairline @[1080px]:pl-5">
        <Sentence state={state} />
        <ServiceButtons state={state} />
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
    <p role="status" title={text} className="flex min-w-0 flex-1 items-center gap-2.5 text-[13px] font-medium text-foreground">
      <StatusDot tone={stale && situation !== "stopped" ? "warn" : TONES[situation]} />
      <span className="truncate">{text}</span>
    </p>
  );
}

/**
 * One group of radios: the motherboard, then the profiles of ours from quiet
 * to loud. Only the pill marks a name. That a profile has fans with settings
 * of their own is told by its tooltip, to a screen reader, and by the button
 * beside the group that takes them back out.
 */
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
          "relative flex h-7 cursor-pointer items-center rounded-sm px-2.5 text-[13px] whitespace-nowrap transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
          chosen === id ? "text-primary-foreground" : "text-muted-foreground hover:text-foreground",
        )}
      >
        <input type="radio" name={name} className="sr-only" checked={chosen === id} onChange={() => setProfile(id)} />
        {chosen === id ? <SlidePill group={name} value={chosen} radius={PILL_RADIUS} className="bg-brand-strong" /> : null}
        <span className="relative z-10">{profileName(m, profile, id)}</span>
        {changed ? <span className="sr-only">, {m.hardware.changed}</span> : null}
      </label>
    );
  };
  return (
    <div role="radiogroup" aria-label={label} className="isolate flex h-9 shrink-0 items-center gap-0.5 rounded-lg border border-hairline bg-canvas p-[3px]">
      {option(BOARD)}
      <span aria-hidden className="mx-1 h-4 w-px bg-hairline-strong" />
      {FAN_PROFILES.filter((id) => id !== BOARD).map(option)}
    </div>
  );
}

/** Takes the user's own fan settings out of the profile, and back in right after. Its place is kept while there is nothing to do. */
function ProfileDefault({ state }: { state: HardwareState }) {
  const t = useT().hardware;
  const id = state.activeProfile;
  const history = useHardwarePage((s) => s.history[id]);
  const last = useHardwarePage((s) => s.reset[id]);
  const changed = Object.keys(profileOf(state, id)?.fans ?? {}).length > 0;
  const undoable = !changed && last !== undefined && canUndo(state, history, last);
  const words = undoable ? t.undo : t.resetProfile;
  return (
    <Button
      size="sm"
      variant="ghost"
      className={cn("px-2 @[720px]:min-w-[142px] @[720px]:justify-start", !changed && !undoable && "invisible")}
      aria-label={words}
      title={undoable ? t.undo : `${t.resetProfile}: ${t.resetProfileHint}`}
      onClick={() => (changed || last === undefined ? resetProfile(id) : undoFan(id, last))}
    >
      <Undo2 aria-hidden />
      <span className="hidden @[720px]:inline">{words}</span>
    </Button>
  );
}

/** A minute at full speed. While fans are calibrated, which stops them, its place is the way out of that. */
function BoostButton({ running }: { running: boolean }) {
  const t = useT().hardware;
  const telling = useHardwarePage((s) => s.telling);
  const { answers, left, calibrating } = useLive((telemetry) => ({
    answers: (telemetry?.service ?? null) !== null,
    left: telemetry?.service?.engine.boostSecsLeft ?? 0,
    calibrating: (telemetry?.service?.engine.calibration ?? null) !== null,
  }));
  if (calibrating) {
    return (
      <Button size="sm" className="min-w-[118px]" disabled={telling === "calibrate"} aria-label={t.calibration.cancel} title={t.calibration.cancel} onClick={() => void calibrate([])}>
        <Square aria-hidden />
        <span className="hidden @[720px]:inline">{t.calibration.cancel}</span>
        <span className="@[720px]:hidden">{t.stop}</span>
      </Button>
    );
  }
  return (
    <Button size="sm" className="min-w-[118px]" disabled={!running || !answers || telling === "boost"} title={running ? t.boost.hint : t.needsRunning} onClick={() => void boost(left === 0)}>
      <Gauge aria-hidden />
      <span className="numeric font-sans">{left > 0 ? t.boost.off(left) : t.boost.on}</span>
    </Button>
  );
}

function ServiceButtons({ state }: { state: HardwareState }) {
  const m = useT();
  const t = m.hardware;
  const busy = useHardwarePage((s) => s.busy);
  const openSettings = useUiStore((s) => s.openSettings);
  const running = state.status.state === "running";
  const working = busy === "start" || busy === "stop";
  return (
    <>
      <Button size="sm" className="min-w-[96px]" disabled={busy !== null} title={running ? t.commands.stop : t.commands.start} onClick={() => void (running ? stopHardware() : startHardware())}>
        {working ? <VantaLoader size={16} tone="mono" /> : running ? <Square aria-hidden /> : <Play aria-hidden />}
        {busy === "stop" ? t.stopping : busy === "start" ? t.starting : running ? t.stop : t.start}
      </Button>
      <Button size="icon" variant="ghost" className="-mr-1" aria-label={m.settings.services.open} title={m.settings.services.open} onClick={() => openSettings("services")}>
        <ServerCog aria-hidden />
      </Button>
    </>
  );
}
