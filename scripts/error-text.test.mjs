// Run with `pnpm test`: coded Rust failures are worded in the interface language (TR/EN).
import assert from "node:assert/strict";
import { test } from "node:test";
import { en } from "../src/i18n/en/index.ts";
import { setLocale } from "../src/i18n/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { codedText, describeError, readErrorCode } from "../src/lib/error-text.ts";

/** An IPC error exactly as Rust serializes it (`core::error`). */
const ipcError = (code, params, message) => ({ kind: "remote", message, code, params });

test("HTTP 403 and 404 in both languages", () => {
  const forbidden = readErrorCode(ipcError("net.status", { status: 403 }, "Sunucu 403 yanıtı verdi"));
  assert.equal(describeError("Sunucu 403 yanıtı verdi", forbidden, tr), "Sunucu 403 yanıtı verdi");
  assert.equal(describeError("Sunucu 403 yanıtı verdi", forbidden, en), "The server responded with 403");
  const missing = readErrorCode(ipcError("net.status", { status: 404 }, "Sunucu 404 yanıtı verdi"));
  assert.equal(describeError("x", missing, tr), "Sunucu 404 yanıtı verdi");
  assert.equal(describeError("x", missing, en), "The server responded with 404");
});

test("connection failure", () => {
  const coded = readErrorCode(ipcError("net.connect", {}, "Sunucuya bağlanılamadı"));
  assert.equal(describeError("Sunucuya bağlanılamadı", coded, tr), "Sunucuya bağlanılamadı");
  assert.equal(describeError("Sunucuya bağlanılamadı", coded, en), "Could not connect to the server");
});

test("a SteamGridDB that cannot be reached is not a wrong key", () => {
  for (const code of ["sgdb.unreachable", "sgdb.busy", "sgdb.keyNotStored"]) {
    assert.doesNotMatch(codedText({ code, params: {} }, tr), /tanımadı/);
    assert.doesNotMatch(codedText({ code, params: {} }, en), /know your key/);
  }
  assert.match(codedText({ code: "sgdb.keyRefused", params: {} }, tr), /anahtarını tanımadı/);
});

test("torrent metadata timeout keeps its seconds", () => {
  const update = { state: "failed", message: "Meta veri 25 saniyede alınamadı; şu an paylaşan kimse olmayabilir", code: "torrent.metadataTimeout", params: { secs: 25 } };
  assert.equal(describeError(update.message, readErrorCode(update), tr), "Meta veri 25 saniyede alınamadı; şu an paylaşan kimse olmayabilir");
  assert.equal(describeError(update.message, readErrorCode(update), en), "Couldn't get the metadata within 25 seconds; nobody may be sharing it right now");
});

test("Cloudflare challenge, verification cancelled and timed out", () => {
  assert.equal(codedText({ code: "net.cloudflare", params: {} }, en), "The source requires a Cloudflare browser check");
  assert.equal(codedText({ code: "net.cloudflare", params: {} }, tr), "Kaynak Cloudflare tarayıcı doğrulaması istiyor");
  const cancelled = { code: "verify.cancelled", params: {} };
  assert.equal(codedText(cancelled, en), "Source verification was cancelled: the verification window was closed");
  assert.equal(codedText(cancelled, tr), "Kaynak doğrulaması iptal edildi: doğrulama penceresi kapatıldı");
  const timedOut = { code: "verify.timeout", params: { secs: 90 } };
  assert.equal(codedText(timedOut, en), "Source verification did not finish within 90 seconds");
  assert.equal(codedText(timedOut, tr), "Kaynak doğrulaması 90 saniyede tamamlanmadı");
});

test("every code Rust sends has a text in both languages", () => {
  const codes = [
    ["net.status", { status: 500 }],
    ["net.timeout", {}],
    ["net.redirect", {}],
    ["net.connect", {}],
    ["net.other", {}],
    ["net.tooLarge", { mb: 32 }],
    ["net.cloudflare", {}],
    ["verify.cancelled", {}],
    ["verify.timeout", { secs: 90 }],
    ["torrent.metadataTimeout", { secs: 25 }],
    ["torrent.setupOpen", {}],
    ["torrent.partialLeft", { count: 3 }],
    ["torrent.partialOccupied", {}],
    ["torrent.holdsGame", {}],
    ["torrent.sharedFolder", {}],
    ["torrent.notFilm", {}],
    ["torrent.partOfDownload", {}],
    ["torrent.inUseSaves", {}],
    ["torrent.inUseWatching", {}],
    ["torrent.nothingToPlay", {}],
    ["uninstall.inUseWatching", {}],
    ...["setupNeeded", "unavailable", "notReady", "missing", "inUse", "signature", "antivirus", "needsApp", "failed", "engineBlocked", "engineNetwork", "engineFile", "cannotPlay", "settings"].map((code) => [`player.${code}`, {}]),
    ...["notReady", "folderMissing", "folderSystem"].map((code) => [`media.${code}`, {}]),
    ["torrent.driveMissing", {}],
    ["torrent.filesLeft", {}],
    ["torrent.filesKept", {}],
    ["torrent.notPaused", { count: 2 }],
    ["torrent.notResumed", { count: 1 }],
    ["cloud.clientMissing", {}],
    ["cloud.restoreCut", {}],
    // Connecting Google Drive (src-tauri/src/modules/cloud_save/consent.rs).
    ...["consentRefused", "driveNotTicked", "consentUnfinished", "consentOffline", "consentNotStored", "clientRejected", "browserNotOpened", "consentOpen", "consentNotWaiting"].map((c) => [`cloud.${c}`, {}]),
    ["cloud.consentTimeout", { minutes: 5 }],
    // src-tauri/src/modules/catalog/tool/model.rs
    ...["unreachable", "refused", "siteChanged", "signature", "antivirus", "needsApp", "failed"].map((c) => [`catalogTool.${c}`, {}]),
    // src-tauri/src/modules/watch_catalog/source.rs
    ...["unreachable", "refused", "siteChanged", "signature", "antivirus", "needsApp", "failed"].map((c) => [`watchSource.${c}`, {}]),
    // src-tauri/src/modules/clawdstage/model.rs
    ...["busy", "notInstalled", "notAgreed", "notRunning", "downloadMismatch", "antivirus", "portTaken", "startFailed", "crashed", "unreachable", "stillClosing", "hooksLeft", "hooksNotChanged", "consentNotSaved", "nothingToHide", "badApplicationId", "badButton", "refused", "filesLeft", "updateFailed"].map((c) => [`clawdstage.${c}`, {}]),
    ["clawdstage.notReady", { secs: 30 }],
    ["library.ignoreInvalid", {}],
    ["library.ignoreHoldsGames", {}],
    ["library.copiesChanged", {}],
    ...["running", "busy", "inProgress", "steam", "xbox", "sourceMissing", "sourceLink", "sourceShared", "sharedWithGame", "insideOtherGame", "inUse", "targetInvalid"].map((c) => [`move.${c}`, {}]),
    ...["targetSystem", "targetSteam", "sameFolder", "overlap", "targetExists", "spaceUnknown", "cancelled", "verifyFailed", "recordChanged"].map((c) => [`move.${c}`, {}]),
    ["move.noSpace", { needed: 10, free: 5 }],
    ...["running", "runningInside", "busy", "inProgress", "steam", "link", "shared", "sharedWithGame", "insideOtherGame", "holdsDownload", "inUseDownload", "inUseSharing", "inUseInstall", "inUseSaves", "changed", "driveMissing", "unchecked"].map((c) => [`uninstall.${c}`, {}]),
    ["move.io", { os: 32 }],
    ...["busy", "adapterGone", "ipv4", "ipv6", "template", "read", "notApplied", "noAutomatic"].map((c) => [`dns.${c}`, {}]),
    ["dns.failed", { step: 12 }],
    ...["busy", "notInstalled", "notRunning", "serviceFileMissing", "archiveMismatch", "antivirus", "userUnknown", "denied", "timeout", "conflict"].map((c) => [`dpi.${c}`, {}]),
    ...["configNotWritten", "listNotWritten", "domainInvalid", "domainBuiltin", "domainProtected", "profileInvalid"].map((c) => [`dpi.${c}`, {}]),
    // What the service itself reports (crates/vanta-dpi-service/src/error.rs).
    ...["configInvalid", "configUnreadable", "autoListUnreadable", "autoListNotSaved", "dataDirUnsafe", "driverMissing", "driverOpenFailed"].map((c) => [`dpi.${c}`, {}]),
    ...["notElevated", "driverBlocked", "driverSignature", "driverConflict", "captureStopped", "serviceFailed"].map((c) => [`dpi.${c}`, {}]),
    ...["installFailed", "uninstallFailed", "bootNotChanged"].map((c) => [`dpi.${c}`, { step: 12 }]),
    ["dpi.startFailed", { code: 5 }],
    ["dpi.stopFailed", { code: 5 }],
    ["dpi.domainLimit", { max: 500 }],
    ...["setupBusy", "notInstalled", "notRunning", "serviceFileMissing", "downloadMismatch", "antivirus", "userUnknown", "pawnioFailed", "denied"].map((c) => [`hardware.${c}`, {}]),
    ...["timeout", "unreachable", "configNotWritten", "profileFixed"].map((c) => [`hardware.${c}`, {}]),
    ["hardware.installFailed", { step: 16 }],
    ["hardware.uninstallFailed", { step: 18 }],
    ["hardware.startFailed", { code: 5 }],
    ["hardware.bootNotChanged", { step: 3 }],
    ["hardware.stopFailed", { code: 5 }],
    ["hardware.nameTooLong", { max: 40 }],
    // What the service itself reports (crates/vanta-hw-service/src/error.rs and its engine's warnings).
    ...["configInvalid", "configUnreadable", "fileNotSaved", "badRequest", "unknownFan", "unknownProfile", "readOnlyFan", "busy", "tooHot"].map((c) => [`hardware.${c}`, {}]),
    ...["driverMissing", "notElevated", "driverOpenFailed", "moduleMissing", "moduleHash", "moduleRejected", "driverFailed", "busBusy"].map((c) => [`hardware.${c}`, {}]),
    ...["noController", "controllerFailed", "foreignBackup", "noBackup", "alreadyFixed", "serviceFailed", "pipeFailed"].map((c) => [`hardware.${c}`, {}]),
    ...["critical", "calibrationTooHot", "sensorLost", "fanStalled"].map((c) => [`hardware.${c}`, {}]),
  ];
  for (const [code, params] of codes) {
    for (const m of [tr, en]) assert.equal(typeof codedText({ code, params }, m), "string", code);
  }
});

test("moving a game: Steam's own way and the space it needs", () => {
  assert.equal(codedText({ code: "move.steam", params: {} }, tr), "Steam oyunlarını Steam > Ayarlar > Depolama'dan taşı.");
  assert.equal(codedText({ code: "move.steam", params: {} }, en), "Move Steam games in Steam > Settings > Storage.");
  const gb = 1024 ** 3;
  const space = { code: "move.noSpace", params: { needed: 60.5 * gb, free: 12 * gb } };
  assert.equal(codedText(space, tr), "Hedef sürücüde yeterli yer yok: 60,5 GB gerekiyor, 12,0 GB boş.");
  // The numbers inside follow the language the interface is in.
  setLocale("en");
  try {
    assert.equal(codedText(space, en), "Not enough room on the destination drive: 60.5 GB needed, 12.0 GB free.");
  } finally {
    setLocale("tr");
  }
  assert.equal(codedText({ code: "move.noSpace", params: { needed: 1 } }, en), null, "half the values say nothing");
});

test("an unknown code, a missing value or no code falls back to Rust's message", () => {
  assert.equal(describeError("Eski metin", { code: "net.someday", params: {} }, en), "Eski metin");
  assert.equal(describeError("Sunucu 403 yanıtı verdi", { code: "net.status", params: {} }, en), "Sunucu 403 yanıtı verdi");
  assert.equal(describeError("Oyun bulunamadı", readErrorCode({ kind: "notFound", message: "Oyun bulunamadı" }), en), "Oyun bulunamadı");
  assert.equal(describeError("x", null, en), "x");
});

test("readErrorCode keeps only numeric values", () => {
  assert.deepEqual(readErrorCode({ code: "net.status", params: { status: 403, bad: "403", nan: Number.NaN } }), { code: "net.status", params: { status: 403 } });
  assert.deepEqual(readErrorCode({ code: "net.connect" }), { code: "net.connect", params: {} });
  assert.equal(readErrorCode({ code: 3 }), null);
  assert.equal(readErrorCode(null), null);
});
