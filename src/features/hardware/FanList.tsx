import { Reorder, useDragControls } from "framer-motion";
import { ChevronDown, GripVertical, Wrench } from "lucide-react";
import { type KeyboardEvent, memo, type PointerEvent, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { formatCount, useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import type { HardwareTelemetry } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { lineText } from "./fan-text";
import { dragFans, dropFan, stepFan, useHardwarePage, useLive } from "./hardware-store";
import { calibratable, fanLine, fanName, type FanRow, inOrder } from "./hardware-view";

const readingOf = (telemetry: HardwareTelemetry | null, fan: string) => telemetry?.readings.fans.find((f) => f.id === fan);

/**
 * The motherboard's sockets, one line each: which fan, why it turns as it
 * does, how fast. A line is always as high as the others; only its numbers
 * are drawn every second. The order is the user's, by the grip.
 */
export function FanList({ rows, selected }: { rows: readonly FanRow[]; selected: string | null }) {
  const t = useT().hardware.fans;
  const showHidden = useHardwarePage((s) => s.showHidden);
  const setShowHidden = useHardwarePage((s) => s.setShowHidden);
  const placed = inOrder(
    rows,
    useHardwarePage((s) => s.order),
  );
  const hidden = rows.filter((fan) => fan.hidden).length;
  const visible = showHidden ? placed : placed.filter((fan) => !fan.hidden);
  return (
    <Panel className="self-start overflow-hidden">
      <div className="flex h-12 items-center justify-between gap-3 pr-2.5 pl-8">
        <h2 className="text-[13px] font-medium text-foreground">{t.title}</h2>
        <CalibrateAll rows={rows} />
      </div>
      {/* It knows the hidden ones too: they keep their places. */}
      <Reorder.Group as="ul" axis="y" values={placed.map((fan) => fan.id)} onReorder={dragFans} className="divide-y divide-hairline border-t border-hairline">
        {visible.map((fan) => (
          <Row key={fan.id} fan={fan} selected={fan.id === selected} />
        ))}
      </Reorder.Group>
      <Placed rows={rows} />
      {visible.length === 0 ? <p className="py-4 pr-5 pl-8 text-[13px] text-muted-foreground">{rows.length === 0 ? t.none : t.noneShown}</p> : null}
      {hidden > 0 ? (
        <div className="border-t border-hairline py-1.5 pr-2.5 pl-[22px]">
          <Button size="sm" variant="ghost" aria-expanded={showHidden} onClick={() => setShowHidden(!showHidden)}>
            <ChevronDown className={cn("transition-transform duration-150", showHidden && "rotate-180")} aria-hidden />
            {showHidden ? t.hideHidden : t.hiddenCount(hidden)}
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}

function CalibrateAll({ rows }: { rows: readonly FanRow[] }) {
  const t = useT().hardware.fans;
  const ask = useHardwarePage((s) => s.ask);
  const quiet = useLive((telemetry) => {
    const engine = telemetry?.service?.engine;
    return engine !== undefined && engine.calibration === null && engine.boostSecsLeft === 0;
  });
  const fans = calibratable(rows);
  return (
    <Button size="sm" variant="ghost" disabled={!quiet || fans.length === 0} onClick={() => ask({ what: "calibrate", fans })}>
      <Wrench aria-hidden />
      {t.calibrateAll}…
    </Button>
  );
}

/** Says where the last fan went. */
function Placed({ rows }: { rows: readonly FanRow[] }) {
  const t = useT().hardware.fans;
  const placed = useHardwarePage((s) => s.placed);
  const fan = rows.find((row) => row.id === placed?.fan);
  return (
    <p role="status" className="sr-only">
      {placed === null || fan === undefined ? "" : t.placed(fanName(fan), placed.place, placed.count)}
    </p>
  );
}

/** Does not read the measurements: its parts do. */
const Row = memo(function Row({ fan, selected }: { fan: FanRow; selected: boolean }) {
  const t = useT().hardware.fans;
  const select = useHardwarePage((s) => s.select);
  const controls = useDragControls();
  const [held, setHeld] = useState(false);
  const name = fanName(fan);
  const drop = () => {
    setHeld(false);
    dropFan(fan.id);
  };
  return (
    // Not a stop for the keyboard itself: what is inside is.
    <Reorder.Item
      as="li"
      value={fan.id}
      tabIndex={undefined}
      layout="position"
      dragListener={false}
      dragControls={controls}
      onDragStart={() => setHeld(true)}
      onDragEnd={drop}
      className={cn("group/row relative", fan.hidden && "opacity-60", held && "rounded-lg bg-elevated shadow-lg")}
    >
      <button
        type="button"
        aria-current={selected}
        onClick={() => select(fan.id)}
        className={cn(
          "grid h-16 w-full cursor-pointer grid-cols-[minmax(0,1fr)_minmax(136px,36%)] items-center gap-5 pr-5 pl-8 text-left outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
          selected ? "bg-elevated" : "hover:bg-highlight",
        )}
      >
        {selected ? <span aria-hidden className="absolute inset-y-3 left-0 w-[3px] rounded-r-full bg-brand" /> : null}
        <span className="min-w-0">
          <span className="flex items-baseline gap-2">
            <span className="truncate text-[14px] font-medium text-foreground">{name}</span>
            {fan.custom && fan.controllable ? (
              <span className="shrink-0 text-[11px] text-faint" title={t.ownHint}>
                {t.own}
              </span>
            ) : null}
          </span>
          <Why fan={fan} />
        </span>
        <span className="block transition-opacity duration-150 group-data-stale/hardware:opacity-45">
          <Speed fan={fan} />
          <DutyBar fan={fan.id} label={t.speed(name)} className="mt-2.5" />
        </span>
      </button>
      {fan.auto ? null : <Grip fan={fan.id} label={t.reorder(name)} onGrab={(event) => controls.start(event)} />}
    </Reorder.Item>
  );
});

/** The only part of a line that drags it: pressing the rest picks the fan. The arrow keys move it too. */
function Grip({ fan, label, onGrab }: { fan: string; label: string; onGrab: (event: PointerEvent) => void }) {
  const t = useT().hardware.fans;
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    stepFan(fan, event.key === "ArrowUp" ? -1 : 1);
  };
  return (
    <button
      type="button"
      aria-label={label}
      title={t.reorderHint}
      onPointerDown={onGrab}
      onKeyDown={onKeyDown}
      className="absolute inset-y-2 left-1 grid w-6 cursor-grab touch-none place-items-center rounded-md text-faint opacity-50 outline-none transition-opacity duration-150 group-hover/row:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring active:cursor-grabbing"
    >
      <GripVertical className="size-4" strokeWidth={1.75} aria-hidden />
    </button>
  );
}

/** Why the fan turns as it does. */
export function Why({ fan, className }: { fan: FanRow; className?: string }) {
  const m = useT();
  const line = useLive((telemetry) => fanLine(fan, telemetry));
  const { text, warn } = useMemo(() => lineText(m, line), [m, line]);
  return <span className={cn("numeric block truncate font-sans text-[12px] leading-5", warn ? "text-warning" : "text-muted-foreground", className)}>{text}</span>;
}

/** Tens are enough: a fan never turns evenly. */
const tens = (rpm: number) => Math.round(rpm / 10) * 10;

function Speed({ fan }: { fan: FanRow }) {
  const { rpm, duty } = useLive((telemetry) => {
    const reading = readingOf(telemetry, fan.id);
    return { rpm: reading?.rpm == null ? null : tens(reading.rpm), duty: reading?.dutyPercent == null ? null : Math.round(reading.dutyPercent) };
  });
  return (
    <span className="numeric flex items-baseline justify-between leading-none">
      <span className="text-[16px] font-semibold tracking-[-0.01em] text-foreground">
        {rpm === null ? "—" : formatCount(rpm)}
        <span className="ml-1 text-[11px] font-normal tracking-normal text-faint">RPM</span>
      </span>
      <span className="text-[12px] text-muted-foreground">{duty === null ? "—" : formatWholePercent(duty)}</span>
    </span>
  );
}

/**
 * How hard a fan is driven, and with a tick where that is going. Both slide:
 * from one measurement to the next takes as long as the measurement itself.
 */
export function DutyBar({ fan, label, className }: { fan: string; label: string; className?: string }) {
  const { duty, goal } = useLive((telemetry) => {
    const now = Math.round(readingOf(telemetry, fan)?.dutyPercent ?? 0);
    return { duty: now, goal: telemetry?.service?.engine.fans[fan]?.goalDuty ?? now };
  });
  return (
    <span role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={duty} aria-valuetext={formatWholePercent(duty)} className={cn("relative block h-1", className)}>
      <span className="absolute inset-0 overflow-hidden rounded-full bg-track">
        <span className="absolute inset-0 rounded-full bg-brand transition-transform duration-900 ease-linear motion-reduce:transition-none" style={{ transform: `translateX(${duty - 100}%)` }} />
      </span>
      <span aria-hidden className={cn("absolute -inset-y-[3px] inset-x-0 transition-[transform,opacity] duration-200 ease-out", Math.abs(goal - duty) > 1 ? "opacity-100" : "opacity-0")} style={{ transform: `translateX(${goal}%)` }}>
        <span className="absolute inset-y-0 -left-px w-[2px] rounded-full bg-foreground" />
      </span>
    </span>
  );
}

/** As many lines as fans usually have, while the service looks for them. */
export function FanListSkeleton() {
  const t = useT().hardware;
  return (
    <Panel className="self-start overflow-hidden" aria-busy>
      <h2 className="flex h-12 items-center pr-5 pl-8 text-[13px] font-medium text-foreground">{t.fans.title}</h2>
      <ul className="divide-y divide-hairline border-t border-hairline" aria-label={t.situations.starting}>
        {[132, 96, 148, 112, 124].map((width) => (
          <li key={width}>
            <span className="grid h-16 grid-cols-[minmax(0,1fr)_minmax(136px,36%)] items-center gap-5 pr-5 pl-8">
              <span className="flex flex-col gap-2">
                <span className="h-3 rounded bg-elevated" style={{ width }} />
                <span className="h-2.5 w-24 rounded bg-elevated" />
              </span>
              <span className="h-1 rounded-full bg-track" />
            </span>
          </li>
        ))}
      </ul>
    </Panel>
  );
}
