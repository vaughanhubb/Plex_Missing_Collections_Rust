import assert from "node:assert/strict";
import test from "node:test";

import { posterUrl } from "../ui/dom.js";
import { matches, overflow } from "../ui/grid.js";
import { isCurrentScan } from "../ui/main.js";
import { tmdbId } from "../ui/modal.js";
import { slideDirection } from "../ui/motion.js";
import { errorMessage, needsSettings } from "../ui/tauri.js";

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

test("the codes that the user corrects in Settings open Settings", () => {
  for (const code of ["invalidUrl", "missingUrl", "missingPlexToken", "missingTmdbKey", "plexUnauthorized",
    "tmdbUnauthorized"]) {
    assert.equal(needsSettings(code), true, code);
  }
  for (const code of ["invalidCredential", "credentialStore", "settingsFile", "plexFailed", "tmdbFailed", undefined]) {
    assert.equal(needsSettings(code), false, String(code));
  }
});

test("a rejection shows its message, also when it is a string", () => {
  assert.equal(errorMessage({ code: "plexFailed", message: "Plex failed" }), "Plex failed");
  assert.equal(errorMessage("command not allowed"), "command not allowed");
});

test("a show uses its TMDb ID and a collection uses its ID", () => {
  assert.equal(tmdbId("show", { id: 7, tmdbId: 42 }), 42);
  assert.equal(tmdbId("show", { id: 7, tmdbId: null }), null);
  assert.equal(tmdbId("collection", { id: 5001 }), 5001);
});

test("a poster address holds the result type and ID only", () => {
  assert.equal(posterUrl("show", 7), "http://poster.localhost/show/7");
  assert.equal(posterUrl("collection", 5001), "http://poster.localhost/collection/5001");
});
