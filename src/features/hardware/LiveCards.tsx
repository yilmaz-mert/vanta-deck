import type { ReactNode } from "react";
import { useHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { Figure } from "@/components/ui/figure";
import { MiniSparkline } from "@/components/ui/mini-sparkline";
import { Panel } from "@/components/ui/panel";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatBytes, formatTemp, formatWholePercent } from "@/lib/format";
import { type HardwareSample, memoryPercent } from "@/lib/hardware-telemetry";
import type { GpuReading, HardwareTelemetry } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useLive } from "./hardware-store";
import { CRITICAL_TEMP } from "./hardware-view";

/** Between a cool room and the hottest a chip runs: two cards can be compared at a glance. */
const TEMPS = [20, 100] as const;
const PERCENT = [0, 100] as const;

const UNKNOWN = "—";
const known = <T,>(value: T | null | undefined, format: (value: T) => string): string => (value == null ? UNKNOWN : format(value));
const mhz = (value: number) => `${formatCount(Math.round(value))} MHz`;
const watts = (value: number) => `${Math.round(value)} W`;

/**
 * Graphics card, processor, memory and drives: three cards built alike, a
 * large value with its last minute and three more below. With or without the
 * service; every number is drawn on its own.
 */
export function LiveCards() {
  const gpus = useLive((telemetry) => Math.max(1, telemetry?.readings.gpus.length ?? 0));
  const details = useUiStore((s) => s.prefs.hardwareDetails);
  return (
    <div className="grid gap-3 @xl:grid-cols-3">
      <GpuCard index={0} details={details} />
      <CpuCard details={details} />
      <MemoryCard details={details} />
      {Array.from({ length: gpus - 1 }, (_, i) => (
        <GpuCard key={i} index={i + 1} details={details} />
      ))}
    </div>
  );
}

function GpuCard({ index, details }: { index: number; details: boolean }) {
  const t = useT().hardware.cards;
  const missing = useLive((telemetry) => telemetry !== null && telemetry.readings.gpus[index] === undefined);
  const of = (read: (gpu: GpuReading) => string) => (telemetry: HardwareTelemetry) => known(telemetry.readings.gpus[index], read);
  return (
    <Card title={t.gpu} model={of((gpu) => gpu.name)}>
      {/* The last minute is kept for the first card only. */}
      <Headline what={t.gpu} temp={(r) => r.readings.gpus[index]?.tempC} load={(r) => r.readings.gpus[index]?.loadPercent} temps={index === 0 ? "gpuTemp" : null} loads={index === 0 ? "gpuLoad" : null} />
      {missing ? (
        <p className="border-t border-hairline px-5 pt-3 pb-4 text-[12px] leading-relaxed text-muted-foreground">{t.noGpu}</p>
      ) : (
        <Values>
          <Value term={t.load} read={of((gpu) => known(gpu.loadPercent, formatWholePercent))} />
          <Value term={t.power} read={of((gpu) => known(gpu.powerW, watts))} />
          <Value term={t.vram} read={of((gpu) => known(gpu.vramUsedBytes, formatBytes))} />
        </Values>
      )}
      {details && !missing ? (
        <Values>
          <Value term={t.core} read={of((gpu) => known(gpu.coreMhz, mhz))} />
          <Value term={t.vramClock} read={of((gpu) => known(gpu.memoryMhz, mhz))} />
          <Value term={t.fan} read={of((gpu) => (gpu.fanRpm === null ? known(gpu.fanPercent, formatWholePercent) : `${formatCount(gpu.fanRpm)} RPM`))} />
        </Values>
      ) : null}
    </Card>
  );
}

function CpuCard({ details }: { details: boolean }) {
  const t = useT().hardware.cards;
  const withService = useLive((telemetry) => telemetry === null || telemetry.service !== null);
  const ccds = useLive((telemetry) => telemetry?.readings.cpu.ccdTempsC.length ?? 0);
  return (
    <Card title={t.cpu} model={(r) => (withService ? r.readings.cpu.name || UNKNOWN : t.needsService)} short={withService ? undefined : t.needsServiceShort}>
      <Headline what={t.cpu} temp={(r) => r.readings.cpu.tempC} load={(r) => r.readings.cpu.loadPercent} temps="cpuTemp" loads="cpuLoad" />
      <Values>
        <Value term={t.load} read={(r) => known(r.readings.cpu.loadPercent, formatWholePercent)} />
        <Value term={t.power} read={(r) => known(r.readings.cpu.powerW, watts)} />
        <Value term={t.clock} read={(r) => known(r.readings.cpu.clockMhz, mhz)} />
      </Values>
      {details && ccds > 0 ? (
        <Values>
          {Array.from({ length: ccds }, (_, i) => (
            <Value key={i} term={t.ccd(i + 1)} read={(r) => known(r.readings.cpu.ccdTempsC[i], formatTemp)} />
          ))}
        </Values>
      ) : null}
    </Card>
  );
}

/** The warmest drives; where no temperature can be read, how full they are. */
function MemoryCard({ details }: { details: boolean }) {
  const t = useT().hardware.cards;
  const warmest = ({ readings }: HardwareTelemetry) => readings.drives.filter((d) => d.tempC !== null).sort((a, b) => (b.tempC ?? 0) - (a.tempC ?? 0));
  const { temps, volumes } = useLive((telemetry) => ({ temps: telemetry === null ? 0 : warmest(telemetry).length, volumes: telemetry?.volumes.length ?? 0 }));
  const drive = (i: number) => <Value key={`t${i}`} wide term={(r) => warmest(r)[i]?.name ?? UNKNOWN} read={(r) => known(warmest(r)[i]?.tempC, formatTemp)} />;
  const volume = (i: number) => (
    <Value key={`v${i}`} wide term={(r) => r.volumes[i]?.mount.replace(/\\$/, "") ?? UNKNOWN} read={(r) => known(r.volumes[i], (v) => formatBytes(v.freeBytes))} words={t.freeShort("{value}")} />
  );
  const rows = (from: number, to: number, row: (i: number) => ReactNode) => Array.from({ length: Math.max(0, to - from) }, (_, i) => row(from + i));
  return (
    <Card title={t.memory} measured model={({ readings: { memory } }) => t.of(formatBytes(memory.usedBytes), formatBytes(memory.totalBytes))}>
      <Headline what={t.used} temp={() => null} load={(r) => memoryPercent(r.readings.memory)} temps={null} loads="memory" />
      <Values>{temps > 0 ? rows(0, Math.min(3, temps), drive) : rows(0, Math.min(3, volumes), volume)}</Values>
      {details && (temps > 3 || (temps > 0 ? volumes : volumes - 3) > 0) ? (
        <Values>
          {rows(3, temps, drive)}
          {rows(temps > 0 ? 0 : 3, volumes, volume)}
        </Values>
      ) : null}
    </Card>
  );
}

// ── Parts ─────────────────────────────────────────────────────────────────

/** Old numbers look old (`data-stale` on the page). */
const AGED = "transition-opacity duration-150 group-data-stale/hardware:opacity-45";

/**
 * `measured`: the line under the title is figures, not a name. `short`: said
 * in a card too narrow for the whole line.
 */
function Card({
  title,
  model,
  short,
  measured = false,
  children,
}: {
  title: string;
  model: (telemetry: HardwareTelemetry) => string;
  short?: string | undefined;
  measured?: boolean;
  children: ReactNode;
}) {
  const name = useLive((telemetry) => (telemetry === null ? "" : model(telemetry)));
  return (
    <Panel className="@container">
      <header className="flex flex-col gap-0.5 px-5 pt-4">
        <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
        <p className={cn("h-[18px] truncate text-[12px] leading-[18px] text-muted-foreground", measured && "numeric")} title={name}>
          {short === undefined ? (
            measured ? <Figure>{name}</Figure> : name
          ) : (
            <>
              <span className="@[310px]:hidden">{short}</span>
              <span className="hidden @[310px]:inline">{name}</span>
            </>
          )}
        </p>
      </header>
      {children}
    </Panel>
  );
}

type Series = Exclude<keyof HardwareSample, "at" | "fans">;
type Read = (telemetry: HardwareTelemetry) => number | null | undefined;

/** The temperature where it can be read, else the load, with its last minute. */
function Headline({ what, temp, load, temps, loads }: { what: string; temp: Read; load: Read; temps: Series | null; loads: Series | null }) {
  const t = useT().hardware.cards;
  const { hot, value } = useLive((telemetry) => {
    const degrees = telemetry === null ? null : (temp(telemetry) ?? null);
    const percent = telemetry === null ? null : (load(telemetry) ?? null);
    return degrees !== null ? { hot: true, value: Math.round(degrees) } : { hot: false, value: percent === null ? null : Math.round(percent) };
  });
  const [series, range, format] = hot ? ([temps, TEMPS, formatTemp] as const) : ([loads, PERCENT, formatWholePercent] as const);
  return (
    <div className={`flex h-[68px] items-center gap-2.5 px-5 @[220px]:gap-4 ${AGED}`}>
      <p className="numeric min-w-[98px] shrink-0 text-[28px] leading-none font-semibold tracking-[-0.02em] whitespace-nowrap text-foreground"><Figure unit={15}>{known(value, format)}</Figure></p>
      {series === null ? null : <LastMinute series={series} range={range} format={format} label={t.history(`${what}: ${hot ? t.temp : t.load}`, known(value, format))} {...(hot ? { mark: CRITICAL_TEMP } : {})} />}
    </div>
  );
}

function LastMinute({ series, ...rest }: { series: Series; range: readonly [number, number]; format: (value: number) => string; label: string; mark?: number }) {
  const history = useHardware((s) => s.history);
  return <MiniSparkline className="min-w-0 flex-1" values={history.map((sample) => sample[series])} {...rest} />;
}

/** Terms and values side by side in a narrow card, below one another in a wide one. */
function Values({ children }: { children: ReactNode }) {
  return <dl className="grid gap-x-4 gap-y-1.5 border-t border-hairline px-5 pt-3 pb-4 text-[12px] @[400px]:grid-cols-3 @[400px]:gap-y-3">{children}</dl>;
}

function Value({ term, read, words = "{value}", wide = false }: { term: string | ((telemetry: HardwareTelemetry) => string); read: (telemetry: HardwareTelemetry) => string; /** Said around the measured `{value}`. */ words?: string; /** The name is the long part. */ wide?: boolean }) {
  const { name, value } = useLive((telemetry) => ({ name: typeof term === "string" ? term : telemetry === null ? UNKNOWN : term(telemetry), value: telemetry === null ? UNKNOWN : read(telemetry) }));
  return (
    <div className="flex min-w-0 items-baseline justify-between gap-3 @[400px]:flex-col @[400px]:justify-start @[400px]:gap-0.5">
      <dt className={`min-w-0 truncate text-faint @[400px]:max-w-full ${wide ? "flex-1 @[400px]:flex-none" : ""}`} title={wide ? name : undefined}>
        {name}
      </dt>
      <dd className={`shrink-0 text-foreground @[400px]:text-[13px] ${AGED}`}>
        <Rich text={value === UNKNOWN ? "{value}" : words} values={{ value: <span className="numeric"><Figure>{value}</Figure></span> }} />
      </dd>
    </div>
  );
}
