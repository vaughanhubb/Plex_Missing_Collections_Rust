import logging
import queue
from threading import Event, Thread

import ttkbootstrap as ttk

from config_manager import ConfigManager
from models import CollectionResult
from plex_api import PlexAPI
from scanner import CollectionScanner, LibraryScanner
from tmdb_api import TMDbAPI
from widgets import (COLLECTION_STATUS_LABELS, SHOW_STATUS_LABELS, CollectionDetailWindow,
                     ConfigDialog, LogView, PosterGrid, ShowDetailWindow, StatTiles,
                     collection_subtitle, show_subtitle)

logging.basicConfig(level=logging.INFO, format="%(levelname)s %(name)s: %(message)s")

POLL_MS = 100
TV, MOVIES = "tv", "movies"


class PlexMissingSeasonsApp:
    def __init__(self, root):
        self.root = root
        self.config = ConfigManager()
        self._cancel_event = Event()
        self._queue = queue.Queue()
        self._scanning = False
        self._progress = 0
        self._stats_mode = TV
        self.stats = {TV: {}, MOVIES: {}}

        colors = self.root.style.colors
        self.tile_defs = {
            TV: (("shows", "Shows checked", colors.fg),
                 ("missing", "Missing seasons", colors.danger),
                 ("episodes", "Missing episodes", colors.warning),
                 ("complete", "Complete shows", colors.success),
                 ("error", "Unmatched", colors.light)),
            MOVIES: (("movies", "Movies checked", colors.fg),
                     ("incomplete", "Incomplete collections", colors.danger),
                     ("missing", "Missing movies", colors.warning),
                     ("complete", "Complete collections", colors.success),
                     ("error", "Unmatched movies", colors.light)),
        }

        self.create_ui()
        if not self.config.is_complete():
            self.show_info("Welcome! Open Settings to connect your Plex server and TMDb account.")
            self.root.after(300, self.edit_config)
        self.root.after(POLL_MS, self._process_queue)

    def create_ui(self):
        # Header: title and actions
        header = ttk.Frame(self.root, padding=(20, 16, 20, 8))
        header.pack(fill="x")
        title_box = ttk.Frame(header)
        title_box.pack(side="left")
        ttk.Label(title_box, text="Plex Season Checker", font=("Segoe UI", 20, "bold")).pack(anchor="w")
        ttk.Label(title_box, text="Find missing seasons, episodes and movies in your Plex library",
                  bootstyle="light", font=("Segoe UI", 10)).pack(anchor="w")

        ttk.Button(header, text="⚙  Settings", bootstyle="light-outline",
                   command=self.edit_config).pack(side="right", padx=(8, 0))
        self.stop_button = ttk.Button(header, text="Cancel", bootstyle="danger-outline",
                                      command=self.stop_search, state="disabled")
        self.stop_button.pack(side="right", padx=(8, 0))
        self.search_button = ttk.Button(header, text="▶  Scan Library", bootstyle="warning",
                                        command=self.start_search)
        self.search_button.pack(side="right")

        # Stat tiles, showing TV or movie totals depending on the selected tab
        self.tiles = StatTiles(self.root, count=len(self.tile_defs[TV]))
        self.tiles.pack(fill="x")
        self._update_stats()

        # Progress
        progress = ttk.Frame(self.root, padding=(20, 0, 20, 4))
        progress.pack(fill="x")
        self.progress_bar = ttk.Progressbar(progress, mode="determinate", bootstyle="warning-striped")
        self.progress_bar.pack(fill="x")
        self.status_text = ttk.Label(progress, text="Ready", bootstyle="light", font=("Segoe UI", 9))
        self.status_text.pack(anchor="w", pady=(2, 0))

        # Status bar packs before the notebook so it keeps its space when the window shrinks
        self.status_bar = ttk.Label(self.root, text="", padding=(20, 4), font=("Segoe UI", 9))
        self.status_bar.pack(side="bottom", fill="x")

        self.notebook = ttk.Notebook(self.root, bootstyle="dark")
        self.notebook.pack(expand=True, fill="both", padx=16, pady=(4, 0))
        self.show_grid = PosterGrid(
            self.notebook, self.open_result, subtitle=show_subtitle, noun="TV shows",
            filters=(("All", None), ("Missing seasons", "missing"), ("Missing episodes", "partial"),
                     ("Complete", "complete"), ("Unmatched", "error")))
        self.movie_grid = PosterGrid(
            self.notebook, self.open_result, subtitle=collection_subtitle, noun="movie collections",
            filters=(("All", None), ("Incomplete", "missing"), ("Complete", "complete")))
        self.log_view = LogView(self.notebook, on_select=self.open_result)
        self.notebook.add(self.show_grid, text="  TV Shows  ")
        self.notebook.add(self.movie_grid, text="  Movies  ")
        self.notebook.add(self.log_view, text="  Log  ")
        self.notebook.bind("<<NotebookTabChanged>>", self._on_tab_changed)

    def _on_tab_changed(self, _):
        selected = self.notebook.select()
        if selected == str(self.show_grid):
            self._stats_mode = TV
        elif selected == str(self.movie_grid):
            self._stats_mode = MOVIES
        self._update_stats()  # The Log tab keeps whichever totals were last shown

    # Scanning -------------------------------------------------------------

    def start_search(self):
        """Start a background scan. Results are passed back via self._queue."""
        if self._scanning:
            return
        if not self.config.is_complete():
            self.show_error("Plex and TMDb settings are incomplete.")
            self.edit_config()
            return

        self._scanning = True
        self._cancel_event.clear()
        self.show_grid.clear()
        self.movie_grid.clear()
        self.log_view.clear()
        self.stats = {mode: dict.fromkeys((key for key, _, _ in tiles), 0)
                      for mode, tiles in self.tile_defs.items()}
        self._update_stats()
        self._progress = 0
        self.search_button.configure(state="disabled")
        self.stop_button.configure(state="normal")
        self.progress_bar.configure(value=0)
        self.status_text.configure(text="Connecting to Plex…")
        self.show_info("")
        Thread(target=self._scan_worker, args=(self.config.get_config(),), daemon=True).start()

    def _scan_worker(self, config):
        """Runs off the UI thread; never touches widgets directly."""
        post = self._queue.put
        try:
            plex_api = PlexAPI(config["server_url"], config["plex_token"])
            tmdb_api = TMDbAPI(config["tmdb_api_key"])
            shows = plex_api.get_all_shows()
            movies = plex_api.get_all_movies()
            post(("total", (len(shows), len(movies))))

            completed = LibraryScanner(plex_api, tmdb_api).scan(
                shows, self._cancel_event, lambda r: post(("show", r)))
            if completed:
                post(("phase", f"Looking up collections for {len(movies)} movies…"))
                completed = CollectionScanner(plex_api, tmdb_api).scan(
                    movies, self._cancel_event,
                    on_movie=lambda title, error: post(("movie", (title, error))),
                    on_collections_found=lambda n: post(("collections", n)),
                    on_result=lambda r: post(("collection", r)))
            post(("done", completed))
        except Exception as e:
            logging.exception("Scan failed")
            post(("failed", str(e)))

    def stop_search(self):
        """Cancel the ongoing search."""
        self._cancel_event.set()
        self.stop_button.configure(state="disabled")
        self.status_text.configure(text="Cancelling… waiting for in-flight items to finish")

    def _process_queue(self):
        try:
            for _ in range(25):  # Cap work per tick so the UI stays responsive
                kind, payload = self._queue.get_nowait()
                getattr(self, f"_on_{kind}")(payload)
        except queue.Empty:
            pass
        self.root.after(POLL_MS, self._process_queue)

    def _advance(self, text):
        self._progress += 1
        self.progress_bar.configure(value=self._progress)
        self.status_text.configure(text=f"{text} ({self._progress}/{int(self.progress_bar['maximum'])})")

    def _on_total(self, counts):
        shows, movies = counts
        self.progress_bar.configure(maximum=max(shows + movies, 1))
        self.status_text.configure(text=f"Found {shows} shows and {movies} movies. Checking against TMDb…")
        if not shows:
            self.log_view.message("No TV shows found in Plex library")
        if not movies:
            self.log_view.message("No movies found in Plex library")

    def _on_phase(self, text):
        self.status_text.configure(text=text)

    def _on_show(self, result):
        self.show_grid.add(result)
        self.log_view.add_result("TV", result, SHOW_STATUS_LABELS)
        stats = self.stats[TV]
        stats["shows"] += 1
        stats["missing"] += bool(result.missing_seasons)
        stats["episodes"] += result.missing_episode_count
        stats["complete"] += result.status == "complete"
        stats["error"] += result.status == "error"
        self._update_stats()
        self._advance(f"Checked {result.title}")

    def _on_movie(self, payload):
        title, error = payload
        stats = self.stats[MOVIES]
        stats["movies"] += 1
        if error:
            stats["error"] += 1
            self.log_view.add_row("Movies", title, "Unmatched", error, "error")
        self._update_stats()
        self._advance(f"Looked up {title}")

    def _on_collections(self, count):
        self.progress_bar.configure(maximum=self.progress_bar["maximum"] + count)
        self.status_text.configure(text=f"Checking {count} movie collections…")

    def _on_collection(self, result):
        self.movie_grid.add(result)
        self.log_view.add_result("Movies", result, COLLECTION_STATUS_LABELS)
        stats = self.stats[MOVIES]
        stats["incomplete"] += bool(result.missing)
        stats["missing"] += len(result.missing)
        stats["complete"] += result.status == "complete"
        self._update_stats()
        self._advance(f"Checked {result.title}")

    def _on_done(self, completed):
        self._finish_scan()
        if completed:
            self.status_text.configure(text="Everything checked!")
            self.show_info("Scan completed.")
        else:
            self.status_text.configure(text="Scan was cancelled")
            self.log_view.message("Scan cancelled by user")
            self.show_info("Scan stopped.")

    def _on_failed(self, message):
        self._finish_scan()
        self.status_text.configure(text="Scan failed")
        self.log_view.message(message)
        self.show_error(message)

    def _finish_scan(self):
        self._scanning = False
        self.show_grid.sort()
        self.movie_grid.sort()
        self.search_button.configure(state="normal")
        self.stop_button.configure(state="disabled")

    def _update_stats(self):
        self.tiles.show(self.tile_defs[self._stats_mode], self.stats[self._stats_mode])

    # Dialogs --------------------------------------------------------------

    def open_result(self, result):
        if isinstance(result, CollectionResult):
            CollectionDetailWindow(self.root, result)
        else:
            ShowDetailWindow(self.root, result)

    def edit_config(self):
        ConfigDialog(self.root, self.config,
                     on_save=lambda: self.show_info("Settings saved. Ready to scan."))

    def show_error(self, message):
        self.status_bar.configure(text=message, bootstyle="danger")

    def show_info(self, message):
        self.status_bar.configure(text=message, bootstyle="default")


def main():
    root = ttk.Window(title="Plex Season Checker", themename="darkly",
                      size=(1180, 780), minsize=(820, 560))
    PlexMissingSeasonsApp(root)
    root.mainloop()


if __name__ == "__main__":
    main()
