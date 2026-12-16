/**
 * App-wide navigation metadata: page ids, icons and roadmap phase. Pure
 * data — no components — so the sidebar, the command palette and pages can
 * all import it without cycles. Labels and search terms live in the
 * dictionary (`shell.pages`, `shell.keywords`).
 */
import {
  CloudUpload,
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
  | "maintenance"
  | "network-fan"
  | "settings";

export type Phase = 1 | 2 | 3;

export interface NavItem {
  id: PageId;
  icon: LucideIcon;
}

export interface NavGroup {
  phase: Phase;
  items: readonly NavItem[];
}

export const NAV_GROUPS: readonly NavGroup[] = [
  {
    phase: 1,
    items: [
      { id: "overview", icon: LayoutGrid },
      { id: "library", icon: Gamepad2 },
      { id: "cloud-save", icon: CloudUpload },
      { id: "catalog", icon: Newspaper },
      { id: "downloads", icon: Download },
    ],
  },
  { phase: 2, items: [{ id: "maintenance", icon: Wrench }] },
  { phase: 3, items: [{ id: "network-fan", icon: Radar }] },
];

export const SETTINGS_ITEM: NavItem = { id: "settings", icon: Settings };

export const ALL_NAV_ITEMS: readonly NavItem[] = [...NAV_GROUPS.flatMap((g) => g.items), SETTINGS_ITEM];
