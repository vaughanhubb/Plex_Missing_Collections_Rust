import { el, poster } from "./dom.js";
import { morph } from "./motion.js";
import { errorMessage, invoke } from "./tauri.js";

const SEASON_LABELS = { missing: "Not in library", partial: "Missing episodes", complete: "Complete" };
const MOVIE_LABELS = { complete: "On Plex", missing: "Missing", upcoming: "Not yet released" };
const UNENCRYPTED = "Warning: the server address is outside the local network. "
  + "The Plex token travels to it without encryption.";

/** The TMDb ID of a result, or null. The ID of a collection result is its TMDb ID. */
export function tmdbId(type, result) {
  return (type === "show" ? result.tmdbId : result.id) ?? null;
}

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
    const id = tmdbId(type, result);
    tmdb.disabled = id === null;
    const failure = el("p");
    failure.setAttribute("role", "alert");
    tmdb.addEventListener("click", () => {
      failure.textContent = "";
      invoke("open_tmdb", { kind: type, id }).catch((error) => { failure.textContent = errorMessage(error); });
    });
    side.append(art, tmdb, failure);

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
  const { serverUrl, plexToken, tmdbKey } = form.elements;
  const save = form.querySelector('[type="submit"]');
  const warning = form.querySelector(".warning");
  const failure = form.querySelector(".failure");
  let closes = 0;
  const close = () => dialog.close();
  const unchanged = () => [...form.querySelectorAll("input")].every((input) => input.value === input.defaultValue);

  function notify(node, text) {
    node.textContent = text;
    if (text) node.scrollIntoView({ block: "nearest" }); // The form scrolls in a small window.
  }

  // A new default value does not replace text that the user typed.
  function show(settings) {
    serverUrl.defaultValue = settings.serverUrl ?? "";
    plexToken.placeholder = settings.hasPlexToken ? "Stored" : "Not set";
    tmdbKey.placeholder = settings.hasTmdbKey ? "Stored" : "Not set";
    notify(warning, settings.unencrypted ? UNENCRYPTED : "");
  }

  async function open(message = "") {
    if (dialog.open) {
      notify(failure, message);
      return;
    }
    dialog.showModal();
    notify(failure, message);
    save.disabled = true; // A save before the URL arrives would send a blank URL.
    try {
      show(await invoke("get_settings"));
    } catch (error) {
      notify(failure, errorMessage(error));
    } finally {
      save.disabled = false;
    }
  }

  async function submit() {
    // If the user closes the modal during the save, the save must not change what they do next.
    const opening = closes;
    save.disabled = true;
    notify(failure, "");
    try {
      await invoke("save_settings", {
        serverUrl: serverUrl.value,
        plexToken: plexToken.value.trim() ? plexToken.value : null,
        tmdbKey: tmdbKey.value.trim() ? tmdbKey.value : null,
      });
      if (closes === opening) {
        plexToken.value = "";
        tmdbKey.value = "";
        serverUrl.defaultValue = serverUrl.value;
      }
      const saved = await invoke("get_settings");
      if (closes === opening) serverUrl.value = saved.serverUrl ?? "";
      show(saved);
      // The user must see the warning, also if the modal closed during the save.
      if (saved.unencrypted) dialog.showModal();
      else if (closes === opening) close();
    } catch (error) {
      notify(failure, errorMessage(error));
    }
    if (closes !== opening) return;
    save.disabled = false;
    // A disabled button loses the focus.
    if (dialog.open && !dialog.contains(document.activeElement)) save.focus();
  }

  wireDismiss(dialog, close, unchanged);
  dialog.addEventListener("close", () => {
    closes += 1;
    form.reset();
    warning.textContent = "";
    failure.textContent = "";
    button.focus();
  });
  form.addEventListener("submit", (event) => { event.preventDefault(); submit(); });
  button.addEventListener("click", () => open());
  return { open };
}
