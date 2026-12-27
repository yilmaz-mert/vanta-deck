import { SquareTerminal } from "lucide-react";
import { useState } from "react";
import { useT } from "@/i18n";
import type { ClawdstageState } from "@/lib/tauri";
import { elapsed, whyNoCard } from "./clawdstage-view";

/**
 * The card as others see it, laid out like Discord's, and one line on what
 * became of it. Always as high as with a card: nothing moves when one comes.
 * Its buttons stand beside the text, where they fit into that height; in
 * Discord they are below. They are a picture of buttons and open nothing.
 */
export function CardPreview({ state, now }: { state: ClawdstageState; now: number }) {
  const t = useT().clawdstage;
  const { live } = state;
  const why = whyNoCard(state);
  const card = why === null && live !== null ? live.card : null;
  // What Discord did with the card. Without one ClawdStage has not asked
  // Discord anything yet, and says "offline" also while it is open.
  const said = card === null || live === null ? null : t.delivery[live.delivery];
  return (
    <div className="flex min-h-[120px] min-w-0 flex-1 items-start gap-4">
      <Picture url={card?.image ?? null} text={card?.imageText ?? ""} />
      <div className="min-w-0 flex-1 text-[13px] leading-[19px]">
        {card === null ? (
          <p className="max-w-[52ch] text-muted-foreground">{t.why[why ?? "noCard"]}</p>
        ) : (
          <div className="flex items-start gap-4">
            <div className="min-w-0 flex-1">
              <p className="text-[12px] text-faint">{t.activity[card.activityType]}</p>
              <p className="truncate font-medium text-foreground">{live?.cardSettings.discordClientId ? t.ownApp : t.title}</p>
              {card.details === null ? null : <p className="truncate text-foreground">{card.details}</p>}
              {card.state === null ? null : <p className="truncate text-muted-foreground">{card.state}</p>}
              {card.startedAt === null ? null : <p className="numeric text-[12px] text-muted-foreground">{elapsed(card.startedAt, now)}</p>}
            </div>
            {card.buttons.length === 0 ? null : (
              <ul aria-label={t.buttons.title} className="flex w-[120px] shrink-0 flex-col gap-[5px]">
                {card.buttons.map(({ label, url }) => (
                  <li key={url} title={url} className="h-[26px] cursor-default truncate rounded-md border border-hairline px-2 text-center text-[12px] leading-6 text-muted-foreground">
                    {label}
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
        {said === null ? null : <p className="mt-1 max-w-[60ch] text-[12px] text-muted-foreground">{said}</p>}
      </div>
    </div>
  );
}

function Picture({ url, text }: { url: string | null; text: string }) {
  const [broken, setBroken] = useState<string | null>(null);
  if (url === null || url === broken) {
    return (
      <span className="grid size-[84px] shrink-0 place-items-center rounded-lg border border-hairline text-faint">
        <SquareTerminal className="size-6" strokeWidth={1.5} aria-hidden />
      </span>
    );
  }
  return <img src={url} alt={text} title={text} width={84} height={84} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(url)} className="size-[84px] shrink-0 rounded-lg" />;
}
