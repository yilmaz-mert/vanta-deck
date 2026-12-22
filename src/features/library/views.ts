/** The library's own warm views (`lib/warm-view.tsx`); the shell loads them ahead (`features/shell/views.ts`). */
import { warmView } from "@/lib/warm-view";

export const GameDetailView = warmView(() => import("./GameDetailView").then((m) => m.GameDetailView));
export const EditGameDialog = warmView(() => import("./EditGameDialog").then((m) => m.EditGameDialog));
export const MoveGameDialog = warmView(() => import("./MoveGameDialog").then((m) => m.MoveGameDialog));
