import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { remove, setHooks, turnOn, useClawdstage } from "./clawdstage-store";

/** The user's yes to the hooks. Nothing is started, and no hook added, before it. */
export function ConsentDialog() {
  const m = useT();
  const t = m.clawdstage.consent;
  const asking = useClawdstage((s) => s.asking);
  const ask = useClawdstage((s) => s.ask);
  const accept = () => {
    ask(null);
    void (asking === "connect" ? setHooks(true) : turnOn(true));
  };
  return (
    <Dialog open={asking === "switchOn" || asking === "connect"} onOpenChange={(open) => (open ? undefined : ask(null))}>
      <DialogContent size="sm" title={t.title} description={t.hooks}>
        <DialogBody className="flex flex-col gap-3 text-[13px] leading-relaxed text-foreground">
          <p>{t.visible}</p>
          <p>{t.never}</p>
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="ghost">{m.common.cancel}</Button>
          </DialogClose>
          <Button variant="primary" onClick={accept}>
            {asking === "connect" ? t.connect : t.accept}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function RemoveDialog() {
  const open = useClawdstage((s) => s.asking === "remove");
  const ask = useClawdstage((s) => s.ask);
  return (
    <Dialog open={open} onOpenChange={(on) => ask(on ? "remove" : null)}>
      <RemoveContent />
    </Dialog>
  );
}

function RemoveContent() {
  const m = useT();
  const t = m.clawdstage.remove;
  return (
    <DialogContent size="sm" title={t.title} description={t.body}>
      <RemoveForm />
    </DialogContent>
  );
}

/** Of its own, so that the box is unticked each time the window opens. */
function RemoveForm() {
  const m = useT();
  const t = m.clawdstage.remove;
  const [settings, setSettings] = useState(false);
  return (
    <>
      <DialogBody>
        <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed">
          <input type="checkbox" className="mt-[3px] size-4 shrink-0 accent-brand-control" checked={settings} onChange={(e) => setSettings(e.target.checked)} />
          <span>
            <span className="text-foreground">{t.settings}</span>
            <span className="mt-0.5 block text-[12px] text-muted-foreground">{t.settingsHint}</span>
          </span>
        </label>
      </DialogBody>
      <DialogFooter className="justify-end">
        <DialogClose asChild>
          <Button variant="ghost">{m.common.cancel}</Button>
        </DialogClose>
        <Button variant="danger" onClick={() => void remove(settings)}>
          <Trash2 aria-hidden />
          {t.action}
        </Button>
      </DialogFooter>
    </>
  );
}
