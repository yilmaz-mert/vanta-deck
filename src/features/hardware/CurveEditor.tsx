import { Plus, Trash2 } from "lucide-react";
import { type KeyboardEvent, type RefObject, useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { useT } from "@/i18n";
import { formatTemp, formatWholePercent } from "@/lib/format";
import type { CurvePoint } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { addPoint, CRITICAL_TEMP, MAX_POINTS, MIN_POINTS, movePoint, removePoint, widestGap } from "./hardware-view";

const HEIGHT = 280;
const PAD = { left: 46, right: 14, top: 12, bottom: 28 };
const TEMP_TICKS = [0, 20, 40, 60, 80, 100];
const DUTY_TICKS = [0, 25, 50, 75, 100];
/** The pointer only has to come near. */
const REACH = 15;

/** The element's width, so that the plot is drawn in real pixels and its text keeps its size. */
function useWidth(): [RefObject<HTMLDivElement | null>, number] {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const look = () => setWidth(element.clientWidth);
    look();
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, width];
}

/**
 * Temperature across, fan speed up. Points are dragged, added with a double
 * click and removed with Delete; every one is also reachable with the keyboard
 * and as two numbers below the plot.
 */
export function CurveEditor({
  points,
  minDuty,
  now,
  onChange,
}: {
  points: readonly CurvePoint[];
  minDuty: number;
  /** Where the fan stands on the curve; `null` = the temperature is not known. */
  now: CurvePoint | null;
  onChange: (points: CurvePoint[]) => void;
}) {
  const t = useT().hardware.editor;
  const [box, width] = useWidth();
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<{ index: number; origin: readonly CurvePoint[] } | null>(null);
  const [picked, setPicked] = useState(0);
  const helpId = useId();

  const plotWidth = Math.max(1, width - PAD.left - PAD.right);
  const plotHeight = HEIGHT - PAD.top - PAD.bottom;
  const bottom = HEIGHT - PAD.bottom;
  const right = PAD.left + plotWidth;
  const x = (temp: number) => PAD.left + (temp / 100) * plotWidth;
  const y = (duty: number) => PAD.top + (1 - duty / 100) * plotHeight;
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
    onChange(added.points);
  };
  const remove = (i: number) => {
    if (points.length <= MIN_POINTS) return;
    setPicked(Math.max(0, i - 1));
    onChange(removePoint(points, i));
  };
  const onKey = (event: KeyboardEvent, i: number, p: CurvePoint) => {
    const step = event.shiftKey ? 5 : 1;
    const moves: Partial<Record<string, [number, number]>> = { ArrowRight: [step, 0], ArrowLeft: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
    const move = moves[event.key];
    if (move !== undefined) onChange(movePoint(points, i, p.temp + move[0], p.duty + move[1]));
    else if (event.key === "Delete" || event.key === "Backspace") remove(i);
    else return;
    event.preventDefault();
  };

  const first = points[0];
  const last = points[points.length - 1];
  // Flat before the first and after the last point, as the service reads it.
  const line = first && last ? [`M${x(0)} ${y(first.duty)}`, ...points.map((p) => `L${x(p.temp)} ${y(p.duty)}`), `L${x(100)} ${y(last.duty)}`].join(" ") : "";
  const nowLeft = now !== null && now.temp > 55;

  return (
    <div className="min-w-0">
      <div ref={box} style={{ height: HEIGHT }}>
        {width > 0 ? (
          <svg
            ref={svg}
            width={width}
            height={HEIGHT}
            role="group"
            aria-label={t.curve}
            aria-describedby={helpId}
            className="block touch-none select-none"
            onPointerMove={(event) => {
              const held = drag.current;
              if (held === null) return;
              const at = valueAt(event.clientX, event.clientY);
              onChange(movePoint(held.origin, held.index, at.temp, at.duty));
            }}
            onPointerUp={() => (drag.current = null)}
            onPointerCancel={() => (drag.current = null)}
            onDoubleClick={(event) => {
              const at = valueAt(event.clientX, event.clientY);
              if (at.temp >= 0 && at.temp <= 100 && at.duty >= 0 && at.duty <= 100) add(at.temp, at.duty);
            }}
          >
            {DUTY_TICKS.map((duty) => (
              <g key={duty}>
                <line x1={PAD.left} x2={right} y1={y(duty)} y2={y(duty)} stroke={duty === 0 ? "var(--hairline-strong)" : "var(--hairline)"} />
                <text x={PAD.left - 8} y={y(duty) + 4} textAnchor="end" className="numeric fill-faint text-[11px]">
                  {formatWholePercent(duty)}
                </text>
              </g>
            ))}
            {TEMP_TICKS.map((temp) => (
              <text key={temp} x={x(temp)} y={HEIGHT - 8} textAnchor={temp === 100 ? "end" : temp === 0 ? "start" : "middle"} className="numeric fill-faint text-[11px]">
                {temp === 100 ? "100 °C" : temp}
              </text>
            ))}

            <line x1={x(CRITICAL_TEMP)} x2={x(CRITICAL_TEMP)} y1={PAD.top} y2={bottom} stroke="var(--text-muted)" strokeWidth="1.5" strokeDasharray="6 4" />
            <text x={x(CRITICAL_TEMP) - 7} y={bottom - 8} textAnchor="end" className="fill-muted-foreground text-[11px]">
              {t.criticalLine(CRITICAL_TEMP)}
            </text>
            {minDuty > 0 ? (
              <>
                <line x1={PAD.left} x2={right} y1={y(minDuty)} y2={y(minDuty)} stroke="var(--text-muted)" strokeWidth="1.5" strokeDasharray="6 4" />
                <text x={PAD.left + 7} y={minDuty > 90 ? y(minDuty) + 14 : y(minDuty) - 6} className="fill-muted-foreground text-[11px]">
                  {t.minLine(formatWholePercent(minDuty))}
                </text>
              </>
            ) : null}

            <path d={`${line} L${x(100)} ${bottom} L${x(0)} ${bottom} Z`} fill="var(--brand)" fillOpacity="0.1" className="pointer-events-none" />
            <path d={line} fill="none" stroke="var(--brand)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" className="pointer-events-none" />

            {now !== null ? (
              <g className="pointer-events-none">
                <line x1={x(now.temp)} x2={x(now.temp)} y1={PAD.top} y2={bottom} stroke="var(--text-muted)" strokeOpacity="0.55" />
                <circle cx={x(now.temp)} cy={y(now.duty)} r="5" fill="var(--brand-alt)" stroke="var(--surface)" strokeWidth="2" />
                <text x={x(now.temp) + (nowLeft ? -8 : 8)} y={PAD.top + 10} textAnchor={nowLeft ? "end" : "start"} className="numeric fill-foreground text-[11px]">
                  {t.now(formatTemp(now.temp), formatWholePercent(now.duty))}
                </text>
              </g>
            ) : null}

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
                onKeyDown={(event) => onKey(event, i, p)}
                onPointerDown={(event) => {
                  if (event.button !== 0) return;
                  svg.current?.setPointerCapture(event.pointerId);
                  drag.current = { index: i, origin: points };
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
      <p id={helpId} className="mt-2 text-[12px] leading-relaxed text-faint">
        {t.curveHelp}
        {now === null ? ` ${t.noTemp}` : ""}
      </p>
      {point ? (
        <div className="mt-3 flex flex-wrap items-end gap-3">
          <p className="w-[64px] pb-2 text-[13px] font-medium text-foreground">{t.point(index + 1)}</p>
          <NumberField label={t.pointTemp} value={point.temp} onCommit={(temp) => onChange(movePoint(points, index, temp, point.duty))} />
          <NumberField label={t.pointDuty} value={point.duty} onCommit={(duty) => onChange(movePoint(points, index, point.temp, duty))} />
          <Button size="sm" className="mb-0.5 ml-auto" disabled={points.length >= MAX_POINTS} onClick={() => add(widestGap(points))}>
            <Plus aria-hidden />
            {t.addPoint}
          </Button>
          <Button size="sm" className="mb-0.5" disabled={points.length <= MIN_POINTS} onClick={() => remove(index)}>
            <Trash2 aria-hidden />
            {t.removePoint}
          </Button>
        </div>
      ) : null}
    </div>
  );
}

/** Takes the number when the field is left, not while "6" is on its way to "60". */
function NumberField({ label, value, onCommit }: { label: string; value: number; onCommit: (value: number) => void }) {
  const id = useId();
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    const next = typed === null || typed.trim() === "" ? Number.NaN : Number(typed);
    setTyped(null);
    if (Number.isFinite(next) && next !== value) onCommit(next);
  };
  return (
    <Field id={id} label={label} className="w-[112px]">
      <Input
        id={id}
        type="number"
        min={0}
        max={100}
        className="numeric h-8"
        value={typed ?? value}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
        }}
      />
    </Field>
  );
}
