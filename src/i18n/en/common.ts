import type { Messages } from "../tr/index.ts";

export const common: Messages["common"] = {
  close: "Close",
  dismissNotice: "Dismiss notification",
  cancel: "Cancel",
  save: "Save",
  back: "Back",
  change: "Change",
  apply: "Apply",
  retry: "Try again",
  clearSearch: "Clear search",
  copied: "Copied",
  copyPath: "Copy path",
  openInExplorer: "Open in Explorer",
  image: "Image",
  perSecond: "s",
  now: "now",
  seconds: (n: number) => `${n} s`,
  minutes: (n: number) => `${n} min`,
  percent: (value) => `${value}%`,
};
