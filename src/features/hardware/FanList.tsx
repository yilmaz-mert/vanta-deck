import { Reorder, useDragControls } from "framer-motion";
import { ChevronDown, GripVertical, Wrench } from "lucide-react";
import { type KeyboardEvent, memo, type PointerEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { formatCount, useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import type { HardwareTelemetry } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { lineText } from "./fan-text";
import { dragFans, dropFan, holdFan, settleNow, stepFan, useHardwarePage, useLive } from "./hardware-store";
import { calibratable, fanColumns, fanLine, fanName, type FanRow, inOrder } from "./hardware-view";

const readingOf = (telemetry: HardwareTelemetry | null, fan: string) => telemetry?.readings.fans.find((f) => f.id === fan);

/** Before the list has been measured: as many as fit. */
const GRID = "grid grid-cols-[repeat(auto-fit,minmax(212px,1fr))] gap-3";

/**
 * The columns for `count` cards in the list's own width (`fanColumns`): no
 * card alone in the last row. Measured before the first paint, again when the
 * page gets wider or narrower.
 */
function useFanGrid<T extends HTMLElement>(count: number) {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState<number | null>(null);
  useLayoutEffect(() => {
    const list = ref.current;
    if (!list) return;
    setWidth(list.clientWidth);
    const observer = new ResizeObserver(() => setWidth(list.clientWidth));
    observer.observe(list);
    return () => observer.disconnect();
  }, []);
  const style = width === null ? {} : { gridTemplateColumns: `repeat(${fanColumns(count, width)}, minmax(0, 1fr))` };
  return { ref, style };
}
/** Always as high as the others, whatever the fan does. */
const CARD = "h-[108px] rounded-[12px] border bg-surface";

/**
 * The motherboard's sockets as equal cards: which fan, why it turns as it
 * does, how fast. Only a card's numbers are drawn every second. The order is
 * the user's, by the grip, along the rows and between them.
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
  const grid = useFanGrid<HTMLUListElement>(visible.length);
  // Opening the page never glides the cards, whatever an earlier visit left.
  useLayoutEffect(() => {
    settleNow();
    return settleNow;
  }, []);
  return (
    <section aria-label={t.title}>
      <div className="mb-2 flex h-8 items-center gap-1">
        <h2 className="mr-auto pl-1 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.title}</h2>
        <CalibrateAll rows={rows} />
        {hidden > 0 ? (
          <Button size="sm" variant="ghost" aria-expanded={showHidden} onClick={() => setShowHidden(!showHidden)}>
            {showHidden ? t.hideHidden : t.hiddenCount(hidden)}
            <ChevronDown className={cn("transition-transform duration-150", showHidden && "rotate-180")} aria-hidden />
          </Button>
        ) : null}
      </div>
      {/* It knows the hidden ones too: they keep their places. */}
      <Reorder.Group ref={grid.ref} style={grid.style} as="ul" axis="xy" values={placed.map((fan) => fan.id)} onReorder={dragFans} className={GRID}>
        {visible.map((fan) => (
          <Card key={fan.id} fan={fan} selected={fan.id === selected} />
        ))}
      </Reorder.Group>
      <Placed rows={rows} />
      {visible.length === 0 ? <p className="px-1 py-3 text-[13px] text-muted-foreground">{rows.length === 0 ? t.none : t.noneShown}</p> : null}
    </section>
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

/**
 * `Reorder.Item` types `layout` as `true | "position"` but hands it to `motion`
 * as it is (framer-motion 15), where `false` turns its layout animation off.
 */
const STILL = false as unknown as "position";

/** Does not read the measurements: its parts do. */
const Card = memo(function Card({ fan, selected }: { fan: FanRow; selected: boolean }) {
  const t = useT().hardware.fans;
  const select = useHardwarePage((s) => s.select);
  const controls = useDragControls();
  const [held, setHeld] = useState(false);
  const arranging = useHardwarePage((s) => s.arranging);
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
      // A card glides only while the user moves fans (a drag, the keyboard).
      // Moved by anything else it stands where it is laid out: as the page
      // opened, the cards above grew with the service's first answer, or the
      // list was sorted again as the fans' state came in, and the fans slid
      // into place every time, as if they were being sorted. A draggable item
      // is measured on every render whatever `layoutDependency` says, and any
      // other layout animation on the page (the profile pill) moved it too:
      // only `layout` itself keeps it still.
      layout={arranging ? "position" : STILL}
      dragListener={false}
      dragControls={controls}
      onDragStart={() => {
        holdFan();
        setHeld(true);
      }}
      onDragEnd={drop}
      className={cn(
        CARD,
        "group/card relative",
        // `card-edge` and a ring are both shadows: one of them.
        selected ? "border-brand ring-1 ring-brand/50" : "card-edge border-card-border hover:border-hairline-strong",
        fan.hidden && "opacity-60",
        held && "bg-elevated",
      )}
    >
      <button
        type="button"
        aria-current={selected}
        onClick={() => select(fan.id)}
        className="flex h-full w-full cursor-pointer flex-col rounded-[11px] px-3.5 pt-3 pb-3.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className={cn("flex w-full items-baseline gap-2", !fan.auto && "pr-6")}>
          <span className="truncate text-[13px] font-medium text-foreground">{name}</span>
          {fan.custom && fan.controllable ? (
            <span className="shrink-0 text-[11px] text-faint" title={t.ownHint}>
              {t.own}
            </span>
          ) : null}
        </span>
        <Why fan={fan} className="w-full" />
        <span className="mt-auto block w-full transition-opacity duration-150 group-data-stale/hardware:opacity-45">
          <Speed fan={fan} />
          <DutyBar fan={fan.id} label={t.speed(name)} className="mt-2" />
        </span>
      </button>
      {fan.auto ? null : <Grip fan={fan.id} label={t.reorder(name)} onGrab={(event) => controls.start(event)} />}
    </Reorder.Item>
  );
});

const STEPS: Partial<Record<string, -1 | 1>> = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 };

/** The only part of a card that drags it: pressing the rest picks the fan. The arrow keys move it too. */
function Grip({ fan, label, onGrab }: { fan: string; label: string; onGrab: (event: PointerEvent) => void }) {
  const t = useT().hardware.fans;
  const onKeyDown = (event: KeyboardEvent) => {
    const step = STEPS[event.key];
    if (step === undefined) return;
    event.preventDefault();
    stepFan(fan, step);
  };
  return (
    <button
      type="button"
      aria-label={label}
      title={t.reorderHint}
      onPointerDown={onGrab}
      onKeyDown={onKeyDown}
      className="absolute top-2 right-1.5 grid size-7 cursor-grab touch-none place-items-center rounded-md text-faint opacity-50 outline-none transition-opacity duration-150 group-hover/card:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring active:cursor-grabbing"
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
      <span className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">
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
function DutyBar({ fan, label, className }: { fan: string; label: string; className?: string }) {
  const { duty, goal } = useLive((telemetry) => {
    const now = Math.round(readingOf(telemetry, fan)?.dutyPercent ?? 0);
    return { duty: now, goal: telemetry?.service?.engine.fans[fan]?.goalDuty ?? now };
  });
  return (
    <span role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={duty} aria-valuetext={formatWholePercent(duty)} className={cn("relative block h-1", className)}>
      <span className="absolute inset-0 overflow-hidden rounded-full bg-track">
        <span className="absolute inset-0 rounded-full bg-brand transition-transform duration-900 ease-linear motion-reduce:transition-none" style={{ transform: `translateX(${duty - 100}%)` }} />
      </span>
      <span aria-hidden className={cn("pointer-events-none absolute -inset-y-[3px] right-full w-full transition-[transform,opacity] duration-200 ease-out", Math.abs(goal - duty) > 1 ? "opacity-100" : "opacity-0")} style={{ transform: `translateX(${goal}%)` }}>
        <span className="absolute inset-y-0 -right-px w-[2px] rounded-full bg-foreground" />
      </span>
    </span>
  );
}

/** As many cards as fans usually are, while the service looks for them. */
export function FanListSkeleton() {
  const t = useT().hardware;
  const grid = useFanGrid<HTMLUListElement>(4);
  return (
    <section aria-busy aria-label={t.situations.starting}>
      <div className="mb-2 flex h-8 items-center">
        <h2 className="pl-1 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.fans.title}</h2>
      </div>
      <ul ref={grid.ref} style={grid.style} className={GRID}>
        {[132, 96, 148, 112].map((width) => (
          <li key={width} className={cn(CARD, "card-edge flex flex-col border-card-border px-3.5 pt-4 pb-3.5")}>
            <span className="h-3 max-w-full rounded bg-elevated" style={{ width }} />
            <span className="mt-2.5 h-2.5 w-24 rounded bg-elevated" />
            <span className="mt-auto h-1 rounded-full bg-track" />
          </li>
        ))}
      </ul>
    </section>
  );
}
