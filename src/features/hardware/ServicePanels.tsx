import { Check, Download, Fan, Trash2 } from "lucide-react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { installHardware, uninstallHardware, useHardwarePage } from "./hardware-store";

/** What installing the service brings and what it does to this computer. */
export function SetupCard({ pawnioVersion }: { pawnioVersion: string | null }) {
  const t = useT().hardware.setup;
  const busy = useHardwarePage((s) => s.busy);
  const installing = busy === "install";
  return (
    <Panel className="max-w-[760px]">
      <PanelHeader icon={Fan} title={t.title} />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[14px] leading-relaxed text-foreground">{t.summary}</p>
        <ul className="mt-4 flex flex-col gap-2.5">
          {[...t.points, ...(pawnioVersion === null ? [] : [t.pawnio(pawnioVersion)])].map((point) => (
            <li key={point} className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
              <Check className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
              {point}
            </li>
          ))}
        </ul>
        <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-hairline pt-4">
          <Button variant="primary" disabled={busy !== null} onClick={() => void installHardware()}>
            {installing ? <VantaLoader size={16} tone="mono" /> : <Download aria-hidden />}
            {installing ? t.installing : t.install}
          </Button>
          <p className="max-w-[52ch] text-[12px] leading-relaxed text-faint">{t.note}</p>
        </div>
      </div>
    </Panel>
  );
}

export function RemovePanel() {
  const m = useT();
  const t = m.hardware.remove;
  const busy = useHardwarePage((s) => s.busy);
  const open = useHardwarePage((s) => s.asking?.what === "uninstall");
  const ask = useHardwarePage((s) => s.ask);
  return (
    <Panel className="flex-row flex-wrap items-center gap-x-6 gap-y-3 px-5 py-4">
      <p className="min-w-0 flex-1 basis-[320px] text-[13px] leading-relaxed text-muted-foreground">{t.hint}</p>
      <Button className="text-destructive" disabled={busy !== null} onClick={() => ask({ what: "uninstall" })}>
        {busy === "uninstall" ? <VantaLoader size={16} tone="mono" /> : <Trash2 aria-hidden />}
        {busy === "uninstall" ? t.running : t.action}
      </Button>
      <Dialog open={open} onOpenChange={(on) => ask(on ? { what: "uninstall" } : null)}>
        <DialogContent size="sm" title={t.title} description={t.body}>
          <DialogBody>
            <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[13px] leading-relaxed text-muted-foreground">
              {t.points.map((point) => (
                <li key={point}>{point}</li>
              ))}
            </ul>
          </DialogBody>
          <DialogFooter className="justify-end">
            <DialogClose asChild>
              <Button variant="ghost">{m.common.cancel}</Button>
            </DialogClose>
            <Button className="text-destructive" onClick={() => void uninstallHardware()}>
              <Trash2 aria-hidden />
              {t.action}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Panel>
  );
}
