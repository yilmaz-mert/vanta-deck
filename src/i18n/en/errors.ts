import type { Messages } from "../tr/index.ts";

export const errors: Messages["errors"] = {
  status: (status: number) => `The server responded with ${status}`,
  timeout: "The server did not respond in time",
  redirect: "Redirect refused (https and public addresses only)",
  connect: "Could not connect to the server",
  network: "Network error",
  tooLarge: (mb: number) => `The response exceeds the ${mb} MB limit`,
  cloudflare: "The source requires a Cloudflare browser check",
  verifyCancelled: "Source verification was cancelled: the verification window was closed",
  verifyTimeout: (secs: number) => `Source verification did not finish within ${secs} seconds`,
  metadataTimeout: (secs: number) => `Couldn't get the metadata within ${secs} seconds; nobody may be sharing it right now`,
  launchArgsControl: "Launch arguments can't contain line breaks or control characters",
  launchArgsQuote: "A quote in the launch arguments is never closed",
  launchArgsTooLong: (max) => `Launch arguments can be at most ${max} characters`,
  notesTooLong: (max) => `A note can be at most ${max} characters`,
};
