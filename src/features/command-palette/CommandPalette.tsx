import { PALETTE_GLOBAL_KEYS } from "@/app/core-status";
import { Command, defaultFilter, useCommandState } from "cmdk";
import { Search } from "lucide-react";
import { type RefObject, useEffect, useMemo, useRef } from "react";
import { useUiStore } from "@/app/ui-store";
import { Kbd, KeyCombo } from "@/components/ui/kbd";
import { useT } from "@/i18n";
import "./builtinCommands";
import { collectCommands, type PaletteCommand } from "./commandRegistry";
import { listCommands } from "./palette-order";

export function CommandPalette() {
  const open = useUiStore((s) => s.paletteOpen);
  const setOpen = useUiStore((s) => s.setPaletteOpen);
  const { searchHint, palette: t } = useT().shell;
  const list = useRef<HTMLDivElement>(null);

  const run = (command: PaletteCommand) => {
    setOpen(false);
    Promise.resolve()
      .then(command.perform)
      .catch((err: unknown) => console.error(`command ${command.id} failed`, err));
  };

  return (
    <Command.Dialog
      open={open}
      onOpenChange={setOpen}
      label={t.label}
      shouldFilter={false}
      loop
      overlayClassName="palette-overlay fixed inset-0 z-50 bg-scrim backdrop-blur-[2px]"
      contentClassName="palette-content fixed left-1/2 top-[14vh] z-50 w-[min(640px,calc(100vw-48px))] -translate-x-1/2 overflow-hidden rounded-2xl border border-hairline-strong bg-popover shadow-lift outline-none"
    >
      <div className="flex items-center gap-3 border-b border-hairline px-4">
        <Search className="size-4 shrink-0 text-faint" aria-hidden />
        <Command.Input
          placeholder={searchHint}
          className="h-12 min-w-0 flex-1 bg-transparent text-[15px] text-foreground outline-none placeholder:text-faint"
        />
        <Kbd>Esc</Kbd>
      </div>

      <Command.List ref={list} className="max-h-[min(380px,52vh)] scroll-py-2 overflow-y-auto overscroll-contain p-2">
        <Command.Empty className="py-10 text-center text-[13px] text-muted-foreground">
          {t.empty}
        </Command.Empty>
        <Results list={list} onRun={run} />
      </Command.List>

      <footer className="flex items-center gap-4 border-t border-hairline px-4 py-2.5 text-[12px] text-faint">
        <span className="flex items-center gap-1.5">
          <KeyCombo keys={["↑", "↓"]} /> {t.navigate}
        </span>
        <span className="flex items-center gap-1.5">
          <Kbd aria-label="Enter">↵</Kbd> {t.run}
        </span>
        <span className="ml-auto flex items-center gap-1.5">
          {t.openAnywhere} <KeyCombo keys={PALETTE_GLOBAL_KEYS} />
        </span>
      </footer>
    </Command.Dialog>
  );
}

/**
 * The rows. Mounted when the palette opens, so titles reflect what is true
 * then. The list is ordered here, not by cmdk: cmdk does not put its rows back
 * once the field is emptied, and what an empty field shows is not what a search finds.
 */
function Results({ list, onRun }: { list: RefObject<HTMLDivElement | null>; onRun: (command: PaletteCommand) => void }) {
  const search = useCommandState((s) => s.search);
  const t = useT().shell.palette.groups;
  const commands = useMemo(collectCommands, []);
  // A new list starts at its top, where the selected row is: Enter never runs a row that is out of sight.
  // Not a layout effect: cmdk scrolls to the row that was selected before in its own, which runs after ours.
  useEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [list, search]);
  return listCommands(commands, search, [t.navigation, t.window], defaultFilter).map(({ group, commands: rows }) => (
    <Command.Group
      key={group}
      heading={group}
      className="[&_[cmdk-group-heading]]:px-2.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:pb-1.5 [&_[cmdk-group-heading]]:text-[12px] [&_[cmdk-group-heading]]:text-faint"
    >
      {rows.map((command) => (
        <Command.Item
          key={command.id}
          value={command.id}
          onSelect={() => onRun(command)}
          className="flex h-10 cursor-default items-center gap-3 rounded-[7px] px-2.5 text-[13px] text-muted-foreground data-[selected=true]:bg-row-selected data-[selected=true]:text-foreground"
        >
          <command.icon className="size-4 shrink-0" strokeWidth={1.75} aria-hidden />
          <span className="truncate">{command.title}</span>
          {command.shortcut ? <KeyCombo keys={command.shortcut} className="ml-auto" /> : null}
        </Command.Item>
      ))}
    </Command.Group>
  ));
}
