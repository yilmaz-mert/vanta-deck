import { Gauge, Play, ServerCog, Square, Undo2 } from "lucide-react";
import { useId } from "react";
import { useHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { Panel } from "@/components/ui/panel";
import { PICKED_PILL } from "@/components/ui/segmented";
import { SlidePill } from "@/components/ui/slide-pill";
import { useT } from "@/i18n";
import { nested, RADIUS } from "@/lib/radius";
import type { HardwareState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { profileName } from "./fan-text";
import { boost, calibrate, canUndo, resetProfile, setProfile, startHardware, stopHardware, undoFan, useHardwarePage, useLive } from "./hardware-store";
import { BOARD, canPickAgain, FAN_PROFILES, profileOf, situationOf, strips } from "./hardware-view";

/** The padding of the profile group lies around the pill. */
const PILL_RADIUS = nested(RADIUS.lg, 4);

/**
 * One line, at every width: what the fans should do (profile, back to
 * default, Boost) on the left, the service on the right. The page shows what
 * the fans do; where things stand is said to screen readers only
 * (`Sentence`), a dot and a sentence above the profiles told the user what
 * the picked profile already shows. The thresholds are the page's width, and
 * hold for English at the "Comfortable" scale (110 %) in the narrowest window
 * (1024 px, so 617 px of bar): under 920 px "back to default" keeps its icon
 * only, under 820 px so do Boost (with its seconds while it runs) and the
 * service button. Nothing in it wraps or moves.
 */
export function TopBar({ state }: { state: HardwareState }) {
  const t = useT().hardware;
  return (
    <Panel className="flex-row items-center gap-2 px-4 py-3">
      <ProfilePicker state={state} label={t.profile} />
      <ProfileDefault state={state} />
      <BoostButton running={state.status.state === "running"} />
      <Sentence state={state} />
      <ServiceButtons state={state} />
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
    <p role="status" className="min-w-0 flex-1">
      <span className="sr-only">{text}</span>
    </p>
  );
}

/**
 * One group of radios: the motherboard, then the profiles of ours from quiet
 * to loud. Only the pill marks a name: filled while the service runs, quiet
 * while it is off, when the choice is for the next start. That a profile has fans with settings
 * of their own is told by its tooltip, to a screen reader, and by the button
 * beside the group that takes them back out.
 */
function ProfilePicker({ state, label }: { state: HardwareState; label: string }) {
  const m = useT();
  const name = useId();
  const chosen = state.activeProfile;
  const running = state.status.state === "running";
  const option = (id: string) => {
    const profile = profileOf(state, id);
    const changed = profile !== null && Object.keys(profile.fans).length > 0;
    return (
      <label
        key={id}
        title={changed ? m.hardware.changed : undefined}
        className={cn(
          "relative flex h-7 cursor-pointer items-center rounded-sm px-2.5 text-[13px] whitespace-nowrap transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
          chosen !== id ? "text-muted-foreground hover:text-foreground" : running ? "text-primary-foreground" : "text-foreground",
        )}
      >
        <input
          type="radio"
          name={name}
          className="sr-only"
          checked={chosen === id}
          onChange={() => setProfile(id)}
          // A radio that is checked does not change: this is how the fans are taken back from a rule.
          onClick={() => {
            if (chosen === id && canPickAgain(state)) setProfile(id);
          }}
        />
        {chosen === id ? <SlidePill group={name} value={chosen} radius={PILL_RADIUS} className={running ? PICKED_PILL : "border border-hairline-strong bg-elevated"} /> : null}
        <span className="relative z-10">{profileName(m, profile, id)}</span>
        {changed ? <span className="sr-only">, {m.hardware.changed}</span> : null}
      </label>
    );
  };
  return (
    <div role="radiogroup" aria-label={label} className="isolate flex h-9 shrink-0 items-center gap-0.5 rounded-lg bg-segment p-1">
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
      className={cn("px-2 @[920px]:min-w-[142px] @[920px]:justify-start", !changed && !undoable && "invisible")}
      aria-label={words}
      title={undoable ? t.undo : `${t.resetProfile}: ${t.resetProfileHint}`}
      onClick={() => (changed || last === undefined ? resetProfile(id) : undoFan(id, last))}
    >
      <Undo2 aria-hidden />
      <span className="hidden @[920px]:inline">{words}</span>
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
      <Button size="sm" className="w-16 px-2 @[820px]:w-auto @[820px]:min-w-[118px] @[820px]:px-3" disabled={telling === "calibrate"} aria-label={t.calibration.cancel} title={t.calibration.cancel} onClick={() => void calibrate([])}>
        <Square aria-hidden />
        <span className="hidden @[820px]:inline">{t.calibration.cancel}</span>
      </Button>
    );
  }
  const words = left > 0 ? t.boost.off(left) : t.boost.on;
  // Narrow, it is as wide with its seconds as without them.
  return (
    <Button
      size="sm"
      className="w-16 px-2 @[820px]:w-auto @[820px]:min-w-[118px] @[820px]:px-3"
      disabled={!running || !answers || telling === "boost"}
      aria-label={words}
      title={running ? t.boost.hint : t.needsRunning}
      onClick={() => void boost(left === 0)}
    >
      <Gauge aria-hidden />
      <span className="numeric hidden font-sans @[820px]:inline">{words}</span>
      {left > 0 ? <span className="numeric @[820px]:hidden">{left}</span> : null}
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
      <BusyButton
        busy={working}
        icon={running ? <Square aria-hidden /> : <Play aria-hidden />}
        size="sm"
        // A strip that offers an update has the page's one filled button.
        variant={running || strips(state).includes("update") ? "secondary" : "primary"}
        className="w-9 px-0 @[820px]:w-auto @[820px]:min-w-[96px] @[820px]:px-3"
        disabled={busy !== null}
        aria-label={running ? t.stop : t.start}
        title={running ? t.commands.stop : t.commands.start}
        onClick={() => void (running ? stopHardware() : startHardware())}
      >
        <span className="hidden @[820px]:inline">{running ? t.stop : t.start}</span>
      </BusyButton>
      <Button size="icon" variant="ghost" className="-mr-1" aria-label={m.settings.services.open} title={m.settings.services.open} onClick={() => openSettings("services")}>
        <ServerCog aria-hidden />
      </Button>
    </>
  );
}
