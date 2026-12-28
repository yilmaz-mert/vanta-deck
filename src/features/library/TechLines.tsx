import { Check, ExternalLink, Minus, RefreshCw, Wrench, X } from "lucide-react";
import { useEffect, useState } from "react";
import { attemptDone, formatDate } from "@/app/library";
import { Button } from "@/components/ui/button";
import { ColophonGroup, ColophonLine } from "@/components/ui/colophon";
import { getT, useT } from "@/i18n";
import { errorMessage, type Game, ipc, type PcgwInfo, type ReferenceTarget } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { type BadgeState, type TechBadge, techBadges } from "./game-extras";

/** Site names are the same in every language. */
const SITES: readonly { target: ReferenceTarget; name: string }[] = [
  { target: "pcgw", name: "PCGamingWiki" },
  { target: "hltb", name: "HowLongToBeat" },
];

/** Facts, not work: the icon tells them apart, none has a colour. */
const LOOKS: Record<BadgeState, { icon: typeof Check; className: string }> = {
  supported: { icon: Check, className: "text-foreground" },
  partial: { icon: Minus, className: "text-muted-foreground" },
  patch: { icon: Wrench, className: "text-foreground" },
  unsupported: { icon: X, className: "text-faint" },
};

/** The game's facts; a newer request always wins over an older one. */
export function usePcgwInfo(game: Game) {
  const [request, setRequest] = useState({ n: 0, force: false });
  const [info, setInfo] = useState<PcgwInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    ipc.library
      .pcgwInfo(game.id, request.force)
      .then((result) => {
        if (cancelled) return;
        setInfo(result);
        setError(null);
      })
      .catch((err: unknown) => !cancelled && setError(errorMessage(err)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
    // A renamed game, or one whose app id was found, is looked up again.
  }, [game.id, game.title, game.steamAppId, request]);

  return { info, error, loading, refresh: () => setRequest((r) => ({ n: r.n + 1, force: true })) };
}

/**
 * What PCGamingWiki says about the game: two lines of the colophon that are
 * there from the start, so the answer moves nothing. What it does not say, or
 * that it could not be asked, stands in their place; only an old answer shown
 * while offline adds its note under the features.
 */
export function TechLines({ tech: { info, error, loading } }: { tech: ReturnType<typeof usePcgwInfo> }) {
  const t = useT().library.tech;
  const badges = info?.found ? techBadges(info) : [];

  let note: string | null = null;
  if (info === null) note = loading ? t.loading : t.failed;
  else if (info.stale) note = t.stale(formatDate(info.checkedAt));
  else if (!info.found) note = t.notFound;
  else if (badges.length === 0 && !info.engine) note = t.noDetails;

  return (
    <ColophonGroup>
      <ColophonLine term={t.engineTerm}>{info?.engine ?? <span className="text-faint">{info === null && loading ? "…" : t.unknown}</span>}</ColophonLine>
      <ColophonLine term={t.features}>
        {badges.length > 0 ? (
          <ul className="flex flex-wrap items-center gap-x-5">
            {badges.map((badge) => (
              <Feature key={badge.feature} badge={badge} />
            ))}
          </ul>
        ) : note === null ? (
          <span className="text-faint">{t.unknown}</span>
        ) : null}
        {note ? (
          <p role="status" className="text-[12px] leading-6 text-muted-foreground" title={error ?? undefined}>
            {note}
          </p>
        ) : null}
      </ColophonLine>
    </ColophonGroup>
  );
}

/** Links to look further, and the button that asks PCGamingWiki again. */
export function ReferenceLinks({ game, tech: { loading, refresh } }: { game: Game; tech: ReturnType<typeof usePcgwInfo> }) {
  const t = useT().library.tech;
  return (
    <span className="-mr-2 flex items-center gap-0.5">
      {SITES.map(({ target, name }) => (
        <Button
          key={target}
          size="sm"
          variant="ghost"
          className="px-2"
          aria-label={t.open(name)}
          title={t.open(name)}
          onClick={() => void attemptDone(getT().library.notices.pageOpenFailed, () => ipc.library.openReference(game.id, target))}
        >
          {name}
          <ExternalLink aria-hidden />
        </Button>
      ))}
      <Button size="icon" variant="ghost" aria-label={t.refresh} title={t.refresh} disabled={loading} onClick={refresh}>
        <RefreshCw className={cn(loading && "animate-spin")} aria-hidden />
      </Button>
    </span>
  );
}

function Feature({ badge }: { badge: TechBadge }) {
  const t = useT().library.tech;
  const { icon: Icon, className } = LOOKS[badge.state];
  const name = t.badges[badge.feature];
  return (
    <li className={cn("flex items-center gap-1.5", className)} title={t.state(name, t.states[badge.state])}>
      <Icon className="size-3.5 shrink-0" aria-hidden />
      <span className="tabular-nums">{name}</span>
      <span className="sr-only">: {t.states[badge.state]}</span>
    </li>
  );
}
