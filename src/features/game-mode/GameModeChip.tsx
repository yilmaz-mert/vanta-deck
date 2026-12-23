import { Gamepad2, Power, Settings2 } from "lucide-react";
import { useState } from "react";
import { setGameMode, useGameMode } from "@/app/game-mode";
import { hasFailure, onFor, partLines } from "@/app/game-mode-view";
import { loadHardware } from "@/app/hardware";
import { loadServices } from "@/app/network-services";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { StatusDot } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import type { GameModeView } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { OnFor, PART_ICON } from "./OnFor";
import { useServicesNow } from "./use-services";

/**
 * The title bar's word while game mode is on, right after "Vanta Deck" (the
 * search box stays in the middle); nothing while it is off. Its list says
 * what each part did.
 */
export function GameModeChip() {
  const m = useT();
  const t = m.gameMode;
  const view = useGameMode((s) => s.view);
  const [open, setOpen] = useState(false);
  if (!view?.on) return null;
  const failed = hasFailure(view);
  const label = t.chipLabel(onFor(view, Date.now() / 1000, m.library.time)) + (failed ? t.stepFailed : "");
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        // Whether the fans and the DPI engine could act: their services may have changed meanwhile.
        if (next) {
          void loadHardware();
          void loadServices();
        }
      }}
    >
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={label}
          className={cn(
            "relative ml-1.5 flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-brand/35 bg-brand/10 px-2.5 text-[12px] font-medium whitespace-nowrap text-foreground outline-none",
            "transition-colors duration-150 hover:border-brand/55 focus-visible:ring-2 focus-visible:ring-ring",
            open && "border-brand/55",
          )}
        >
          {failed ? <span aria-hidden className="size-1.5 rounded-full bg-warning" /> : <Gamepad2 className="size-3.5 text-brand" aria-hidden />}
          {t.title}
          <span className="numeric text-muted-foreground">
            <OnFor since={view.since} />
          </span>
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" sideOffset={6} className="flex w-[360px] flex-col overflow-hidden">
        <GameModePanel view={view} close={() => setOpen(false)} />
      </PopoverContent>
    </Popover>
  );
}

function GameModePanel({ view, close }: { view: GameModeView; close: () => void }) {
  const t = useT().gameMode;
  const openSettings = useUiStore((u) => u.openSettings);
  const services = useServicesNow();
  const lines = partLines(view, services, t);
  return (
    <>
      <header className="flex items-center gap-2 border-b border-hairline py-2.5 pr-3 pl-4">
        <PopoverTitle className="text-[13px] font-semibold text-foreground">{t.title}</PopoverTitle>
        <span className="text-[12px] text-faint">
          <Dotted text={t.openFor("")} />
          <span className="numeric">
            <OnFor since={view.since} />
          </span>
        </span>
        {view.source ? <span className="ml-auto text-[12px] text-faint">{t.source[view.source]}</span> : null}
      </header>
      <ul className="py-1.5">
        {lines.map((line) => {
          const Icon = PART_ICON[line.part];
          return (
            <li key={line.part} className="flex items-center gap-3 px-4 py-2">
              <Icon className={cn("size-4 shrink-0", line.tone === "ok" ? "text-muted-foreground" : "text-faint")} aria-hidden />
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium text-foreground">{t.parts[line.part]}</p>
                <p className={cn("truncate text-[12px]", line.tone === "warn" ? "text-warning" : line.tone === "ok" ? "text-muted-foreground" : "text-faint")}>
                  {line.detail}
                  {line.aside ? <span className="text-faint"> {line.aside}</span> : null}
                </p>
              </div>
              <StatusDot tone={line.tone} />
            </li>
          );
        })}
      </ul>
      {hasFailure(view) ? <p className="border-t border-hairline px-4 py-2 text-[12px] text-muted-foreground">{t.seeHistory}</p> : null}
      <footer className="flex items-center gap-2 border-t border-hairline py-2 pr-2 pl-4">
        <p className="min-w-0 flex-1 text-[11px] leading-snug text-faint">{t.undoneWhenOff}</p>
        <Button
          size="sm"
          variant="ghost"
          className="h-7 px-2 text-[12px]"
          onClick={() => {
            close();
            openSettings("library", "game-mode");
          }}
        >
          <Settings2 />
          {t.settings}
        </Button>
        <Button
          size="sm"
          className="h-7 px-2.5 text-[12px]"
          onClick={() => {
            close();
            void setGameMode(false);
          }}
        >
          <Power />
          {t.turnOff}
        </Button>
      </footer>
    </>
  );
}
