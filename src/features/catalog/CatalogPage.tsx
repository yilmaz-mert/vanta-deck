import { PageHeader } from "@/components/ui/page-header";
import { useT } from "@/i18n";
import { CatalogView } from "./CatalogView";

/** Repack Oyunlar: the user's JSON catalogs. */
export function CatalogPage() {
  const t = useT();
  return (
    <div className="mx-auto w-full max-w-[1600px]">
      <PageHeader title={t.shell.pages.catalog} />
      <CatalogView />
    </div>
  );
}
