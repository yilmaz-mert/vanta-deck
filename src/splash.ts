/**
 * Entry of the `splash` window (`splash.html`): its own small page that renders
 * nothing with React, so it is drawn while `main` is still loading behind it.
 * Rust (`core::splash`) decides when it ends; this page only says that its
 * first frame is there and that the animation has played.
 */
import { prepareCard, wantsNoMotion } from "@/features/splash/splash-card";
import { closeBrowserMenu } from "@/lib/browser-menu";
import { paintAccent, readAccent } from "@/lib/palette";
import { events, ipc } from "@/lib/tauri";
import "./index.css";
import "./splash.css";

const root = document.documentElement;
if (import.meta.env.PROD) closeBrowserMenu();

async function play(): Promise<void> {
  if (wantsNoMotion()) {
    await ipc.splash.done();
    return;
  }
  const given = window.__VANTA_APPEARANCE__;
  const look: Record<string, unknown> = typeof given === "object" && given !== null ? { ...given } : {};
  const dark = getComputedStyle(root).colorScheme !== "light";
  paintAccent(root, readAccent(dark ? look.accentDark : look.accentLight, dark ? "dark" : "light"), dark);

  const card = await prepareCard(document.body, look.splashFinish === "wet" ? "wet" : "absorb");
  await events.onSplashOver(card.leave);
  await ipc.splash.show();
  card.play(() => void ipc.splash.done().catch(() => {}));
}

// Whatever goes wrong here must not keep the app waiting.
play().catch((e: unknown) => {
  console.error("splash failed", e);
  void ipc.splash.done().catch(() => {});
});
