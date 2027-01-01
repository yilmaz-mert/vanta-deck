import { type Dispatch, type SetStateAction, useEffect, useRef } from "react";
import { type CatalogItem, events, ipc } from "@/lib/tauri";
import { coversToAsk, withCover } from "./catalog-view";

/**
 * Lazy covers of the entries on screen: asks Rust for those not looked up
 * yet (known ones come back at once, the rest as events) and puts each on
 * its entries. Asked once for each list shown and each catalog `revision`,
 * always for all it lacks: Rust lets go of what an earlier list still waited
 * for, so a list without gaps asks for nothing, and that is said too.
 */
export function useCatalogCovers(items: CatalogItem[], setItems: Dispatch<SetStateAction<CatalogItem[]>>, revision: number): void {
  const asked = useRef("");

  useEffect(() => {
    // A cover put on its card makes a new array of the same list.
    const list = `${revision}:${items.map((i) => i.id).join()}`;
    if (items.length === 0 || list === asked.current) return;
    asked.current = list;
    ipc.catalog
      .resolveCovers(coversToAsk(items))
      .then((known) => setItems((list) => known.reduce(withCover, list)))
      .catch(() => {}); // a failed lookup leaves the placeholder; the next visit asks again
  }, [items, setItems, revision]);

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
