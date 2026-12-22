/**
 * The right-click menu of the browser under the app (Back, Reload, Print...).
 * It stays where it copies or pastes: in a text field and on selected text.
 *
 * No React, no Tauri: `scripts/browser-menu.test.mjs` imports this file.
 */

/** Tick boxes, choices and sliders are `input`s too, but hold no text. */
export const TEXT_FIELD = 'textarea, input:not([type="checkbox"], [type="radio"], [type="range"])';

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

interface Click {
  clientX: number;
  clientY: number;
  /** `Element.closest`; anything else that was clicked is no text field. */
  target: unknown;
}

/** `selected`: where the selected text is on the screen, one box per line. */
export function keepsMenu({ clientX: x, clientY: y, target }: Click, selected: readonly Box[]): boolean {
  if (typeof target === "object" && target !== null && "closest" in target && typeof target.closest === "function" && target.closest(TEXT_FIELD)) {
    return true;
  }
  return selected.some((box) => x >= box.left && x <= box.right && y >= box.top && y <= box.bottom);
}

function selectedBoxes(): Box[] {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return [];
  return [...selection.getRangeAt(0).getClientRects()];
}

/** For the installed app; once per page. */
export function closeBrowserMenu(): void {
  window.addEventListener("contextmenu", (e) => {
    if (!keepsMenu(e, selectedBoxes())) e.preventDefault();
  });
}
