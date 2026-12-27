import { SquareTerminal } from "lucide-react";
import { useState } from "react";
import { useT } from "@/i18n";
import type { ClawdstageState } from "@/lib/tauri";
import { elapsed, whyNoCard } from "./clawdstage-view";

/**
 * The card as others see it, laid out like Discord's: its buttons are below
 * the picture and the text. They are a picture of buttons and open nothing.
 * Always as high as with all of it: nothing moves when a card or a button comes.
 */
export function CardPreview({ state, now }: { state: ClawdstageState; now: number }) {
  const t = useT().clawdstage;
  const card = cardOf(state);
  return (
    <div className="min-h-[121px] min-w-0 flex-1">
      <div className="flex items-start gap-4">
        <Picture url={card?.image ?? null} text={card?.imageText ?? ""} />
        <div className="min-w-0 flex-1 text-[13px] leading-[17px]">
          {card === null ? (
            <p className="max-w-[52ch] leading-[19px] text-muted-foreground">{t.why[whyNoCard(state) ?? "noCard"]}</p>
          ) : (
            <>
              <p className="text-[12px] text-faint">{t.activity[card.activityType]}</p>
              <p className="truncate font-medium text-foreground">{state.live?.cardSettings.discordClientId ? t.ownApp : t.title}</p>
              {card.details === null ? null : <p className="truncate text-foreground">{card.details}</p>}
              {card.state === null ? null : <p className="truncate text-muted-foreground">{card.state}</p>}
              {card.startedAt === null ? null : <p className="numeric text-[12px] text-muted-foreground">{elapsed(card.startedAt, now)}</p>}
            </>
          )}
        </div>
      </div>
      {card === null || card.buttons.length === 0 ? null : (
        <ul aria-label={t.buttons.title} className="mt-2 flex max-w-[380px] gap-2">
          {card.buttons.map(({ label, url }) => (
            <li key={url} title={url} className="h-7 min-w-0 flex-1 cursor-default truncate rounded-md bg-elevated px-3 text-center text-[12px] leading-7 font-medium text-foreground">
              {label}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * What Discord did with the card. Without one ClawdStage has not asked Discord
 * anything yet, and says "offline" also while it is open.
 */
export function CardDelivery({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage;
  if (state.live === null || cardOf(state) === null) return null;
  return <p className="text-right text-[12px] leading-4 text-muted-foreground">{t.delivery[state.live.delivery]}</p>;
}

const cardOf = (state: ClawdstageState) => (whyNoCard(state) === null ? (state.live?.card ?? null) : null);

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
