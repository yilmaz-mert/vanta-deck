/**
 * Cloud Save palette commands: back up everything, scan Drive, and
 * "Yedekle: <Ad>" for every game with known save locations. Imported for its
 * side effect by the main shell.
 */
import { CloudDownload, CloudUpload, HardDriveUpload } from "lucide-react";
import { backupAll, backupGame, scanRemote, useCloud } from "@/app/cloud";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";

registerCommandProvider("cloud-save", () => {
  const { status, games, jobs } = useCloud.getState();
  if (!status) return [];
  const t = getT().cloud;
  const GROUP = t.title;
  const c = t.commands;
  if (!status.connected) {
    return [
      {
        id: "cloud:connect",
        title: status.connectionLost ? c.reconnect : c.connect,
        group: GROUP,
        icon: CloudUpload,
        keywords: c.connectKeywords,
        perform: () => useUiStore.getState().navigate("cloud-save"),
      },
    ];
  }

  const perGame = (games ?? [])
    .filter((g) => !g.ignored && g.paths.length > 0 && !(g.gameId in jobs))
    .map((g) => ({
      id: `cloud:backup:${g.gameId}`,
      title: c.backup(g.title),
      group: GROUP,
      icon: HardDriveUpload,
      keywords: c.backupKeywords,
      whenEmpty: "hidden" as const,
      perform: () => backupGame({ gameId: g.gameId, title: g.title }),
    }));

  return [
    {
      id: "cloud:backup-all",
      title: c.backupAll,
      group: GROUP,
      icon: CloudUpload,
      keywords: c.backupAllKeywords,
      perform: () => void backupAll(),
    },
    {
      id: "cloud:scan",
      title: c.scan,
      group: GROUP,
      icon: CloudDownload,
      keywords: c.scanKeywords,
      perform: scanRemote,
    },
    ...perGame,
  ];
});
