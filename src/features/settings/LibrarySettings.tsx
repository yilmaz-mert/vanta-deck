import { FolderPlus, FolderSearch, KeyRound, Radar, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import {
  attempt,
  fetchMissingArtwork,
  formatDate,
  hasMissingArtwork,
  pickAndScan,
  requestScan,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { FetchArtworkButton } from "@/features/library";
import { getT, useT } from "@/i18n";
import { errorMessage, ipc, type LibrarySettings, type ScanRoot } from "@/lib/tauri";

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
      if (firstKey && useLibrary.getState().games.some(hasMissingArtwork)) void fetchMissingArtwork();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    const done = await attempt(t.keyDeleteFailed, () => ipc.steamGridDb.deleteKey());
    setBusy(false);
    if (done === null) return;
    await refreshKeyStatus();
    notify({ tone: "info", title: t.sgdbDeleted });
  };

  return (
    <Panel>
      <PanelHeader
        icon={KeyRound}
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
            <FetchArtworkButton />
          </div>
        ) : null}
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
    <Panel>
      <PanelHeader icon={Radar} title={t.tracking} />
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
          disabled={settings === null || busy}
          onCheckedChange={(checked) => void toggle(checked)}
          aria-labelledby="capture-external-title"
          aria-describedby="capture-external-desc"
        />
      </div>
    </Panel>
  );
}

/** Folders scanned before; rescan or forget them. Forgetting never touches the folder. */
export function ScanRootsSection() {
  const [roots, setRoots] = useState<ScanRoot[] | null>(null);
  const [version, setVersion] = useState(0);
  const t = useT().settings.library;

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .scanRoots()
      .then((list) => !cancelled && setRoots(list))
      .catch(() => !cancelled && setRoots([]));
    return () => {
      cancelled = true;
    };
  }, [version]);

  const remove = async (root: ScanRoot) => {
    const done = await attempt(t.removeRootFailed, () => ipc.library.removeScanRoot(root.id));
    if (done !== null) setVersion((v) => v + 1);
  };

  return (
    <Panel>
      <PanelHeader
        icon={FolderSearch}
        title={t.scannedFolders}
        aside={
          <Button size="sm" onClick={() => void pickAndScan()}>
            <FolderPlus />
            {t.addFolder}
          </Button>
        }
      />
      {roots === null ? null : roots.length === 0 ? (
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
                  {t.added} <span className="numeric">{formatDate(root.addedAt)}</span>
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
                onClick={() => void remove(root)}
              >
                <Trash2 />
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
