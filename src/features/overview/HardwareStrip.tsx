import { ArrowRight } from "lucide-react";
import { useHardware, useLiveHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { formatTemp } from "@/lib/format";

/** Temperatures and the fan profile in one line. Rendered only while the hardware service runs. */
export function HardwareStrip() {
  const t = useT().hardware;
  useLiveHardware();
  const cpu = useHardware((s) => rounded(s.telemetry?.readings.cpu.tempC));
  const gpu = useHardware((s) => rounded(s.telemetry?.readings.gpus[0]?.tempC));
  const paused = useHardware((s) => s.telemetry?.service?.engine.paused === true);
  const profile = useHardware((s) => s.state?.heldProfile ?? s.state?.activeProfile ?? "bios");
  const navigate = useUiStore((s) => s.navigate);
  const names: Partial<Record<string, string>> = t.profiles;

  return (
    <Panel className="flex-1 flex-row flex-wrap items-center gap-x-8 gap-y-3 px-5 py-3.5">
      <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.overview.title}</h2>
      <dl className="flex flex-1 flex-wrap items-baseline gap-x-8 gap-y-2">
        <Item term={t.cards.cpu} value={cpu === null ? "—" : formatTemp(cpu)} numeric />
        <Item term={t.cards.gpu} value={gpu === null ? "—" : formatTemp(gpu)} numeric />
        <Item term={t.profile} value={paused ? t.profiles.bios : (names[profile] ?? profile)} />
      </dl>
      {/* Only its arrow where the strip is short, so the fan profile stays on the readings' line. */}
      <Button size="sm" variant="ghost" className="@max-3xl:w-8 @max-3xl:px-0" aria-label={t.overview.open} title={t.overview.open} onClick={() => navigate("hardware")}>
        <span className="@max-3xl:hidden">{t.overview.open}</span>
        <ArrowRight />
      </Button>
    </Panel>
  );
}

/** Whole degrees: the line is drawn again only when what it says changes. */
const rounded = (temp: number | null | undefined): number | null => (temp == null ? null : Math.round(temp));

function Item({ term, value, numeric = false }: { term: string; value: string; numeric?: boolean }) {
  return (
    <div className="flex items-baseline gap-2.5">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className={numeric ? "numeric min-w-[6ch] text-[15px] font-medium text-foreground" : "text-[13px] font-medium text-foreground"}>{value}</dd>
    </div>
  );
}
