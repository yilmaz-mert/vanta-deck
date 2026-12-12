/** Built-in palette commands: navigation and window/system actions. Imported for its side effect. */
import { AppWindow, EyeOff, PanelLeftClose, PanelLeftOpen, Power } from "lucide-react";
import { ALL_NAV_ITEMS } from "@/app/navigation";
import { useUiStore } from "@/app/ui-store";
import { ipc } from "@/lib/tauri";
import { registerCommandProvider } from "./commandRegistry";

registerCommandProvider("navigation", () =>
  ALL_NAV_ITEMS.map((item) => ({
    id: `nav:${item.id}`,
    title: item.label,
    group: "Navigasyon",
    icon: item.icon,
    keywords: item.keywords,
    perform: () => useUiStore.getState().navigate(item.id),
  })),
);

registerCommandProvider("window", () => {
  const { sidebarCollapsed, toggleSidebar } = useUiStore.getState();
  return [
    {
      id: "window:tray-widget",
      title: "Mini widget'ı aç veya kapat",
      group: "Pencere & Sistem",
      icon: AppWindow,
      keywords: ["tepsi", "tray", "widget"],
      perform: ipc.toggleTrayWidget,
    },
    {
      id: "window:hide-to-tray",
      title: "Tepsiye gizle",
      group: "Pencere & Sistem",
      icon: EyeOff,
      keywords: ["gizle", "küçült", "tray"],
      perform: ipc.hideMainWindow,
    },
    {
      id: "window:toggle-sidebar",
      title: sidebarCollapsed ? "Sol menüyü genişlet" : "Sol menüyü daralt",
      group: "Pencere & Sistem",
      icon: sidebarCollapsed ? PanelLeftOpen : PanelLeftClose,
      keywords: ["sidebar", "menü", "kenar çubuğu"],
      perform: toggleSidebar,
    },
    {
      id: "app:quit",
      title: "Vanta Deck'ten çık",
      group: "Pencere & Sistem",
      icon: Power,
      keywords: ["kapat", "quit", "exit", "çıkış"],
      perform: ipc.quitApp,
    },
  ];
});
