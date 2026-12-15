/**
 * App-wide navigation metadata: page ids, icons and roadmap phase. Pure
 * data — no components — so the sidebar, the command palette and pages can
 * all import it without cycles. Labels, search terms and the planned
 * modules' copy live in the dictionary (`shell.pages`, `shell.keywords`,
 * `shell.planned`).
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
  status: "active" | "planned";
  items: readonly NavItem[];
}

export const NAV_GROUPS: readonly NavGroup[] = [
  {
    phase: 1,
    status: "active",
    items: [
      { id: "overview", icon: LayoutGrid },
      { id: "library", icon: Gamepad2 },
      { id: "cloud-save", icon: CloudUpload },
      { id: "catalog", icon: Newspaper },
      { id: "downloads", icon: Download },
    ],
  },
  { phase: 2, status: "active", items: [{ id: "maintenance", icon: Wrench }] },
  { phase: 3, status: "planned", items: [{ id: "network-fan", icon: Radar }] },
];

export const SETTINGS_ITEM: NavItem = { id: "settings", icon: Settings };

export const ALL_NAV_ITEMS: readonly NavItem[] = [...NAV_GROUPS.flatMap((g) => g.items), SETTINGS_ITEM];

export type PlannedPageId = "network-fan";

export function isPlannedPage(id: PageId): id is PlannedPageId {
  return id === "network-fan";
}

/** The roadmap phase of each planned module (its copy: `shell.planned.modules`). */
export const PLANNED_PHASES: Record<PlannedPageId, Phase> = { "network-fan": 3 };
