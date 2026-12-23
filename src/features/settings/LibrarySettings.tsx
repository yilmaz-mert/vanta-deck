import { FolderPlus, RefreshCw, ShieldCheck, Store as StoreIcon, Trash2, Undo2 } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import {
  attempt,
  attemptDone,
  fetchMissingArtwork,
  formatDate,
  hasMissingArtwork,
  pickAndScan,
  requestScan,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { FetchArtworkButton, StoreFindDialog, StoreLine } from "@/features/library";
import { getT, useT } from "@/i18n";
import { STORE_NAME } from "@/lib/stores";
import { errorMessage, type IgnoredPath, ipc, type LibrarySettings, type ScanRoot, type SteamAccounts, type StoreFind } from "@/lib/tauri";
import { accountLabels, pickedAfter } from "./steam-accounts";

/**
 * SteamGridDB API key. The key goes to Rust once, is validated against
 * SteamGridDB and stored in Windows Credential Manager; the UI only ever
 * learns whether one is stored.
 */
export function SteamGridDbSection() {
  const configured = useLibrary((s) => s.sgdbConfigured);
  const refreshKeyStatus = useLibrary((s) => s.refreshKeyStatus);
  const [editing, setEditing] = useState(false);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const t = useT().settings.library;
  const showForm = configured === false || editing;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const firstKey = configured === false;
      await ipc.steamGridDb.setKey(key);
      setKey("");
      setEditing(false);
      await refreshKeyStatus();
      notify({ tone: "success", title: getT().settings.library.sgdbSaved, message: getT().settings.library.sgdbSavedHint });
      // The first key: fill what is empty right away. Chosen images stay.
      if (firstKey && useLibrary.getState().games.some(hasMissingArtwork)) void fetchMissingArtwork(true);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    const done = await attemptDone(t.keyDeleteFailed, () => ipc.steamGridDb.deleteKey());
    setBusy(false);
    if (!done) return;
    await refreshKeyStatus();
    notify({ tone: "info", title: t.sgdbDeleted });
  };

  return (
    <Panel data-setting="steamgriddb">
      <PanelHeader
        title="SteamGridDB"
        aside={
          configured === null ? null : (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={configured ? "ok" : "idle"} />
              {configured ? t.keyStored : t.noKey}
            </span>
          )
        }
      />
      <div className="px-5 pt-2 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{t.sgdbBody}</p>

        {showForm ? (
          <form onSubmit={(e) => void save(e)} className="mt-4 flex max-w-[560px] items-end gap-2">
            <Field id="sgdb-key" label={t.apiKey} error={error} className="flex-1">
              <Input
                id="sgdb-key"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder={t.keyPlaceholder}
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? "sgdb-key-error" : undefined}
                className="numeric"
              />
            </Field>
            <Button type="submit" variant="primary" disabled={busy || key.trim() === ""} className={error ? "mb-[22px]" : undefined}>
              {busy ? <VantaLoader tone="mono" /> : <ShieldCheck />}
              {t.verifyAndSave}
            </Button>
            {editing ? (
              <Button onClick={() => setEditing(false)} disabled={busy} className={error ? "mb-[22px]" : undefined}>
                {getT().common.cancel}
              </Button>
            ) : null}
          </form>
        ) : configured ? (
          <div className="mt-4 flex flex-wrap items-center gap-3">
            <span
              aria-label={t.keyHidden}
              className="numeric inline-flex h-9 items-center rounded-lg border border-hairline bg-canvas px-3 text-[13px] tracking-[0.2em] text-muted-foreground"
            >
              ••••••••••••••••
            </span>
            <Button onClick={() => setEditing(true)} disabled={busy}>
              {t.change}
            </Button>
            <Button variant="ghost" onClick={() => void remove()} disabled={busy} className="hover:text-destructive">
              <Trash2 />
              {t.delete}
            </Button>
          </div>
        ) : null}
        <div className="mt-4">
          <FetchArtworkButton />
        </div>
      </div>
    </Panel>
  );
}

/**
 * Passive capture: library games started from Steam, Epic or a shortcut are
 * found in the background and tracked like a launch from Vanta Deck
 * (playtime, automation rules, the tray widget, automatic Cloud Save).
 */
export function ExternalCaptureSection() {
  const [settings, setSettings] = useState<LibrarySettings | null>(null);
  const [busy, setBusy] = useState(false);
  const t = useT().settings.library;

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .settings()
      .then((loaded) => !cancelled && setSettings(loaded))
      .catch(() => !cancelled && setSettings(null));
    return () => {
      cancelled = true;
    };
  }, []);

  const toggle = async (captureExternal: boolean) => {
    if (!settings) return;
    setBusy(true);
    const saved = await attempt(t.settingSaveFailed, () => ipc.library.setSettings({ ...settings, captureExternal }));
    setBusy(false);
    if (saved) setSettings(saved);
  };

  return (
    <Panel data-setting="tracking">
      <PanelHeader title={t.tracking} />
      <div className="flex items-center gap-6 px-5 pt-2 pb-5">
        <div className="min-w-0 flex-1">
          <p id="capture-external-title" className="text-[13px] font-medium text-foreground">
            {t.captureExternal}
          </p>
          <p id="capture-external-desc" className="mt-0.5 max-w-[72ch] text-[13px] leading-relaxed text-muted-foreground">
            {t.captureExternalHint}
          </p>
        </div>
        <Switch
          checked={settings?.captureExternal ?? false}
          disabled={busy}
          pending={settings === null}
          onCheckedChange={(checked) => void toggle(checked)}
          aria-labelledby="capture-external-title"
          aria-describedby="capture-external-desc"
        />
      </div>
    </Panel>
  );
}

/**
 * Which Steam accounts' time counts. None does until the user picks one:
 * Steam's file also holds the friends list and sign-in data.
 */
export function SteamHoursSection() {
  const [steam, setSteam] = useState<SteamAccounts | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const rows = useUiStore((s) => s.prefs.steamAccountRows);
  const t = useT().settings.library;

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .steamAccounts()
      .then((loaded) => {
        if (cancelled) return;
        setSteam(loaded);
        useUiStore.getState().setSteamAccountRows(loaded.accounts.length);
      })
      .catch((e: unknown) => !cancelled && setError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, []);

  const toggle = async (before: SteamAccounts, id: number, counted: boolean) => {
    setBusy(true);
    // Shown at once: Rust answers only after it has read Steam's files.
    setSteam({ ...before, accounts: before.accounts.map((a) => (a.id === id ? { ...a, counted } : a)) });
    const saved = await attempt(t.settingSaveFailed, () => ipc.library.setSteamAccounts(pickedAfter(before.accounts, id, counted)));
    setBusy(false);
    setSteam(saved ?? before);
  };

  const labels = accountLabels(steam?.accounts ?? [], t.steamUnnamed);

  return (
    <Panel data-setting="steam-hours">
      <PanelHeader
        title={t.steamHours}
        aside={
          steam?.unreadable ? (
            <span role="status" className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone="warn" />
              {t.steamUnreadable}
            </span>
          ) : null
        }
      />
      <div className="px-5 pt-2 pb-2">
        <p className="max-w-[72ch] text-[13px] leading-relaxed text-muted-foreground">{t.steamHoursBody}</p>
        {error !== null ? (
          <p role="alert" className="mt-2 py-3 text-[13px] leading-5 text-destructive">
            {error}
          </p>
        ) : steam === null ? (
          // As high as the accounts were last time, so the sections below stay where they are.
          <div aria-hidden className="mt-2">
            {Array.from({ length: rows }, (_, i) => (
              <div key={i} className="h-11 box-content border-b border-transparent last:border-b-0" />
            ))}
          </div>
        ) : steam.accounts.length === 0 ? (
          <p className="mt-2 py-3 text-[13px] leading-5 text-muted-foreground">{t.steamNoAccount}</p>
        ) : (
          <ul className="mt-2">
            {steam.accounts.map((account, i) => (
              <li key={account.id} className="flex items-center gap-6 border-b border-hairline py-3 last:border-b-0">
                <p id={`steam-account-${account.id}`} title={labels[i]} className="min-w-0 flex-1 truncate text-[13px] leading-5 font-medium text-foreground">
                  {labels[i]}
                </p>
                <Switch
                  checked={account.counted}
                  disabled={busy}
                  onCheckedChange={(counted) => void toggle(steam, account.id, counted)}
                  aria-labelledby={`steam-account-${account.id}`}
                />
              </li>
            ))}
          </ul>
        )}
      </div>
    </Panel>
  );
}

/** Folders scanned before; rescan or forget them. Forgetting never touches the folder. */
export function ScanRootsSection() {
  const { list: roots, error, setList: setRoots } = useList<ScanRoot>(ipc.library.scanRoots);
  /** The folder being forgotten. */
  const [removing, setRemoving] = useState<number | null>(null);
  const t = useT().settings.library;

  const remove = async (root: ScanRoot) => {
    setRemoving(root.id);
    const left = await attempt(t.removeRootFailed, () => ipc.library.removeScanRoot(root.id));
    setRemoving(null);
    if (!left) return;
    setRoots(left);
    notify({ tone: "info", title: getT().settings.library.rootRemoved, message: root.path });
  };

  return (
    <Panel data-setting="scan-roots">
      <PanelHeader
        title={t.scannedFolders}
        aside={
          <Button size="sm" onClick={() => void pickAndScan()}>
            <FolderPlus />
            {t.addFolder}
          </Button>
        }
      />
      {error !== null ? (
        <p role="alert" className="px-5 pt-2 pb-5 text-[13px] text-destructive">
          {t.rootsFailed(error)}
        </p>
      ) : roots === null ? null : roots.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">
          {t.noRoots}
        </p>
      ) : (
        <ul className="px-5 pb-2">
          {roots.map((root) => (
            <li key={root.id} className="flex items-center gap-3 border-b border-hairline py-3 last:border-b-0">
              <div className="min-w-0 flex-1">
                <p className="numeric truncate text-[13px] text-foreground select-text" title={root.path}>
                  {root.path}
                </p>
                <p className="mt-0.5 text-[12px] text-faint">
                  {t.added} <span className="tabular-nums">{formatDate(root.addedAt)}</span>
                </p>
              </div>
              <Button size="sm" onClick={() => requestScan(root.path)}>
                <RefreshCw />
                {t.rescan}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={t.removeRoot(root.path)}
                title={t.removeRootHint}
                disabled={removing !== null}
                onClick={() => void remove(root)}
              >
                {removing === root.id ? <VantaLoader tone="mono" /> : <Trash2 />}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

/** A list read once from Rust; a change answers with the new one. */
function useList<T>(read: () => Promise<T[]>) {
  const [list, setList] = useState<T[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    read()
      .then((loaded) => !cancelled && setList(loaded))
      .catch((e: unknown) => !cancelled && setError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
    // Read once per visit: `read` is one of the fixed `ipc` calls.
  }, [read]);

  return { list, error, setList };
}

/** Folders called "not a game" in a scan or on a game's page; nothing is shown while there is none. */
export function IgnoredPathsSection() {
  const { list: paths, error, setList: setPaths } = useList<IgnoredPath>(ipc.library.ignoredPaths);
  const [restoring, setRestoring] = useState<number | null>(null);
  const t = useT().settings.library;

  const restore = async (entry: IgnoredPath) => {
    setRestoring(entry.id);
    const left = await attempt(t.unignoreFailed, () => ipc.library.unignorePath(entry.id));
    setRestoring(null);
    if (!left) return;
    setPaths(left);
    notify({ tone: "info", title: getT().settings.library.unignored, message: entry.path });
  };

  if (error === null && (paths === null || paths.length === 0)) return null;
  return (
    <Panel>
      <PanelHeader title={t.ignoredFolders} />
      <div className="px-5 pt-2 pb-2">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{t.ignoredHint}</p>
        {error !== null ? (
          <p role="alert" className="py-3 text-[13px] text-destructive">
            {t.ignoredFailed(error)}
          </p>
        ) : (
          <ul className="mt-2">
            {(paths ?? []).map((entry) => (
              <li key={entry.id} className="flex items-center gap-3 border-b border-hairline py-3 last:border-b-0">
                <div className="min-w-0 flex-1">
                  <p className="numeric truncate text-[13px] text-foreground select-text" title={entry.path}>
                    {entry.path}
                  </p>
                  <p className="mt-0.5 text-[12px] text-faint">
                    {t.added} <span className="tabular-nums">{formatDate(entry.addedAt)}</span>
                  </p>
                </div>
                <Button size="sm" disabled={restoring !== null} aria-label={t.unignoreOf(entry.path)} onClick={() => void restore(entry)}>
                  {restoring === entry.id ? <VantaLoader tone="mono" /> : <Undo2 />}
                  {t.unignore}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Panel>
  );
}

/**
 * The stores Vanta reads, one line each: found / no games / not installed /
 * unreadable. Reading writes nothing and starts no store; games are added only
 * from the preview.
 */
export function StoresSection() {
  const l = useT().library;
  const s = l.stores;
  const [find, setFind] = useState<StoreFind | string | null>(null);
  const [open, setOpen] = useState(false);
  const [round, setRound] = useState(0);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .findStoreGames()
      .then((f) => {
        if (!cancelled) setFind(f);
      })
      .catch((e: unknown) => {
        if (!cancelled) setFind(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [round]);

  return (
    <Panel data-setting="stores">
      <PanelHeader
        title={s.settingsTitle}
        aside={
          <Button size="sm" onClick={() => setOpen(true)}>
            <StoreIcon />
            {l.findStores}
          </Button>
        }
      />
      <p className="max-w-[68ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">{s.settingsBody}</p>
      {find === null ? (
        <div role="status" className="flex items-center gap-2 px-5 py-4 text-[13px] text-muted-foreground">
          <VantaLoader tone="mono" />
          {s.reading}
        </div>
      ) : typeof find === "string" ? (
        <p role="alert" className="px-5 py-4 text-[13px] text-destructive">
          {s.failed}: {find}
        </p>
      ) : (
        <ul className="px-5 pt-2 pb-2">
          {find.stores.map((state) => {
            const note = state.state === "found" && (state.store === "gog" || state.store === "xbox") ? s.notes[state.store] : null;
            return (
              <li key={state.store} className="flex items-center gap-3 border-b border-hairline py-3 last:border-b-0">
                <StatusDot tone={state.state === "found" ? "ok" : "idle"} />
                <div className="min-w-0 flex-1">
                  <p className="text-[13px] font-medium text-foreground">{STORE_NAME[state.store]}</p>
                  {note ? <p className="mt-0.5 text-[12px] text-faint">{note}</p> : null}
                </div>
                <span className={state.state === "found" ? "text-[12px] text-muted-foreground" : "text-[12px] text-faint"}>
                  <StoreLine state={state} />
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {open ? (
        <StoreFindDialog
          onClose={(added) => {
            setOpen(false);
            if (added) setRound((r) => r + 1);
          }}
        />
      ) : null}
    </Panel>
  );
}
