import { el, poster } from "./dom.js";
import { morph } from "./motion.js";

const SEASON_LABELS = { missing: "Not in library", partial: "Missing episodes", complete: "Complete" };
const MOVIE_LABELS = { complete: "On Plex", missing: "Missing", upcoming: "Not yet released" };

/** Close button and click outside. `mayDismiss` guards the click outside only. */
function wireDismiss(dialog, close, mayDismiss = () => true) {
  let pressedOutside = false; // A text selection that ends outside must not close the modal.
  dialog.addEventListener("pointerdown", (event) => { pressedOutside = event.target === dialog; });
  dialog.addEventListener("click", (event) => {
    if (event.target.closest("[data-close]")) close();
    else if (pressedOutside && event.target === dialog && mayDismiss()) close();
  });
}

function seasonSection(season) {
  const section = el("details", "season");
  section.open = season.status === "partial";
  const summary = el("summary");
  const name = season.name.toLowerCase() === `season ${season.number}`
    ? season.name : `Season ${season.number}: ${season.name}`;
  summary.append(el("span", "name", name),
    el("span", `badge ${season.status}`, SEASON_LABELS[season.status]),
    el("span", "count", `${season.ownedCount} / ${season.airedCount} on Plex`));
  const episodes = el("ul", "rows");
  for (const episode of season.missingEpisodes) {
    const row = el("li");
    row.append(el("span", "name", `E${String(episode.number).padStart(2, "0")}  ${episode.title}`),
      el("span", "count", `Aired ${episode.airDate}`));
    episodes.append(row);
  }
  if (!season.missingEpisodes.length) {
    episodes.append(el("li", "", season.status === "missing"
      ? "No episode of this season is on Plex." : "No episode is missing."));
  }
  section.append(summary, episodes);
  return section;
}

function movieRows(movies) {
  const rows = el("ul", "rows films");
  for (const movie of movies) {
    const row = el("li");
    row.append(el("span", "name", movie.title), el("span", "count", movie.releaseDate || "TBA"),
      el("span", `badge ${movie.status}`, MOVIE_LABELS[movie.status]));
    rows.append(row);
  }
  return rows;
}

export function createDetails(dialog) {
  let opener = null;
  let art = null;

  function close() {
    if (!dialog.open) return;
    const target = opener?.querySelector(".poster");
    // The poster returns only to a card that the user can see.
    const onScreen = target && target.checkVisibility({ visibilityProperty: true, contentVisibilityAuto: true });
    const back = opener;
    morph(onScreen ? art : null, target, () => {
      dialog.close();
      back?.focus({ preventScroll: true });
    });
  }

  wireDismiss(dialog, close);
  dialog.addEventListener("cancel", (event) => { event.preventDefault(); close(); });

  return function open(type, result, source) {
    opener = source;
    const head = el("div", "modal-head");
    const heading = el("h2", "", result.year ? `${result.title} (${result.year})` : result.title);
    heading.id = "details-title";
    const closeButton = el("button", "close", "\u2715");
    closeButton.type = "button";
    closeButton.dataset.close = "";
    closeButton.autofocus = true;
    closeButton.setAttribute("aria-label", "Close");
    head.append(heading, closeButton);

    art = poster(type, result);
    const side = el("div", "side");
    const tmdb = el("button", "button", "View on TMDb");
    tmdb.type = "button";
    tmdb.disabled = true;
    side.append(art, tmdb);

    const body = el("div", "body");
    body.append(head, el("p", `description ${result.status}`, result.description));
    const summary = type === "show" ? result.summary : result.overview;
    if (summary) body.append(el("p", "summary", summary));
    if (type === "show") body.append(...result.seasons.map(seasonSection));
    else body.append(movieRows(result.movies));

    const content = el("div", "details");
    content.append(side, body);
    dialog.replaceChildren(content);
    // A card in the log has no poster, so there is nothing to morph from.
    morph(source.querySelector(".poster"), art, () => {
      if (!dialog.open) dialog.showModal();
      body.scrollTop = 0;
    });
  };
}

export function createSettings(dialog, button) {
  const form = dialog.querySelector("form");
  const close = () => dialog.close();
  const unchanged = () => [...form.querySelectorAll("input")].every((input) => input.value === input.defaultValue);
  wireDismiss(dialog, close, unchanged);
  dialog.addEventListener("close", () => { form.reset(); button.focus(); });
  button.addEventListener("click", () => dialog.showModal());
}
