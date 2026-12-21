import { COLLECTION_STATUS_LABELS, SHOW_STATUS_LABELS, el, poster } from "./dom.js";
import { glide } from "./motion.js";

export function matches(result, query, status) {
  // The status of a show that lacks seasons and also episodes is "missing".
  const hasStatus = result.status === status || (status === "partial" && result.missingEpisodeCount > 0);
  return (status === null || hasStatus)
    && result.title.toLowerCase().includes(query.trim().toLowerCase());
}

/** Splits `items` for a space with `max` places. The "+N" badge uses one of the places. */
export function overflow(items, max) {
  if (items.length <= max) return { shown: items, more: 0 };
  const shown = items.slice(0, max - 1);
  return { shown, more: items.length - shown.length };
}

const plural = (count, noun) => `${count} ${noun}${count === 1 ? "" : "s"}`;

function cornerBadges(type, result) {
  if (result.status === "error") return [["error", type === "show" ? "Unmatched" : "Error"]];
  if (result.status === "complete") return [["complete", "Complete"]];
  if (type === "collection") return [["missing", `${result.missingCount} missing`]];
  const badges = [];
  if (result.missingSeasonCount) badges.push(["missing", plural(result.missingSeasonCount, "season")]);
  if (result.missingEpisodeCount) badges.push(["partial", plural(result.missingEpisodeCount, "ep")]);
  return badges;
}

function badgeList(badges, className) {
  const list = el("span", className);
  for (const [status, text] of badges) list.append(el("span", `badge ${status}`, text));
  return list;
}

function overlayGroup(overlay, heading, status, labels, max, className) {
  const { shown, more } = overflow(labels, max);
  const badges = shown.map((text) => [status, text]);
  if (more) badges.push(["error", `+${more}`]);
  overlay.append(el("span", "overlay-heading", heading), badgeList(badges, className));
}

function overlayContents(type, result) {
  const overlay = el("span", "overlay");
  if (result.status === "error") {
    overlay.classList.add("centred");
    overlay.append(el("span", "", result.description));
  } else if (result.status === "complete") {
    overlay.classList.add("centred");
    overlay.append(el("span", "tick", "\u2713"),
      el("span", "", type === "show" ? "All seasons complete" : "Collection complete"));
  } else if (type === "collection") {
    const titles = result.movies.filter((movie) => movie.status === "missing")
      .map((movie) => movie.releaseDate ? `${movie.title} (${movie.releaseDate.slice(0, 4)})` : movie.title);
    overlayGroup(overlay, `Missing ${result.missingCount} of ${result.releasedCount}`, "missing", titles, 5, "badges stacked");
  } else {
    const missing = result.seasons.filter((season) => season.status === "missing");
    const partial = result.seasons.filter((season) => season.status === "partial");
    const max = missing.length && partial.length ? 6 : 9;
    if (missing.length) {
      overlayGroup(overlay, "Missing seasons", "missing", missing.map((s) => `S${s.number}`), max, "badges");
    }
    if (partial.length) {
      overlayGroup(overlay, "Missing episodes", "partial",
        partial.map((s) => `S${s.number} \u00b7 ${s.missingEpisodes.length}`), max, "badges");
    }
  }
  overlay.append(el("span", "overlay-hint", "Click for details"));
  return overlay;
}

function card(type, result, onSelect) {
  const button = el("button", "card");
  button.type = "button";
  const art = el("span", "art");
  art.append(poster(type, result), badgeList(cornerBadges(type, result), "corner"), overlayContents(type, result));
  let subtitle;
  if (type === "show") {
    subtitle = [result.year, SHOW_STATUS_LABELS[result.status]].filter(Boolean).join(" \u00b7 ");
  } else if (result.status === "error") {
    subtitle = COLLECTION_STATUS_LABELS.error;
  } else {
    subtitle = `${result.ownedCount} of ${result.releasedCount} owned`;
  }
  const title = el("span", "card-title", result.title);
  title.title = result.title;
  button.append(art, title, el("span", `card-subtitle ${result.status}`, subtitle));
  button.addEventListener("click", () => onSelect(type, result, button));
  return button;
}

/** A searchable, filterable grid of poster cards inside one area. */
export function createGrid(area, { type, noun, filters, onSelect }) {
  const toolbar = el("div", "toolbar");
  const search = el("input", "search");
  search.type = "search";
  search.placeholder = "Search by title";
  search.setAttribute("aria-label", `Search ${noun}`);
  const group = el("div", "filters");
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", "Filter by status");
  toolbar.append(search, group);
  const scroller = el("div", "scroller");
  const list = el("ul", "cards");
  const empty = el("p", "empty", `Run a scan to see your ${noun} here.`);
  scroller.append(list, empty);
  area.append(toolbar, scroller);

  let entries = []; // {result, item}
  let status = null;
  let burst = 0;

  const apply = (entry) => { entry.item.hidden = !matches(entry.result, search.value, status); };
  const updateEmpty = () => {
    empty.textContent = entries.length ? `No ${noun} match this filter.` : `Run a scan to see your ${noun} here.`;
    empty.hidden = entries.some((entry) => !entry.item.hidden);
  };
  const rearrange = (change) => {
    // A card that is still entering would restart its entrance when it moves.
    entries.forEach((entry) => entry.item.classList.remove("enter"));
    glide(scroller, entries.map((entry) => entry.item), () => { change(); updateEmpty(); });
  };
  const refilter = () => rearrange(() => entries.forEach(apply));

  search.addEventListener("input", refilter);
  for (const [label, value] of filters) {
    const button = el("button", "", label);
    button.type = "button";
    button.setAttribute("aria-pressed", String(value === status));
    button.addEventListener("click", () => {
      status = value;
      for (const other of group.children) other.setAttribute("aria-pressed", String(other === button));
      refilter();
    });
    group.append(button);
  }

  return {
    add(result) {
      const item = el("li", "enter");
      item.append(card(type, result, onSelect));
      // Results that arrive together enter in turn, with a limit on the delay.
      if (!burst) requestAnimationFrame(() => { burst = 0; });
      item.style.setProperty("--order", Math.min(burst++, 8));
      item.addEventListener("animationend", () => item.classList.remove("enter"));
      const entry = { result, item };
      entries.push(entry);
      apply(entry);
      list.append(item);
      updateEmpty();
    },
    sort() {
      rearrange(() => {
        entries.sort((a, b) => a.result.title.localeCompare(b.result.title, undefined, { sensitivity: "base" }));
        list.append(...entries.map((entry) => entry.item));
      });
    },
    clear() {
      entries = [];
      list.replaceChildren();
      scroller.querySelectorAll(".ghost").forEach((ghost) => ghost.remove());
      updateEmpty();
    },
  };
}
