import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import { useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import { CRITICAL_TEMP } from "./hardware-view";

/** Temperature across, fan speed up: the frame the curve and a fixed speed share. */
export const PAD = { left: 44, right: 14, top: 10, bottom: 26 };
const TEMP_TICKS = [0, 20, 40, 60, 80, 100];
/** Where there is room for them. */
const FINE_TEMP_TICKS = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
const FINE_FROM = 620;
const DUTY_TICKS = [0, 25, 50, 75, 100];

/** The element's size, so that a plot is drawn in real pixels and its text keeps its size. */
export function useSize(): [RefObject<HTMLDivElement | null>, { width: number; height: number }] {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const look = () => {
      const { clientWidth: width, clientHeight: height } = element;
      setSize((was) => (was.width === width && was.height === height ? was : { width, height }));
    };
    look();
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, size];
}

export interface Scale {
  width: number;
  height: number;
  plotWidth: number;
  bottom: number;
  right: number;
  x: (temp: number) => number;
  y: (duty: number) => number;
}

export function scaleOf(width: number, height: number): Scale {
  const plotWidth = Math.max(1, width - PAD.left - PAD.right);
  const plotHeight = height - PAD.top - PAD.bottom;
  return {
    width,
    height,
    plotWidth,
    bottom: height - PAD.bottom,
    right: PAD.left + plotWidth,
    x: (temp) => PAD.left + (temp / 100) * plotWidth,
    y: (duty) => PAD.top + (1 - duty / 100) * plotHeight,
  };
}

/**
 * Everything under the line: the grid and its numbers, the critical
 * temperature, and the band under the slowest the fan turns (`floor`).
 * `id` names the band's pattern, unique per plot.
 */
export function PlotGrid({ scale, id, floor, stops }: { scale: Scale; id: string; floor: number; stops: boolean }) {
  const t = useT().hardware.curve;
  const { width, height, plotWidth, bottom, right, x, y } = scale;
  return (
    <>
      <defs>
        <pattern id={`${id}-floor`} width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
          <line x1="0" x2="0" y1="0" y2="6" stroke="var(--text-faint)" strokeOpacity="0.45" strokeWidth="1" />
        </pattern>
      </defs>
      {DUTY_TICKS.map((duty) => (
        <g key={duty}>
          <line x1={PAD.left} x2={right} y1={y(duty)} y2={y(duty)} stroke={duty === 0 ? "var(--hairline-strong)" : "var(--hairline)"} />
          <text x={PAD.left - 8} y={y(duty) + 4} textAnchor="end" className="numeric fill-faint text-[11px]">
            {formatWholePercent(duty)}
          </text>
        </g>
      ))}
      {(width >= FINE_FROM ? FINE_TEMP_TICKS : TEMP_TICKS).map((temp) => (
        <g key={temp}>
          {temp > 0 ? <line x1={x(temp)} x2={x(temp)} y1={PAD.top} y2={bottom} stroke="var(--hairline)" /> : null}
          <text x={x(temp)} y={height - 7} textAnchor={temp === 100 ? "end" : temp === 0 ? "start" : "middle"} className="numeric fill-faint text-[11px]">
            {temp === 100 ? "100 °C" : temp}
          </text>
        </g>
      ))}

      <line x1={x(CRITICAL_TEMP)} x2={x(CRITICAL_TEMP)} y1={PAD.top} y2={bottom} stroke="var(--text-faint)" strokeDasharray="3 4" />
      {/* Cool and fast is the one corner no curve goes through. */}
      <line x1={PAD.left + 8} x2={PAD.left + 8} y1={PAD.top + 8} y2={PAD.top + 20} stroke="var(--text-faint)" strokeDasharray="3 2" />
      <text x={PAD.left + 16} y={PAD.top + 18} className="fill-faint text-[11px]">
        {t.criticalLine(CRITICAL_TEMP)}
      </text>
      {floor > 0 ? (
        <>
          <rect x={PAD.left} y={y(floor)} width={plotWidth} height={bottom - y(floor)} fill={`url(#${id}-floor)`} />
          <line x1={PAD.left} x2={right} y1={y(floor)} y2={y(floor)} stroke="var(--text-faint)" strokeOpacity="0.7" />
          <text x={right - 6} y={floor > 88 ? y(floor) + 15 : y(floor) - 6} textAnchor="end" stroke="var(--surface)" strokeWidth="3" paintOrder="stroke" className="fill-muted-foreground text-[11px]">
            {stops ? t.stopLine(formatWholePercent(floor)) : t.minLine(formatWholePercent(floor))}
          </text>
        </>
      ) : null}
    </>
  );
}
