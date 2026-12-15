import { type Dispatch, type SetStateAction, useEffect, useRef } from "react";
import { type CatalogItem, events, ipc } from "@/lib/tauri";
import { coversToAsk, withCover } from "./catalog-view";

/**
 * Lazy covers of the entries on screen: asks Rust for those not looked up
 * yet (known ones come back at once, the rest as events) and puts each on
 * its entries. A title is asked once per catalog `revision`.
 */
export function useCatalogCovers(items: CatalogItem[], setItems: Dispatch<SetStateAction<CatalogItem[]>>, revision: number): void {
  const asked = useRef(new Set<string>());

  useEffect(() => {
    asked.current = new Set();
  }, [revision]);

  useEffect(() => {
    const titles = coversToAsk(items, asked.current);
    if (titles.length === 0) return;
    ipc.catalog
      .resolveCovers(titles)
      .then((known) => setItems((list) => known.reduce(withCover, list)))
      .catch(() => {}); // a failed lookup leaves the placeholder; the next visit asks again
  }, [items, setItems]);

  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void events
      .onCatalogCoversUpdated((cover) => setItems((list) => withCover(list, cover)))
      .then((unlisten) => {
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
    };
  }, [setItems]);
}
