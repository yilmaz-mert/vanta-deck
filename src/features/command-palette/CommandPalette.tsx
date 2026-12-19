import { PALETTE_GLOBAL_KEYS } from "@/app/core-status";
import { Command, defaultFilter } from "cmdk";
import { Search } from "lucide-react";
import { useMemo } from "react";
import { useUiStore } from "@/app/ui-store";
import { Kbd, KeyCombo } from "@/components/ui/kbd";
import { useT } from "@/i18n";
import "./builtinCommands";
import { collectCommandGroups, type PaletteCommand } from "./commandRegistry";

// cmdk selects by `value`, so two games with the same title would share one
// selection. The value carries the id after this separator; search still
// scores the title alone.
const ID_SEPARATOR = "\u0000";

function filterByTitle(value: string, search: string, keywords?: string[]) {
  const end = value.indexOf(ID_SEPARATOR);
  return defaultFilter(end === -1 ? value : value.slice(0, end), search, keywords);
}

export function CommandPalette() {
  const open = useUiStore((s) => s.paletteOpen);
  const setOpen = useUiStore((s) => s.setPaletteOpen);
  const t = useT().shell.palette;
  // Re-collect on every open so provider titles reflect current state.
  const groups = useMemo(() => (open ? collectCommandGroups() : []), [open]);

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
      filter={filterByTitle}
      loop
      overlayClassName="palette-overlay fixed inset-0 z-50 bg-scrim backdrop-blur-[2px]"
      contentClassName="palette-content fixed left-1/2 top-[14vh] z-50 w-[min(640px,calc(100vw-48px))] -translate-x-1/2 overflow-hidden rounded-2xl border border-hairline-strong bg-elevated shadow-2xl shadow-shade outline-none"
    >
      <div className="flex items-center gap-3 border-b border-hairline px-4">
        <Search className="size-4 shrink-0 text-faint" aria-hidden />
        <Command.Input
          placeholder={t.placeholder}
          className="h-12 min-w-0 flex-1 bg-transparent text-[15px] text-foreground outline-none placeholder:text-faint"
        />
        <Kbd>Esc</Kbd>
      </div>

      <Command.List className="max-h-[min(380px,52vh)] scroll-py-2 overflow-y-auto overscroll-contain p-2">
        <Command.Empty className="py-10 text-center text-[13px] text-muted-foreground">
          {t.empty}
        </Command.Empty>
        {groups.map(({ group, commands }) => (
          <Command.Group
            key={group}
            heading={group}
            className="[&_[cmdk-group-heading]]:px-2.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:pb-1.5 [&_[cmdk-group-heading]]:text-[12px] [&_[cmdk-group-heading]]:text-faint"
          >
            {commands.map((command) => (
              <Command.Item
                key={command.id}
                value={`${command.title}${ID_SEPARATOR}${command.id}`}
                keywords={[...(command.keywords ?? []), group]}
                onSelect={() => run(command)}
                className="flex h-10 cursor-default items-center gap-3 rounded-[7px] px-2.5 text-[13px] text-muted-foreground data-[selected=true]:bg-highlight data-[selected=true]:text-foreground"
              >
                <command.icon className="size-4 shrink-0" strokeWidth={1.75} aria-hidden />
                <span className="truncate">{command.title}</span>
                {command.shortcut ? <KeyCombo keys={command.shortcut} className="ml-auto" /> : null}
              </Command.Item>
            ))}
          </Command.Group>
        ))}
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
