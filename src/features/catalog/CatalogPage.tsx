import { PageHeader } from "@/components/ui/page-header";
import { useT } from "@/i18n";
import { CatalogView } from "./CatalogView";

/** Oyun Kataloğu: what the user's own tool reads, and the JSON catalogs they add. */
export function CatalogPage() {
  const t = useT();
  return (
    <div className="mx-auto w-full max-w-[1600px]">
      <PageHeader title={t.shell.pages.catalog} />
      <CatalogView />
    </div>
  );
}
