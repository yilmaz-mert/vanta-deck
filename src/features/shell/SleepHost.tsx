import { Moon } from "lucide-react";
import { useEffect, useState } from "react";
import { cancelSleep, secondsLeft, useSleep } from "@/app/sleep";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";

/**
 * The 60 second countdown before an automation rule puts the PC to sleep.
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

  const left = countdown ? secondsLeft(countdown.deadlineAt, now) : 0;
  const ratio = countdown && countdown.totalSecs > 0 ? Math.min(1, left / countdown.totalSecs) : 0;

  return (
    <Dialog open={countdown !== null} onOpenChange={(open) => (open ? undefined : cancelSleep())}>
      {countdown ? (
        <DialogContent size="sm" title="Sistem uyutulacak" description={`"${countdown.ruleName}" kuralı: tüm indirmeler bitti.`}>
          <DialogBody>
            <div className="flex items-center gap-4" aria-live="polite">
              <span className="grid size-12 shrink-0 place-items-center rounded-xl border border-hairline bg-elevated">
                <Moon className="size-5 text-brand" aria-hidden />
              </span>
              <div className="min-w-0 flex-1">
                <p className="numeric text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">{left} sn</p>
                <p className="mt-1 text-[13px] text-muted-foreground">sonra bilgisayar uyku moduna geçecek.</p>
              </div>
            </div>
            <div
              role="progressbar"
              aria-label="Uykuya kalan süre"
              aria-valuemin={0}
              aria-valuemax={countdown.totalSecs}
              aria-valuenow={left}
              className="mt-4 h-1.5 overflow-hidden rounded-full bg-elevated"
            >
              <div className="h-full origin-left rounded-full bg-brand transition-transform duration-300 ease-linear" style={{ transform: `scaleX(${ratio})` }} />
            </div>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="primary" autoFocus onClick={cancelSleep}>
              Uykuyu iptal et
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
