import { useState } from "react";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { calibrate, setFans, useHardwarePage } from "./hardware-store";
import { copyCurve, copyTargets, fanName, type FanRow, mustTurn } from "./hardware-view";

export function FanDialogs({ rows, profile }: { rows: readonly FanRow[]; profile: string }) {
  const asking = useHardwarePage((s) => s.asking);
  const ask = useHardwarePage((s) => s.ask);
  const from = asking?.what === "copy" ? rows.find((fan) => fan.id === asking.fan) : undefined;
  return (
    <>
      <Dialog open={asking?.what === "calibrate"} onOpenChange={(on) => (on ? undefined : ask(null))}>
        {asking?.what === "calibrate" ? <CalibrateContent fans={asking.fans} rows={rows} /> : null}
      </Dialog>
      <Dialog open={from !== undefined} onOpenChange={(on) => (on ? undefined : ask(null))}>
        {from === undefined ? null : <CopyContent from={from} rows={rows} profile={profile} />}
      </Dialog>
    </>
  );
}

function CalibrateContent({ fans, rows }: { fans: string[]; rows: readonly FanRow[] }) {
  const m = useT();
  const t = m.hardware.calibration;
  const several = fans.length > 1;
  const chosen = rows.filter((fan) => fans.includes(fan.id));
  const warning = chosen.some((fan) => fan.cpu) ? t.cpuFan : chosen.some(mustTurn) ? t.protectedFan : null;
  const skips = several && rows.some((fan) => mustTurn(fan) && fan.controllable && !fan.empty && !fan.hidden && !fans.includes(fan.id));
  return (
    <DialogContent size="sm" title={several ? t.titleAll : t.title} description={t.body}>
      <DialogBody>
        {warning === null ? null : <p className="mb-3 rounded-lg border border-warning/40 px-3 py-2.5 text-[13px] leading-relaxed text-foreground">{warning}</p>}
        <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[13px] leading-relaxed text-muted-foreground">
          {[...t.points, ...(skips ? [t.skips] : [])].map((point) => (
            <li key={point}>{point}</li>
          ))}
        </ul>
      </DialogBody>
      <DialogFooter className="justify-end">
        <DialogClose asChild>
          <Button variant="ghost">{m.common.cancel}</Button>
        </DialogClose>
        <Button variant="primary" onClick={() => void calibrate(fans)}>
          {t.start}
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}

/** Which fans get this one's curve: saved, and undone, as one change. */
function CopyContent({ from, rows, profile }: { from: FanRow; rows: readonly FanRow[]; profile: string }) {
  const m = useT();
  const t = m.hardware.copy;
  const ask = useHardwarePage((s) => s.ask);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const toggle = (id: string) => setPicked((before) => new Set(before.has(id) ? [...before].filter((other) => other !== id) : [...before, id]));
  const copy = () => {
    setFans(profile, Object.fromEntries(rows.filter((fan) => picked.has(fan.id)).map((fan) => [fan.id, copyCurve(from.settings, fan.settings)])));
    ask(null);
    notify({ tone: "success", title: m.hardware.notices.copied(picked.size) });
  };
  return (
    <DialogContent size="sm" title={t.title} description={t.body(fanName(from))}>
      <DialogBody>
        <ul className="-mx-2 flex flex-col gap-0.5">
          {copyTargets(rows, from.id).map(({ fan, locked }) => (
            <li key={fan.id}>
              <label className={cn("flex h-10 items-center gap-3 rounded-lg px-2 text-[13px]", locked ? "cursor-not-allowed opacity-50" : "cursor-pointer hover:bg-highlight")}>
                <input type="checkbox" className="size-4 shrink-0 accent-brand-control" disabled={locked} checked={picked.has(fan.id)} onChange={() => toggle(fan.id)} />
                <span className="min-w-0 flex-1 truncate text-foreground">{fanName(fan)}</span>
                <span className="shrink-0 text-[12px] text-faint">{locked ? (fan.cpu ? t.locked : t.lockedByUser) : fan.name === null ? "" : fan.label}</span>
              </label>
            </li>
          ))}
        </ul>
      </DialogBody>
      <DialogFooter className="justify-end">
        <DialogClose asChild>
          <Button variant="ghost">{m.common.cancel}</Button>
        </DialogClose>
        <Button variant="primary" disabled={picked.size === 0} onClick={copy}>
          {t.action(picked.size)}
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
