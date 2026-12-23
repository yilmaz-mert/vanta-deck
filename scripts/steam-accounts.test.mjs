// Run with `pnpm test`: the Steam accounts whose time counts (Settings, Library).
import assert from "node:assert/strict";
import { test } from "node:test";
import { accountLabels, pickedAfter } from "../src/features/settings/steam-accounts.ts";

const labels = (...names) => accountLabels(names.map((name) => ({ name })), "Account without a name");

test("two accounts with one name can be told apart", () => {
  assert.deepEqual(labels("Ana", "Berk"), ["Ana", "Berk"]);
  assert.deepEqual(labels("Ana", "Ana", "Ana"), ["Ana", "Ana (2)", "Ana (3)"]);
  assert.deepEqual(labels("Ana", "Ana (2)", "Ana"), ["Ana", "Ana (2)", "Ana (3)"]);
  assert.deepEqual(labels(null, "Ana", null), ["Account without a name", "Ana", "Account without a name (2)"]);
});

test("a switch changes its own account only", () => {
  const accounts = [
    { id: 1, name: "Ana", counted: true },
    { id: 2, name: "Berk", counted: false },
    { id: 3, name: null, counted: true },
  ];
  assert.deepEqual(pickedAfter(accounts, 2, true), [1, 2, 3]);
  assert.deepEqual(pickedAfter(accounts, 1, false), [3]);
  assert.deepEqual(pickedAfter(accounts, 1, true), [1, 3]);
});
