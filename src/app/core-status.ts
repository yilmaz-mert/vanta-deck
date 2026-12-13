/**
 * Snapshot of `app_info` + `core_status`, shared by every component of a
 * window. Call `ensureCoreStatus()` once at the window root; call `refresh()`
 * when the data may have changed (e.g. the tray widget regaining focus).
 */
import { create } from "zustand";
import type { StatusTone } from "@/components/ui/status-dot";
import { type AppInfo, type CoreStatus, errorMessage, ipc } from "@/lib/tauri";
import { notify } from "./notices";

export type CoreSnapshot =
  | { state: "loading" }
  | { state: "ready"; info: AppInfo; core: CoreStatus }
  /** Not running inside Tauri (browser preview) or the backend failed. */
  | { state: "offline"; reason: string };

interface CoreStatusState {
  snapshot: CoreSnapshot;
  refresh: () => Promise<void>;
}

/** Keys of the global palette shortcut; mirrors `core::shell::PALETTE_SHORTCUT_LABEL`. */
export const PALETTE_GLOBAL_KEYS = ["Alt", "Shift", "V"] as const;

// Only the latest refresh may write: a slow earlier response must not overwrite a newer one.
let latestRequest = 0;

export const useCoreStatus = create<CoreStatusState>()((set) => ({
  snapshot: { state: "loading" },
  refresh: async () => {
    const request = ++latestRequest;
    try {
      const [info, core] = await Promise.all([ipc.appInfo(), ipc.coreStatus()]);
      if (request === latestRequest) set({ snapshot: { state: "ready", info, core } });
    } catch (err) {
      if (request === latestRequest) {
        set({ snapshot: { state: "offline", reason: err instanceof Error ? err.message : String(err) } });
      }
    }
  },
}));

export interface StatusCopy {
  tone: StatusTone;
  label: string;
  description: string;
}

/** User-facing state of the global `Alt+Shift+V` shortcut. */
export function describeGlobalShortcut(snapshot: CoreSnapshot): StatusCopy {
  switch (snapshot.state) {
    case "ready":
      return snapshot.core.globalShortcut.registered
        ? { tone: "ok", label: "Etkin", description: "Vanta Deck gizliyken bile komut paletini açar." }
        : {
            tone: "warn",
            label: "Kullanılamıyor",
            description: "Bu tuş birleşimini başka bir uygulama kullanıyor. O uygulamayı kapatıp Vanta Deck'i yeniden başlat.",
          };
    case "loading":
      return { tone: "idle", label: "Denetleniyor", description: "Kısayolun durumu alınıyor." };
    case "offline":
      return { tone: "idle", label: "Önizlemede yok", description: "Global kısayol yalnızca masaüstü uygulamasında çalışır." };
  }
}

let started = false;

/** Idempotent first load for the current window. */
export function ensureCoreStatus(): void {
  if (started) return;
  started = true;
  void useCoreStatus.getState().refresh();
}

/** Opens the app data folder in Explorer. */
export function openDataDir(): void {
  ipc.openDataDir().catch((e: unknown) => notify({ tone: "error", title: "Klasör açılamadı", message: errorMessage(e) }));
}
