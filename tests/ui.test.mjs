import assert from "node:assert/strict";
import test from "node:test";

import { matches, overflow } from "../ui/grid.js";
import { isCurrentScan } from "../ui/main.js";
import { slideDirection } from "../ui/motion.js";

const result = { title: "Amber Harbour", status: "partial" };

test("search ignores case and outer spaces", () => {
  assert.equal(matches(result, "  HARB ", null), true);
  assert.equal(matches(result, "lantern", null), false);
});

test("the status filter and the search must both match", () => {
  assert.equal(matches(result, "amber", "partial"), true);
  assert.equal(matches(result, "amber", "complete"), false);
  assert.equal(matches(result, "lantern", "partial"), false);
});

test("items that fit have no +N badge", () => {
  assert.deepEqual(overflow([1, 2, 3], 3), { shown: [1, 2, 3], more: 0 });
  assert.deepEqual(overflow([], 3), { shown: [], more: 0 });
});

test("the +N badge takes one place", () => {
  assert.deepEqual(overflow([1, 2, 3, 4], 3), { shown: [1, 2], more: 2 });
});

test("an area slides from the side of its tab", () => {
  assert.equal(slideDirection(0, 2), 1);
  assert.equal(slideDirection(2, 1), -1);
});

test("an event of an earlier scan is ignored", () => {
  assert.equal(isCurrentScan({ scanId: 1 }, 2), false);
  assert.equal(isCurrentScan({ scanId: 2 }, 2), true);
});
