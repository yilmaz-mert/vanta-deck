import { ArrowRight, Lock } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "@/i18n";

/**
 * What the browser will show, drawn small: SteamGridDB's sign-in page with its one button in its
 * own words and colour, then what a key looks like. Drawings, not screenshots. The second one
 * shows only the key: how that page looks after signing in was never seen.
 */
export function SitePictures({ opened, onOpen }: { opened: boolean; onOpen: () => void }) {
  const t = useT().library.coverKey;
  return (
    <div className="grid grid-cols-[1fr_auto_1fr] gap-x-2">
      {/* The drawn button looks like one: pressing it does what it promises. The real button for it is in the footer. */}
      <Page title={t.signIn} hint={t.signInHint} onClick={onOpen}>
        <Bar className="w-4/5" />
        <span lang="en" translate="no" className="mt-2.5 inline-flex h-6 items-center self-start rounded-[2px] bg-[var(--site-sgdb-button)] px-2.5 text-[11px] font-medium text-[var(--site-sgdb-button-text)]">
          Login via Steam
        </span>
      </Page>
      <ArrowRight className="mt-[37px] size-3.5 text-faint" aria-hidden />
      <Page title={t.copyKey} hint={opened ? t.copyKeyLost : t.copyKeyHint}>
        <Bar className="w-1/2" />
        <span className="numeric mt-2 w-fit text-[11px] leading-[17px] text-foreground">
          <span className="bg-brand/25 px-1 py-px">7c1f0a94d2e8b35f</span>
          <br />
          <span className="bg-brand/25 px-1 py-px">61a7c09e4d28b6f3</span>
        </span>
      </Page>
    </div>
  );
}

/** A line of text on the drawn page. */
const Bar = ({ className }: { className: string }) => <span className={`h-[5px] shrink-0 rounded-full bg-hairline-strong ${className}`} />;

function Page({ title, hint, onClick, children }: { title: string; hint: string; onClick?: () => void; children: ReactNode }) {
  return (
    <figure className="min-w-0">
      <div aria-hidden onClick={onClick} className={`flex h-[88px] flex-col overflow-hidden rounded-lg border border-hairline-strong bg-canvas ${onClick ? "cursor-pointer" : ""}`}>
        <div className="flex h-[22px] shrink-0 items-center gap-1.5 border-b border-hairline bg-elevated px-2 text-muted-foreground">
          <Lock className="size-2.5 shrink-0" />
          <span className="truncate text-[11px]">steamgriddb.com</span>
        </div>
        <div className="flex flex-1 flex-col justify-center px-3">{children}</div>
      </div>
      <figcaption className="mt-2 text-[12px] leading-[18px]">
        <span className="block truncate font-medium text-foreground">{title}</span>
        <span className="block truncate text-muted-foreground">{hint}</span>
      </figcaption>
    </figure>
  );
}
