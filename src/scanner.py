import logging
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import date

import artwork
from models import CollectionResult, Episode, Movie, Season, ShowResult
from plex_api import PlexAPI

log = logging.getLogger(__name__)


def run_parallel(func, items, cancel_event, on_result, workers):
    """Run func over items concurrently, calling on_result in this thread as each finishes.

    Returns True if every item was processed, False if cancelled.
    """
    with ThreadPoolExecutor(max_workers=workers) as executor:
        futures = [executor.submit(func, item) for item in items]
        for future in as_completed(futures):
            if cancel_event.is_set():
                executor.shutdown(wait=False, cancel_futures=True)
                return False
            on_result(future.result())
    return True


class LibraryScanner:
    """Compares each Plex show against TMDb to find missing seasons and episodes."""

    def __init__(self, plex_api, tmdb_api, workers=4):
        self.plex = plex_api
        self.tmdb = tmdb_api
        self.workers = workers

    def scan(self, shows, cancel_event, on_result):
        """Scan shows concurrently, calling on_result(ShowResult) as each finishes."""
        return run_parallel(self.scan_show, shows, cancel_event, on_result, self.workers)

    def scan_show(self, show):
        result = ShowResult(
            title=show.title,
            year=show.year,
            rating_key=str(show.ratingKey),
            summary=show.summary or "",
        )
        try:
            self._compare_with_tmdb(show, result)
        except Exception as e:
            log.exception("Error checking %s", show.title)
            result.error = f"Error: {e}"
        self._render_artwork(show, result)
        return result

    def _compare_with_tmdb(self, show, result):
        owned = PlexAPI.get_owned_episodes(show)
        result.tmdb_id = PlexAPI.get_tmdb_id(show) or self.tmdb.search_show(
            PlexAPI.clean_title(show.title), show.year
        )
        if not result.tmdb_id:
            result.error = "No TMDb match found"
            return

        regular_owned = {n for n in owned if n > 0}  # Season 0 is specials
        details, season_details = self.tmdb.get_show(result.tmdb_id, regular_owned)
        today = date.today().isoformat()

        for tmdb_season in details.get("seasons", []):
            number = tmdb_season["season_number"]
            name = tmdb_season.get("name") or f"Season {number}"
            if number == 0:
                continue
            if number in owned:
                aired = [
                    Episode(ep["episode_number"], ep.get("name") or "", ep["air_date"])
                    for ep in season_details.get(number, {}).get("episodes", [])
                    if ep.get("air_date") and ep["air_date"] <= today
                ]
                result.seasons.append(Season(
                    number=number,
                    name=name,
                    aired_count=len(aired),
                    owned_count=len(owned[number]),
                    missing_episodes=[ep for ep in aired if ep.number not in owned[number]],
                ))
            elif tmdb_season.get("air_date") and tmdb_season["air_date"] <= today \
                    and tmdb_season.get("episode_count"):
                result.seasons.append(Season(number, name, aired_count=tmdb_season["episode_count"]))

        # Seasons on Plex that TMDb doesn't know about (e.g. different season ordering)
        known = {s.number for s in result.seasons}
        for number in sorted(regular_owned - known):
            result.seasons.append(Season(number, f"Season {number}", len(owned[number]), len(owned[number])))
        result.seasons.sort(key=lambda s: s.number)

        if not result.seasons:
            result.error = "TMDb has no released seasons for this show"

    def _render_artwork(self, show, result):
        """Fetch the poster and pre-render card images off the UI thread."""
        data = _download(lambda: self.plex.fetch_poster(show, *artwork.DETAIL_SIZE), show.title)
        result.poster = artwork.load_poster(data, show.title)
        result.card_image = artwork.render_card(result.poster, artwork.show_badges(result))
        result.hover_image = artwork.render_show_hover(result.poster, result)


class CollectionScanner:
    """Groups Plex movies into TMDb collections and finds released films not on Plex."""

    def __init__(self, plex_api, tmdb_api, workers=6):
        self.plex = plex_api
        self.tmdb = tmdb_api
        self.workers = workers

    def scan(self, movies, cancel_event, on_movie, on_collections_found, on_result):
        """Two passes: look up every movie's collection, then check each collection.

        on_movie(title, error) is called per movie, error being None if it matched TMDb.
        on_collections_found(count) is called between passes.
        on_result(CollectionResult) is called per collection.
        Returns True if the scan ran to completion, False if it was cancelled.
        """
        collections = {}  # TMDb collection id -> {"name", "owned": set of TMDb ids, "movies"}

        def record(lookup):
            movie, tmdb_id, collection, error = lookup
            if collection:
                entry = collections.setdefault(
                    collection["id"], {"name": collection.get("name", ""), "owned": set(), "movies": []})
                entry["owned"].add(tmdb_id)
                entry["movies"].append(movie)
            on_movie(movie.title, error)

        if not run_parallel(self._lookup_movie, movies, cancel_event, record, self.workers):
            return False
        on_collections_found(len(collections))
        return run_parallel(lambda item: self.scan_collection(*item), collections.items(),
                            cancel_event, on_result, self.workers)

    def _lookup_movie(self, movie):
        """Returns (movie, tmdb_id, belongs_to_collection or None, error or None)."""
        try:
            tmdb_id = PlexAPI.get_tmdb_id(movie) or self.tmdb.search_movie(
                PlexAPI.clean_title(movie.title), movie.year)
            if not tmdb_id:
                return movie, None, None, "No TMDb match found"
            return movie, tmdb_id, self.tmdb.get_movie(tmdb_id).get("belongs_to_collection"), None
        except Exception as e:
            log.exception("Error looking up %s", movie.title)
            return movie, None, None, f"Error: {e}"

    def scan_collection(self, collection_id, entry):
        result = CollectionResult(tmdb_id=collection_id, title=entry["name"])
        poster_path = None
        try:
            data = self.tmdb.get_collection(collection_id)
            result.title = data.get("name") or result.title
            result.overview = data.get("overview") or ""
            poster_path = data.get("poster_path")
            result.parts = sorted(
                (Movie(part["id"], part.get("title") or part.get("original_title") or "Untitled",
                       part.get("release_date") or None, part["id"] in entry["owned"])
                 for part in data.get("parts", [])),
                key=lambda m: m.release_date or "9999",
            )
        except Exception as e:
            log.exception("Error checking collection %s", result.title)
            result.error = f"Error: {e}"

        image = _download(lambda: self.tmdb.fetch_image(poster_path), result.title) \
            or _download(lambda: self.plex.fetch_poster(entry["movies"][0], *artwork.DETAIL_SIZE),
                         result.title)
        result.poster = artwork.load_poster(image, result.title)
        result.card_image = artwork.render_card(result.poster, artwork.collection_badges(result))
        result.hover_image = artwork.render_collection_hover(result.poster, result)
        return result


def _download(fetch, title):
    """Run an image download, logging and returning None on failure."""
    try:
        return fetch()
    except Exception as e:
        log.warning("Poster download failed for %s: %s", title, e)
        return None
