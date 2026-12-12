import { FolderSearch, Gamepad2, Search } from "lucide-react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { cn } from "@/lib/utils";

const SORT_OPTIONS = ["Son oynanan", "A–Z", "Oynama süresi"] as const;

/** Step 2 fills this: scanning, SteamGridDB covers, playtime. The chrome is final. */
export function LibraryPage() {
  return (
    <>
      <PageHeader
        title="Oyun kütüphanesi"
        description="Bilgisayarındaki oyunlar, kapak görselleri ve oynama süreleri tek yerde."
        actions={
          <>
            <span className="text-[12px] text-faint">Adım 2'de etkinleşir</span>
            <Button variant="primary" disabled>
              <FolderSearch />
              Klasör tara
            </Button>
          </>
        }
      />

      <div className="mt-6 flex flex-wrap items-center gap-3">
        <label className="relative w-full max-w-sm">
          <span className="sr-only">Kütüphanede ara</span>
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
          <input
            type="search"
            disabled
            placeholder="Kütüphanede ara"
            className="h-9 w-full rounded-lg border border-hairline bg-surface pr-3 pl-9 text-[13px] text-foreground outline-none placeholder:text-faint focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-60"
          />
        </label>
        <div role="radiogroup" aria-label="Sıralama" className="ml-auto flex rounded-lg border border-hairline bg-surface p-0.5">
          {SORT_OPTIONS.map((option, i) => (
            <button
              key={option}
              type="button"
              role="radio"
              aria-checked={i === 0}
              disabled
              className={cn(
                "h-7 rounded-md px-2.5 text-[12px] disabled:cursor-not-allowed",
                i === 0 ? "bg-elevated text-foreground" : "text-faint",
              )}
            >
              {option}
            </button>
          ))}
        </div>
      </div>

      <EmptyState
        className="mt-4"
        icon={Gamepad2}
        title="Henüz oyun yok"
        description="Klasör taraması oyun klasörlerini ve kurulu başlatıcıları bulup kütüphaneni otomatik oluşturacak. Kapak görselleri SteamGridDB'den alınıp bilgisayarında saklanır."
      />
    </>
  );
}
