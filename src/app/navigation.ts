/**
 * App-wide navigation metadata: page ids, labels, icons, roadmap phase and
 * the copy for planned modules. Pure data — no components — so the sidebar,
 * the command palette and pages can all import it without cycles.
 */
import {
  CloudUpload,
  Gamepad2,
  LayoutGrid,
  type LucideIcon,
  Radar,
  Rss,
  Settings,
  Wrench,
} from "lucide-react";

export type PageId =
  | "overview"
  | "library"
  | "cloud-save"
  | "maintenance"
  | "torrent-feed"
  | "network-fan"
  | "settings";

export type Phase = 1 | 2 | 3;

export interface NavItem {
  id: PageId;
  label: string;
  icon: LucideIcon;
  /** Extra search terms for the command palette. */
  keywords: readonly string[];
}

export interface NavGroup {
  phase: Phase;
  status: "Aktif" | "Planlı";
  items: readonly NavItem[];
}

export const NAV_GROUPS: readonly NavGroup[] = [
  {
    phase: 1,
    status: "Aktif",
    items: [
      { id: "overview", label: "Genel Bakış", icon: LayoutGrid, keywords: ["dashboard", "ana sayfa", "overview"] },
      { id: "library", label: "Oyun Kütüphanesi", icon: Gamepad2, keywords: ["oyunlar", "games", "library"] },
      { id: "cloud-save", label: "Cloud Save", icon: CloudUpload, keywords: ["yedek", "google drive", "kayıt"] },
    ],
  },
  {
    phase: 2,
    status: "Planlı",
    items: [
      { id: "maintenance", label: "Bakım & Otomasyon", icon: Wrench, keywords: ["bağımlılık", "otomasyon", "temizlik"] },
      { id: "torrent-feed", label: "Torrent & Feed", icon: Rss, keywords: ["rqbit", "rss", "yama"] },
    ],
  },
  {
    phase: 3,
    status: "Planlı",
    items: [{ id: "network-fan", label: "Ağ (DPI/DNS) & Fan", icon: Radar, keywords: ["goodbyedpi", "dns", "fan", "sıcaklık"] }],
  },
];

export const SETTINGS_ITEM: NavItem = {
  id: "settings",
  label: "Ayarlar",
  icon: Settings,
  keywords: ["tercihler", "kısayollar", "settings"],
};

export const ALL_NAV_ITEMS: readonly NavItem[] = [...NAV_GROUPS.flatMap((g) => g.items), SETTINGS_ITEM];

export type PlannedPageId = "maintenance" | "torrent-feed" | "network-fan";

export function isPlannedPage(id: PageId): id is PlannedPageId {
  return id === "maintenance" || id === "torrent-feed" || id === "network-fan";
}

export interface PlannedModule {
  title: string;
  phase: Phase;
  summary: string;
  capabilities: readonly string[];
  architecture: readonly string[];
}

export const PLANNED_MODULES: Record<PlannedPageId, PlannedModule> = {
  maintenance: {
    title: "Bakım & Otomasyon",
    phase: 2,
    summary: "Sistemin çalışma zamanlarını güncel tutar, tekrar eden işleri kurallara bağlar.",
    capabilities: [
      "Visual C++, .NET ve DirectX çalışma zamanlarının eksik ya da eski olanlarını bulur.",
      "Geçici dosya ve önbellek temizliği için güvenli öneriler sunar.",
      "Olay ve eylem kuralları kurar: örneğin bir oyun kapandığında kayıtlarını yedekler.",
    ],
    architecture: [
      "Otomasyon motoru EventBus'taki olaylara abone olur, diğer modüllere doğrudan bağlanmaz.",
      "Yönetici yetkisi gereken adımlar Faz 3'teki Windows servisine devredilir.",
    ],
  },
  "torrent-feed": {
    title: "Torrent & Feed",
    phase: 2,
    summary: "İndirmeleri ve takip ettiğin kaynakları uygulamadan çıkmadan yönetir.",
    capabilities: [
      "rqbit tabanlı, uygulama içinde çalışan torrent istemcisi.",
      "RSS, Atom ve JSON Feed kaynakları için tek bir okuyucu.",
      "Kütüphanedeki oyunların yama notlarını takip eder.",
    ],
    architecture: [
      "rqbit bir Rust kütüphanesi olarak aynı süreçte çalışır, ayrı servis gerekmez.",
      "Feed yenileme arka planda zamanlanır, arayüzü bloklamaz.",
    ],
  },
  "network-fan": {
    title: "Ağ (DPI/DNS) & Fan",
    phase: 3,
    summary: "Yönetici yetkisi isteyen ağ ve donanım ayarlarını güvenli bir ayrımla yönetir.",
    capabilities: [
      "GoodbyeDPI ile DPI atlatma profilleri.",
      "Sistem DNS sunucusunu tek adımda değiştirme.",
      "LibreHardwareMonitorLib ile sıcaklık okuma ve fan eğrileri.",
    ],
    architecture: [
      "Yönetici yetkisi gereken her şey ayrı bir Windows servisinde çalışır; arayüz hiçbir zaman yönetici olmaz.",
      "Arayüz ile servis Named Pipe üzerinden dar ve sürümlü bir protokolle konuşur.",
      "Fan kontrolü, LibreHardwareMonitorLib kullanan bir C# sidecar olarak gelir.",
    ],
  },
};
