import { ArrowLeft, BadgeCheck, ImageOff, Search } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { mutateGame } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { getT, useT } from "@/i18n";
import { type ArtworkKind, type ArtworkOption, errorMessage, type Game, ipc, type SgdbGame } from "@/lib/tauri";
import { cn } from "@/lib/utils";

type Remote<T> = { state: "loading" } | { state: "error"; message: string } | { state: "ready"; data: T };

const GRID: Record<ArtworkKind, string> = {
  cover: "grid-cols-[repeat(auto-fill,minmax(112px,1fr))]",
  hero: "grid-cols-2",
  logo: "grid-cols-3",
};

const ASPECT: Record<ArtworkKind, string> = { cover: "aspect-[2/3]", hero: "aspect-[96/31]", logo: "aspect-[2/1]" };

/** SteamGridDB: find the game, then pick one image for `kind`. */
export function ArtworkPicker({ game, kind, onDone }: { game: Game; kind: ArtworkKind; onDone: () => void }) {
  const [sgdbGame, setSgdbGame] = useState<Pick<SgdbGame, "id" | "name"> | null>(
    game.steamgriddbId === null ? null : { id: game.steamgriddbId, name: game.title },
  );

  return sgdbGame ? (
    <OptionGrid game={game} kind={kind} sgdbGame={sgdbGame} onChangeGame={() => setSgdbGame(null)} onDone={onDone} />
  ) : (
    <GameSearch initial={game.title} onSelect={setSgdbGame} onBack={onDone} />
  );
}

function GameSearch({
  initial,
  onSelect,
  onBack,
}: {
  initial: string;
  onSelect: (game: SgdbGame) => void;
  onBack: () => void;
}) {
  const a = useT().library.artwork;
  const [term, setTerm] = useState(initial);
  const [submitted, setSubmitted] = useState(initial);
  const [results, setResults] = useState<Remote<SgdbGame[]>>({ state: "loading" });

  useEffect(() => {
    let cancelled = false;
    setResults({ state: "loading" });
    ipc.artwork
      .searchGames(submitted)
      .then((data) => !cancelled && setResults({ state: "ready", data }))
      .catch((e: unknown) => !cancelled && setResults({ state: "error", message: errorMessage(e) }));
    return () => {
      cancelled = true;
    };
  }, [submitted]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (term.trim()) setSubmitted(term.trim());
  };

  return (
    <>
      <DialogBody className="pt-1">
        <form onSubmit={submit} className="flex gap-2">
          <label className="relative flex-1">
            <span className="sr-only">{a.searchSgdb}</span>
            <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
            <Input value={term} onChange={(e) => setTerm(e.target.value)} className="pl-9" autoFocus />
          </label>
          <Button type="submit">{a.search}</Button>
        </form>
        <div className="mt-4 min-h-[200px]">
          {results.state === "loading" ? (
            <Loading label={a.searching} />
          ) : results.state === "error" ? (
            <ErrorLine message={results.message} />
          ) : results.data.length === 0 ? (
            <p className="py-10 text-center text-[13px] text-muted-foreground">{a.noResults}</p>
          ) : (
            <ul className="flex flex-col gap-1">
              {results.data.map((g) => (
                <li key={g.id}>
                  <button
                    type="button"
                    onClick={() => onSelect(g)}
                    className="flex h-10 w-full items-center gap-3 rounded-lg px-3 text-left text-[13px] text-foreground outline-none hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <span className="min-w-0 flex-1 truncate">{g.name}</span>
                    {g.verified ? <BadgeCheck className="size-4 shrink-0 text-foreground" aria-label={a.verified} /> : null}
                    {g.releaseDate ? (
                      <span className="tabular-nums shrink-0 text-[12px] text-faint">{new Date(g.releaseDate * 1000).getFullYear()}</span>
                    ) : null}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onBack}>
          <ArrowLeft />
          {a.back}
        </Button>
      </DialogFooter>
    </>
  );
}

function OptionGrid({
  game,
  kind,
  sgdbGame,
  onChangeGame,
  onDone,
}: {
  game: Game;
  kind: ArtworkKind;
  sgdbGame: Pick<SgdbGame, "id" | "name">;
  onChangeGame: () => void;
  onDone: () => void;
}) {
  const a = useT().library.artwork;
  const [options, setOptions] = useState<Remote<ArtworkOption[]>>({ state: "loading" });
  const [applying, setApplying] = useState<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.artwork
      .list(sgdbGame.id, kind)
      .then((data) => !cancelled && setOptions({ state: "ready", data }))
      .catch((e: unknown) => !cancelled && setOptions({ state: "error", message: errorMessage(e) }));
    return () => {
      cancelled = true;
    };
  }, [sgdbGame.id, kind]);

  const apply = async (option: ArtworkOption) => {
    setApplying(option.id);
    const updated = await mutateGame(getT().library.artwork.downloadFailed, () => ipc.artwork.apply(game.id, kind, option.url, sgdbGame.id));
    setApplying(null);
    if (!updated) return;
    notify({ tone: "success", title: getT().library.artwork.updated });
    onDone();
  };

  return (
    <>
      <DialogBody className="pt-1">
        {options.state === "loading" ? (
          <Loading label={a.loading} />
        ) : options.state === "error" ? (
          <ErrorLine message={options.message} />
        ) : options.data.length === 0 ? (
          <div className="flex flex-col items-center gap-2 py-12 text-center">
            <ImageOff className="size-5 text-faint" aria-hidden />
            <p className="text-[13px] text-muted-foreground">{a.noneFit}</p>
          </div>
        ) : (
          <ul className={cn("grid gap-3", GRID[kind])}>
            {options.data.map((option) => (
              <li key={option.id}>
                <button
                  type="button"
                  disabled={applying !== null}
                  onClick={() => void apply(option)}
                  aria-label={a.pickSize(option.width, option.height)}
                  className={cn(
                    "relative block w-full overflow-hidden rounded-[10px] border border-hairline bg-canvas outline-none",
                    "hover:border-brand focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-wait",
                    ASPECT[kind],
                  )}
                >
                  <img
                    src={option.thumb}
                    alt=""
                    loading="lazy"
                    decoding="async"
                    referrerPolicy="no-referrer"
                    className={cn("absolute inset-0 size-full", kind === "logo" ? "object-contain p-3" : "object-cover")}
                  />
                  {applying === option.id ? (
                    <span className="absolute inset-0 grid place-items-center bg-scrim">
                      <VantaLoader size={20} tone="mono" label={a.downloading} className="text-foreground" />
                    </span>
                  ) : null}
                </button>
              </li>
            ))}
          </ul>
        )}
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" onClick={onDone} disabled={applying !== null}>
          <ArrowLeft />
          {a.back}
        </Button>
        <p className="ml-auto truncate text-[12px] text-faint">
          {a.record} <span className="text-muted-foreground">{sgdbGame.name}</span>
        </p>
        <Button size="sm" onClick={onChangeGame} disabled={applying !== null}>
          {a.otherGame}
        </Button>
      </DialogFooter>
    </>
  );
}

function Loading({ label }: { label: string }) {
  return (
    <div role="status" className="flex items-center justify-center gap-2.5 py-14 text-[13px] text-muted-foreground">
      <VantaLoader size={16} />
      {label}
    </div>
  );
}

function ErrorLine({ message }: { message: string }) {
  return (
    <p role="alert" className="rounded-lg border border-destructive/30 bg-destructive/10 px-4 py-3 text-[13px] text-foreground">
      {message}
    </p>
  );
}
