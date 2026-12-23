import { CloudUpload, LogOut, RefreshCw } from "lucide-react";
import { useState } from "react";
import { formatAgo, useCloud } from "@/app/cloud";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Select } from "@/components/ui/select";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { formatCount, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { type CloudSettings, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const DELAYS = [0, 15, 60, 300] as const;
const KEEPS: readonly number[] = [3, 5, 10, 20];

/** Settings → Cloud Save: automatic backup, retention, manifest data and the account. */
export function CloudSettingsSection() {
  const t = useT().cloud;
  const s = t.settings;
  const status = useCloud((s) => s.status);
  const setStatus = useCloud((s) => s.setStatus);
  const navigate = useUiStore((s) => s.navigate);
  const [saving, setSaving] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);

  if (!status) {
    return (
      <Panel>
        <PanelHeader title={t.title} />
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{s.unreadable}</p>
      </Panel>
    );
  }
  const { settings, manifest } = status;

  const update = async (patch: Partial<CloudSettings>) => {
    setSaving(true);
    try {
      setStatus(await ipc.cloud.updateSettings({ ...settings, ...patch }));
    } catch (e) {
      notify({ tone: "error", title: getT().cloud.notices.settingFailed, message: errorMessage(e) });
    } finally {
      setSaving(false);
    }
  };

  const refreshManifest = async () => {
    setRefreshing(true);
    try {
      const { notModified, status: next } = await ipc.cloud.refreshManifest();
      setStatus(next);
      const done = getT().cloud.settings;
      notify({
        tone: notModified ? "info" : "success",
        title: notModified ? done.manifestNotModified : done.manifestCurrent,
        message: done.gamesKnown(formatCount(next.manifest.games)),
      });
    } catch (e) {
      notify({ tone: "error", title: getT().cloud.settings.manifestFailed, message: errorMessage(e) });
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <Panel>
      <PanelHeader
        title={t.title}
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone={status.connected ? "ok" : "idle"} />
            {status.connected ? s.connected : status.connectionLost ? t.game.connectionLost : s.notConnected}
          </span>
        }
      />
      <div className="flex flex-col px-5 pt-2 pb-5">
        <div data-setting="cloud-auto" className="flex items-center gap-6">
          <div className="min-w-0 flex-1">
            <p id="cloud-auto-title" className="text-[13px] font-medium text-foreground">
              {s.auto}
            </p>
            <p id="cloud-auto-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              {s.autoHint}
            </p>
          </div>
          <Switch
            checked={settings.autoBackup}
            disabled={saving}
            onCheckedChange={(v) => void update({ autoBackup: v })}
            aria-labelledby="cloud-auto-title"
            aria-describedby="cloud-auto-desc"
          />
        </div>

        <div data-setting="cloud-timing" className="mt-5 grid gap-4 @2xl:grid-cols-2">
          <label className="flex flex-col gap-1.5">
            <span className="text-[12px] text-faint">{s.delay}</span>
            <Select
              value={String(settings.backupDelaySecs)}
              disabled={saving || !settings.autoBackup}
              onValueChange={(v) => void update({ backupDelaySecs: Number(v) })}
              options={withCurrent(DELAYS, settings.backupDelaySecs).map((secs) => ({
                value: String(secs),
                label: secs in s.delays ? s.delays[secs as keyof typeof s.delays] : s.secondsLater(secs),
              }))}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-[12px] text-faint">{s.keep}</span>
            <Select
              value={String(settings.keepCount)}
              disabled={saving}
              onValueChange={(v) => void update({ keepCount: Number(v) })}
              options={(KEEPS.includes(settings.keepCount) ? KEEPS : [...KEEPS, settings.keepCount].sort((a, b) => a - b)).map((n) => ({
                value: String(n),
                label: s.versions(n),
              }))}
            />
          </label>
        </div>
        <p className="mt-2 text-[12px] leading-relaxed text-faint">
          {s.rotationHint}
        </p>

        <div data-setting="cloud-manifest" className="mt-5 flex flex-wrap items-center gap-x-6 gap-y-3 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">{s.manifest}</p>
            <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              {manifest.available ? (
                <Rich
                  text={s.manifestInfo}
                  values={{
                    count: <span className="tabular-nums">{formatCount(manifest.games)}</span>,
                    ago: <span className="tabular-nums">{formatAgo(manifest.fetchedAt)}</span>,
                  }}
                />
              ) : (
                s.manifestMissing
              )}
            </p>
          </div>
          <Button size="sm" onClick={() => void refreshManifest()} disabled={refreshing}>
            {refreshing ? <VantaLoader tone="mono" /> : <RefreshCw />}
            {s.updateNow}
          </Button>
        </div>

        <div data-setting="cloud-account" className="mt-4 flex flex-wrap items-center gap-x-6 gap-y-3 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">{s.account}</p>
            {/* Only an address is cut; a sentence wraps. */}
            <p
              className={cn("mt-0.5 text-[13px] text-muted-foreground", status.connected ? "truncate" : "leading-relaxed")}
              title={status.connected ? (status.accountEmail ?? undefined) : undefined}
            >
              {status.connected
                ? (status.accountEmail ?? s.accountConnected)
                : status.connectionLost
                  ? settings.autoBackup
                    ? s.connectionLost
                    : s.connectionLostManual
                  : status.clientConfigured
                    ? s.clientStored
                    : s.notConnected}
            </p>
          </div>
          {/* A lost connection offers both: until one is picked, closed games are noted for a backup. */}
          {status.connected || status.clientConfigured || status.connectionLost ? (
            <Button size="sm" onClick={() => setDisconnecting(true)}>
              <LogOut />
              {s.disconnect}
            </Button>
          ) : null}
          {!status.connected && (status.connectionLost || !status.clientConfigured) ? (
            <Button size="sm" onClick={() => navigate("cloud-save")}>
              <CloudUpload />
              {status.connectionLost ? s.reconnect : s.connect}
            </Button>
          ) : null}
        </div>
      </div>
      <DisconnectDialog open={disconnecting} onClose={() => setDisconnecting(false)} />
    </Panel>
  );
}

function withCurrent(list: readonly number[], current: number): number[] {
  return list.includes(current) ? [...list] : [...list, current].sort((a, b) => a - b);
}

function DisconnectDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useT();
  const s = t.cloud.settings;
  const setStatus = useCloud((s) => s.setStatus);
  // Only an own client can be forgotten; the built-in one lives in the program.
  const ownStored = useCloud((s) => s.status?.clientConfigured ?? false);
  const [forget, setForget] = useState(false);
  const [busy, setBusy] = useState(false);

  const disconnect = async () => {
    setBusy(true);
    try {
      setStatus(await ipc.cloud.disconnect(forget && ownStored));
      notify({ tone: "info", title: getT().cloud.settings.disconnected, message: getT().cloud.settings.disconnectedHint });
      onClose();
    } catch (e) {
      notify({ tone: "error", title: getT().cloud.settings.disconnectFailed, message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <DialogContent
        size="sm"
        title={s.disconnectTitle}
        description={s.disconnectBody}
      >
        {ownStored ? (
          <DialogBody className="pb-1">
            <label className="flex items-start gap-3 rounded-lg border border-hairline bg-canvas px-3 py-2.5">
              <Switch checked={forget} onCheckedChange={setForget} aria-labelledby="cloud-forget-title" className="mt-0.5" />
              <span>
                <span id="cloud-forget-title" className="block text-[13px] text-foreground">
                  {s.forget}
                </span>
                <span className="mt-0.5 block text-[12px] leading-relaxed text-muted-foreground">
                  {s.forgetHint}
                </span>
              </span>
            </label>
          </DialogBody>
        ) : null}
        <DialogFooter className="justify-end">
          <Button variant="ghost" onClick={onClose} disabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="danger" disabled={busy} onClick={() => void disconnect()}>
            {busy ? <VantaLoader tone="mono" /> : <LogOut />}
            {s.disconnect}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
