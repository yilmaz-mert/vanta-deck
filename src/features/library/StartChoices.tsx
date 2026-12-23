import { Download, FilePlus2, FolderSearch, Store } from "lucide-react";
import { pickAndScan } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { openAddGame } from "./library-view";

/**
 * The first step while there is no game yet, the same on the overview and in the library: what is already
 * installed, a folder, or a new game; the line under each says which one is meant. The page keeps the store
 * window (`onFind`): these buttons go as soon as the first game is there, and it must not go with them.
 */
export function StartChoices({ align = "center", onFind, className }: { align?: "center" | "start"; onFind: () => void; className?: string }) {
  const s = useT().library.start;
  const navigate = useUiStore((u) => u.navigate);
  const ways = [
    { id: "start-stores", icon: Store, label: s.stores, hint: s.storesHint, run: onFind },
    { id: "start-folder", icon: FolderSearch, label: s.folder, hint: s.folderHint, run: () => void pickAndScan() },
    { id: "start-catalog", icon: Download, label: s.get, hint: s.getHint, run: () => navigate("catalog") },
  ];
  return (
    <div className={className}>
      <ul className={cn("flex flex-wrap gap-x-3 gap-y-4", align === "center" && "justify-center")}>
        {ways.map(({ id, icon: Icon, label, hint, run }, i) => (
          <li key={id} className="flex flex-col">
            <Button variant={i === 0 ? "primary" : "secondary"} onClick={run} aria-describedby={id}>
              <Icon />
              {label}
            </Button>
            <span id={id} className={cn("mt-2 text-[12px] text-muted-foreground", align === "center" && "text-center")}>
              {hint}
            </span>
          </li>
        ))}
      </ul>
      <Button variant="ghost" size="sm" className={cn("mt-5", align === "start" && "-ml-3")} onClick={openAddGame}>
        <FilePlus2 />
        {s.exe}
      </Button>
    </div>
  );
}
