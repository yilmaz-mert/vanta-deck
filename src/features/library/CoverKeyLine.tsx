import { ImageDown, Images, X } from "lucide-react";
import { openCoverKey } from "@/app/cover-key";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { getT, useT } from "@/i18n";

/** The library's one-time suggestion: some games have no cover, a key can look for them. */
export function CoverKeyLine({ missing }: { missing: number }) {
  const t = useT().library.coverKey;
  const close = () => {
    useUiStore.getState().closeCoverLine();
    notify({ tone: "info", title: getT().library.coverKey.lineClosed, message: getT().library.coverKey.lineClosedHint });
  };
  return (
    <section aria-label={t.titles.covers} className="flex items-center gap-3 rounded-[14px] border border-hairline py-2 pr-2 pl-4">
      <Images className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <p className="min-w-0 flex-1 text-[13px] leading-snug text-pretty text-muted-foreground">
        <span className="font-medium text-foreground">{t.lineMissing(missing)}</span> {t.lineHow}
      </p>
      <Button size="sm" onClick={() => openCoverKey("covers")}>
        <ImageDown />
        {t.titles.covers}
      </Button>
      <Button size="icon" variant="ghost" aria-label={t.lineClose} title={t.lineClose} onClick={close}>
        <X />
      </Button>
    </section>
  );
}
