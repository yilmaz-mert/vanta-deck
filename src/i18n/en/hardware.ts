import type { Messages } from "../tr/index.ts";

export const hardware: Messages["hardware"] = {
  description: "Temperatures and fan control. Vanta Deck never runs as administrator; only a separate service touches the hardware.",
  intro: {
    title: "Fan control",
    summary: "Reads temperatures and runs your fans on the curve you pick.",
    points: [
      "Only the signed PawnIO driver touches the hardware.",
      "Failsafe: if the service stops, the fans go back to the BIOS's own setting.",
      "Runs in a separate service; this window never gets administrator rights.",
    ],
    later: "Coming in a later version.",
  },
};
