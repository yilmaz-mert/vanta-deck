// Run with `pnpm test`: where the browser's right-click menu stays open.
import assert from "node:assert/strict";
import { test } from "node:test";
import { keepsMenu, TEXT_FIELD } from "../src/lib/browser-menu.ts";

const at = (clientX, clientY, field = false) => ({
  clientX,
  clientY,
  target: { closest: (selector) => (field && selector === TEXT_FIELD ? {} : null) },
});
const line = { left: 10, top: 20, right: 110, bottom: 36 };

test("an empty place opens no menu", () => {
  assert.equal(keepsMenu(at(50, 28), []), false);
  assert.equal(keepsMenu({ clientX: 50, clientY: 28, target: null }, []), false);
});

test("a text field keeps the menu: it copies and pastes", () => {
  assert.equal(keepsMenu(at(50, 28, true), []), true);
});

test("selected text keeps the menu, a place beside it does not", () => {
  assert.equal(keepsMenu(at(50, 28), [line]), true);
  assert.equal(keepsMenu(at(50, 60), [line]), false, "below it");
  assert.equal(keepsMenu(at(300, 28), [line]), false, "right of it");
  assert.equal(keepsMenu(at(50, 60), [line, { ...line, top: 52, bottom: 68 }]), true, "on its second line");
});
