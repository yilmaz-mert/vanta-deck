/**
 * Turkish — the source dictionary. Its shape is `Messages`: every other
 * language implements exactly this. One file per area.
 */
import { automation } from "./automation.ts";
import { catalog } from "./catalog.ts";
import { clawdstage } from "./clawdstage.ts";
import { cloud } from "./cloud.ts";
import { common } from "./common.ts";
import { errors } from "./errors.ts";
import { gameMode } from "./gameMode.ts";
import { hardware } from "./hardware.ts";
import { library } from "./library.ts";
import { maintenance } from "./maintenance.ts";
import { media } from "./media.ts";
import { network } from "./network.ts";
import { overview } from "./overview.ts";
import { player } from "./player.ts";
import { remove } from "./remove.ts";
import { settings } from "./settings.ts";
import { shell } from "./shell.ts";
import { torrent } from "./torrent.ts";
import { tray } from "./tray.ts";
import { watchCatalog } from "./watch-catalog.ts";

export const tr = { common, settings, shell, torrent, library, media, watchCatalog, player, remove, catalog, clawdstage, cloud, overview, tray, automation, maintenance, network, hardware, gameMode, errors };

export type Messages = typeof tr;
