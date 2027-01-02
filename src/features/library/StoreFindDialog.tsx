import { FolderOpen, LibraryBig } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { StatusDot } from "@/components/ui/status-dot";
import { formatCount, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { findGroups, initialPicks, isAddable, STORE_NAME, storeKey } from "@/lib/stores";
import { errorMessage, ipc, type StoreFind, type StoreGame, type StoreState } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** What a store says in one line: found / no games / not installed / unreadable. */
export function StoreLine({ state }: { state: StoreState }) {
  const s = useT().library.stores;
  if (state.state !== "found") return <>{s.state[state.state]}</>;
  const fresh = state.found - state.inLibrary;
  const num = (n: number) => <span className="tabular-nums text-foreground">{formatCount(n)}</span>;
  return (
    <>
      <Rich text={s.found(state.found)} values={{ count: num(state.found) }} />
      {fresh > 0 ? <Rich text={s.fresh(fresh)} values={{ count: num(fresh) }} /> : s.allIn}
    </>
  );
}

/**
 * "Mağazalardan bul": the games the stores' own records list and the library
 * has not. Rust reads them (nothing is written, no store is started); nothing
 * is added until picked, and only `(store, storeId)` goes back.
 */
export function StoreFindDialog({ onClose }: { onClose: (added: boolean) => void }) {
  const t = useT();
  const s = t.library.stores;
  const [find, setFind] = useState<StoreFind | string | null>(null);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .findStoreGames()
      .then((f) => {
        if (cancelled) return;
        setFind(f);
        setPicked(initialPicks(f));
      })
      .catch((e: unknown) => {
        if (!cancelled) setFind(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const found = typeof find === "object" && find !== null ? find : null;
  const { groups, quiet } = found ? findGroups(found) : { groups: [], quiet: [] };
  const toggle = (key: string, on: boolean) =>
    setPicked((p) => {
      const next = new Set(p);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });

  const add = async () => {
    if (!found) return;
    setAdding(true);
    const n = getT().library.stores;
    const keys = found.games.filter((g) => picked.has(storeKey(g))).map((g) => ({ store: g.store, storeId: g.storeId }));
    const report = await attempt(n.importFailed, () => ipc.library.importStoreGames(keys));
    setAdding(false);
    if (!report) return;
    notify({ tone: "success", title: n.added(report.added), message: report.skipped > 0 ? n.skipped(report.skipped) : undefined });
    onClose(true);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !adding && onClose(false)}>
      <DialogContent size="lg" title={s.title} description={s.description}>
        <DialogBody className="px-0 pb-0">
          {find === null ? (
            <div role="status" className="flex flex-col items-center gap-3 px-6 py-16 text-[13px] text-muted-foreground">
              <VantaLoader size={20} />
              {s.reading}
            </div>
          ) : typeof find === "string" ? (
            <div role="alert" className="mx-6 mb-6 rounded-lg border border-destructive/30 bg-destructive/10 px-4 py-3 text-[13px] text-foreground">
              <p className="font-medium">{s.failed}</p>
              <p className="mt-0.5 text-muted-foreground">{find}</p>
            </div>
          ) : (
            <>
              <p className="border-y border-hairline px-6 py-2.5 text-[12px] text-muted-foreground">
                {groups.length === 0 ? (
                  s.nothingNew
                ) : (
                  <Rich
                    text={s.summary(find.games.length)}
                    values={{
                      fresh: <span className="tabular-nums text-foreground">{formatCount(find.games.length)}</span>,
                      picked: <span className="tabular-nums text-foreground">{formatCount(picked.size)}</span>,
                    }}
                  />
                )}
              </p>
              <ul>
                {groups.map(({ store, state, games }) => (
                  <li key={store} className="border-b border-hairline last:border-b-0">
                    <p className="flex items-baseline gap-2 px-6 pt-3 pb-1 text-[12px]">
                      <span className="font-medium text-foreground">{STORE_NAME[store]}</span>
                      {state && state.inLibrary > 0 ? (
                        <span className="text-faint">
                          {"· "}
                          <Rich text={s.inLibrary(state.inLibrary)} values={{ count: <span className="tabular-nums">{formatCount(state.inLibrary)}</span> }} />
                        </span>
                      ) : null}
                    </p>
                    <ul>
                      {games.map((g) => (
                        <FindRow key={storeKey(g)} game={g} on={picked.has(storeKey(g))} disabled={adding} onChange={(on) => toggle(storeKey(g), on)} />
                      ))}
                    </ul>
                  </li>
                ))}
              </ul>
              {quiet.length > 0 ? (
                <ul className="flex flex-wrap gap-x-5 gap-y-1.5 border-t border-hairline bg-canvas px-6 py-3 text-[12px] text-faint">
                  {quiet.map((q) => (
                    <li key={q.store} className="flex items-center gap-2">
                      <StatusDot tone={q.state === "found" ? "ok" : "idle"} />
                      <span className="text-muted-foreground">{STORE_NAME[q.store]}</span>
                      <span>
                        <StoreLine state={q} />
                      </span>
                    </li>
                  ))}
                </ul>
              ) : null}
            </>
          )}
        </DialogBody>
        <DialogFooter>
          <p className="mr-auto text-[12px] text-faint">{s.untouched}</p>
          <Button variant="ghost" disabled={adding} onClick={() => onClose(false)}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" disabled={picked.size === 0 || adding} onClick={() => void add()}>
            {adding ? <VantaLoader size={16} tone="mono" /> : <LibraryBig />}
            {picked.size > 0 ? s.addN(picked.size) : s.pickGames}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function FindRow({ game, on, disabled, onChange }: { game: StoreGame; on: boolean; disabled: boolean; onChange: (on: boolean) => void }) {
  const s = useT().library.stores;
  const addable = isAddable(game);
  return (
    <li className={cn("flex items-center gap-3 px-6 py-2.5", !on && "opacity-60")}>
      <input
        type="checkbox"
        checked={on}
        disabled={disabled || !addable}
        onChange={(e) => onChange(e.target.checked)}
        aria-label={s.include(game.title)}
        className="size-4 shrink-0 accent-brand-control disabled:cursor-not-allowed"
      />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground">{game.title}</p>
        <p className="mt-0.5 flex min-w-0 items-center gap-1 text-[11px] text-faint" title={game.installDir}>
          <FolderOpen className="size-3 shrink-0" aria-hidden />
          <span className="numeric truncate">{game.installDir}</span>
        </p>
      </div>
      <div className="w-[34%] shrink-0 text-right">
        {game.sizeBytes !== null ? <p className="numeric truncate text-[12px] text-muted-foreground"><Figure>{formatBytes(game.sizeBytes)}</Figure></p> : null}
        <p className={cn("mt-0.5 truncate text-[11px] text-faint", game.exeName && "numeric")} title={game.exeName ?? undefined}>
          {game.exeName ?? (game.store === "xbox" ? s.xboxExe : s.noExe)}
        </p>
      </div>
    </li>
  );
}
