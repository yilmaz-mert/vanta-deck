/**
 * Cloud Save palette commands: back up everything, scan Drive, and
 * "Yedekle: <Ad>" for every game with known save locations. Imported for its
 * side effect by the main shell.
 */
import { CloudDownload, CloudUpload, HardDriveUpload } from "lucide-react";
import { backupAll, backupGame, scanRemote, useCloud } from "@/app/cloud";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";

const GROUP = "Cloud Save";

registerCommandProvider("cloud-save", () => {
  const { status, games, jobs } = useCloud.getState();
  if (!status) return [];
  if (!status.connected) {
    return [
      {
        id: "cloud:connect",
        title: "Google Drive'ı bağla",
        group: GROUP,
        icon: CloudUpload,
        keywords: ["bulut", "drive", "yedek", "google"],
        perform: () => useUiStore.getState().navigate("cloud-save"),
      },
    ];
  }

  const perGame = (games ?? [])
    .filter((g) => !g.ignored && g.paths.length > 0 && !(g.gameId in jobs))
    .map((g) => ({
      id: `cloud:backup:${g.gameId}`,
      title: `Yedekle: ${g.title}`,
      group: GROUP,
      icon: HardDriveUpload,
      keywords: ["yedek", "kayıt", "save", "drive"],
      perform: () => backupGame({ gameId: g.gameId, title: g.title }),
    }));

  return [
    {
      id: "cloud:backup-all",
      title: "Tüm oyunları yedekle",
      group: GROUP,
      icon: CloudUpload,
      keywords: ["yedek", "bulut", "drive", "save", "backup"],
      perform: backupAll,
    },
    {
      id: "cloud:scan",
      title: "Buluttan tara",
      group: GROUP,
      icon: CloudDownload,
      keywords: ["drive", "geri yükle", "format", "bul"],
      perform: scanRemote,
    },
    ...perGame,
  ];
});
