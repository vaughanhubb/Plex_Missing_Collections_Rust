# Plex Missing Collections

A Windows application that compares your Plex library with TMDb (The Movie Database). It shows the missing seasons,
the missing episodes and the films that are missing from your collections. The application only reads your Plex library.

[Open the site of the project](https://vaughanhubb.github.io/Plex_Missing_Collections_Rust/)

![The TV Shows area: totals, filters and poster cards. One card shows its missing seasons and episodes.](docs/images/tv-shows.png)

## Features

- **TV Shows:** one poster card for each show. Move the pointer to a card, or select it with the keyboard, to see its
  missing seasons (red) and its missing episodes (amber).
- **Movies:** one card for each TMDb collection of your films. The card shows how many of its films you own.
- **Details:** select a card to see each season or film. A season with gaps lists each missing episode with its air date.
  "View on TMDb" opens the title in your browser.
- **Log:** a list of every show, every collection and every film without a TMDb match.
- **Totals:** the totals at the top follow the selected area. In TV Shows, each total is a number of shows.
- **Search and filters:** find cards by title or by status. A show that lacks seasons and also episodes is in both filters.
- **Scan:** the results appear during the scan. You can cancel a scan at any time.

Only episodes, seasons and films that are already released count as missing. The application ignores specials (season 0).

## Screenshots

The screenshots show sample data. The titles and the posters are not real.

**Details of a show:** each season, with its missing episodes and their air dates.

![The details of a show: five seasons, two of them not in the library and two with missing episodes](docs/images/details.png)

**Movies:** each TMDb collection, with the number of films that you own.

![The Movies area: one poster card for each collection. One card shows its missing films.](docs/images/movies.png)

**Log:** the result for each title.

![The Log area: a table with the library, name, status and details of each title](docs/images/log.png)

## Requirements

- Windows 10 or 11, 64-bit
- A Plex Media Server that your PC can connect to
- A [Plex token](https://support.plex.tv/articles/204059436-finding-an-authentication-token-x-plex-token/)
- A [TMDb API key or read access token](https://www.themoviedb.org/settings/api)

## Install

1. Download [the installer](https://github.com/vaughanhubb/Plex_Missing_Collections_Rust/releases/latest/download/Plex-Missing-Collections_x64-setup.exe).
2. Run the installer.

The installer has no code signature, so Windows can show a warning that the publisher is unknown.

## First start

The Settings window opens if a credential is missing.

1. Enter the URL of your Plex server, such as `http://192.168.1.10:32400`.
2. Enter your Plex token.
3. Enter your TMDb API key or read access token.
4. Select **Save**.
5. Select **Scan Library**.

To find your Plex token, open an item in the Plex Web App and select **Get Info**, then **View XML**. The token is the value
after `X-Plex-Token=` in the address.

If you used the Python version on the same Windows account, the application copies its settings. It does not change the
credentials of the Python version.

## Settings and privacy

| Data | Location |
| :- | :- |
| Server URL | `%LOCALAPPDATA%\PlexMissingCollections\settings.json` |
| Plex token and TMDb key | Windows Credential Manager |

- The application sends the Plex token only to the server URL in Settings. It does not use a proxy for Plex.
- The application sends TMDb the TMDb IDs of your titles. If Plex has no TMDb ID for a title, it sends the title and the year.
- The application does not write a log file.

> **CAUTION:** An `http` URL sends the Plex token without encryption. If the server is not on your local network,
> use an `https` URL.

## Problems

| Message or symptom | Action |
| :- | :- |
| "Plex rejected the token" | Enter a new Plex token in Settings. |
| "TMDb rejected the key" | Enter the TMDb key again in Settings. |
| "Plex did not answer correctly" | Make sure that the server is on. Compare the server URL in Settings with the address of the server. |
| A title has the status "Unmatched" | Select **Fix Match** for the title in Plex, then scan again. |

## Limits

- The application checks only films that belong to a TMDb collection.
- The application uses the default episode order of TMDb. A show with a different order in Plex, such as DVD order, can
  show false gaps.
- Plex can list a file with two episodes, such as `S01E01-E02`, as its first episode only. The second episode then counts as missing.

## Development

The application uses Rust and [Tauri 2](https://tauri.app/). The page is HTML, CSS and plain JavaScript, without npm packages.

1. Install [Rust](https://rustup.rs/), the Visual Studio C++ build tools and [Node.js](https://nodejs.org/) (for the tests only).
2. Install the Tauri command line tool: `cargo install tauri-cli --locked`.

| Task | Command |
| :- | :- |
| Start the application | `cargo tauri dev` |
| Test the Rust code | `cargo test --locked --manifest-path src-tauri/Cargo.toml` |
| Test the page | `node --test` |
| Build the installer | `cargo tauri build -- --locked` |

The build writes the installer to `src-tauri/target/release/bundle/nsis/`.

| Path | Contents |
| :- | :- |
| `src-tauri/src/` | Plex and TMDb clients, scan, settings and commands |
| `ui/` | Page, styles and animations |
| `tests/` | Tests of the page |
| `site/` | GitHub Pages site. It also uses the styles in `ui/` and the screenshots. |
| `docs/` | Conversion plan, notes for agents and screenshots |

## Licence

MIT

This product uses the TMDB API but is not endorsed or certified by TMDB.
