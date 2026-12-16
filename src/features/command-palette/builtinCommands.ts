/** Built-in palette commands: navigation and window/system actions. Imported for its side effect. */
import { AppWindow, EyeOff, PanelLeftClose, PanelLeftOpen, Power, Settings } from "lucide-react";
import { ALL_NAV_ITEMS } from "@/app/navigation";
import { useUiStore } from "@/app/ui-store";
import { getT } from "@/i18n";
import { ipc } from "@/lib/tauri";
import { registerCommandProvider } from "./commandRegistry";

registerCommandProvider("navigation", () => {
  const { shell: t, settings } = getT();
  const group = t.palette.groups.navigation;
  return [
    ...ALL_NAV_ITEMS.map((item) => ({
      id: `nav:${item.id}`,
      title: t.pages[item.id],
      group,
      icon: item.icon,
      keywords: t.keywords[item.id],
      perform: () => useUiStore.getState().navigate(item.id),
    })),
    {
      id: "nav:settings",
      title: settings.title,
      group,
      icon: Settings,
      keywords: t.keywords.settings,
      perform: () => useUiStore.getState().openSettings(),
    },
  ];
});

registerCommandProvider("window", () => {
  const { sidebarCollapsed, toggleSidebar } = useUiStore.getState();
  const t = getT().shell;
  const group = t.palette.groups.window;
  return [
    {
      id: "window:tray-widget",
      title: t.palette.toggleWidget,
      group,
      icon: AppWindow,
      keywords: t.palette.keywords.widget,
      perform: ipc.toggleTrayWidget,
    },
    {
      id: "window:hide-to-tray",
      title: t.hideToTray,
      group,
      icon: EyeOff,
      keywords: t.palette.keywords.hide,
      perform: ipc.hideMainWindow,
    },
    {
      id: "window:toggle-sidebar",
      title: sidebarCollapsed ? t.expandSidebar : t.collapseSidebar,
      group,
      icon: sidebarCollapsed ? PanelLeftOpen : PanelLeftClose,
      keywords: t.palette.keywords.sidebar,
      perform: toggleSidebar,
    },
    {
      id: "app:quit",
      title: t.palette.quit,
      group,
      icon: Power,
      keywords: t.palette.keywords.quit,
      perform: ipc.quitApp,
    },
  ];
});
