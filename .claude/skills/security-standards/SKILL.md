---
name: security-standards
description: Security standards for this repo (Rust, Tauri 2). Use before you change or review a command, a capability, credentials, HTML rendering, logging, outbound calls, Tauri configuration or dependencies.
---

# Security Standards

Each rule has an ID. When you review, cite the ID.

## Trust boundaries

| Source | Trust | Enters at |
| :- | :- | :- |
| Arguments of a Tauri command | Untrusted: a script injection in the page can call each permitted command | `commands.rs` |
| Requests to the `poster` protocol | Untrusted, for the same reason | Poster protocol handler |
| Plex response | Untrusted content: titles, summaries and images | `plex.rs`, `ui/` |
| TMDb response | Untrusted content: the public can edit it | `tmdb.rs`, `ui/` |
| `settings.json` | Untrusted format: a user or a program can edit it | `config.rs` |
| Operating system credential store | Trusted, confidential | `config.rs` |

The Rust process holds the credentials. The web view must never hold them after the user saves the settings.

## Secrets

- **SEC-01** Keep the Plex token and the TMDb key in the credential store of the operating system only. Do not write them to
  `settings.json`, logs, tests, fixtures or issues. If the store is not available, show an error.
- **SEC-02** No command returns a credential. The settings command tells the page only whether each credential exists.
- **SEC-03** Send the Plex token in the `X-Plex-Token` header and a TMDb read access token in the `Authorization`
  header. Never put the Plex token in a URL. A TMDb v3 key must go in the query string, so SEC-04 is mandatory.
- **SEC-04** Call `reqwest::Error::without_url()` before you log, store or display a request error. The default text can
  contain the full URL, which includes the TMDb v3 key.
- **SEC-05** Hold credentials in a type whose `Debug` output is redacted. Do not derive `Serialize` for that type.
- **SEC-06** If a secret enters a commit, revoke it first. Then remove it from the history with approval.

## Input

- **SEC-10** Validate each command argument in Rust: type, length and range. Checks in the page are only for convenience.
- **SEC-11** Parse the server URL with a URL parser. Accept only `http` and `https`. Reject a URL that contains a user name,
  a password, a query or a fragment.
- **SEC-12** The `poster` protocol accepts only a result type and a numeric ID. Rust finds the image address from the
  current scan. The page must never supply a URL or a path.
- **SEC-13** Limit the size of each response body that you read. For a poster, forward only JPEG, PNG or WebP data,
  and set the matching `Content-Type`.

## Page and output

- **SEC-20** Put response text in the page with `textContent`. Do not use `innerHTML`, `outerHTML`, `insertAdjacentHTML`,
  `document.write` or `eval`.
- **SEC-21** Rust opens external links. The page sends a result type and a numeric ID, and Rust builds the
  `https://www.themoviedb.org/` address. Do not give the page a general command to open a URL.
- **SEC-22** Do not load scripts, styles, fonts or images from the internet into the page. Package them with the application.
- **SEC-23** An error that reaches the page contains a stable code and a fixed message. The application has no log file.
  If you add one, apply SEC-04 before you write the detail to it.

## Tauri configuration

- **SEC-30** Set a Content Security Policy. Start from `default-src 'none'` and permit only what the page uses: its own scripts
  and styles, the IPC endpoint and the `poster` protocol. Do not add `unsafe-inline`, `unsafe-eval` or a remote host.
- **SEC-31** Tauri permits every registered command by default. List the application commands with `AppManifest::commands`
  in `build.rs`, then permit each one in a capability.
- **SEC-32** Use one capability for the `main` window, with specific permissions. Do not give remote content a capability.
  Do not add the shell, file system or HTTP plugins, because Rust does that work.
- **SEC-33** Do not enable the `devtools` feature in a release build. Do not use a setting whose name starts with `dangerous`.
- **SEC-34** The application must not listen on a network port.

## Outbound calls

- **SEC-40** Use HTTPS for TMDb. Do not disable certificate validation for any host.
- **SEC-41** `http` is permitted for the Plex server because many home servers use it. If the host is not a loopback or
  private address, warn the user that the token travels without encryption.
- **SEC-42** Disable automatic redirects in the clients that send credentials. `reqwest` does not know that
  `X-Plex-Token` is a secret, so a redirect could send it to a different host.

## Privacy

- **SEC-50** The library contents and the watch history are personal data. Do not log titles above `debug` level.
  Do not send them to any service except the title search on TMDb.
- **SEC-51** Treat the GitHub repository and its issues as public. Do not commit or attach an export of a library,
  a local address or a screenshot of a real library without approval.

## Dependencies

- **SEC-60** `cargo audit` reports no known vulnerability. If you must accept one, record the advisory, the reason and the
  review date in `src-tauri/.cargo/audit.toml`.
- **SEC-61** Before you add a crate, check its owner, its last release date and its licence. Get crates from crates.io only.
- **SEC-62** Build releases with `--locked`, so that the build uses the versions that you audited.

## Review method

1. Follow each untrusted source in the table to each place that uses it.
2. For each finding, give the attacker, the input and the result. If you cannot, report it as hardening.
3. Run `cargo audit` in `src-tauri/`. Search the git history for secrets.
4. Compare the registered commands with the capability file. Each command that the page does not use is a finding.
5. Report which rules pass, which fail and which you could not check.
