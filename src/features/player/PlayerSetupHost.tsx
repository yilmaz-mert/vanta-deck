import { ArrowDownToLine } from "lucide-react";
import { leaveSetup, setUpPlayer, usePlayer } from "@/app/player";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogBody } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { EmakiMark } from "./EmakiMark";
import { SetupLine } from "./SetupLine";

/** Before the first film: the player is not on this computer yet. Once it is, the film opens by itself. */
export function PlayerSetupHost() {
  const t = useT();
  const s = t.player.setup;
  const asking = usePlayer((p) => p.asking);
  const installing = usePlayer((p) => p.installing);

  return (
    <Dialog open={asking !== null} onOpenChange={(open) => (open ? undefined : leaveSetup())}>
      <DialogContent size="sm" art={<EmakiMark />} title={s.title} description={s.body}>
        <DialogBody>
          <SetupLine />
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button variant="ghost" onClick={leaveSetup}>
            {installing ? s.hide : s.later}
          </Button>
          <BusyButton variant="primary" busy={installing} disabled={installing} icon={<ArrowDownToLine />} onClick={() => void setUpPlayer()}>
            {s.start}
          </BusyButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

