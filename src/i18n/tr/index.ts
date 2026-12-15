/**
 * Turkish — the source dictionary. Its shape is `Messages`: every other
 * language implements exactly this. One file per area.
 */
import { automation } from "./automation.ts";
import { catalog } from "./catalog.ts";
import { cloud } from "./cloud.ts";
import { common } from "./common.ts";
import { errors } from "./errors.ts";
import { feeds } from "./feeds.ts";
import { library } from "./library.ts";
import { maintenance } from "./maintenance.ts";
import { overview } from "./overview.ts";
import { settings } from "./settings.ts";
import { shell } from "./shell.ts";
import { torrent } from "./torrent.ts";
import { tray } from "./tray.ts";

export const tr = { common, settings, shell, torrent, library, feeds, catalog, cloud, overview, tray, automation, maintenance, errors };

export type Messages = typeof tr;
