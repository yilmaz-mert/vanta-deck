/**
 * App-wide navigation metadata: page ids, icons and menu groups. Pure
 * data — no components — so the sidebar, the command palette and pages can
 * all import it without cycles. Labels and search terms live in the
 * dictionary (`shell.pages`, `shell.groups`, `shell.keywords`). Settings is
 * not a page: it opens over one (`openSettings` in `ui-store.ts`).
 */
import {
  Boxes,
  Clapperboard,
  CloudUpload,
  Cpu,
  Gamepad2,
  Download,
  LayoutGrid,
  type LucideIcon,
  MonitorPlay,
  Radar,
  Wrench,
} from "lucide-react";

export type PageId =
  | "overview"
  | "library"
  | "cloud-save"
  | "catalog"
  | "downloads"
  | "media"
  | "watch-catalog"
  | "hardware"
  | "network"
  | "maintenance";

export interface NavItem {
  id: PageId;
  icon: LucideIcon;
}

export interface NavGroup {
  /** `top` stands above the labelled groups, without a label: what belongs to games and films alike. */
  id: "top" | "games" | "watching" | "system";
  items: readonly NavItem[];
}

export const NAV_GROUPS: readonly NavGroup[] = [
  {
    id: "top",
    items: [
      { id: "overview", icon: LayoutGrid },
      { id: "downloads", icon: Download },
    ],
  },
  {
    id: "games",
    items: [
      { id: "library", icon: Gamepad2 },
      { id: "cloud-save", icon: CloudUpload },
      { id: "catalog", icon: Boxes },
    ],
  },
  {
    id: "watching",
    items: [
      { id: "media", icon: Clapperboard },
      { id: "watch-catalog", icon: MonitorPlay },
    ],
  },
  {
    id: "system",
    items: [
      { id: "hardware", icon: Cpu },
      { id: "network", icon: Radar },
      { id: "maintenance", icon: Wrench },
    ],
  },
];

export const ALL_NAV_ITEMS: readonly NavItem[] = NAV_GROUPS.flatMap((g) => g.items);
