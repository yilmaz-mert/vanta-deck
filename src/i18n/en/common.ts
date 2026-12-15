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
  copied: "Copied",
  copyPath: "Copy path",
  openInExplorer: "Open in Explorer",
  image: "Image",
  perSecond: "s",
  now: "now",
  seconds: (n: number) => `${n} s`,
  percent: (value) => `${value}%`,
  density: { comfortable: "Comfortable", compact: "Compact" },
};
