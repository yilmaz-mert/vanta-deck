import { motion } from "framer-motion";
import { useEffect, useState } from "react";
import { Kbd } from "@/components/ui/kbd";
import { type AppInfo, ipc } from "@/lib/tauri";
import { LogoMark } from "./TitleBar";

type InfoState = { status: "loading" } | { status: "ready"; info: AppInfo } | { status: "offline" };

/** Step 0 placeholder: proves the shell, tokens, fonts and typed IPC are wired. */
export function ReadyScreen() {
  const [state, setState] = useState<InfoState>({ status: "loading" });

  useEffect(() => {
    let cancelled = false;
    ipc
      .appInfo()
      .then((info) => !cancelled && setState({ status: "ready", info }))
      .catch(() => !cancelled && setState({ status: "offline" }));
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <main className="relative grid flex-1 place-items-center overflow-hidden">
      {/* Ambient glow — later driven by the focused game's cover colour via --ambient. */}
      <div
        aria-hidden
        className="pointer-events-none absolute left-1/2 top-1/2 size-[640px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-ambient blur-[120px]"
      />

      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.5, ease: [0.22, 1, 0.36, 1] }}
        className="relative flex flex-col items-center gap-6 text-center"
      >
        <div className="grid size-16 place-items-center rounded-2xl border border-hairline bg-surface">
          <LogoMark className="size-8" />
        </div>

        <div className="space-y-2">
          <h1 className="text-3xl font-semibold tracking-tight">
            Vanta Deck <span className="text-faint">—</span> Ready
          </h1>
          <StatusLine state={state} />
        </div>

        <p className="flex items-center gap-1.5 text-xs text-faint">
          <Kbd>Ctrl</Kbd>
          <Kbd>K</Kbd>
          <span className="ml-1">komut paleti · yakında</span>
        </p>
      </motion.section>
    </main>
  );
}

function StatusLine({ state }: { state: InfoState }) {
  const dot =
    state.status === "ready" ? "bg-brand-alt" : state.status === "offline" ? "bg-amber-400" : "bg-faint";
  const label =
    state.status === "ready"
      ? `v${state.info.version}`
      : state.status === "offline"
        ? "tarayıcı önizlemesi · IPC yok"
        : "başlatılıyor…";

  return (
    <p className="flex items-center justify-center gap-2 text-sm text-muted-foreground">
      <span className={`size-1.5 rounded-full ${dot}`} aria-hidden />
      <span className="numeric">{label}</span>
      {state.status === "ready" && (
        <span className="numeric max-w-[420px] truncate text-faint" title={state.info.dataDir}>
          · {state.info.dataDir}
        </span>
      )}
    </p>
  );
}
