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
const SITES: readonly { target: ReferenceTarget; name: string }[] = [
  { target: "pcgw", name: "PCGamingWiki" },
  { target: "hltb", name: "HowLongToBeat" },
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

/** One row: what PCGamingWiki says about the game, and links to look further. */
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
      <Cpu className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <h2 id="tech-title" className="text-[13px] font-medium text-foreground">
        {t.title}
      </h2>
      {badges.length > 0 || info?.engine ? (
        <ul className="flex min-w-0 flex-wrap items-center gap-1.5">
          {badges.map((badge) => (
            <li key={badge.feature} className="flex">
              <FeatureBadge badge={badge} />
            </li>
          ))}
          {info?.engine ? (
            <li className="flex min-w-0">
              <Badge className="max-w-[320px] shrink" title={t.engine(info.engine)}>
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

      <div className="ml-auto flex flex-wrap items-center gap-1.5">
        <Button size="icon" variant="ghost" aria-label={t.refresh} title={t.refresh} disabled={loading} onClick={refresh}>
          <RefreshCw className={cn(loading && "animate-spin")} aria-hidden />
        </Button>
        {SITES.map(({ target, name }) => (
          <Button
            key={target}
            size="sm"
            aria-label={t.open(name)}
            title={t.open(name)}
            onClick={() => void attemptDone(getT().library.notices.pageOpenFailed, () => ipc.library.openReference(game.id, target))}
          >
            {name}
            <ExternalLink aria-hidden />
          </Button>
        ))}
      </div>
    </Panel>
  );
}

function FeatureBadge({ badge }: { badge: TechBadge }) {
  const t = useT().library.tech;
  const { icon: Icon, className } = LOOKS[badge.state];
  const name = t.badges[badge.feature];
  return (
    <Badge className={className} title={t.state(name, t.states[badge.state])}>
      <Icon aria-hidden />
      <span className="tabular-nums">{name}</span>
      <span className="sr-only">: {t.states[badge.state]}</span>
    </Badge>
  );
}
