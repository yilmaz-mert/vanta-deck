/**
 * App-wide navigation metadata: page ids, icons and menu groups. Pure
 * data — no components — so the sidebar, the command palette and pages can
 * all import it without cycles. Labels and search terms live in the
 * dictionary (`shell.pages`, `shell.groups`, `shell.keywords`).
 */
import {
  CloudUpload,
  Cpu,
  Gamepad2,
  Download,
  LayoutGrid,
  type LucideIcon,
  Newspaper,
  Radar,
  Settings,
  Wrench,
} from "lucide-react";

export type PageId =
  | "overview"
  | "library"
  | "cloud-save"
  | "catalog"
  | "downloads"
  | "hardware"
  | "network"
  | "maintenance"
  | "settings";

export interface NavItem {
  id: PageId;
  icon: LucideIcon;
}

export interface NavGroup {
  /** `top` stands alone above the labelled groups and shows no label. */
  id: "top" | "games" | "system";
  items: readonly NavItem[];
}

export const NAV_GROUPS: readonly NavGroup[] = [
  { id: "top", items: [{ id: "overview", icon: LayoutGrid }] },
  {
    id: "games",
    items: [
      { id: "library", icon: Gamepad2 },
      { id: "cloud-save", icon: CloudUpload },
      { id: "catalog", icon: Newspaper },
      { id: "downloads", icon: Download },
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

export const SETTINGS_ITEM: NavItem = { id: "settings", icon: Settings };

export const ALL_NAV_ITEMS: readonly NavItem[] = [...NAV_GROUPS.flatMap((g) => g.items), SETTINGS_ITEM];
