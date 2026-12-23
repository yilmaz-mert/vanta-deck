/** "Yeniden kur" on a game's page: only while the files it was installed from are still on the disk. */
import { PackageOpen } from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";
import { useLibrary } from "@/app/library";
import { formatSize, refreshCompleted, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import type { CompletedDownload, Game } from "@/lib/tauri";
import { canInstallAgain, isSettling } from "./install-view";
import { gameIn } from "./library-game";

const InstallDialog = lazy(() => import("./InstallDialog").then((m) => ({ default: m.InstallDialog })));

export function ReinstallRow({ game }: { game: Game }) {
  const t = useT().torrent.install.again;
  const games = useLibrary((s) => s.games);
  const playing = useLibrary((s) => s.running[game.id] !== undefined);
  const item = useTorrents((s) => s.completed?.find((c) => canInstallAgain(c) && gameIn(games, c.installed.folder, c.suggestedName)?.id === game.id) ?? null);
  const active = useTorrents((s) => item !== null && s.install?.completedId === item.id && (s.install.phase === "running" || isSettling(s.install)));
  const [open, setOpen] = useState<{ item: CompletedDownload; again: boolean } | null>(null);
  // The files may have been deleted by hand since the list was read.
  const id = item?.id ?? null;
  useEffect(() => {
    if (id !== null) refreshCompleted();
  }, [id]);
  return (
    <>
      {item !== null ? (
        <div className="flex items-center gap-6 border-t border-hairline px-5 py-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">{t.title}</p>
            <p id="reinstall-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint tabular-nums">
              {active ? t.busy : playing ? t.playing : t.hint(formatSize(item.totalBytes))}
            </p>
          </div>
          <Button size="sm" disabled={playing && !active} aria-describedby="reinstall-desc" onClick={() => setOpen({ item, again: !active })}>
            <PackageOpen />
            {active ? t.watch : t.title}
          </Button>
        </div>
      ) : null}
      {/* Beside the row: the row goes once the files are deleted, the window stays to say so. */}
      <Suspense fallback={null}>{open !== null ? <InstallDialog item={open.item} again={open.again} onClose={() => setOpen(null)} /> : null}</Suspense>
    </>
  );
}
