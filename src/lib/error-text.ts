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

/** `core::error::ErrorCode` */
export interface ErrorCode {
  code: string;
  params: Record<string, number>;
}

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
    case "launchArgs.control":
      return e.launchArgsControl;
    case "launchArgs.unclosedQuote":
      return e.launchArgsQuote;
    case "launchArgs.tooLong":
      return withValue("max", e.launchArgsTooLong);
    case "notes.tooLong":
      return withValue("max", e.notesTooLong);
    default:
      return null;
  }
}

/** The text to show: the translated code, else Rust's own message. */
export function describeError(message: string, coded: ErrorCode | null | undefined, m: Messages): string {
  return (coded && codedText(coded, m)) ?? message;
}
