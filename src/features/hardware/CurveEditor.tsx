import { Plus, Trash2 } from "lucide-react";
import { type KeyboardEvent, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useT } from "@/i18n";
import { formatTemp, formatWholePercent } from "@/lib/format";
import type { CurvePoint, FanSettings } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useLive } from "./hardware-store";
import { addPoint, dutyAt, type FanRow, MAX_POINTS, MIN_POINTS, movePoint, mustTurn, removePoint, slowsBelow, sourceOf, sourceTemp, widestGap } from "./hardware-view";
import { PAD, PlotGrid, scaleOf, useSize } from "./PlotFrame";
import type { Touch } from "./Range";

/** Of where the fan stands now, in words. */
const LABEL_WIDTH = 124;
/** The pointer only has to come near. */
const REACH = 15;

/** Flat before the first and after the last point, as the service reads it. */
function linePath(points: readonly CurvePoint[], x: (temp: number) => number, y: (duty: number) => number): string {
  const [first] = points;
  const last = points[points.length - 1];
  if (first === undefined || last === undefined) return "";
  return [`M${x(0)} ${y(first.duty)}`, ...points.map((p) => `L${x(p.temp)} ${y(p.duty)}`), `L${x(100)} ${y(last.duty)}`].join(" ");
}

/**
 * Temperature across, fan speed up. Points are dragged, added with a double
 * click and removed with Delete; every one is also reachable with the keyboard
 * and as two numbers below the plot. What is under the pointer is only shown;
 * `onRelease` says when it counts.
 */
export function CurveEditor({
  fan,
  settings,
  points,
  floor,
  shared,
  onChange,
  onRelease,
}: {
  fan: FanRow;
  /** The curve's, for where the fan stands on it. */
  settings: FanSettings;
  points: readonly CurvePoint[];
  /** The slowest the fan turns. */
  floor: number;
  /** The profile's own curve, when this fan has another. */
  shared: readonly CurvePoint[] | null;
  onChange: (points: CurvePoint[], touch: Touch) => void;
  onRelease: () => void;
}) {
  const t = useT().hardware.curve;
  const [box, { width, height }] = useSize();
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<{ index: number; origin: readonly CurvePoint[] | null } | null>(null);
  const [picked, setPicked] = useState(0);
  const id = useId();

  const scale = scaleOf(width, height);
  const { plotWidth, bottom, x, y } = scale;
  const plotHeight = height - PAD.top - PAD.bottom;
  const valueAt = (clientX: number, clientY: number): CurvePoint => {
    const rect = svg.current?.getBoundingClientRect();
    if (rect === undefined) return { temp: 0, duty: 0 };
    return { temp: ((clientX - rect.left - PAD.left) / plotWidth) * 100, duty: (1 - (clientY - rect.top - PAD.top) / plotHeight) * 100 };
  };

  const index = Math.min(picked, points.length - 1);
  const point = points[index];
  const add = (temp: number, duty?: number) => {
    const added = addPoint(points, temp, duty);
    if (added === null) return;
    setPicked(added.index);
    onChange(added.points, "now");
  };
  const remove = (i: number) => {
    if (points.length <= MIN_POINTS) return;
    setPicked(Math.max(0, i - 1));
    onChange(removePoint(points, i), "now");
  };
  const onKey = (event: KeyboardEvent, i: number, p: CurvePoint) => {
    const step = event.shiftKey ? 5 : 1;
    const moves: Partial<Record<string, [number, number]>> = { ArrowRight: [step, 0], ArrowLeft: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
    const move = moves[event.key];
    if (move !== undefined) onChange(movePoint(points, i, p.temp + move[0], p.duty + move[1]), "key");
    else if (event.key === "Delete" || event.key === "Backspace") remove(i);
    else return;
    event.preventDefault();
  };
  const drop = () => {
    if (drag.current === null) return;
    drag.current = null;
    onRelease();
  };

  const line = linePath(points, x, y);
  const stops = settings.zeroRpm && !mustTurn(fan);

  return (
    <div className="min-w-0">
      <div ref={box} className="h-[284px] @4xl:h-[320px]">
        {width > 0 ? (
          <svg
            ref={svg}
            width={width}
            height={height}
            role="group"
            aria-label={t.label}
            aria-describedby={`${id}-help`}
            className="block touch-none select-none"
            onPointerMove={(event) => {
              const held = drag.current;
              if (held === null) return;
              const at = valueAt(event.clientX, event.clientY);
              // Only now: a number typed below was taken when the point was pressed.
              held.origin ??= points;
              onChange(movePoint(held.origin, held.index, at.temp, at.duty), "hold");
            }}
            onPointerUp={drop}
            onPointerCancel={drop}
            onDoubleClick={(event) => {
              const at = valueAt(event.clientX, event.clientY);
              if (at.temp >= 0 && at.temp <= 100 && at.duty >= 0 && at.duty <= 100) add(at.temp, at.duty);
            }}
          >
            <PlotGrid scale={scale} id={id} floor={floor} stops={stops} />

            {shared === null ? null : (
              <path d={linePath(shared, x, y)} fill="none" stroke="var(--text-muted)" strokeOpacity="0.6" strokeWidth="1.5" strokeDasharray="5 5" className="pointer-events-none">
                <title>{t.shared}</title>
              </path>
            )}
            <path d={`${line} L${x(100)} ${bottom} L${x(0)} ${bottom} Z`} fill="var(--brand)" fillOpacity="0.1" className="pointer-events-none" />
            <path d={line} fill="none" stroke="var(--brand)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" className="pointer-events-none" />

            <Now fan={fan} settings={settings} points={points} floor={floor} stops={stops} x={x} y={y} />

            {points.map((p, i) => (
              <g
                // The place in the curve is the point's identity: a drag changes both values.
                key={i}
                role="slider"
                tabIndex={0}
                aria-label={t.point(i + 1)}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={p.duty}
                aria-valuetext={t.pointValue(p.temp, formatWholePercent(p.duty))}
                className="group cursor-grab outline-none active:cursor-grabbing"
                onFocus={() => setPicked(i)}
                onBlur={onRelease}
                onKeyDown={(event) => onKey(event, i, p)}
                onPointerDown={(event) => {
                  if (event.button !== 0) return;
                  svg.current?.setPointerCapture(event.pointerId);
                  // A number typed for the point picked before is that point's: it is taken before another one is picked.
                  if (document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
                  drag.current = { index: i, origin: null };
                  setPicked(i);
                }}
                onDoubleClick={(event) => event.stopPropagation()}
              >
                <circle cx={x(p.temp)} cy={y(p.duty)} r={REACH} fill="transparent" />
                <circle
                  cx={x(p.temp)}
                  cy={y(p.duty)}
                  r={i === index ? 6.5 : 5.5}
                  strokeWidth="2"
                  className={cn("stroke-brand group-hover:stroke-foreground group-focus-visible:stroke-foreground", i === index ? "fill-brand" : "fill-surface")}
                />
              </g>
            ))}
          </svg>
        ) : null}
      </div>
      <p id={`${id}-help`} className="sr-only">
        {t.help}
      </p>
      <Reading fan={fan} settings={settings} floor={floor} />
      {point ? (
        <div className="mt-2 flex h-8 items-center gap-2">
          <p className="numeric mr-1 w-[58px] shrink-0 font-sans text-[12px] text-muted-foreground">{t.point(index + 1)}</p>
          <NumberField label={t.pointTemp} unit="°C" value={point.temp} onCommit={(temp) => onChange(movePoint(points, index, temp, point.duty), "now")} />
          <NumberField label={t.pointDuty} unit="%" value={point.duty} onCommit={(duty) => onChange(movePoint(points, index, point.temp, duty), "now")} />
          <Button size="icon" variant="ghost" className="ml-auto" aria-label={t.addPoint} title={t.addPoint} disabled={points.length >= MAX_POINTS} onClick={() => add(widestGap(points))}>
            <Plus aria-hidden />
          </Button>
          <Button size="icon" variant="ghost" aria-label={t.removePoint} title={t.removePoint} disabled={points.length <= MIN_POINTS} onClick={() => remove(index)}>
            <Trash2 aria-hidden />
          </Button>
        </div>
      ) : null}
    </div>
  );
}

/** Whether what the service says about the fan is about this curve: not while a rule's profile is used, nor for another sensor. */
const follows = (fan: FanRow, settings: FanSettings): boolean => fan.following === fan.settings && sourceOf(settings) === sourceOf(fan.following);

/** Where the fan stands on this curve: where the service has it, or for a source not saved yet the sensor itself. */
function useStand(fan: FanRow, settings: FanSettings): { temp: number | null; held: boolean } {
  const source = sourceOf(settings);
  const same = follows(fan, settings);
  return useLive((telemetry) => {
    const status = telemetry?.service?.engine.fans[fan.id];
    const held = same && status?.control === "curve" && status.tempC !== null;
    const temp = held ? status.tempC : telemetry === null ? null : sourceTemp(source, telemetry.readings);
    return { temp: temp === null ? null : Math.round(temp * 2) / 2, held };
  });
}

/**
 * The dot that moves with the temperature, and to its left how far it has to
 * cool down before the fan follows. Drawn every second, alone.
 */
function Now({
  fan,
  settings,
  points,
  floor,
  stops,
  x,
  y,
}: {
  fan: FanRow;
  settings: FanSettings;
  points: readonly CurvePoint[];
  floor: number;
  stops: boolean;
  x: (temp: number) => number;
  y: (duty: number) => number;
}) {
  const t = useT().hardware.curve;
  const { temp, held } = useStand(fan, settings);
  if (temp === null) return null;
  const wanted = dutyAt(points, temp);
  const duty = wanted >= floor ? wanted : stops ? 0 : floor;
  const back = held ? x(temp) - x(Math.max(0, temp - settings.hysteresisC)) : 0;
  // A curve only rises: above it, to the left, there is room. At the edges of the plot there is not.
  const left = x(temp) - x(0) > LABEL_WIDTH;
  return (
    <g className="pointer-events-none transition-transform duration-300 ease-out motion-reduce:transition-none" style={{ transform: `translate(${x(temp)}px, ${y(duty)}px)` }}>
      {back > 0 ? (
        <>
          <line x1={-back} x2="0" y1="0" y2="0" stroke="var(--brand-alt)" strokeWidth="2" strokeOpacity="0.7" strokeDasharray="2 3" />
          <line x1={-back} x2={-back} y1="-4" y2="4" stroke="var(--brand-alt)" strokeWidth="1.5" strokeOpacity="0.7" />
        </>
      ) : null}
      <circle r="5" fill="var(--brand-alt)" stroke="var(--surface)" strokeWidth="2" />
      <text
        x={left ? -10 : 10}
        y={duty > 85 ? 20 : -10}
        textAnchor={left ? "end" : "start"}
        stroke="var(--surface)"
        strokeWidth="3"
        paintOrder="stroke"
        className="tabular-nums fill-foreground text-[11px]"
      >
        {t.now(formatTemp(Math.round(temp)), formatWholePercent(duty))}
      </text>
    </g>
  );
}

/** One line below the plot: what the fan waits for, or what is missing. */
function Reading({ fan, settings, floor }: { fan: FanRow; settings: FanSettings; floor: number }) {
  const t = useT().hardware.curve;
  const { temp } = useStand(fan, settings);
  const below = useLive((telemetry) => slowsBelow(settings, telemetry?.service?.engine.fans[fan.id], floor));
  return (
    <p className="numeric h-5 truncate font-sans text-[12px] leading-5 text-muted-foreground">
      {temp === null ? t.noTemp : below !== null && follows(fan, settings) ? t.slows(formatTemp(below)) : fan.custom ? t.shared : ""}
    </p>
  );
}

/** Takes the number when the field is left, not while "6" is on its way to "60". */
function NumberField({ label, unit, value, onCommit }: { label: string; unit: string; value: number; onCommit: (value: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    const next = typed === null || typed.trim() === "" ? Number.NaN : Number(typed);
    setTyped(null);
    if (Number.isFinite(next) && next !== value) onCommit(next);
  };
  return (
    <span className="relative block w-[92px]">
      <Input
        type="number"
        min={0}
        max={100}
        aria-label={label}
        className="numeric h-8 [appearance:textfield] pr-8 [&::-webkit-inner-spin-button]:appearance-none"
        value={typed ?? value}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
        }}
      />
      <span aria-hidden className="pointer-events-none absolute inset-y-0 right-3 grid place-items-center text-[12px] text-faint">
        {unit}
      </span>
    </span>
  );
}
