/**
 * "There is a newer ClawdStage", once per version (main window only). Rust
 * remembers what was told; the page asks when it opens and when Rust calls, so
 * nothing is lost while there is no page. The update itself is a button in
 * Settings → Dev Mode (`features/clawdstage`).
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { events, ipc } from "@/lib/tauri";
import { notify } from "./notices";
import { useUiStore } from "./ui-store";

/** The user pressed the button and does not know yet how it went. */
export const useClawdstageUpdate = create<{ running: boolean }>()(() => ({ running: false }));

let started = false;

export function ensureClawdstageNotice(): void {
  if (started) return;
  started = true;
  void events.onClawdstageUpdate(() => void tell());
  void tell();
}

async function tell(): Promise<void> {
  try {
    const version = await ipc.clawdstage.updateNotice();
    const ui = useUiStore.getState();
    // The button is before their eyes.
    if (version === null || (ui.settingsOpen && ui.settingsTab === "dev")) return;
    const t = getT().clawdstage.update;
    notify({ tone: "info", title: t.ready(version), message: t.readyHint, kind: "other", action: { label: t.show, run: () => ui.openSettings("dev", "clawdstage") } });
  } catch (e) {
    console.error("clawdstage: could not ask about an update", e);
  }
}
