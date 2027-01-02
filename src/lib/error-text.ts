/**
 * Words a coded Rust failure in the interface language.
 *
 * Some `AppError`s (and the torrent preview's `failed` state, and a catalog
 * source's last error) carry `code` + `params` next to `message`
 * (`core::error::ErrorCode`). The code is an identity: it is mapped to
 * `Messages.errors` here; `message` — Rust's Turkish text — is only the
 * fallback for a code this file does not know or a missing value.
 *
 * Pure: no Tauri or React import, so `pnpm test` loads it
 * (`scripts/error-text.test.mjs`).
 */
import type { Messages } from "../i18n/index.ts";
import { formatBytes } from "./format.ts";

/** `core::error::ErrorCode` */
export interface ErrorCode {
  code: string;
  params: Record<string, number>;
}

type DpiTexts = Messages["errors"]["dpi"];
type PlainDpiText = { [K in keyof DpiTexts]: DpiTexts[K] extends string ? K : never }[keyof DpiTexts];

type HardwareTexts = Messages["errors"]["hardware"];
type PlainHardwareText = { [K in keyof HardwareTexts]: HardwareTexts[K] extends string ? K : never }[keyof HardwareTexts];

type ClawdstageTexts = Messages["errors"]["clawdstage"];
type PlainClawdstageText = { [K in keyof ClawdstageTexts]: ClawdstageTexts[K] extends string ? K : never }[keyof ClawdstageTexts];

type CatalogToolTexts = Messages["errors"]["catalogTool"];
type WatchSourceTexts = Messages["errors"]["watchSource"];
type PlayerTexts = Messages["errors"]["player"];
type MediaTexts = Messages["errors"]["media"];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** The `code`/`params` pair of an IPC error or event payload, if it has one. */
export function readErrorCode(value: unknown): ErrorCode | null {
  if (!isRecord(value) || typeof value.code !== "string") return null;
  const params: Record<string, number> = {};
  if (isRecord(value.params)) {
    for (const [name, n] of Object.entries(value.params)) {
      if (typeof n === "number" && Number.isFinite(n)) params[name] = n;
    }
  }
  return { code: value.code, params };
}

/** The translated text of a known code; `null` when the code or a value is unknown. */
export function codedText(coded: ErrorCode, m: Messages): string | null {
  const e = m.errors;
  const n = (name: string): number | null => coded.params[name] ?? null;
  const withValue = (name: string, text: (value: number) => string): string | null => {
    const value = n(name);
    return value === null ? null : text(value);
  };
  switch (coded.code) {
    case "net.status":
      return withValue("status", e.status);
    case "net.timeout":
      return e.timeout;
    case "net.redirect":
      return e.redirect;
    case "net.connect":
      return e.connect;
    case "net.other":
      return e.network;
    case "net.tooLarge":
      return withValue("mb", e.tooLarge);
    case "net.cloudflare":
      return e.cloudflare;
    case "verify.cancelled":
      return e.verifyCancelled;
    case "verify.timeout":
      return withValue("secs", e.verifyTimeout);
    case "torrent.metadataTimeout":
      return withValue("secs", e.metadataTimeout);
    case "torrent.setupOpen":
      return e.setupOpen;
    case "torrent.partialLeft":
      return withValue("count", e.partialLeft);
    case "torrent.partialOccupied":
      return e.partialOccupied;
    case "torrent.holdsGame":
      return e.holdsGame;
    case "torrent.sharedFolder":
      return e.sharedFolder;
    case "torrent.notFilm":
      return e.notFilm;
    case "torrent.partOfDownload":
      return e.partOfDownload;
    case "torrent.inUseSaves":
      return e.inUseSaves;
    case "torrent.inUseWatching":
      return e.inUseWatching;
    case "torrent.nothingToPlay":
      return e.nothingToPlay;
    case "torrent.driveMissing":
      return e.driveMissing;
    case "torrent.filesKept":
      return e.filesKept;
    case "torrent.filesLeft":
      return e.filesLeft;
    case "torrent.notPaused":
      return withValue("count", e.notPaused);
    case "torrent.notResumed":
      return withValue("count", e.notResumed);
    case "cloud.restoreCut":
      return e.restoreCut;
    case "cloud.clientMissing":
      return e.googleClientMissing;
    case "cloud.consentRefused":
      return e.driveConnect.refused;
    case "cloud.driveNotTicked":
      return e.driveConnect.driveNotTicked;
    case "cloud.consentTimeout":
      return withValue("minutes", e.driveConnect.timeout);
    case "cloud.consentUnfinished":
      return e.driveConnect.unfinished;
    case "cloud.consentOffline":
      return e.driveConnect.offline;
    case "cloud.consentNotStored":
      return e.driveConnect.notStored;
    case "cloud.clientRejected":
      return e.driveConnect.clientRejected;
    case "cloud.browserNotOpened":
      return e.driveConnect.browserNotOpened;
    case "cloud.consentOpen":
      return e.driveConnect.alreadyOpen;
    case "cloud.consentNotWaiting":
      return e.driveConnect.notWaiting;
    case "sgdb.keyRefused":
      return e.sgdb.keyRefused;
    case "sgdb.unreachable":
      return e.sgdb.unreachable;
    case "sgdb.busy":
      return e.sgdb.busy;
    case "sgdb.keyNotStored":
      return e.sgdb.keyNotStored;
    case "launchArgs.control":
      return e.launchArgsControl;
    case "launchArgs.unclosedQuote":
      return e.launchArgsQuote;
    case "launchArgs.tooLong":
      return withValue("max", e.launchArgsTooLong);
    case "notes.tooLong":
      return withValue("max", e.notesTooLong);
    case "library.ignoreInvalid":
      return e.library.ignoreInvalid;
    case "library.ignoreHoldsGames":
      return e.library.ignoreHoldsGames;
    case "library.copiesChanged":
      return e.library.copiesChanged;
    case "move.running":
      return e.move.running;
    case "move.busy":
      return e.move.busy;
    case "move.inProgress":
      return e.move.inProgress;
    case "move.steam":
      return e.move.steam;
    case "move.xbox":
      return e.move.xbox;
    case "move.sourceMissing":
      return e.move.sourceMissing;
    case "move.sourceLink":
      return e.move.sourceLink;
    case "move.sourceShared":
      return e.move.sourceShared;
    case "move.sharedWithGame":
      return e.move.sharedWithGame;
    case "move.insideOtherGame":
      return e.move.insideOtherGame;
    case "move.inUse":
      return e.move.inUse;
    case "move.targetInvalid":
      return e.move.targetInvalid;
    case "move.targetSystem":
      return e.move.targetSystem;
    case "move.targetSteam":
      return e.move.targetSteam;
    case "move.sameFolder":
      return e.move.sameFolder;
    case "move.overlap":
      return e.move.overlap;
    case "move.targetExists":
      return e.move.targetExists;
    case "move.noSpace": {
      const free = n("free");
      return free === null ? null : withValue("needed", (needed) => e.move.noSpace(formatBytes(needed), formatBytes(free)));
    }
    case "move.spaceUnknown":
      return e.move.spaceUnknown;
    case "move.cancelled":
      return e.move.cancelled;
    case "move.verifyFailed":
      return e.move.verifyFailed;
    case "move.recordChanged":
      return e.move.recordChanged;
    case "move.io":
      return withValue("os", e.move.io);
    case "uninstall.running":
      return e.uninstall.running;
    case "uninstall.runningInside":
      return e.uninstall.runningInside;
    case "uninstall.busy":
      return e.uninstall.busy;
    case "uninstall.inProgress":
      return e.uninstall.inProgress;
    case "uninstall.steam":
      return e.uninstall.steam;
    case "uninstall.link":
      return e.uninstall.link;
    case "uninstall.shared":
      return e.uninstall.shared;
    case "uninstall.sharedWithGame":
      return e.uninstall.sharedWithGame;
    case "uninstall.insideOtherGame":
      return e.uninstall.insideOtherGame;
    case "uninstall.holdsDownload":
      return e.uninstall.holdsDownload;
    case "uninstall.inUseDownload":
      return e.uninstall.inUseDownload;
    case "uninstall.inUseSharing":
      return e.uninstall.inUseSharing;
    case "uninstall.inUseInstall":
      return e.uninstall.inUseInstall;
    case "uninstall.inUseSaves":
      return e.uninstall.inUseSaves;
    case "uninstall.inUseWatching":
      return e.uninstall.inUseWatching;
    case "uninstall.changed":
      return e.uninstall.changed;
    case "uninstall.driveMissing":
      return e.uninstall.driveMissing;
    case "uninstall.unchecked":
      return e.uninstall.unchecked;
    case "dns.busy":
      return e.dns.busy;
    case "dns.adapterGone":
      return e.dns.adapterGone;
    case "dns.ipv4":
      return e.dns.ipv4;
    case "dns.ipv6":
      return e.dns.ipv6;
    case "dns.template":
      return e.dns.template;
    case "dns.read":
      return e.dns.read;
    case "dns.failed":
      return withValue("step", e.dns.failed);
    case "dns.notApplied":
      return e.dns.notApplied;
    case "dns.noAutomatic":
      return e.dns.noAutomatic;
    case "dpi.installFailed":
      return withValue("step", e.dpi.installFailed);
    case "dpi.uninstallFailed":
      return withValue("step", e.dpi.uninstallFailed);
    case "dpi.bootNotChanged":
      return withValue("step", e.dpi.bootNotChanged);
    case "dpi.startFailed":
      return withValue("code", e.dpi.startFailed);
    case "dpi.stopFailed":
      return withValue("code", e.dpi.stopFailed);
    case "dpi.domainLimit":
      return withValue("max", e.dpi.domainLimit);
    case "dpi.busy":
    case "dpi.notInstalled":
    case "dpi.notRunning":
    case "dpi.serviceFileMissing":
    case "dpi.archiveMismatch":
    case "dpi.antivirus":
    case "dpi.userUnknown":
    case "dpi.denied":
    case "dpi.timeout":
    case "dpi.conflict":
    case "dpi.configNotWritten":
    case "dpi.listNotWritten":
    case "dpi.domainInvalid":
    case "dpi.domainBuiltin":
    case "dpi.domainProtected":
    case "dpi.profileInvalid":
    case "dpi.configInvalid":
    case "dpi.configUnreadable":
    case "dpi.autoListUnreadable":
    case "dpi.autoListNotSaved":
    case "dpi.dataDirUnsafe":
    case "dpi.driverMissing":
    case "dpi.driverOpenFailed":
    case "dpi.notElevated":
    case "dpi.driverBlocked":
    case "dpi.driverSignature":
    case "dpi.driverConflict":
    case "dpi.captureStopped":
    case "dpi.serviceFailed":
      // Texts without a value are named like their code.
      return e.dpi[coded.code.slice("dpi.".length) as PlainDpiText];
    case "hardware.installFailed":
      return withValue("step", e.hardware.installFailed);
    case "hardware.uninstallFailed":
      return withValue("step", e.hardware.uninstallFailed);
    case "hardware.bootNotChanged":
      return withValue("step", e.hardware.bootNotChanged);
    case "hardware.startFailed":
      return withValue("code", e.hardware.startFailed);
    case "hardware.stopFailed":
      return withValue("code", e.hardware.stopFailed);
    case "hardware.nameTooLong":
      return withValue("max", e.hardware.nameTooLong);
    case "hardware.setupBusy":
    case "hardware.notInstalled":
    case "hardware.notRunning":
    case "hardware.serviceFileMissing":
    case "hardware.downloadMismatch":
    case "hardware.antivirus":
    case "hardware.userUnknown":
    case "hardware.pawnioFailed":
    case "hardware.denied":
    case "hardware.timeout":
    case "hardware.unreachable":
    case "hardware.configNotWritten":
    case "hardware.profileFixed":
    case "hardware.configInvalid":
    case "hardware.configUnreadable":
    case "hardware.fileNotSaved":
    case "hardware.badRequest":
    case "hardware.unknownFan":
    case "hardware.unknownProfile":
    case "hardware.readOnlyFan":
    case "hardware.busy":
    case "hardware.tooHot":
    case "hardware.driverMissing":
    case "hardware.notElevated":
    case "hardware.driverOpenFailed":
    case "hardware.moduleMissing":
    case "hardware.moduleHash":
    case "hardware.moduleRejected":
    case "hardware.driverFailed":
    case "hardware.busBusy":
    case "hardware.noController":
    case "hardware.controllerFailed":
    case "hardware.foreignBackup":
    case "hardware.noBackup":
    case "hardware.alreadyFixed":
    case "hardware.serviceFailed":
    case "hardware.pipeFailed":
    case "hardware.critical":
    case "hardware.calibrationTooHot":
    case "hardware.sensorLost":
    case "hardware.fanStalled":
      return e.hardware[coded.code.slice("hardware.".length) as PlainHardwareText];
    case "catalogTool.unreachable":
    case "catalogTool.refused":
    case "catalogTool.siteChanged":
    case "catalogTool.signature":
    case "catalogTool.antivirus":
    case "catalogTool.needsApp":
    case "catalogTool.failed":
      return e.catalogTool[coded.code.slice("catalogTool.".length) as keyof CatalogToolTexts];
    case "watchSource.unreachable":
    case "watchSource.refused":
    case "watchSource.siteChanged":
    case "watchSource.signature":
    case "watchSource.antivirus":
    case "watchSource.needsApp":
    case "watchSource.failed":
      return e.watchSource[coded.code.slice("watchSource.".length) as keyof WatchSourceTexts];
    case "player.setupNeeded":
    case "player.unavailable":
    case "player.notReady":
    case "player.missing":
    case "player.inUse":
    case "player.signature":
    case "player.antivirus":
    case "player.needsApp":
    case "player.failed":
    case "player.engineBlocked":
    case "player.engineNetwork":
    case "player.engineFile":
    case "player.cannotPlay":
    case "player.settings":
      return e.player[coded.code.slice("player.".length) as keyof PlayerTexts];
    case "media.notReady":
    case "media.folderMissing":
    case "media.folderSystem":
      return e.media[coded.code.slice("media.".length) as keyof MediaTexts];
    case "clawdstage.notReady":
      return withValue("secs", e.clawdstage.notReady);
    case "clawdstage.busy":
    case "clawdstage.notInstalled":
    case "clawdstage.notAgreed":
    case "clawdstage.notRunning":
    case "clawdstage.downloadMismatch":
    case "clawdstage.antivirus":
    case "clawdstage.portTaken":
    case "clawdstage.startFailed":
    case "clawdstage.crashed":
    case "clawdstage.unreachable":
    case "clawdstage.stillClosing":
    case "clawdstage.hooksLeft":
    case "clawdstage.hooksNotChanged":
    case "clawdstage.consentNotSaved":
    case "clawdstage.nothingToHide":
    case "clawdstage.badApplicationId":
    case "clawdstage.badButton":
    case "clawdstage.refused":
    case "clawdstage.filesLeft":
    case "clawdstage.updateFailed":
      return e.clawdstage[coded.code.slice("clawdstage.".length) as PlainClawdstageText];
    default:
      return null;
  }
}

/** The text to show: the translated code, else Rust's own message. */
export function describeError(message: string, coded: ErrorCode | null | undefined, m: Messages): string {
  return (coded && codedText(coded, m)) ?? message;
}
