// Run with `pnpm test`: the pure rules of games from other stores and their save folders (Step 16 F1 + F9).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  awaitedFrom,
  effectiveFilter,
  filterByStore,
  findGroups,
  initialPicks,
  shortSavePath,
  shownStoreId,
  sourceName,
  sourceShort,
  startsThroughStore,
  storeSaveOf,
  storeSaveOfPaths,
  storeSources,
} from "../src/lib/stores.ts";

const game = (store, over = {}) => ({ store, storeId: null, launchViaSteam: false, launchViaStore: false, steamAppId: null, ...over });

test("the grid shows one store, the games of none, or all", () => {
  const games = [game("steam"), game("epic"), game(null), game("steam")];
  assert.equal(filterByStore(games, "all").length, 4);
  assert.equal(filterByStore(games, "steam").length, 2);
  assert.deepEqual(filterByStore(games, "other"), [games[2]]);
  assert.equal(filterByStore(games, "xbox").length, 0);
});

test("the store menu lists only sources with a game, and only when there are two", () => {
  assert.deepEqual(storeSources([game("steam"), game("steam")]), [], "one source: no menu");
  assert.deepEqual(storeSources([]), []);
  assert.deepEqual(
    storeSources([game(null), game("xbox"), game("steam"), game("steam")]).map((s) => [s.key, s.count]),
    [["all", 4], ["steam", 2], ["xbox", 1], ["other", 1]],
  );
  const sources = storeSources([game("steam"), game(null)]);
  assert.equal(effectiveFilter("steam", sources), "steam");
  assert.equal(effectiveFilter("epic", sources), "all", "a store with no game left shows everything");
  assert.equal(effectiveFilter("steam", []), "all");
});

test("who starts a game", () => {
  assert.equal(startsThroughStore(game("steam", { launchViaSteam: true, steamAppId: 620 })), true);
  assert.equal(startsThroughStore(game("steam", { launchViaSteam: true })), false, "no app id yet: the exe");
  assert.equal(startsThroughStore(game("epic", { launchViaStore: true })), true);
  assert.equal(startsThroughStore(game("gog", { launchViaStore: true })), false, "GOG has no switch");
  assert.equal(startsThroughStore(game("xbox")), true, "Xbox: always Windows");
  assert.equal(startsThroughStore(game(null, { launchViaStore: true })), false);
});

test("whom an awaited game is waited from", () => {
  assert.equal(awaitedFrom(game("steam", { launchViaSteam: true, steamAppId: 620 })), "Steam");
  assert.equal(awaitedFrom(game("ubisoft", { launchViaStore: true })), "Ubisoft");
  assert.equal(awaitedFrom(game("xbox")), "Xbox");
  assert.equal(awaitedFrom(game("steam", { steamAppId: 620 })), null, "its exe, as administrator: not Steam");
  assert.equal(awaitedFrom(game(null)), null);
});

test("where a copy is from, as a name and as the mark under a card", () => {
  const all = ["steam", "epic", "gog", "ubisoft", "xbox", "fitgirl", "dodi", "elamigos", "kaos", "other"];
  assert.deepEqual(all.map((s) => sourceName(s, "Diğer")), ["Steam", "Epic Games", "GOG", "Ubisoft Connect", "Xbox", "FitGirl", "DODI", "ElAmigos", "KaOs", "Diğer"]);
  assert.deepEqual(all.map((s) => sourceShort(s, "DİĞER")), ["STEAM", "EPIC", "GOG", "UBISOFT", "XBOX", "FITGIRL", "DODI", "ELAMIGOS", "KAOS", "DİĞER"]);
});

test("only numeric store ids are shown", () => {
  assert.equal(shownStoreId({ storeId: "1086940" }), "1086940");
  assert.equal(shownStoreId({ storeId: "a1b2:4f2a:Iris" }), null);
  assert.equal(shownStoreId({ storeId: "Microsoft.Ara_8wekyb3d8bbwe!Game" }), null);
  assert.equal(shownStoreId({ storeId: null }), null);
});

test("the preview groups new games by store and keeps the quiet stores apart", () => {
  const find = {
    stores: [
      { store: "steam", state: "found", found: 4, inLibrary: 4 },
      { store: "epic", state: "found", found: 3, inLibrary: 1 },
      { store: "gog", state: "notInstalled", found: 0, inLibrary: 0 },
      { store: "xbox", state: "found", found: 1, inLibrary: 0 },
    ],
    games: [
      { store: "xbox", storeId: "X_8wekyb3d8bbwe!Game", title: "Ara", installDir: "D:\\XboxGames\\Ara", exeName: "Ara.exe", sizeBytes: null },
      { store: "epic", storeId: "a:b:c", title: "Control", installDir: "D:\\Epic\\Control", exeName: "Control.exe", sizeBytes: 1 },
      { store: "epic", storeId: "a:b:d", title: "No Exe", installDir: "D:\\Epic\\NoExe", exeName: null, sizeBytes: null },
    ],
  };
  const { groups, quiet } = findGroups(find);
  assert.deepEqual(groups.map((g) => [g.store, g.games.length, g.state?.inLibrary]), [["epic", 2, 1], ["xbox", 1, 0]]);
  assert.deepEqual(quiet.map((s) => s.store), ["steam", "gog"]);
  assert.deepEqual([...initialPicks(find)].sort(), ["epic:a:b:c", "xbox:X_8wekyb3d8bbwe!Game"], "a game without an exe is not ticked");
});

test("a save in a store's own folder is told apart", () => {
  assert.equal(storeSaveOf("<root:steam>/userdata/*/620/remote"), "steam");
  assert.equal(storeSaveOf("<root:ubisoft>/savegames/*/13504"), "ubisoft");
  assert.equal(storeSaveOf("%LOCALAPPDATA%/Packages/Microsoft.Hibiki_8wekyb3d8bbwe/SystemAppData/wgs/*"), "xbox");
  assert.equal(storeSaveOf("%APPDATA%/Team Cherry/Hollow Knight"), null);
  assert.equal(storeSaveOf("<install_dir>/save"), null);
  assert.equal(storeSaveOfPaths([{ template: "%APPDATA%/X" }, { template: "<root:steam>/userdata/*/7/remote" }]), "steam");
  assert.equal(storeSaveOfPaths([]), null);
});

test("a store save folder is shown short, the store first and the account hidden", () => {
  assert.equal(shortSavePath("<root:steam>/userdata/*/620/remote"), "Steam\\userdata\\*\\620\\remote");
  assert.equal(shortSavePath("<root:steam>/userdata/10000001/620/remote"), "Steam\\userdata\\*\\620\\remote", "an account picked by hand is hidden too");
  assert.equal(shortSavePath("<root:ubisoft>/savegames/*/13504"), "Ubisoft Connect\\savegames\\*\\13504");
  assert.equal(shortSavePath("%LOCALAPPDATA%/Packages/Microsoft.Hibiki_8wekyb3d8bbwe/SystemAppData/wgs/*"), "Xbox\\Microsoft.Hibiki\\wgs");
  assert.equal(shortSavePath("%APPDATA%/Team Cherry/Hollow Knight"), null);
});
