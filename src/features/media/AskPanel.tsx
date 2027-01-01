import { useState } from "react";
import { correct } from "@/app/media";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { ipc, type TitlePage } from "@/lib/tauri";

/** What only the user can say about a title, asked where it is seen. */
export function AskPanel({ page }: { page: TitlePage }) {
  const t = useT().media.same;
  const [busy, setBusy] = useState(false);
  const { card, sameAs } = page;
  if (card.ask !== "sameFilm" || sameAs === null) return null;
  const say = (change: () => Promise<string>) => {
    setBusy(true);
    void correct(change).finally(() => setBusy(false));
  };
  return (
    <Panel>
      <PanelHeader title={t.title} />
      <div className="flex flex-wrap items-center gap-x-6 gap-y-3 px-5 pb-4">
        <p className="min-w-0 flex-1 basis-[280px] text-[13px] leading-relaxed text-pretty text-muted-foreground">{t.body(sameAs.year === null ? sameAs.name : `${sameAs.name} (${sameAs.year})`)}</p>
        <div className="flex gap-2">
          <Button disabled={busy} onClick={() => say(() => ipc.media.merge(card.id, sameAs.id))}>
            {t.yes}
          </Button>
          {/* Said again by the user, it is settled. */}
          <Button disabled={busy} onClick={() => say(() => ipc.media.rename(card.id, { name: card.name, year: card.year, kind: card.kind, anime: card.anime }))}>
            {t.no}
          </Button>
        </div>
      </div>
    </Panel>
  );
}
