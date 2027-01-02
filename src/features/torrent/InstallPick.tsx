/** "Hangisi oyunu açıyor?": asked once, with the library's own guess chosen. */
import { Check, FolderSearch } from "lucide-react";
import { useEffect, useState } from "react";
import { useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { getT, useT } from "@/i18n";
import { formatBytes } from "@/lib/format";
import { dialogs, errorMessage, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { INSET } from "./InstallBits";
import { exeChoices, type ExeChoice, samePath } from "./install-view";

/** Puts it into the library as `title`; answers with the game. */
async function addToLibrary(title: string, { path, installDir }: ExeChoice): Promise<Game | null> {
  // One picked by hand may be anywhere: the library finds its folder.
  if (installDir === null) return ipc.library.addManual(title, path);
  await ipc.library.import([{ title, exePath: path, installDir }]);
  await useLibrary.getState().refresh();
  return useLibrary.getState().games.find((g) => samePath(g.exePath, path)) ?? null;
}

export function PickView({ title, target, onDone }: { title: string; /** Where it was installed. */ target: string; onDone: (gameId: string | null) => void }) {
  const p = useT().torrent.install.which;
  const [known, setKnown] = useState<ExeChoice[] | null>(null);
  // A file picked by hand joins the list, so what "Bunu kullan" takes is always on screen.
  const [own, setOwn] = useState<ExeChoice | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let gone = false;
    ipc.library.scan(target).then(
      (report) => !gone && setKnown(exeChoices(report.candidates)),
      () => !gone && setKnown([]),
    );
    return () => {
      gone = true;
    };
  }, [target]);

  const list = own !== null && !known?.some((o) => samePath(o.path, own.path)) ? [...(known ?? []), own] : (known ?? []);
  const current = list.find((o) => o.path === chosen) ?? list[0] ?? null;

  const use = async () => {
    if (current === null || busy) return;
    setBusy(true);
    try {
      const game = await addToLibrary(title, current);
      if (game === null) throw new Error(getT().torrent.install.which.failed);
      useLibrary.getState().upsert(game);
      onDone(game.id);
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.which.failed, message: errorMessage(e) });
      setBusy(false);
    }
  };
  const other = async () => {
    const path = await dialogs.pickExe(getT().torrent.install.which.other);
    if (!path) return;
    const inside = path.toLowerCase().startsWith(`${target.toLowerCase()}\\`);
    setOwn({ path, relative: inside ? path.slice(target.length + 1) : path, sizeBytes: 0, installDir: null });
    setChosen(known?.find((o) => samePath(o.path, path))?.path ?? path);
  };

  return (
    <>
      <DialogBody>
        <div role="radiogroup" aria-label={p.title} className="grid gap-2" inert={busy}>
          {known === null ? (
            <div className="grid h-[132px] place-items-center">
              <VantaLoader size={24} label={p.title} />
            </div>
          ) : null}
          {list.map((o, i) => {
            const cut = o.relative.lastIndexOf("\\");
            const on = o === current;
            return (
              <label
                key={o.path}
                title={o.path}
                className={cn(
                  "flex min-w-0 cursor-pointer items-center gap-3 rounded-xl border px-4 py-3 transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
                  on ? "border-brand" : "border-card-border hover:border-hairline-strong",
                )}
              >
                <input type="radio" name="install-exe" checked={on} onChange={() => setChosen(o.path)} className="size-4 shrink-0 accent-brand-control outline-none" />
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-2.5">
                    <span className="numeric truncate text-[13px] text-foreground">{o.relative.slice(cut + 1)}</span>
                    {i === 0 && list.length > 1 && o !== own ? (
                      <Badge tone="strong" size="sm">
                        {p.recommended}
                      </Badge>
                    ) : null}
                  </span>
                  {cut > 0 ? <span className="numeric mt-0.5 block truncate text-[12px] text-muted-foreground">{o.relative.slice(0, cut)}</span> : null}
                </span>
                {o.sizeBytes > 0 ? <span className="numeric shrink-0 text-[12px] text-muted-foreground"><Figure>{formatBytes(o.sizeBytes)}</Figure></span> : null}
              </label>
            );
          })}
        </div>
        {known !== null ? <p className={cn("text-[12px] leading-relaxed text-muted-foreground", list.length > 0 && "mt-4", INSET)}>{list.length > 0 ? p.hint : p.none}</p> : null}
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" className="mr-auto -ml-3.5" onClick={() => void other()} disabled={busy}>
          <FolderSearch />
          {p.other}
        </Button>
        <Button variant="primary" onClick={() => void use()} disabled={current === null || busy}>
          {busy ? <VantaLoader size={16} tone="mono" /> : <Check />}
          {p.use}
        </Button>
      </DialogFooter>
    </>
  );
}
