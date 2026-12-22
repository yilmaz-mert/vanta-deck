/**
 * What the log gets when a page or a whole window could not be drawn. Rust
 * takes names and paths out of the message; here only the addresses of the
 * app's own scripts become file names, which say where it happened.
 *
 * No React, no Tauri: `scripts/page-failure.test.mjs` imports this file.
 */

/** `core::page_failure::PageFailure`. */
export interface PageFailure {
  /** The page's id; `null`: the whole window. */
  page: string | null;
  /** The error's class; empty when something else was thrown. */
  kind: string;
  message: string;
  /** `<script>:<line>:<column>`, where it was thrown. */
  at: string | null;
}

/** Enough for Rust, which cuts it again. */
const LONGEST = 500;
const SCRIPT_ADDRESS = /\bhttps?:\/\/[^\s)'"]*\/([\w.-]+\.(?:js|tsx?))(?:\?[^\s:)'"]*)?/g;
const PLACE = /([\w.-]+\.(?:js|tsx?)):(\d+):(\d+)/;

const shortened = (text: string): string => text.replace(SCRIPT_ADDRESS, "$1");

export function pageFailure(page: string | null, error: unknown): PageFailure {
  if (!(error instanceof Error)) return { page, kind: "", message: "", at: null };
  const message = shortened(error.message);
  // The stack repeats the message first.
  const place = PLACE.exec(shortened(error.stack ?? "").replace(message, ""));
  return { page, kind: error.name, message: message.slice(0, LONGEST), at: place ? place[0] : null };
}
