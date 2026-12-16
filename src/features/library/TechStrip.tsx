import { Check, Cpu, ExternalLink, Minus, RefreshCw, Wrench, X } from "lucide-react";
import { useEffect, useState } from "react";
import { attemptDone, formatDate } from "@/app/library";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { getT, useT } from "@/i18n";
import { errorMessage, type Game, ipc, type PcgwInfo, type ReferenceTarget } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { type BadgeState, type TechBadge, techBadges } from "./game-extras";

/** Site names are the same in every language. */
const SITES: readonly { target: ReferenceTarget; name: string; short: string }[] = [
  { target: "pcgw", name: "PCGamingWiki", short: "PCGW" },
  { target: "hltb", name: "HowLongToBeat", short: "HLTB" },
];

/** Amber is kept for warnings (01-A): "with a fix" takes the accent colour. */
const LOOKS: Record<BadgeState, { icon: typeof Check; className: string }> = {
  supported: { icon: Check, className: "border-brand-alt/25 bg-brand-alt/[0.07] text-foreground [&_svg]:text-brand-alt" },
  partial: { icon: Minus, className: "border-brand-alt/25 text-foreground [&_svg]:text-brand-alt" },
  patch: { icon: Wrench, className: "border-brand/30 bg-brand/[0.08] text-foreground [&_svg]:text-brand" },
  unsupported: { icon: X, className: "text-faint" },
};

/** The game's facts; a newer request always wins over an older one. */
function usePcgwInfo(game: Game) {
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

/** Closer together where the strip is short. */
const TIGHT_BADGE = "@max-5xl:gap-1 @max-5xl:px-1.5";

/**
 * What PCGamingWiki says about the game, and links to look further. One row as
 * long as it fits (tighter badges and short site names below 1024 px); after
 * that the links take a row of their own from its start, with full names again.
 */
export function TechStrip({ game }: { game: Game }) {
  const t = useT().library.tech;
  const { info, error, loading, refresh } = usePcgwInfo(game);
  const badges = info?.found ? techBadges(info) : [];

  let note: string | null = null;
  if (info === null) note = loading ? t.loading : t.failed;
  else if (info.stale) note = t.stale(formatDate(info.checkedAt));
  else if (!info.found) note = t.notFound;
  else if (badges.length === 0 && !info.engine) note = t.noDetails;

  return (
    <Panel className="col-span-12 flex-row flex-wrap items-center gap-x-3 gap-y-2.5 px-5 py-3" aria-labelledby="tech-title">
      <div className="flex min-w-0 grow flex-wrap items-center gap-x-3 gap-y-2">
        <Cpu className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <h2 id="tech-title" className="text-[13px] font-medium whitespace-nowrap text-foreground @max-3xl:sr-only">
          {t.title}
        </h2>
        {badges.length > 0 || info?.engine ? (
          <ul className="flex min-w-0 flex-wrap items-center gap-1.5 @max-5xl:gap-1">
            {badges.map((badge) => (
              <li key={badge.feature} className="flex">
                <FeatureBadge badge={badge} />
              </li>
            ))}
            {info?.engine ? (
              <li className="flex min-w-0">
                <Badge className={cn("max-w-[320px] shrink @max-5xl:max-w-[180px]", TIGHT_BADGE)} title={t.engine(info.engine)}>
                  <span className="truncate">{info.engine}</span>
                </Badge>
              </li>
            ) : null}
          </ul>
        ) : null}
        {note ? (
          <p role="status" className="text-[12px] text-muted-foreground" title={error ?? undefined}>
            {note}
          </p>
        ) : null}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {SITES.map(({ target, name, short }) => (
          <Button
            key={target}
            size="sm"
            className="@2xl:@max-5xl:px-2"
            aria-label={t.open(name)}
            title={t.open(name)}
            onClick={() => void attemptDone(getT().library.notices.pageOpenFailed, () => ipc.library.openReference(game.id, target))}
          >
            <span className="@2xl:@max-5xl:hidden">{name}</span>
            <span className="hidden @2xl:@max-5xl:inline">{short}</span>
            <ExternalLink className="@2xl:@max-5xl:hidden" aria-hidden />
          </Button>
        ))}
        <Button size="icon" variant="ghost" aria-label={t.refresh} title={t.refresh} disabled={loading} onClick={refresh}>
          <RefreshCw className={cn(loading && "animate-spin")} aria-hidden />
        </Button>
      </div>
    </Panel>
  );
}

function FeatureBadge({ badge }: { badge: TechBadge }) {
  const t = useT().library.tech;
  const { icon: Icon, className } = LOOKS[badge.state];
  const name = t.badges[badge.feature];
  return (
    <Badge className={cn(className, TIGHT_BADGE)} title={t.state(name, t.states[badge.state])}>
      <Icon aria-hidden />
      <span className="tabular-nums">{name}</span>
      <span className="sr-only">: {t.states[badge.state]}</span>
    </Badge>
  );
}
