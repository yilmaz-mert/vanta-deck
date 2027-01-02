/**
 * What the main window waits for before its first render. A window built after
 * deep sleep opens where the one before was: without that page's code it would
 * come early and then stand empty for 300 ms.
 */
import { wakeUp } from "@/app/deep-sleep";
import { openedOn, useUiStore } from "@/app/ui-store";
import { MainShell } from "./MainShell";
import { loadFirstPage } from "./views";

export async function openShell(): Promise<typeof MainShell> {
  wakeUp();
  const ui = useUiStore.getState();
  await loadFirstPage(ui.page, openedOn(ui) !== null);
  return MainShell;
}
