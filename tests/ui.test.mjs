import assert from "node:assert/strict";
import test from "node:test";

import { posterUrl } from "../ui/dom.js";
import { matches, overflow } from "../ui/grid.js";
import { countShow, isCurrentScan, scanFraction } from "../ui/main.js";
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

test("a show that lacks seasons and episodes matches both filters", () => {
  const both = { title: "Amber Harbour", status: "missing", missingEpisodeCount: 2 };
  assert.equal(matches(both, "", "missing"), true);
  assert.equal(matches(both, "", "partial"), true);
  assert.equal(matches({ ...both, missingEpisodeCount: 0 }, "", "partial"), false);
});

test("the statistics count shows, not seasons or episodes", () => {
  const tv = { shows: 0, missing: 0, episodes: 0, complete: 0, error: 0 };
  countShow(tv, { status: "missing", missingSeasonCount: 5, missingEpisodeCount: 9 });
  countShow(tv, { status: "complete", missingSeasonCount: 0, missingEpisodeCount: 0 });
  assert.deepEqual(tv, { shows: 2, missing: 1, episodes: 1, complete: 1, error: 0 });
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

test("the progress never moves backwards when the collections are found", () => {
  assert.equal(scanFraction(0, 0, null), 0);
  const steps = [[0, 10, null], [9, 10, null], [10, 10, null], [10, 10, 4], [12, 10, 4], [14, 10, 4]]
    .map((step) => scanFraction(...step));
  assert.deepEqual(steps, [...steps].sort((a, b) => a - b));
  assert.equal(steps.at(-1), 1);
  assert.equal(scanFraction(10, 10, 0), 1);
  assert.equal(scanFraction(0, 0, 0), 1);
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
