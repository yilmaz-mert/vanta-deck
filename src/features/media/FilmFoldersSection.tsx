import { FolderPlus, FolderSearch, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt } from "@/app/library";
import { pickAndScanFilms, requestFilmScan, useMedia } from "@/app/media";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { getT, useT } from "@/i18n";
import { errorMessage, ipc, type MediaRoot } from "@/lib/tauri";

/** Settings → Oynatıcı: the folders that are read for films. The film folder of the downloads is changed where it is set. */
export function FilmFoldersSection() {
  const m = useT().media;
  const f = m.folders;
  const openSettings = useUiStore((s) => s.openSettings);
  // Rust says "changed" when a folder was read: then the counts are new too.
  const revision = useMedia((s) => s.revision);
  const [roots, setRoots] = useState<MediaRoot[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [removing, setRemoving] = useState<number | null>(null);

  useEffect(() => {
    let left = false;
    ipc.media.roots().then(
      (read) => {
        if (left) return;
        setRoots(read);
        setFailure(null);
      },
      (e: unknown) => !left && setFailure(errorMessage(e)),
    );
    return () => {
      left = true;
    };
  }, [revision]);

  const remove = async (id: number) => {
    setRemoving(id);
    const left = await attempt(f.removeFailed, () => ipc.media.removeRoot(id));
    setRemoving(null);
    if (left === null) return;
    setRoots(left);
    const n = getT().media.folders;
    notify({ tone: "info", title: n.removed, message: n.removedHint });
  };

  return (
    <Panel data-setting="media-folders">
      <PanelHeader
        title={f.title}
        aside={
          <Button size="sm" onClick={() => void pickAndScanFilms()}>
            <FolderPlus />
            {m.addFolder}
          </Button>
        }
      />
      <div className="px-5 pt-1 pb-2">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{f.hint}</p>
        {roots === null ? (
          failure === null ? null : (
            <p role="alert" className="py-3 text-[13px] text-destructive">
              {f.failed(failure)}
            </p>
          )
        ) : (
          <ul className="mt-1">
            {roots.map((root) => {
              const { id } = root;
              const told = [id === null ? f.own : null, root.anime ? f.anime : root.animeBelow.length > 0 ? f.animeBelow(root.animeBelow.join(", ")) : null, root.missing ? f.missing : root.unknown ? f.unknown(root.unknown) : null].filter((x) => x !== null).join(" · ");
              return (
                <li key={id ?? "own"} className="flex min-h-14 items-center gap-3 border-b border-hairline py-2.5 last:border-b-0">
                  <div className="min-w-0 flex-1">
                    <p className="numeric truncate text-[13px] text-foreground select-text" title={root.path}>
                      {root.path}
                    </p>
                    {told === "" ? null : <p className="mt-0.5 text-[12px] text-faint">{told}</p>}
                  </div>
                  <Button size="sm" aria-label={f.lookAt(root.path)} disabled={root.missing} onClick={() => requestFilmScan(root.path)}>
                    <FolderSearch />
                    {f.look}
                  </Button>
                  {id === null ? (
                    <Button size="sm" variant="ghost" onClick={() => openSettings("downloads", "film-folder")}>
                      {f.change}
                    </Button>
                  ) : (
                    <Button size="icon" variant="ghost" aria-label={f.remove(root.path)} title={f.removeHint} disabled={removing !== null} onClick={() => void remove(id)}>
                      {removing === id ? <VantaLoader tone="mono" /> : <Trash2 />}
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </Panel>
  );
}
