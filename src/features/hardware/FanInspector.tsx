import { ArrowLeft, ArrowRight, ChevronDown, Copy, Ellipsis, Eye, EyeOff, Pencil, Square, Undo2, Volume2, Wrench } from "lucide-react";
import { motion } from "framer-motion";
import { useEffect, useId, useRef, useState } from "react";
import { useHardware } from "@/app/hardware";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Menu, MenuItem, MenuSeparator } from "@/components/ui/menu";
import { MiniSparkline } from "@/components/ui/mini-sparkline";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Segmented } from "@/components/ui/segmented";
import { Switch } from "@/components/ui/switch";
import { formatCount, useT } from "@/i18n";
import { formatTemp, formatWholePercent } from "@/lib/format";
import type { FanSettings, HardwareState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { CurveEditor } from "./CurveEditor";
import { profileName } from "./fan-text";
import { calibrate, canUndo, identifyFan, setFanLabel, setFanProtected, setFans, setProfile, stepFan, undoFan, useHardwarePage, useLive } from "./hardware-store";
import { BOARD, copyTargets, CPU_FLOOR, CRITICAL_TEMP, FAN_PROFILES, type FanModeKind, fanName, type FanRow, floorOf, moveFan, mustTurn, profileOf, rpmScale, snapDuty, sourceOf, sourceTemp, withMode, withSource } from "./hardware-view";
import { PlotGrid, scaleOf, useSize } from "./PlotFrame";
import { Range, type Touch } from "./Range";
import { DUR, EASE_OUT } from "@/lib/motion";

/** `hardware::repo::MAX_NAME_CHARS` */
const MAX_NAME = 40;
/** As high as the curve with everything around it: another mode moves nothing. */
const BODY = "h-[344px] @4xl:h-[380px]";
/**
 * The top of the body in the modes without a curve: as high as the mode, its
 * note and its gap on the left, so that the plot below starts where the left
 * column's own text does.
 */
const HEAD = "h-[124px]";
/** Keys are pressed one after the other; the fan gets the last one. */
const KEY_PAUSE_MS = 400;

/**
 * Everything about the picked fan: what it does, and how it behaves in the
 * chosen profile. Wide (`@4xl` of its panel): what is chosen on the left, the
 * curve beside it; else one under the other. As high for every fan and mode.
 */
export function FanInspector({ fan, rows, state }: { fan: FanRow; rows: readonly FanRow[]; state: HardwareState }) {
  const [tuning, setTuning] = useState(false);
  return (
    <motion.div key={fan.id} initial={{ opacity: 0.2 }} animate={{ opacity: 1 }} transition={{ duration: DUR.fast, ease: EASE_OUT }}>
      <Header fan={fan} rows={rows} state={state} />
      {/* Mounted anew for another fan or profile, not for another mode. */}
      <Settings key={`${state.activeProfile}/${fan.id}`} fan={fan} state={state} tuning={tuning} setTuning={setTuning} />
    </motion.div>
  );
}

// ── Head ──────────────────────────────────────────────────────────────────

function Header({ fan, rows, state }: { fan: FanRow; rows: readonly FanRow[]; state: HardwareState }) {
  const t = useT().hardware;
  const profile = state.activeProfile;
  const history = useHardwarePage((s) => s.history[profile]);
  const ask = useHardwarePage((s) => s.ask);
  const showHidden = useHardwarePage((s) => s.showHidden);
  const quiet = useLive((telemetry) => {
    const engine = telemetry?.service?.engine;
    return engine !== undefined && engine.calibration === null && engine.boostSecsLeft === 0;
  });
  const curve = fan.controllable && profile !== BOARD && fan.settings.mode.kind === "curve";
  return (
    <header className="flex items-center gap-1 px-5 pt-3.5 pb-3">
      <Title key={fan.id} fan={fan} />
      <Readout fan={fan} />
      <Button size="icon" variant="ghost" aria-label={t.undo} title={t.undo} disabled={!canUndo(state, history, fan.id)} onClick={() => undoFan(profile, fan.id)}>
        <Undo2 aria-hidden />
      </Button>
      <Menu
        trigger={
          <Button size="icon" variant="ghost" className="-mr-1.5" aria-label={t.menu} title={t.menu}>
            <Ellipsis aria-hidden />
          </Button>
        }
      >
        {fan.controllable ? (
          <>
            <MenuItem icon={Copy} disabled={!curve || copyTargets(rows, fan.id).every((target) => target.locked)} onSelect={() => ask({ what: "copy", fan: fan.id })}>
              {t.fan.copy}
            </MenuItem>
            <MenuItem icon={Undo2} disabled={!fan.custom} onSelect={() => setFans(profile, { [fan.id]: null })}>
              {t.fan.useShared}
            </MenuItem>
            <MenuItem icon={Wrench} disabled={!quiet} onSelect={() => ask({ what: "calibrate", fans: [fan.id] })}>
              {t.fan.calibrate}
            </MenuItem>
            <MenuSeparator />
          </>
        ) : null}
        {fan.auto ? null : (
          <>
            <MenuItem icon={ArrowLeft} disabled={moveFan(rows, fan.id, -1, showHidden) === null} onSelect={() => stepFan(fan.id, -1)}>
              {t.fan.moveBack}
            </MenuItem>
            <MenuItem icon={ArrowRight} disabled={moveFan(rows, fan.id, 1, showHidden) === null} onSelect={() => stepFan(fan.id, 1)}>
              {t.fan.moveOn}
            </MenuItem>
          </>
        )}
        <MenuItem icon={fan.hidden ? Eye : EyeOff} onSelect={() => void setFanLabel(fan.id, fan.name, !fan.hidden)}>
          {fan.hidden ? t.fan.show : t.fan.hide}
        </MenuItem>
      </Menu>
    </header>
  );
}

/** The fan's name, which becomes a field when pressed, and what is known about the fan. */
function Title({ fan }: { fan: FanRow }) {
  const t = useT().hardware.fan;
  const [draft, setDraft] = useState<string | null>(null);
  const name = fanName(fan);
  const calibrated = useLive((telemetry) => {
    const known = telemetry?.service?.calibrations;
    const found = known?.[fan.id];
    if (found?.connected) return t.calibrated(formatWholePercent(found.minSpinDuty), formatCount(found.maxRpm));
    return known !== undefined && found === undefined && fan.controllable ? t.notCalibrated : null;
  });
  // Never empty: a fan nobody named and nothing is known about says where it is plugged in.
  const about = [fan.name === null ? null : fan.label, calibrated].filter((part) => part !== null).join(" · ") || t.socket(fan.label);

  const save = () => {
    if (draft === null) return;
    setDraft(null);
    const next = draft.trim() === "" || draft.trim() === fan.label ? null : draft.trim();
    if (next !== fan.name) void setFanLabel(fan.id, next, fan.hidden);
  };

  return (
    <div className="h-12 min-w-0 flex-1">
      {draft === null ? (
        <h2 className="flex h-7 items-center">
          <button
            type="button"
            aria-label={t.rename(name)}
            title={t.rename(name)}
            onClick={() => setDraft(fan.name ?? "")}
            className="group flex max-w-full cursor-pointer items-center gap-2 rounded-md text-left text-[15px] font-semibold tracking-[-0.01em] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            <span className="truncate">{name}</span>
            <Pencil className="size-3.5 shrink-0 text-faint group-hover:text-foreground" aria-hidden />
          </button>
        </h2>
      ) : (
        <Input
          autoFocus
          className="-ml-3 h-7"
          aria-label={t.nameLabel}
          placeholder={fan.label}
          maxLength={MAX_NAME}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
            if (e.key === "Escape") setDraft(null);
          }}
        />
      )}
      <p className="h-5 truncate text-[12px] leading-5 text-faint" title={about}>
        {about}
      </p>
    </div>
  );
}

function Readout({ fan }: { fan: FanRow }) {
  const t = useT().hardware.fan;
  const { rpm, duty, identifying, busy } = useLive((telemetry) => {
    const reading = telemetry?.readings.fans.find((f) => f.id === fan.id);
    const engine = telemetry?.service?.engine;
    return {
      rpm: reading?.rpm == null ? null : Math.round(reading.rpm / 10) * 10,
      duty: reading?.dutyPercent == null ? null : Math.round(reading.dutyPercent),
      identifying: engine?.fans[fan.id]?.control === "identify",
      busy: engine === undefined || engine.calibration !== null || engine.boostSecsLeft > 0 || engine.critical,
    };
  });
  return (
    <div className="mr-1 ml-3 flex shrink-0 items-center gap-5">
      <p className="numeric flex items-baseline gap-3 leading-none transition-opacity duration-150 group-data-stale/hardware:opacity-45">
        <span className="min-w-[96px] text-right text-[20px] font-semibold tracking-[-0.02em] text-foreground">
          {rpm === null ? "—" : formatCount(rpm)}
          <span className="ml-1.5 text-[12px] font-normal tracking-normal text-faint">RPM</span>
        </span>
        <span className="min-w-[4ch] text-right text-[13px] text-muted-foreground">{duty === null ? "—" : formatWholePercent(duty)}</span>
      </p>
      {fan.controllable ? (
        <Button size="sm" disabled={busy || identifying} title={t.identifyHint} onClick={() => void identifyFan(fan.id)}>
          {identifying ? <VantaLoader size={16} tone="mono" /> : <Volume2 aria-hidden />}
          {t.identify}
        </Button>
      ) : null}
    </div>
  );
}

// ── Settings ──────────────────────────────────────────────────────────────

/**
 * What is under the user's hand: shown at once, saved when they let go or
 * 400 ms after the last key, and when they leave the fan before that.
 */
function useDraft(saved: FanSettings, save: (settings: FanSettings) => void) {
  const [draft, setDraft] = useState<FanSettings | null>(null);
  const waiting = useRef<FanSettings | null>(null);
  const timer = useRef(0);
  const store = useRef(save);
  useEffect(() => {
    store.current = save;
  });
  const flush = () => {
    window.clearTimeout(timer.current);
    const next = waiting.current;
    waiting.current = null;
    if (next !== null) store.current(next);
  };
  const release = () => {
    flush();
    setDraft(null);
  };
  const change = (next: FanSettings, touch: Touch) => {
    window.clearTimeout(timer.current);
    waiting.current = next;
    if (touch === "now") return release();
    setDraft(next);
    if (touch === "key") timer.current = window.setTimeout(release, KEY_PAUSE_MS);
  };
  useEffect(() => flush, []);
  return { settings: draft ?? saved, change, release };
}

function Settings({ fan, state, tuning, setTuning }: { fan: FanRow; state: HardwareState; tuning: boolean; setTuning: (on: boolean) => void }) {
  const m = useT();
  const t = m.hardware.fan;
  const profile = state.activeProfile;
  const { settings, change, release } = useDraft(fan.settings, (next) => setFans(profile, { [fan.id]: next }));
  const floor = useLive((telemetry) => floorOf(fan, settings, telemetry?.service ?? null));
  const calibrating = useLive((telemetry) => {
    const run = telemetry?.service?.engine.calibration;
    return run != null && (run.fan === fan.id || run.waiting?.includes(fan.id) === true);
  });
  const { mode } = settings;
  // The motherboard has it, whatever its settings say.
  const boards = profile === BOARD || !fan.controllable;
  const kind = boards ? "bios" : mode.kind;
  const slowest = mustTurn(fan) ? CPU_FLOOR : 0;
  const patch = (next: Partial<FanSettings>, touch: Touch) => change({ ...settings, ...next }, touch);

  const changeMode = (next: FanModeKind) => {
    release();
    const reading = useHardware.getState().telemetry?.readings.fans.find((f) => f.id === fan.id);
    change(withMode({ ...fan, settings }, next, reading?.dutyPercent ?? null, floor), "now");
  };

  // Wide, the left column reads from the top: the mode, its note, the curve's
  // source (its place is kept in the other modes) and "keep turning" right
  // under them, where it stands in every mode. Kept at the bottom before, it
  // left a hole in the middle beside the taller fixed-speed body.
  return (
    <div className="grid gap-x-8 border-t border-hairline px-5 pt-4 pb-3 @4xl:grid-cols-[352px_minmax(0,1fr)] @4xl:grid-rows-[auto_1fr]">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 @4xl:h-[188px] @4xl:flex-col @4xl:flex-nowrap @4xl:items-stretch @4xl:justify-start @4xl:gap-y-3">
        <div className="flex h-9 items-center gap-2">
          {!fan.controllable ? (
            <p className="text-[13px] leading-snug text-muted-foreground">{t.notes.readOnly}</p>
          ) : boards ? (
            <>
              <span className="mr-1 min-w-0 truncate text-[13px] text-muted-foreground">{t.handOver}</span>
              {FAN_PROFILES.filter((id) => id !== BOARD && id !== "max").map((id) => (
                <Button key={id} size="sm" onClick={() => setProfile(id)}>
                  {profileName(m, profileOf(state, id), id)}
                </Button>
              ))}
            </>
          ) : (
            <Segmented label={t.mode(fanName(fan))} options={t.modes} value={mode.kind} onChange={changeMode} />
          )}
        </div>
        <Note fan={fan} state={state} />
        {kind === "curve" && mode.kind === "curve" ? (
          <div className="order-2 flex h-9 items-center gap-3 @4xl:order-3 @4xl:mt-1 @4xl:h-auto @4xl:flex-col @4xl:items-start @4xl:gap-2">
            <span className="text-[12px] text-muted-foreground">{t.source}</span>
            <Segmented label={t.source} options={t.sources} value={sourceOf(settings)} disabled={calibrating} onChange={(source) => change(withSource(settings, source), "now")} />
          </div>
        ) : kind === "fixed" ? (
          // In the source's place, wide only: what a fixed speed does not do.
          <p className="hidden max-w-[44ch] text-[12px] leading-relaxed text-faint @4xl:order-3 @4xl:mt-1 @4xl:block">{t.fixedNote}</p>
        ) : null}
      </div>

      <div className={cn("mt-3 min-w-0 @4xl:row-span-2 @4xl:mt-0", BODY)}>
        <motion.div key={calibrating ? "calibrating" : kind} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.12 }} className="flex h-full flex-col">
          {calibrating ? (
            <CalibrationView />
          ) : mode.kind === "curve" && !boards ? (
            <CurveEditor
              fan={fan}
              settings={settings}
              points={mode.points}
              floor={floor}
              shared={fan.custom && fan.shared.mode.kind === "curve" ? fan.shared.mode.points : null}
              onChange={(points, touch) => patch({ mode: { kind: "curve", points } }, touch)}
              onRelease={release}
            />
          ) : mode.kind === "fixed" && !boards ? (
            <>
              <FixedSpeed duty={mode.duty} floor={floor} mayStop={!mustTurn(fan)} onChange={(duty, touch) => patch({ mode: { kind: "fixed", duty } }, touch)} onRelease={release} />
              <SpeedPlot fan={fan} settings={settings} duty={snapDuty(mode.duty, floor, !mustTurn(fan))} floor={floor} />
            </>
          ) : (
            <>
              <div className={cn(HEAD, "pt-2")}>
                {fan.controllable ? (
                  <>
                    <p className="text-[15px] font-medium tracking-[-0.01em] text-foreground">{m.hardware.fans.lines.board}</p>
                    <p className="mt-1.5 max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">{profile === BOARD ? t.boardWatch : t.board}</p>
                  </>
                ) : null}
              </div>
              <LastMinute fan={fan} />
            </>
          )}
        </motion.div>
      </div>

      <div className="mt-3 min-h-8 @4xl:mt-5">{fan.controllable ? <KeepTurning key={fan.id} fan={fan} /> : null}</div>

      <div className="mt-2 border-t border-hairline pt-2 @4xl:col-span-2 @4xl:mt-4">
        <Button size="sm" variant="ghost" className={cn("-ml-2.5", kind === "bios" && "invisible")} aria-expanded={tuning} onClick={() => setTuning(!tuning)}>
          <ChevronDown className={cn("transition-transform duration-150", tuning && "rotate-180")} aria-hidden />
          {t.fineTuning}
        </Button>
        {tuning && kind !== "bios" ? (
          <div className="grid gap-x-8 gap-y-5 pt-2 pb-2 @[480px]:grid-cols-2 @4xl:grid-cols-4">
            <Range label={t.minDuty} hint={t.minDutyHint} value={Math.max(settings.minDuty, slowest)} min={slowest} max={100} format={formatWholePercent} onChange={(minDuty, touch) => patch({ minDuty }, touch)} onRelease={release} />
            {kind === "curve" ? (
              <>
                <Range label={t.hysteresis} hint={t.hysteresisHint} value={settings.hysteresisC} min={0} max={20} format={(v) => `${v} °C`} onChange={(hysteresisC, touch) => patch({ hysteresisC }, touch)} onRelease={release} />
                <Range label={t.smoothing} hint={t.smoothingHint} value={settings.smoothingSecs} min={0} max={60} format={m.common.seconds} onChange={(smoothingSecs, touch) => patch({ smoothingSecs }, touch)} onRelease={release} />
                {mustTurn(fan) ? null : (
                  <div>
                    <div className="flex items-center justify-between gap-4">
                      <span className="text-[12px] text-muted-foreground" aria-hidden>
                        {t.mayStop}
                      </span>
                      <Switch checked={settings.zeroRpm} aria-label={t.mayStop} onCheckedChange={(zeroRpm) => patch({ zeroRpm }, "now")} />
                    </div>
                    <p className="mt-1.5 text-[12px] leading-relaxed text-faint">{t.mayStopHint}</p>
                  </div>
                )}
              </>
            ) : null}
          </div>
        ) : null}
      </div>
    </div>
  );
}

/** For a pump, or any fan that must never stand still: the same in every profile. The processor's always is. */
function KeepTurning({ fan }: { fan: FanRow }) {
  const t = useT().hardware.fan;
  const id = useId();
  const [asked, setAsked] = useState<boolean | null>(null);
  const change = async (on: boolean) => {
    setAsked(on);
    await setFanProtected(fan.id, on);
    setAsked(null);
  };
  const floor = formatWholePercent(CPU_FLOOR);
  return (
    <div className="flex items-start justify-between gap-5">
      <div className="min-w-0">
        <p id={id} className="text-[13px] text-foreground">
          {t.keepTurning}
        </p>
        <p id={`${id}-hint`} className="mt-0.5 text-[12px] leading-relaxed text-faint">
          {fan.cpu ? t.notes.cpu(floor) : t.keepTurningHint(floor)}
        </p>
      </div>
      <Switch aria-labelledby={id} aria-describedby={`${id}-hint`} checked={asked ?? mustTurn(fan)} disabled={fan.cpu} onCheckedChange={(on) => void change(on)} />
    </div>
  );
}

/** One line under the mode: whose setting this is, or why it does not show right now. */
function Note({ fan, state }: { fan: FanRow; state: HardwareState }) {
  const m = useT();
  const t = m.hardware.fan.notes;
  const { boosting, calibrating } = useLive((telemetry) => ({
    boosting: telemetry?.service?.engine.boostSecsLeft ?? 0,
    calibrating: telemetry?.service?.engine.calibration?.fan === fan.id,
  }));
  let text = fan.custom ? t.own : t.shared;
  if (!fan.controllable) text = "";
  else if (state.activeProfile === BOARD) text = t.board;
  else if (boosting > 0) text = t.boost(boosting);
  else if (calibrating) text = t.calibrating;
  else if (state.heldProfile !== null) text = t.held(profileName(m, profileOf(state, state.heldProfile), state.heldProfile));
  return (
    <p className="numeric order-3 line-clamp-1 h-5 basis-full font-sans text-[12px] leading-5 text-muted-foreground @4xl:order-2 @4xl:line-clamp-3 @4xl:h-[60px] @4xl:basis-auto" title={text}>
      {text}
    </p>
  );
}

/** One speed for every temperature. Between standstill and the slowest the fan can turn there is nothing to pick. */
function FixedSpeed({ duty, floor, mayStop, onChange, onRelease }: { duty: number; floor: number; mayStop: boolean; onChange: (duty: number, touch: Touch) => void; onRelease: () => void }) {
  const t = useT().hardware.fan;
  const words = (value: number) => (value === 0 ? t.stops : formatWholePercent(value));
  const shown = snapDuty(duty, floor, mayStop);
  const hint = mayStop ? t.floorStops(formatWholePercent(floor)) : t.floorTurns(formatWholePercent(floor));
  // One press at the edge of the gap crosses it.
  const pressed = (value: number) => (value >= floor ? value : mayStop && value < shown ? 0 : floor);
  return (
    <div className={cn(HEAD, "pt-2")}>
      <Range
        label={t.duty}
        {...(floor > 0 ? { hint } : {})}
        value={shown}
        min={0}
        max={100}
        format={words}
        onChange={(value, touch) => onChange(touch === "key" ? pressed(value) : snapDuty(value, floor, mayStop), touch)}
        onRelease={onRelease}
        large
      />
    </div>
  );
}

/**
 * The curve's frame, read only: a fixed speed is a flat line on it (it does
 * not look at the temperature) up to the critical temperature, where the
 * safety takes the fan to full speed.
 */
function SpeedPlot({ fan, settings, duty, floor }: { fan: FanRow; settings: FanSettings; duty: number; floor: number }) {
  const t = useT().hardware.curve;
  const [box, { width, height }] = useSize();
  const id = useId();
  const temp = useLive((telemetry) => {
    const reading = telemetry === null ? null : sourceTemp(sourceOf(settings), telemetry.readings);
    return reading === null ? null : Math.round(reading);
  });
  const scale = scaleOf(width, height);
  const { bottom, right, x, y } = scale;
  const flat = `M${x(0)} ${y(duty)} L${x(CRITICAL_TEMP)} ${y(duty)}`;
  // Past the critical temperature the safety has it.
  const now = temp === null ? null : { temp, duty: temp >= CRITICAL_TEMP ? 100 : duty };
  return (
    <div ref={box} className="min-h-0 flex-1">
      {width > 0 && height > 0 ? (
        <svg width={width} height={height} role="img" aria-label={now === null ? t.label : t.now(formatTemp(now.temp), formatWholePercent(now.duty))} className="block select-none">
          <PlotGrid scale={scale} id={id} floor={floor} stops={settings.zeroRpm && !mustTurn(fan)} />
          <path d={`${flat} L${x(CRITICAL_TEMP)} ${bottom} L${x(0)} ${bottom} Z`} fill="var(--brand)" fillOpacity="0.1" />
          <path d={flat} fill="none" stroke="var(--brand)" strokeWidth="2" strokeLinecap="round" />
          {/* The safety: full speed when it is this hot. */}
          <path d={`M${x(CRITICAL_TEMP)} ${y(duty)} L${x(CRITICAL_TEMP)} ${y(100)} L${right} ${y(100)}`} fill="none" stroke="var(--brand)" strokeOpacity="0.45" strokeWidth="2" strokeDasharray="4 4" />
          {now === null ? null : (
            <g className="transition-transform duration-300 ease-out motion-reduce:transition-none" style={{ transform: `translate(${x(Math.min(now.temp, 100))}px, ${y(now.duty)}px)` }}>
              <circle r="5" fill="var(--brand-alt)" stroke="var(--surface)" strokeWidth="2" />
              <text x={now.temp > 80 ? -10 : 10} y={now.duty > 85 ? 20 : -10} textAnchor={now.temp > 80 ? "end" : "start"} stroke="var(--surface)" strokeWidth="3" paintOrder="stroke" className="tabular-nums fill-foreground text-[11px]">
                {t.now(formatTemp(now.temp), formatWholePercent(now.duty))}
              </text>
            </g>
          )}
        </svg>
      ) : null}
    </div>
  );
}

/** The fan's own last minute, on a scale that fits its top speed. */
function LastMinute({ fan }: { fan: FanRow }) {
  const t = useT().hardware;
  const history = useHardware((s) => s.history);
  const top = useLive((telemetry) => telemetry?.service?.calibrations[fan.id]?.maxRpm ?? 0);
  const values = history.map((sample) => sample.fans[fan.id] ?? null);
  const max = rpmScale(Math.max(top, ...values.map((value) => value ?? 0)));
  const rpm = (value: number) => `${formatCount(Math.round(value))} RPM`;
  const now = values[values.length - 1] ?? null;
  const [box, { height: room }] = useSize();
  // The chart's own bottom edge stays inside.
  const height = room - 4;
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <p className="mb-2 flex items-baseline justify-between text-[12px] text-muted-foreground">
        {t.fan.lastMinute}
        <span className="numeric text-[11px] text-faint">0–{rpm(max)}</span>
      </p>
      <div ref={box} className="relative min-h-0 flex-1 pb-1">
        {/* The curve's grid, so that a steady line has something to stand against. */}
        {ticks(max).map((tick) => (
          <div key={tick} aria-hidden className="pointer-events-none absolute inset-x-0 border-t border-hairline" style={{ bottom: `calc(${(tick / max) * 100}% - ${(tick / max) * 4}px + 4px)` }}>
            <span className="numeric absolute right-0 -top-[8px] bg-surface pl-1.5 text-[11px] leading-4 text-faint">{formatCount(tick)}</span>
          </div>
        ))}
        {height > 0 ? <MiniSparkline height={height} values={values} range={[0, max]} format={rpm} label={t.cards.history(fanName(fan), now === null ? "—" : rpm(now))} /> : null}
      </div>
    </div>
  );
}

/** Round steps under `max`: two to four of them. */
function ticks(max: number): number[] {
  const step = [100, 250, 500, 1000, 2500, 5000].find((s) => max / s <= 4) ?? max / 2;
  return Array.from({ length: Math.ceil(max / step) - 1 }, (_, i) => (i + 1) * step);
}

/** In the place of the settings while this fan is measured or waits for it. */
function CalibrationView() {
  const t = useT().hardware.calibration;
  const telling = useHardwarePage((s) => s.telling === "calibrate");
  const { fraction, number, total, phase } = useLive((telemetry) => {
    const run = telemetry?.service?.engine.calibration;
    return { fraction: run?.fraction ?? 0, number: run?.number ?? 1, total: run?.total ?? 1, phase: run?.phase ?? "spinUp" };
  });
  return (
    <div className="flex h-full flex-col justify-center gap-4 pb-10">
      <div role="status">
        <p className="text-[15px] font-medium text-foreground">{t.running(number, total)}</p>
        <p className="mt-1 text-[13px] text-muted-foreground">{t.phases[phase]}</p>
      </div>
      <ProgressBar label={t.progress} value={fraction} />
      <p className="text-[12px] leading-relaxed text-faint">{t.safe}</p>
      <Button size="sm" className="self-start" disabled={telling} onClick={() => void calibrate([])}>
        <Square aria-hidden />
        {t.cancel}
      </Button>
    </div>
  );
}
