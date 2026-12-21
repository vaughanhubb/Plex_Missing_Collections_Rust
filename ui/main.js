import { el } from "./dom.js";
import { createGrid } from "./grid.js";
import { createLog } from "./log.js";
import { createDetails, createSettings } from "./modal.js";
import { countTo, moveMarker, slideAreas, slideDirection } from "./motion.js";
import { createChannel, errorMessage, invoke, needsSettings } from "./tauri.js";

/** An event of an earlier scan must not change the page. */
export function isCurrentScan(event, scanId) {
  return event.scanId === scanId;
}

/**
 * The part of the scan that is done. The number of collections is known only after all shows and films, so
 * the collections have their own part at the end of the bar. Otherwise the bar would move backwards.
 */
const LIBRARY_PART = 0.85;
export function scanFraction(done, library, collections) {
  if (done < library) return LIBRARY_PART * done / library;
  if (collections === null) return library ? LIBRARY_PART : 0;
  return collections ? LIBRARY_PART + (1 - LIBRARY_PART) * (done - library) / collections : 1;
}

/** Adds one show to the statistics. Every number is a number of shows. */
export function countShow(tv, result) {
  tv.shows += 1;
  tv.missing += result.missingSeasonCount > 0;
  tv.episodes += result.missingEpisodeCount > 0;
  tv.complete += result.status === "complete";
  tv.error += result.status === "error";
}

// Each tile: [key, label, status colour]
const TILES = {
  tv: [["shows", "Shows checked"], ["missing", "Missing seasons", "missing"],
    ["episodes", "Missing episodes", "partial"], ["complete", "Complete shows", "complete"],
    ["error", "Unmatched", "error"]],
  movies: [["movies", "Movies checked"], ["incomplete", "Incomplete collections", "missing"],
    ["missing", "Missing movies", "partial"], ["complete", "Complete collections", "complete"],
    ["error", "Unmatched movies", "error"]],
};

function start() {
  const byId = (id) => document.getElementById(id);
  const openDetails = createDetails(byId("details"));
  const settings = createSettings(byId("settings"), byId("open-settings"));

  const shows = createGrid(byId("area-tv"), {
    type: "show", noun: "TV shows", onSelect: openDetails,
    filters: [["All", null], ["Missing seasons", "missing"], ["Missing episodes", "partial"],
      ["Complete", "complete"], ["Unmatched", "error"]],
  });
  const collections = createGrid(byId("area-movies"), {
    type: "collection", noun: "movie collections", onSelect: openDetails,
    filters: [["All", null], ["Incomplete", "missing"], ["Complete", "complete"]],
  });
  const log = createLog(byId("area-log"), openDetails);

  // Statistics
  let stats;
  let statsMode = "tv";
  const tiles = TILES.tv.map(() => {
    const tile = el("div", "tile");
    const label = el("dt");
    const value = el("dd", "", "0");
    tile.append(label, value);
    byId("stats").append(tile);
    return { label, value };
  });
  const showStats = () => TILES[statsMode].forEach(([key, label, status], index) => {
    tiles[index].label.textContent = label;
    tiles[index].value.className = status ?? "";
    countTo(tiles[index].value, stats[statsMode][key]);
  });
  const resetStats = () => {
    const zero = (mode) => Object.fromEntries(TILES[mode].map(([key]) => [key, 0]));
    stats = { tv: zero("tv"), movies: zero("movies") };
    showStats();
  };
  resetStats();

  // Areas
  const tabs = [...document.querySelectorAll('[role="tab"]')];
  const marker = document.querySelector(".marker");
  const areaOf = (tab) => byId(tab.getAttribute("aria-controls"));
  let selected = 0;

  function select(index) {
    if (index === selected) return;
    const direction = slideDirection(selected, index);
    const outgoing = areaOf(tabs[selected]);
    selected = index;
    tabs.forEach((tab, i) => {
      tab.setAttribute("aria-selected", String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
    });
    moveMarker(marker, tabs[index]);
    slideAreas(outgoing, areaOf(tabs[index]), direction);
    // The Log area keeps the last statistics.
    if (tabs[index].id !== "tab-log") {
      statsMode = tabs[index].id === "tab-tv" ? "tv" : "movies";
      showStats();
    }
  }

  tabs.forEach((tab, index) => {
    tab.addEventListener("click", () => select(index));
    tab.addEventListener("keydown", (event) => {
      const next = {
        ArrowLeft: (index + tabs.length - 1) % tabs.length,
        ArrowRight: (index + 1) % tabs.length,
        Home: 0,
        End: tabs.length - 1,
      }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      select(next);
      tabs[next].focus();
    });
    areaOf(tab).inert = index !== selected;
  });
  new ResizeObserver(() => moveMarker(marker, tabs[selected])).observe(tabs[0].parentElement);

  // Scan
  const scanButton = byId("scan");
  const cancelButton = byId("cancel");
  const status = byId("status");
  const bar = byId("progress");
  let scanId = 0;
  let done = 0;
  let library = 0; // The number of shows and films.
  let collectionCount = null;

  function showProgress() {
    const fraction = scanFraction(done, library, collectionCount);
    bar.style.setProperty("--progress", fraction);
    bar.setAttribute("aria-valuenow", String(Math.round(fraction * 100)));
  }

  function advance(text) {
    done += 1;
    showProgress();
    status.textContent = `${text} (${done}/${library + (collectionCount ?? 0)})`;
  }

  function finish({ outcome, error }) {
    // Move the focus before the button that holds it becomes disabled.
    const hadFocus = document.activeElement === cancelButton;
    scanButton.disabled = false;
    cancelButton.disabled = true;
    if (hadFocus) scanButton.focus();
    shows.sort();
    collections.sort();
    if (outcome === "completed") {
      status.textContent = "Everything checked!";
    } else if (outcome === "cancelled") {
      status.textContent = "Scan was cancelled";
      log.message("Scan cancelled by user");
    } else {
      status.textContent = error.message;
      log.message(error.message);
      if (needsSettings(error.code)) settings.open(error.message);
    }
  }

  const handlers = {
    total({ shows: showCount, movies }) {
      library = showCount + movies;
      status.textContent = `Found ${showCount} shows and ${movies} movies. Checking against TMDb\u2026`;
    },
    show({ result }) {
      shows.add(result);
      log.result("show", result);
      countShow(stats.tv, result);
      advance(`Checked ${result.title}`);
    },
    movie({ title, error }) {
      stats.movies.movies += 1;
      if (error) {
        stats.movies.error += 1;
        log.unmatched(title, error);
      }
      advance(`Looked up ${title}`);
    },
    collectionsFound({ count }) {
      collectionCount = count;
      showProgress();
      status.textContent = `Checking ${count} movie collections\u2026`;
    },
    collection({ result }) {
      collections.add(result);
      log.result("collection", result);
      const movies = stats.movies;
      movies.incomplete += result.missingCount > 0;
      movies.missing += result.missingCount;
      movies.complete += result.status === "complete";
      advance(`Checked ${result.title}`);
    },
    finished: finish,
  };

  let statsQueued = false;
  function handle(event) {
    if (!isCurrentScan(event, scanId)) return;
    handlers[event.type](event);
    if (statsQueued) return;
    statsQueued = true; // Events that arrive together cause one count-up.
    queueMicrotask(() => { statsQueued = false; showStats(); });
  }

  scanButton.addEventListener("click", () => {
    scanId += 1;
    shows.clear();
    collections.clear();
    log.clear();
    resetStats();
    done = 0;
    library = 0;
    collectionCount = null;
    showProgress();
    status.textContent = "Connecting to Plex\u2026";
    cancelButton.disabled = false;
    cancelButton.focus();
    scanButton.disabled = true;
    // Each scan has its own channel and number, so a late message of an earlier scan is ignored.
    const id = scanId;
    const channel = createChannel((message) => handle({ ...message, scanId: id }));
    invoke("start_scan", { channel }).catch((error) => handle({
      type: "finished", outcome: "failed", error: { code: error?.code, message: errorMessage(error) }, scanId: id,
    }));
  });
  cancelButton.addEventListener("click", () => {
    invoke("cancel_scan").catch((error) => { status.textContent = errorMessage(error); });
  });

  // After a reload, a scan of the earlier page would continue without a Cancel button.
  invoke("cancel_scan").catch(() => {}); // Without this call the page still works.

  // First start
  invoke("get_settings").then(
    ({ hasPlexToken, hasTmdbKey }) => { if (!hasPlexToken || !hasTmdbKey) settings.open(); },
    (error) => { status.textContent = errorMessage(error); },
  );
}

// The tests import this module without a page.
if (typeof document !== "undefined") start();
