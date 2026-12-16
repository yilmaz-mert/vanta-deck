import { Eye, EyeOff, Fan, Pencil, SlidersHorizontal, Square, Volume2, Wrench } from "lucide-react";
import { type ReactNode, useState } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Segmented } from "@/components/ui/segmented";
import { formatCount, useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import type { HardwareState, HardwareTelemetry, LiveHardwareService } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { FanEditor } from "./FanEditor";
import { calibrate, identifyFan, setFan, setFanLabel, useHardwarePage } from "./hardware-store";
import { type FanModeKind, fanName, type FanRow, fanRows, profileOf, withMode } from "./hardware-view";

/** `hardware::repo::MAX_NAME_CHARS` */
const MAX_NAME = 40;

/** Every fan socket of the motherboard, and the settings of the one that is picked. */
export function FanSection({ state, telemetry }: { state: HardwareState; telemetry: HardwareTelemetry | null }) {
  const t = useT().hardware.fans;
  const busy = useHardwarePage((s) => s.busy !== null);
  const selected = useHardwarePage((s) => s.selected);
  const showHidden = useHardwarePage((s) => s.showHidden);
  const { ask, setShowHidden } = useHardwarePage.getState();
  const live = telemetry?.service ?? null;

  if (telemetry === null || live === null) {
    return (
      <Section title={t.title}>
        <p className="text-[13px] text-muted-foreground">{t.stopped}</p>
      </Section>
    );
  }

  const all = fanRows(state, telemetry);
  const hidden = all.filter((fan) => fan.hidden);
  const shown = showHidden ? all : all.filter((fan) => !fan.hidden);
  const controllable = shown.filter((fan) => fan.reading.controllable && !fan.empty);
  const bios = state.activeProfile === "bios";
  const picked = bios ? undefined : all.find((fan) => fan.id === selected && fan.reading.controllable);
  const profile = profileOf(state);

  return (
    <Section
      title={t.title}
      aside={
        <>
          {hidden.length > 0 ? (
            <Button size="sm" variant="ghost" aria-pressed={showHidden} onClick={() => setShowHidden(!showHidden)}>
              {showHidden ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
              {showHidden ? t.hideHidden : t.hiddenCount(hidden.length)}
            </Button>
          ) : null}
          {controllable.length > 1 ? (
            <Button size="sm" disabled={busy || live.engine.calibration !== null} onClick={() => ask({ what: "calibrate", fans: controllable.map((fan) => fan.id) })}>
              <Wrench aria-hidden />
              {t.calibrateAll}
            </Button>
          ) : null}
        </>
      }
    >
      {live.engine.calibration ? <CalibrationStrip run={live.engine.calibration} fans={all} /> : null}
      {all.length === 0 ? <p className="text-[13px] text-muted-foreground">{t.none}</p> : null}
      {bios && all.some((fan) => fan.reading.controllable) ? <p className="text-[13px] text-muted-foreground">{t.biosProfile}</p> : null}
      <ul className="grid gap-3 @2xl:grid-cols-2 @6xl:grid-cols-3">
        {shown.map((fan) => (
          <FanCard key={fan.id} fan={fan} others={profile?.others ?? fan.settings} locked={bios} selected={picked?.id === fan.id} calibrating={live.engine.calibration !== null} />
        ))}
      </ul>
      {picked && profile ? (
        <FanEditor key={`${state.activeProfile}/${picked.id}/${picked.settings.mode.kind}`} fan={picked} profile={profile} readings={telemetry.readings} />
      ) : null}
      <CalibrateDialog />
    </Section>
  );
}

function Section({ title, aside, children }: { title: string; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <div className="flex min-h-8 flex-wrap items-center gap-2">
        <h2 className="mr-auto flex items-center gap-2.5 text-[15px] font-medium text-foreground">
          <Fan className="size-4 text-muted-foreground" aria-hidden />
          {title}
        </h2>
        {aside}
      </div>
      {children}
    </section>
  );
}

// ── One socket ────────────────────────────────────────────────────────────

function FanCard({ fan, others, locked, selected, calibrating }: { fan: FanRow; others: FanRow["settings"]; locked: boolean; selected: boolean; calibrating: boolean }) {
  const t = useT().hardware.fans;
  const busy = useHardwarePage((s) => s.busy);
  const { ask, select, keepCurve } = useHardwarePage.getState();
  const { reading, status, calibration } = fan;
  const name = fanName(fan);
  const control = reading.controllable ? (status?.control ?? "bios") : null;
  const alarming = status?.stalled === true || control === "critical" || control === "lostSensor";

  const changeMode = (kind: FanModeKind) => {
    const { mode } = fan.settings;
    if (mode.kind === "curve") keepCurve(fan.id, mode.points);
    const kept = useHardwarePage.getState().curves[fan.id] ?? null;
    select(fan.id);
    void setFan(fan.id, withMode(fan.settings, kind, reading.dutyPercent, others, kept));
  };

  return (
    <li>
      <Panel className={cn("h-full gap-3.5 px-5 py-4 transition-colors duration-150", selected && "border-brand", fan.hidden && "opacity-70")}>
        <div className="flex items-start gap-2">
          <FanTitle fan={fan} />
          <Button
            size="icon"
            variant="ghost"
            className="-mt-1 -mr-2"
            disabled={busy !== null}
            aria-label={fan.hidden ? t.show(name) : t.hide(name)}
            title={fan.hidden ? t.show(name) : t.hide(name)}
            onClick={() => void setFanLabel(fan.id, fan.name, !fan.hidden)}
          >
            {fan.hidden ? <Eye aria-hidden /> : <EyeOff aria-hidden />}
          </Button>
        </div>

        <div className="flex items-baseline gap-5">
          <p className="numeric text-[22px] leading-none font-semibold tracking-[-0.02em] text-foreground">
            {reading.rpm === null ? "—" : formatCount(reading.rpm)}
            <span className="ml-1.5 text-[12px] font-normal tracking-normal text-faint">RPM</span>
          </p>
          <p className="numeric text-[15px] leading-none text-muted-foreground">{reading.dutyPercent === null ? "—" : formatWholePercent(reading.dutyPercent)}</p>
          <p className={cn("ml-auto min-w-0 truncate text-[12px]", alarming ? "text-warning" : "text-muted-foreground")}>
            {status?.stalled ? t.stalled : fan.empty ? t.empty : control === null ? t.readOnly : t.controls[control]}
          </p>
        </div>

        {reading.controllable ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <Segmented label={t.mode(name)} options={t.modes} value={fan.settings.mode.kind} disabled={locked || busy !== null} onChange={changeMode} />
              <Button size="sm" variant="ghost" className="ml-auto" disabled={locked} aria-expanded={selected} aria-label={t.edit(name)} onClick={() => select(selected ? null : fan.id)}>
                <SlidersHorizontal aria-hidden />
                {t.adjust}
              </Button>
            </div>
            {calibration?.connected ? <p className="text-[12px] text-faint">{t.calibrated(formatWholePercent(calibration.minSpinDuty), formatCount(calibration.maxRpm))}</p> : null}
            <div className="mt-auto flex flex-wrap items-center gap-2">
              <Button size="sm" disabled={busy !== null || calibrating} title={t.identifyHint} onClick={() => void identifyFan(fan.id)}>
                {control === "identify" ? <VantaLoader size={16} tone="mono" /> : <Volume2 aria-hidden />}
                {t.identify}
              </Button>
              <Button size="sm" disabled={busy !== null || calibrating} onClick={() => ask({ what: "calibrate", fans: [fan.id] })}>
                <Wrench aria-hidden />
                {t.calibrate}
              </Button>
            </div>
          </>
        ) : null}
      </Panel>
    </li>
  );
}

/** The fan's name, which becomes a field when pressed. */
function FanTitle({ fan }: { fan: FanRow }) {
  const t = useT().hardware.fans;
  const [draft, setDraft] = useState<string | null>(null);
  const name = fanName(fan);

  const save = () => {
    if (draft === null) return;
    setDraft(null);
    const next = draft.trim() === "" || draft.trim() === fan.label ? null : draft.trim();
    if (next !== fan.name) void setFanLabel(fan.id, next, fan.hidden);
  };

  if (draft !== null) {
    return (
      <Input
        autoFocus
        className="h-8 flex-1"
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
    );
  }
  return (
    <div className="min-w-0 flex-1">
      <button
        type="button"
        aria-label={t.rename(name)}
        title={t.rename(name)}
        onClick={() => setDraft(fan.name ?? "")}
        className="group flex max-w-full items-center gap-2 rounded-md text-left text-[14px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className="truncate">{name}</span>
        <Pencil className="size-3.5 shrink-0 text-faint group-hover:text-foreground" aria-hidden />
      </button>
      <p className="mt-0.5 truncate text-[12px] text-faint">{[fan.name === null ? null : fan.label, fan.hidden ? t.hidden : null].filter(Boolean).join(" · ") || " "}</p>
    </div>
  );
}

// ── Calibration ───────────────────────────────────────────────────────────

function CalibrationStrip({ run, fans }: { run: NonNullable<LiveHardwareService["engine"]["calibration"]>; fans: readonly FanRow[] }) {
  const t = useT().hardware.calibration;
  const busy = useHardwarePage((s) => s.busy !== null);
  const fan = fans.find((f) => f.id === run.fan);
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-3 rounded-[14px] border border-hairline px-4 py-3">
      <div className="min-w-0 flex-1 basis-[280px]">
        <p className="text-[13px] text-foreground" role="status">
          {t.running(fan ? fanName(fan) : run.fan, run.number, run.total)}
          <span className="text-muted-foreground">: {t.phases[run.phase]}</span>
        </p>
        <ProgressBar className="mt-2" label={t.progress} value={run.fraction} />
      </div>
      <Button size="sm" disabled={busy} onClick={() => void calibrate([])}>
        <Square aria-hidden />
        {t.cancel}
      </Button>
    </div>
  );
}

function CalibrateDialog() {
  const m = useT();
  const t = m.hardware.calibration;
  const asking = useHardwarePage((s) => s.asking);
  const ask = useHardwarePage((s) => s.ask);
  const fans = asking?.what === "calibrate" ? asking.fans : null;
  return (
    <Dialog open={fans !== null} onOpenChange={(on) => (on ? undefined : ask(null))}>
      <DialogContent size="sm" title={(fans?.length ?? 1) > 1 ? t.titleAll : t.title} description={t.body}>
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
          <Button variant="primary" onClick={() => void calibrate(fans ?? [])}>
            {t.start}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
