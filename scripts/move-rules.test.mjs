// Run with `pnpm test`: the pure rules of moving a game to another drive.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  canCancelMove,
  destinationOf,
  driveFor,
  innerFolder,
  isSteamManaged,
  missingSpace,
  moveBlock,
  moveRatio,
  SPACE_MARGIN,
  storeRecordLeftBehind,
  storeStillLists,
} from "../src/features/library/move-rules.ts";

const game = (over = {}) => ({ id: "g", installDir: "D:\\Games\\Hades", steamAppId: null, ...over });
const idle = { running: false, movingId: null };

test("Steam games are left to Steam, by app id or by folder", () => {
  assert.equal(isSteamManaged(game()), false);
  assert.equal(isSteamManaged(game({ steamAppId: 1145360 })), true);
  assert.equal(isSteamManaged(game({ installDir: "D:\\SteamLibrary\\steamapps\\common\\Hades" })), true);
  assert.equal(isSteamManaged(game({ installDir: "C:/Steam/SteamApps/Common/Hades/x64" })), true);
  assert.equal(isSteamManaged(game({ installDir: "D:\\Games\\common\\Hades" })), false);
});

test("what keeps a game from being moved", () => {
  assert.equal(moveBlock(game(), idle), null);
  assert.equal(moveBlock(game({ steamAppId: 1 }), { ...idle, running: true }), "steam", "the reason that will not go away comes first");
  assert.equal(moveBlock(game(), { ...idle, running: true }), "running");
  assert.equal(moveBlock(game({ store: "xbox" }), { ...idle, running: true }), "xbox", "Windows moves an Xbox package");
  assert.equal(moveBlock(game({ store: "epic" }), idle), null, "other stores' games move like any folder");
  assert.equal(moveBlock(game(), { ...idle, folderMissing: true }), "noFolder");
  assert.equal(moveBlock(game(), { ...idle, movingId: "other" }), "busy", "one move at a time");
  assert.equal(moveBlock(game(), { ...idle, movingId: "g" }), null, "its own button reopens the progress");
});

test("Epic, GOG and Ubisoft keep a record of the folder that a move leaves behind", () => {
  assert.deepEqual(["epic", "gog", "ubisoft"].map(storeRecordLeftBehind), [true, true, true]);
  assert.deepEqual([null, "steam", "xbox"].map(storeRecordLeftBehind), [false, false, false], "refused before, or no store");
});

test("a store goes on listing a game whose folder Vanta deleted", () => {
  assert.equal(storeStillLists("epic", "folder"), "epic");
  assert.equal(storeStillLists("epic", "windows"), null, "removed the usual way");
  assert.equal(storeStillLists(null, "folder"), null);
  assert.equal(storeStillLists("steam", "steam"), null);
});

test("a record that names only the folder of the exe is told", () => {
  assert.equal(innerFolder("D:\\Games\\Cyberpunk 2077\\bin\\x64"), "x64");
  assert.equal(innerFolder("D:/Games/Stray/Hk_project/Binaries/Win64/"), "Win64");
  assert.equal(innerFolder("D:\\Games\\Hades"), null);
  assert.equal(innerFolder("D:\\Dev\\MySolution\\x64\\Release"), null, "saving again would change nothing");
  assert.equal(innerFolder("D:\\Stuff\\Game"), "Game", "Vanta leaves such a folder only when it is sure");
});

test("the new place is the picked folder plus the game's own folder name", () => {
  assert.equal(destinationOf("E:\\Oyunlar", "D:\\Games\\Hades"), "E:\\Oyunlar\\Hades");
  assert.equal(destinationOf("E:\\", "D:\\Games\\Hades\\"), "E:\\Hades", "a drive root has no double slash");
});

test("free space: the picked folder's drive, with the safety margin", () => {
  const drives = [{ mount: "C:\\", freeBytes: 1 }, { mount: "E:\\", freeBytes: 2 }];
  assert.equal(driveFor("e:\\Oyunlar", drives)?.freeBytes, 2);
  assert.equal(driveFor("\\\\server\\share", drives), null);
  assert.equal(missingSpace(1000, 1000 + SPACE_MARGIN), null, "exactly enough");
  assert.equal(missingSpace(1000, 999 + SPACE_MARGIN), 1000 + SPACE_MARGIN);
  assert.equal(missingSpace(null, 5), null, "not measured yet: Rust decides");
  assert.equal(missingSpace(5, null), null);
});

test("progress runs with the copied bytes and cannot be cancelled at the end", () => {
  const p = (phase, copiedBytes, totalBytes) => ({ phase, copiedBytes, totalBytes });
  assert.equal(moveRatio(p("scanning", 0, 0)), 0);
  assert.equal(moveRatio(p("copying", 25, 100)), 0.25);
  assert.equal(moveRatio(p("copying", 0, 0)), 0);
  assert.equal(moveRatio(p("copying", 120, 100)), 1);
  assert.equal(moveRatio(p("verifying", 100, 100)), 1);
  assert.deepEqual(["scanning", "copying", "verifying", "finalizing"].map(canCancelMove), [true, true, true, false]);
});
