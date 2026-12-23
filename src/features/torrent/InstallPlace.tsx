/**
 * "Nereye kurulsun?": the game's folder as text, always proposed, with the room
 * it needs beneath. "Değiştir" lists the drives with what is free on each; a
 * folder of one's own is the last entry. Rust checks every folder and reads
 * its drive's free space.
 */
import { Check, CircleAlert, FolderInput, FolderSearch, HardDrive, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { formatSize } from "@/app/torrents";
import { Button, type ButtonProps } from "@/components/ui/button";
import { Menu, MenuItem, MenuSeparator } from "@/components/ui/menu";
import { getLocale, getT, useT } from "@/i18n";
import { dialogs, type Drive, errorMessage, type InstallTarget, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { proposedInstallRoot } from "./InstallTarget";
import { gameFolderIn, joinPath, parentFolder, sameFolderOn } from "./install-options";

export interface Place {
  /** The game's folder; `null` only until it has been proposed. */
  path: string | null;
  /** The last checked answer; stays while a new one is on its way. */
  target: InstallTarget | null;
  /** `path` was checked and can be used. */
  usable: boolean;
  error: string | null;
  drives: Drive[];
  setPath: (path: string) => void;
}

/** Never empty: without a folder used before, "Oyunlar" on the drive downloads go to. */
async function firstRoot(): Promise<string> {
  const known = await proposedInstallRoot();
  if (known !== null) return known;
  const drive = await ipc.torrents.settings().then((s) => s.downloadDir.slice(0, 2), () => "C:");
  return joinPath(/^[a-z]:$/i.test(drive) ? drive : "C:", getLocale() === "tr" ? "Oyunlar" : "Games");
}

/** `startAt`: the folder it is or was to be in, before anything is proposed. */
export function usePlace(name: string, startAt: string | null): Place {
  const [path, setPath] = useState(startAt);
  const [target, setTarget] = useState<InstallTarget | null>(null);
  const [answer, setAnswer] = useState<{ path: string; error: string | null } | null>(null);
  const [drives, setDrives] = useState<Drive[]>([]);
  // Read again when the window comes back: the user may just have made room.
  const [look, setLook] = useState(0);

  useEffect(() => {
    let gone = false;
    void firstRoot().then((root) => !gone && setPath((cur) => cur ?? joinPath(root, name)));
    const back = () => setLook((n) => n + 1);
    window.addEventListener("focus", back);
    return () => {
      gone = true;
      window.removeEventListener("focus", back);
    };
  }, [name]);

  useEffect(() => {
    let gone = false;
    ipc.storage.drives(false).then((d) => !gone && setDrives(d), () => {});
    return () => {
      gone = true;
    };
  }, [look]);

  useEffect(() => {
    if (path === null) return;
    let gone = false;
    ipc.torrents.installTarget(path).then(
      (t) => {
        if (gone) return;
        setTarget(t);
        setAnswer({ path, error: null });
      },
      (e: unknown) => !gone && setAnswer({ path, error: errorMessage(e) }),
    );
    return () => {
      gone = true;
    };
  }, [path, look]);

  const error = answer?.error ?? null;
  return { path, target, usable: path !== null && answer?.path === path && error === null, error, drives, setPath };
}

/** The drives with their free space, then "Klasör seç…". `small`: whether that much free space is too little. */
export function PlaceMenu({ place, name, small, label, ...button }: { place: Place; name: string; small: (freeBytes: number) => boolean; label: string } & Pick<ButtonProps, "variant" | "size">) {
  const s = useT().torrent.install.setup;
  const path = place.path ?? "";
  const pick = async () => {
    const picked = await dialogs.pickFolder(getT().torrent.install.pickFolder);
    if (picked) place.setPath(gameFolderIn(picked, name));
  };
  return (
    <Menu
      trigger={
        <Button {...button} disabled={place.path === null}>
          {button.variant === "primary" ? <HardDrive /> : <FolderInput />}
          {label}
        </Button>
      }
    >
      {place.drives.map((d) => {
        const full = small(d.freeBytes);
        const here = path.slice(0, 2).toLowerCase() === d.mount.slice(0, 2).toLowerCase();
        return (
          <MenuItem key={d.mount} icon={here ? Check : HardDrive} onSelect={() => (here ? undefined : place.setPath(sameFolderOn(d.mount, path)))}>
            <span className="flex min-w-0 flex-1 items-baseline gap-2">
              <span className="numeric">{d.mount.slice(0, 2)}</span>
              <span className={cn("truncate", here ? "font-medium" : "text-muted-foreground")}>{d.label}</span>
              {full ? <span className="shrink-0 text-[12px] text-muted-foreground">{s.noRoom}</span> : null}
              <span className={cn("ml-auto pl-6 text-[12px] whitespace-nowrap tabular-nums", full ? "text-muted-foreground" : "text-foreground")}>{s.free(formatSize(d.freeBytes))}</span>
            </span>
          </MenuItem>
        );
      })}
      {place.drives.length > 0 ? <MenuSeparator /> : null}
      <MenuItem icon={FolderSearch} onSelect={() => void pick()}>
        {s.pickFolder}
      </MenuItem>
    </Menu>
  );
}

/** The one question of the window. `line`: what the room line says (`warn` = it does not fit). */
export function PlaceBox({ place, name, small, warn, line }: { place: Place; name: string; small: (freeBytes: number) => boolean; warn: boolean; line: ReactNode }) {
  const t = useT();
  const s = t.torrent.install.setup;
  const Icon = place.error !== null ? CircleAlert : warn ? TriangleAlert : HardDrive;
  return (
    <div className={cn("rounded-xl border px-4 py-3.5 transition-colors duration-150", place.error !== null ? "border-destructive/40" : warn ? "border-warning/40" : "border-card-border")}>
      <div className="flex items-center gap-4">
        <div className="min-w-0 flex-1">
          <p className="text-[12px] text-muted-foreground">{s.where}</p>
          <p className="numeric mt-1 truncate text-[13px] text-foreground select-text" title={place.path ?? undefined}>
            {place.path === null ? "\u00a0" : <Path path={place.path} />}
          </p>
        </div>
        <PlaceMenu place={place} name={name} small={small} label={t.common.change} size="sm" />
      </div>
      <p className={cn("mt-3 flex items-start gap-2 border-t border-hairline pt-3 text-[12px] leading-relaxed tabular-nums", place.error !== null ? "text-destructive" : warn ? "text-warning" : "text-muted-foreground")}>
        <Icon className="mt-[2px] size-3.5 shrink-0" aria-hidden />
        <span role="status">{place.error ?? line}</span>
      </p>
    </div>
  );
}

/** The game's own folder stands out from the one all games share. */
function Path({ path }: { path: string }) {
  const parent = parentFolder(path).replace(/\\$/, "");
  return (
    <>
      <span className="text-muted-foreground">{parent}</span>
      {path.slice(parent.length)}
    </>
  );
}
