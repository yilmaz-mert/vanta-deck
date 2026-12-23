import { Check, Download, Info } from "lucide-react";
import { BusyButton } from "@/components/ui/busy-button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { installHardware, useHardwarePage } from "./hardware-store";

/** What installing the service brings and what it does to this computer. */
export function SetupCard({ pawnioVersion }: { pawnioVersion: string | null }) {
  const t = useT().hardware.setup;
  const busy = useHardwarePage((s) => s.busy);
  const installing = busy === "install";
  return (
    <Panel className="max-w-[760px]">
      <PanelHeader title={t.title} />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-foreground">{t.summary}</p>
        <ul className="mt-4 flex flex-col gap-2.5">
          {[...t.points, ...(pawnioVersion === null ? [] : [t.pawnio(pawnioVersion)])].map((point) => (
            <li key={point} className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
              <Check className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
              {point}
            </li>
          ))}
        </ul>
        <div className="mt-5 border-t border-hairline pt-4">
          <p className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-foreground">
            <Info className="mt-[3px] size-4 shrink-0 text-muted-foreground" strokeWidth={1.75} aria-hidden />
            {t.otherProgram}
          </p>
          <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2.5">
            <BusyButton busy={installing} icon={<Download aria-hidden />} variant="primary" disabled={busy !== null} onClick={() => void installHardware()}>
              {t.install}
            </BusyButton>
            <p className="max-w-[52ch] text-[12px] leading-relaxed text-faint">{t.note}</p>
          </div>
        </div>
      </div>
    </Panel>
  );
}
