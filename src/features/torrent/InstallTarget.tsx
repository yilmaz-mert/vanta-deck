import { CircleAlert, FolderSearch } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { useLibrary } from "@/app/library";
import { useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { useT } from "@/i18n";
import { dialogs, errorMessage, type InstallTarget, ipc } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { defaultInstallRoot, joinPath } from "./install-options";

export type TargetCheck = { state: "idle" } | { state: "checking" } | { state: "ok"; target: InstallTarget } | { state: "error"; message: string };

export interface TargetFolder {
  target: string;
  setTarget: (target: string) => void;
  check: TargetCheck;
  pick: (title: string) => Promise<void>;
}

/** The folder games go into: the one the last game went into (before any: the library's own); `null` = none known. */
export async function proposedInstallRoot(): Promise<string | null> {
  const roots = await ipc.library.scanRoots().catch(() => []);
  const games = (useLibrary.getState().games ?? []).map((g) => g.installDir);
  const installed = (useTorrents.getState().completed ?? []).flatMap((c) => (c.installed ? [c.installed.folder] : []));
  return defaultInstallRoot(useUiStore.getState().prefs.installRoot, roots, [...games, ...installed]);
}

/** The folder a game goes into: proposed from the last one used, checked by Rust as it is typed. */
export function useTargetFolder(suggestedName: string): TargetFolder {
  const [target, setTarget] = useState("");
  const [check, setCheck] = useState<TargetCheck>({ state: "idle" });

  // Default: the proposed root plus a clean game name.
  useEffect(() => {
    let gone = false;
    void proposedInstallRoot().then((root) => {
      if (!gone && root !== null) setTarget((t) => (t === "" ? joinPath(root, suggestedName) : t));
    });
    return () => {
      gone = true;
    };
  }, [suggestedName]);

  // Rust checks every typed folder (after a short pause) and reads the drive's free space.
  useEffect(() => {
    const path = target.trim();
    if (path === "") {
      setCheck({ state: "idle" });
      return;
    }
    let gone = false;
    setCheck({ state: "checking" });
    const timer = window.setTimeout(() => {
      ipc.torrents
        .installTarget(path)
        .then((t) => !gone && setCheck({ state: "ok", target: t }))
        .catch((e: unknown) => !gone && setCheck({ state: "error", message: errorMessage(e) }));
    }, 300);
    return () => {
      gone = true;
      window.clearTimeout(timer);
    };
  }, [target]);

  const pick = async (title: string) => {
    const picked = await dialogs.pickFolder(title);
    if (!picked) return;
    const named = picked.replace(/[\\/]+$/, "").toLowerCase().endsWith(`\\${suggestedName.toLowerCase()}`);
    setTarget(named ? picked : joinPath(picked, suggestedName));
  };

  return { target, setTarget, check, pick };
}

/** The folder field; `note` words a checked folder (`warn` = it will not work, or may not). */
export function TargetField({
  folder,
  label,
  pickTitle,
  disabled = false,
  note,
}: {
  folder: TargetFolder;
  label: string;
  pickTitle: string;
  disabled?: boolean;
  note: (target: InstallTarget) => { warn: boolean; content: ReactNode };
}) {
  const i = useT().torrent.install;
  return (
    <div>
      <div className="flex items-end gap-2">
        <Field id="install-target" label={label} className="min-w-0 flex-1">
          <Input
            id="install-target"
            value={folder.target}
            onChange={(e) => folder.setTarget(e.target.value)}
            placeholder={i.targetPlaceholder}
            disabled={disabled}
            spellCheck={false}
            autoComplete="off"
            className="numeric"
          />
        </Field>
        <Button onClick={() => void folder.pick(pickTitle)} disabled={disabled}>
          <FolderSearch />
          {i.pick}
        </Button>
      </div>
      <TargetLine check={folder.check} note={note} />
    </div>
  );
}

function TargetLine({ check: now, note }: { check: TargetCheck; note: (target: InstallTarget) => { warn: boolean; content: ReactNode } }) {
  const i = useT().torrent.install;
  // Every keystroke checks again: the last answer stays until the new one is
  // there, and "checking" shows only for a check that lasts.
  const [last, setLast] = useState<TargetCheck>(now);
  if (now.state !== "checking" && now !== last) setLast(now);
  const slow = useSteady(now.state === "checking");
  const check = now.state === "checking" && !slow ? last : now;
  if (check.state === "idle") return <p className="mt-2 text-[12px] text-faint">{i.targetIdle}</p>;
  if (check.state === "checking")
    return (
      <p className="mt-2 flex items-center gap-2 text-[12px] text-muted-foreground">
        <VantaLoader size={12} /> {i.checking}
      </p>
    );
  if (check.state === "error")
    return (
      <p className="mt-2 flex items-start gap-1.5 text-[12px] text-destructive">
        <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
        {check.message}
      </p>
    );
  const { warn, content } = note(check.target);
  return (
    <p className={cn("tabular-nums mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px]", warn ? "text-warning" : "text-muted-foreground")}>{content}</p>
  );
}
