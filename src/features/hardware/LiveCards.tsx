import { Cpu, Gpu, type LucideIcon, MemoryStick } from "lucide-react";
import type { ReactNode } from "react";
import { useHardware } from "@/app/hardware";
import { MiniSparkline } from "@/components/ui/mini-sparkline";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { formatCount, useT } from "@/i18n";
import { formatBytes, formatTemp, formatWholePercent } from "@/lib/format";
import { type HardwareSample, memoryPercent } from "@/lib/hardware-telemetry";
import type { CpuReading, GpuReading, HardwareTelemetry } from "@/lib/tauri";

/** Between a cool room and the hottest a chip runs: two cards can be compared at a glance. */
const TEMPS = [20, 100] as const;
const PERCENT = [0, 100] as const;

const UNKNOWN = "—";
const known = <T,>(value: T | null, format: (value: T) => string): string => (value === null ? UNKNOWN : format(value));
const mhz = (value: number) => `${formatCount(value)} MHz`;
const watts = (value: number) => `${Math.round(value)} W`;

/** Graphics card, processor, memory and drives: with or without the service. */
export function LiveCards({ telemetry }: { telemetry: HardwareTelemetry }) {
  const t = useT().hardware.cards;
  const { readings } = telemetry;
  return (
    <div className="grid gap-3 @2xl:grid-cols-2 @5xl:grid-cols-3">
      {readings.gpus.length === 0 ? (
        <Panel>
          <PanelHeader icon={Gpu} title={t.gpu} />
          <p className="px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">{t.noGpu}</p>
        </Panel>
      ) : (
        readings.gpus.map((gpu, i) => <GpuCard key={`${i}:${gpu.name}`} gpu={gpu} first={i === 0} />)
      )}
      <CpuCard cpu={readings.cpu} withService={telemetry.service !== null} />
      <MemoryCard telemetry={telemetry} />
    </div>
  );
}

function GpuCard({ gpu, first }: { gpu: GpuReading; first: boolean }) {
  const t = useT().hardware.cards;
  return (
    <Card icon={Gpu} title={t.gpu} model={gpu.name}>
      {/* The last minute is kept for the first card only. */}
      <Headline temp={gpu.tempC} load={gpu.loadPercent} temps={first ? "gpuTemp" : null} loads={first ? "gpuLoad" : null} what={t.gpu} />
      <Values>
        <Value term={t.load}>{known(gpu.loadPercent, formatWholePercent)}</Value>
        <Value term={t.core}>{known(gpu.coreMhz, mhz)}</Value>
        <Value term={t.vramClock}>{known(gpu.memoryMhz, mhz)}</Value>
        <Value term={t.power}>{known(gpu.powerW, watts)}</Value>
        <Value term={t.vram}>{gpu.vramUsedBytes === null || gpu.vramTotalBytes === null ? UNKNOWN : t.of(formatBytes(gpu.vramUsedBytes), formatBytes(gpu.vramTotalBytes))}</Value>
        <Value term={t.fan}>{[gpu.fanPercent === null ? null : formatWholePercent(gpu.fanPercent), gpu.fanRpm === null ? null : `${formatCount(gpu.fanRpm)} RPM`].filter(Boolean).join(" · ") || UNKNOWN}</Value>
      </Values>
    </Card>
  );
}

function CpuCard({ cpu, withService }: { cpu: CpuReading; withService: boolean }) {
  const t = useT().hardware.cards;
  return (
    <Card icon={Cpu} title={t.cpu} model={cpu.name}>
      <Headline temp={cpu.tempC} load={cpu.loadPercent} temps="cpuTemp" loads="cpuLoad" what={t.cpu} />
      <Values>
        {cpu.tempC === null ? null : <Value term={t.load}>{known(cpu.loadPercent, formatWholePercent)}</Value>}
        <Value term={t.clock}>{known(cpu.clockMhz, mhz)}</Value>
        {withService ? <Value term={t.power}>{known(cpu.powerW, watts)}</Value> : null}
        {cpu.ccdTempsC.map((temp, i) => (
          <Value key={i} term={t.ccd(i + 1)}>
            {formatTemp(temp)}
          </Value>
        ))}
      </Values>
      {withService ? null : <p className="px-5 pb-5 text-[12px] leading-relaxed text-faint">{t.needsService}</p>}
    </Card>
  );
}

function MemoryCard({ telemetry }: { telemetry: HardwareTelemetry }) {
  const t = useT().hardware.cards;
  const { memory, drives } = telemetry.readings;
  const temps = drives.filter((drive) => drive.tempC !== null);
  return (
    // Alone in the second row of two columns it takes the whole row.
    <Card icon={MemoryStick} title={t.memory} model={t.of(formatBytes(memory.usedBytes), formatBytes(memory.totalBytes))} numeric className="@2xl:@max-5xl:last:odd:col-span-2">
      <Headline temp={null} load={memoryPercent(memory)} temps={null} loads="memory" what={t.used} loadTerm={t.used} />
      <ul className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(min(260px,100%),1fr))] gap-x-10 gap-y-1.5 border-t border-hairline px-5 pt-3.5 pb-5 text-[12px]">
        {telemetry.volumes.map((volume) => (
          <Row key={volume.mount} name={volume.mount.replace(/\\$/, "")}>
            {t.free(formatBytes(volume.freeBytes), formatBytes(volume.totalBytes))}
          </Row>
        ))}
        {temps.map((drive, i) => (
          <Row key={`${i}:${drive.name}`} name={drive.name}>
            {known(drive.tempC, formatTemp)}
          </Row>
        ))}
      </ul>
    </Card>
  );
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <li className="flex min-w-0 items-baseline gap-4">
      <span className="min-w-0 flex-1 truncate text-muted-foreground" title={name}>
        {name}
      </span>
      <span className="numeric shrink-0 text-foreground">{children}</span>
    </li>
  );
}

function Card({ icon, title, model, numeric = false, className, children }: { icon: LucideIcon; title: string; model: string; numeric?: boolean; className?: string; children: ReactNode }) {
  return (
    <Panel className={className}>
      <PanelHeader icon={icon} title={title} />
      <p className={numeric ? "numeric truncate px-5 text-[12px] text-muted-foreground" : "truncate px-5 text-[12px] text-muted-foreground"} title={model}>
        {model || UNKNOWN}
      </p>
      {children}
    </Panel>
  );
}

type Series = Exclude<keyof HardwareSample, "at">;

/** The temperature where it can be read, else the load, with its last minute. */
function Headline({ temp, load, temps, loads, what, loadTerm }: { temp: number | null; load: number | null; temps: Series | null; loads: Series | null; what: string; loadTerm?: string }) {
  const t = useT().hardware.cards;
  const history = useHardware((s) => s.history);
  const [term, value, series, range, format] =
    temp !== null ? ([t.temp, temp, temps, TEMPS, formatTemp] as const) : ([loadTerm ?? t.load, load, loads, PERCENT, formatWholePercent] as const);
  return (
    <div className="flex items-end gap-5 px-5 pt-4">
      <div className="min-w-[104px] shrink-0">
        <p className="text-[12px] text-faint">{term}</p>
        <p className="numeric mt-1.5 text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">{known(value, format)}</p>
      </div>
      {series === null ? null : (
        <MiniSparkline
          className="min-w-0 flex-1"
          values={history.map((sample) => sample[series])}
          range={range}
          format={format}
          label={t.history(`${what}: ${term}`, known(value, format))}
        />
      )}
    </div>
  );
}

function Values({ children }: { children: ReactNode }) {
  return <dl className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(112px,1fr))] gap-x-4 gap-y-3 border-t border-hairline px-5 pt-3.5 pb-5">{children}</dl>;
}

function Value({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground">{children}</dd>
    </div>
  );
}
