# Rust conversion plan

Status, 2026-12-21: stages 0 to 5 are complete. Stage 6 is next.

## Goal

Replace the Python and tkinter application with a Rust desktop application that finds the same missing seasons, episodes
and films. The new interface uses hover overlays, modals and smooth transitions between areas.

## Decisions

| Subject | Decision | Reason |
| :- | :- | :- |
| Platform | Windows only for the first release | Each other platform needs its own credential store and tests. |
| Name | Plex Missing Collections | The application checks films as well as seasons. |
| Repository | `Plex_Missing_Collections_Rust` | The original repository keeps the Python version. |
| Framework | Tauri 2 | Selected by the owner. CSS gives the hover, modal and transition effects. |
| Page | HTML, CSS and plain JavaScript, no build step | The page only displays results. It does not need npm packages. |
| Location | `src-tauri/` and `ui/`, beside `src/` | The Python version stays available for comparison until stage 6. |
| Async and HTTP | `tokio`, `reqwest` | Both are common in Tauri applications and support cancellation. |
| Certificates | The trust store of the operating system | AVG on the development PC replaces HTTPS certificates. A fixed certificate list rejects them. |
| Credentials | `keyring-core` with `windows-native-keyring-store` | The `keyring` documentation recommends this for an application that needs control of the store. |
| Dates | `jiff` | The comparison needs the local date, which the standard library does not supply. |
| Error detail | No log file | An error has a stable code and a fixed message, with the HTTP status if there is one. |
| Tests | `wiremock` for HTTP, `node --test` for page logic | Tests must not call Plex or TMDb. |

Checked on 2026-12-21: Rust 1.100.1, `tauri` 2.13.1, `reqwest` 0.13.5, `tokio` 1.55.0, `keyring-core` 1.1.0,
`windows-native-keyring-store` 1.1.0, `jiff` 1.1.1, `wiremock` 0.6.5.

## Out of scope

- The personal helper scripts and film lists in the original repository.
- New comparison features, such as films that are not in a TMDb collection.
- Automatic updates and code signing.

## Architecture

```
ui/ (web view)                       src-tauri/src/ (Rust)
  main.js   start, areas, scan  -->  commands.rs   validate and dispatch
                                     session.rs    cancel signal, scan run, posters
                                     error.rs      error codes and messages
                                     poster.rs     poster protocol
  grid.js   cards, filters           scanner.rs    scan, limits, cancellation
  modal.js  details, settings        plex.rs       Plex client
  motion.js transitions              tmdb.rs       TMDb client, retries
  *.css     theme, motion       <--  models.rs     results, status, description
                                     config.rs     settings and credentials
                                     lib.rs        Tauri setup
```

### Commands

| Command | Input | Output |
| :- | :- | :- |
| `get_settings` | None | Server URL, and whether each credential exists |
| `save_settings` | Server URL, optional token, optional key | None. An omitted credential keeps its stored value. |
| `start_scan` | A Tauri `Channel` | Ordered scan events |
| `cancel_scan` | None | None |
| `open_tmdb` | Result type and numeric ID | None. Rust opens the browser. |

### Scan events

Each scan has its own `Channel`, so that the page can ignore an earlier scan. A new scan cancels the scan before it.

| Event | Contents |
| :- | :- |
| `total` | Number of shows and films |
| `show` | One show result |
| `movie` | Title, and the error if TMDb has no match |
| `collectionsFound` | Number of collections |
| `collection` | One collection result |
| `finished` | `completed`, `cancelled` or `failed`, with an error code and message after a failure |

### Posters

The page requests `poster://localhost/show/<id>` or `poster://localhost/collection/<id>`. On Windows, the address is
`http://poster.localhost/...`. Rust finds the image source from the current scan and downloads it with the credentials.
The page loads a poster only when its card is near the visible area. The Python version downloads every poster during
the scan, so this change also shortens the scan.

## Behaviour to keep

Use these rules as the test list for stages 2 and 3. The Python source is the reference.

**Shows**

1. Ignore season 0.
2. Count an episode or a season only if its air date is today or earlier. An item with no date does not count.
3. Report a season with no Plex episodes as missing only if TMDb gives it one or more episodes.
4. Keep a season that Plex has and TMDb does not have, and mark it complete.
5. If TMDb has no released season for the show, report an error result.
6. Use the TMDb ID from the Plex metadata. If there is none, search by title and year, then by title only.
7. Before a search, remove a final `(2005)`, `(US)` or similar tag from the title.
8. Request a maximum of 20 seasons in one `append_to_response` call. Request the other seasons separately.

**Films**

1. Group films by their TMDb collection. A film without a collection produces no card.
2. A film is upcoming if it has no release date or a future date. An upcoming film is not missing.
3. An owned film counts as released, whatever its date is.
4. A film on Plex is owned, also if TMDb does not return its collection. The Python version reports it as missing.
5. Sort the films in a collection by release date, with undated films last.
6. If the collection has no TMDb poster, use the Plex poster of one of its films.

**General**

1. Check 4 shows and 6 films at the same time.
2. After status 429, wait for the time in `Retry-After`. Stop after 3 attempts.
3. Sort shows and films by their Plex sort title before the scan. Sort the cards by title after the scan.
4. The statistics follow the TV or Movies area. The Log area keeps the last selection.

## Behaviour to change

| Python version | Rust version |
| :- | :- |
| An error message can contain the TMDb key, because the request URL is part of the text. | Rust removes the URL from each error (SEC-04). |
| The Plex poster URL contains the token. | Rust sends the token in a header (SEC-03). |
| The settings window loads the stored credentials into its fields. | The page shows only "Stored". A new value replaces the stored value (SEC-02). |
| If no credential store is available, the credentials go into `settings.json`. | The application shows an error (SEC-01). |
| A wrong TMDb key gives one error for each title. | The scan stops with one clear message (CS-18). |
| The "Missing episodes" total counts episodes. | Each total for TV shows counts shows. |
| The "Missing episodes" filter omits a show that also lacks whole seasons. | It includes that show. |
| The count of a season can be more than its aired episodes, such as "37 / 26". | It counts only aired episodes. |
| A cancelled scan waits for the current requests. | Cancellation stops the current requests. |

## Settings and credentials from the Python version

The Rust version reads the server URL from the same file: `%LOCALAPPDATA%\PlexMissingCollections\settings.json`.

Python `keyring` uses two target names in Windows Credential Manager:

- The credential that was saved last uses `PlexMissingCollections`.
- The other credential uses `<name>@PlexMissingCollections`.

On the development PC, the first target holds `tmdb_api_key` and the second target holds `plex_token`. This order can
be different on another PC. The import must therefore compare the user name of the credential, not only its target name.
The Rust version writes its own entries and does not change the Python entries.

## Interface design

### Areas

The areas are TV Shows, Movies and Log. Settings is a modal.

- The selected-area marker slides to the new tab. The old area slides out and the new area slides in from the side of its tab.
- Each area keeps its scroll position, its search text and its filter.
- The statistics count to their new values when the area changes or when a result arrives.

### Poster cards

- **Hover or keyboard focus:** the card rises, the poster darkens, and an overlay slides up. The overlay lists the missing seasons,
  episodes or films. A `+N` badge replaces the items that do not fit.
- **New result:** the card fades in and rises into its position. If many results arrive together, the delay between cards is limited.
- **Search or filter:** the visible cards glide to their new positions. Cards that do not match fade out.
- **Before a poster loads:** the card shows a placeholder with the title, then the poster fades in.

### Modals

- **Details:** the selected poster moves and grows into the modal. When the modal closes, the poster returns to its card.
  The seasons are expandable sections. The episode list fades and slides into view (CS-34).
- **Settings:** the user enters the server URL, the Plex token and the TMDb key. The modal shows which credentials are stored.
- **All modals:** `Escape`, the close button and a click outside the modal close it. The focus returns to the control that opened it.
  If the settings modal has unsaved changes, a click outside does not close it.

### Motion values

These are starting values. Adjust them in the stage 1 prototype.

| Use | Duration | Method |
| :- | :- | :- |
| Hover | 150 ms | CSS transition |
| Card movement after a filter | 250 ms | Web Animations API, visible cards only |
| Change of area | 300 ms | View Transitions API |
| Poster to modal | 350 ms | View Transitions API |

With `prefers-reduced-motion`, each movement becomes an immediate change or a short fade.

### Performance target

Test with 1,000 invented cards. Hover, scroll and area changes must stay at 55 frames per second or more on the development PC.
Use `content-visibility: auto` on the cards. Add list virtualisation only if the measurement fails.

## Stages

Each stage ends with a working application or a passing test suite. The estimates use the formula in `CLAUDE.md`.
A separate brief is necessary for each task. Each brief must name the skills and ask for no unnecessary code.

### Stage 0: Prerequisites (owner)

1. Install Rust with `rustup`. The C++ build tools, the Windows SDK and WebView2 are already on the development PC.
2. Install the Tauri CLI: `cargo install tauri-cli --locked`.
3. Install `cargo-audit`: `cargo install cargo-audit --locked`.
4. Install the GitHub CLI and run `gh auth login`.

**Check:** `cargo --version`, `cargo tauri --version`, `cargo audit --version` and `gh auth status` succeed.

### Stage 1: Skeleton and motion prototype

| Task | Agent | Deliverable | Estimate |
| :- | :- | :- | :- |
| 1.1 | `coder` | Tauri project, Content Security Policy, capability, command list, `.gitignore` entries | 60,000 |
| 1.2 | `coder` | Areas, cards, hover, details modal and reduced motion, with invented data | 90,000 |

**Acceptance:** the window opens, the three areas and the modal work with the mouse and the keyboard, and no policy violation
appears in the console. The performance target passes. The owner approves the appearance before stage 4.

### Stage 2: Core data (after 1.1)

| Task | Agent | Deliverable | Estimate |
| :- | :- | :- | :- |
| 2.1 | `coder` | `models.rs`: results, status and description, with tests | 60,000 |
| 2.2 | `coder` | `config.rs`: settings, credentials and import, with tests | 65,000 |
| 2.3 | `coder` | `tmdb.rs`: client and retries, with tests | 70,000 |
| 2.4 | `coder` | `plex.rs`: client and paging, with tests | 70,000 |

Do task 2.1 first. Then do tasks 2.2, 2.3 and 2.4 in parallel, because they change different files. The orchestrator adds
the module declarations and all dependencies before the parallel tasks start.

**Acceptance:** all tests pass without internet access. A test proves that no error text contains a test token or key.

### Stage 3: Scanner

| Task | Agent | Deliverable | Estimate |
| :- | :- | :- | :- |
| 3.1 | `test-creator` | Tests for each rule in "Behaviour to keep" | 75,000 |
| 3.2 | `coder` | `scanner.rs`: both scans, limits and cancellation | 85,000 |

**Acceptance:** the tests from 3.1 pass. Cancellation stops a scan in less than 1 second with a slow mock server.

### Stage 4: Connect the page

| Task | Agent | Deliverable | Estimate |
| :- | :- | :- | :- |
| 4.1 | `coder` | Commands, scan channel and poster protocol | 80,000 |
| 4.2 | `coder` | Live results, statistics, progress, search, filters and log | 90,000 |
| 4.3 | `coder` | Settings modal, first start, error messages | 65,000 |

Do these tasks in sequence, because they share files.

**Acceptance:** a scan of the real library operates from start to finish, and each function in `README.md` is available.

### Stage 5: Compare and review

| Task | Agent | Deliverable | Estimate |
| :- | :- | :- | :- |
| 5.1 | Orchestrator | Comparison of the Python and Rust results for the same library on the same day | Not delegated |
| 5.2 | `code-reviewer` | Review against both standards, with `cargo audit` | 100,000 |
| 5.3 | `black-box-tester` | Test of the release build against `README.md` and "Interface design" | 70,000 |

While the AVG web shield is active, the Python version cannot connect to TMDb on the development PC. For task 5.1, the owner
pauses the web shield, then starts it again after the comparison.
Give `black-box-tester` a copy of the "Interface design" section, not this file.

**Acceptance:** each difference in 5.1 is a listed change or a corrected defect. No major finding stays open.

### Stage 6: Release

1. Update `README.md` for the Rust version (`document-writer`, 50,000).
2. Build the installer with `cargo tauri build -- --locked`.
3. Get approval from the owner, then delete `src/` and `pyproject.toml`. The git history keeps the Python version.

## Risks

| Risk | Action |
| :- | :- |
| The View Transitions API is slow with many cards. | Test in stage 1. Give a transition name only to the selected card. Use the Web Animations API if the target fails. |
| The web view does not support an effect. | The action works without the animation (CS-37). |
| The Plex API returns different fields from those that `plexapi` shows. | In task 2.4, compare with one real response. Do not commit the response. |
| The Rust trust store does not accept the AVG certificate. | In task 2.3, make one HTTPS request to TMDb by hand while the AVG web shield is active. |
