import { Moon } from "lucide-react";
import { useEffect, useState } from "react";
import { cancelSleep, secondsLeft, useSleep } from "@/app/sleep";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";

/**
 * The 60 second countdown before an automation rule (or "Kur ve unut", once
 * its installs are done) puts the PC to sleep.
 * Cancelling (button, Esc, closing the dialog) stops it; if it runs out,
 * Rust puts the PC to sleep — never earlier.
 */
export function SleepHost() {
  const countdown = useSleep((s) => s.countdown);
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (!countdown) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [countdown]);

  const t = useT().shell.sleep;
  const left = countdown ? secondsLeft(countdown.deadlineAt, now) : 0;
  const ratio = countdown && countdown.totalSecs > 0 ? Math.min(1, left / countdown.totalSecs) : 0;

  return (
    <Dialog open={countdown !== null} onOpenChange={(open) => (open ? undefined : cancelSleep())}>
      {countdown ? (
        <DialogContent size="sm" title={t.title} description={countdown.origin === "installs" ? t.descriptionInstalls : t.description(countdown.ruleName)}>
          <DialogBody>
            <div className="flex items-center gap-4" aria-live="polite">
              <span className="grid size-12 shrink-0 place-items-center rounded-xl border border-hairline bg-elevated">
                <Moon className="size-5 text-brand" aria-hidden />
              </span>
              <div className="min-w-0 flex-1">
                <p className="numeric text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground"><Figure unit={15}>{t.seconds(left)}</Figure></p>
                <p className="mt-1 text-[13px] text-muted-foreground">{t.after}</p>
              </div>
            </div>
            <ProgressBar className="mt-4" label={t.remaining} value={ratio} valueText={t.seconds(left)} />
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="primary" autoFocus onClick={cancelSleep}>
              {t.cancel}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
