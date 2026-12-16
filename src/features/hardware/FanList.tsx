import { ChevronDown } from "lucide-react";
import { memo, useMemo } from "react";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { formatCount, useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import type { HardwareTelemetry } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { lineText } from "./fan-text";
import { useHardwarePage, useLive } from "./hardware-store";
import { fanLine, fanName, type FanRow } from "./hardware-view";

const readingOf = (telemetry: HardwareTelemetry | null, fan: string) => telemetry?.readings.fans.find((f) => f.id === fan);

/**
 * The motherboard's sockets, one line each: which fan, why it turns as it
 * does, how fast. A line is always as high as the others; only its numbers
 * are drawn every second.
 */
export function FanList({ rows, selected }: { rows: readonly FanRow[]; selected: string | null }) {
  const t = useT().hardware.fans;
  const showHidden = useHardwarePage((s) => s.showHidden);
  const setShowHidden = useHardwarePage((s) => s.setShowHidden);
  const hidden = rows.filter((fan) => fan.hidden).length;
  const visible = showHidden ? rows : rows.filter((fan) => !fan.hidden);
  return (
    <Panel className="self-start overflow-hidden">
      <h2 className="flex h-12 items-center px-5 text-[13px] font-medium text-foreground">{t.title}</h2>
      <ul className="divide-y divide-hairline border-t border-hairline">
        {visible.map((fan) => (
          <Row key={fan.id} fan={fan} selected={fan.id === selected} />
        ))}
      </ul>
      {visible.length === 0 ? <p className="px-5 py-4 text-[13px] text-muted-foreground">{rows.length === 0 ? t.none : t.noneShown}</p> : null}
      {hidden > 0 ? (
        <div className="border-t border-hairline px-2.5 py-1.5">
          <Button size="sm" variant="ghost" aria-expanded={showHidden} onClick={() => setShowHidden(!showHidden)}>
            <ChevronDown className={cn("transition-transform duration-150", showHidden && "rotate-180")} aria-hidden />
            {showHidden ? t.hideHidden : t.hiddenCount(hidden)}
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}

/** Does not read the measurements: its parts do. */
const Row = memo(function Row({ fan, selected }: { fan: FanRow; selected: boolean }) {
  const t = useT().hardware.fans;
  const select = useHardwarePage((s) => s.select);
  const name = fanName(fan);
  return (
    <li className={cn("relative", fan.hidden && "opacity-60")}>
      <button
        type="button"
        aria-current={selected}
        onClick={() => select(fan.id)}
        className={cn(
          "grid h-16 w-full cursor-pointer grid-cols-[minmax(0,1fr)_minmax(136px,36%)] items-center gap-5 px-5 text-left outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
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
    </li>
  );
});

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
      <h2 className="flex h-12 items-center px-5 text-[13px] font-medium text-foreground">{t.fans.title}</h2>
      <ul className="divide-y divide-hairline border-t border-hairline" aria-label={t.situations.starting}>
        {[132, 96, 148, 112, 124].map((width) => (
          <li key={width}>
            <span className="grid h-16 grid-cols-[minmax(0,1fr)_minmax(136px,36%)] items-center gap-5 px-5">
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
