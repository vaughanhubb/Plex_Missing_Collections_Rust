---
name: coding-standards
description: Coding standards for this repo (Rust, Tauri 2, plain JavaScript, CSS motion, tests). Use before you write, change, test or review code here.
---

# Coding Standards

Each rule has an ID. When you review, cite the ID.
`rustfmt`, Clippy and the compiler find layout and type errors, so these rules cover only what those tools cannot find.

The Python code in `src/` is the reference for behaviour. Fix defects in it, but do not add features to it.

## Boundaries

- **CS-01** Rust does all network, credential, file and comparison work. The page in `ui/` only displays results and
  sends user actions.
- **CS-02** Before you add a helper, search `src-tauri/src/` and the shared modules in `ui/`. Put code that two
  callers need in a shared module. Keep other code next to its only caller.
- **CS-03** Keep the Plex and TMDb wire formats private to `plex.rs` and `tmdb.rs`. Other code uses the types in
  `models.rs`.
- **CS-04** Command names, event names and serialised fields are a contract with `ui/`. Change both sides and their
  tests in the same commit. Serialise field names as `camelCase`.
- **CS-05** Keep `#[tauri::command]` functions thin: validate, call a module, map the error. Modules other than
  `lib.rs`, `commands.rs` and the poster protocol handler must not depend on Tauri types, so that tests run without a window.
- **CS-06** Compute the status, the counts and the description of a result in Rust only. The page must not
  calculate them again.

## Rust

- **CS-10** Do not use `unwrap`, `expect`, `panic!` or unchecked indexing on data from outside the process.
  `expect` is permitted for a programming error, with a message that states the invariant. Tests are exempt.
- **CS-11** Each module returns a typed error (`thiserror`). A command returns a serialisable error with a stable
  code and a safe message (see SEC-23).
- **CS-12** Treat each Plex and TMDb field as optional unless the API documentation guarantees it. Handle the missing
  value where the data enters. Use an enum for a closed set of states, not a string.
- **CS-13** Do not block the async runtime. Use `tokio` for waits and network calls. Use `spawn_blocking` for the
  credential store and for slow file work.
- **CS-14** Do not hold a `std::sync` lock across an `.await`. Copy the value that you need, then release the lock.
- **CS-15** Limit the number of concurrent requests. Each limit is a named constant.
- **CS-16** Give each request a timeout. A scan must stop when the user cancels it, which includes waits for a retry.
- **CS-17** Only `tmdb.rs` retries TMDb failures. For status 429, obey `Retry-After`, with a maximum wait and a
  maximum number of attempts.
- **CS-18** One failed item must not stop a scan. Report it as an error result for that item. An invalid credential is
  different: stop the scan and tell the user.
- **CS-19** Only one scan can run at a time. The page must ignore events from an earlier scan.
- **CS-20** Do not use `unsafe`. Set `unsafe_code = "forbid"` in the lint table of `Cargo.toml`.
- **CS-21** Borrow where the caller keeps the value. Do not add a trait, a generic or a builder for one implementation.
- **CS-22** Add a dependency only if the standard library, Tauri or a current dependency cannot do the work. Enable only
  the features that the code uses. Commit `Cargo.lock`.

## JavaScript and CSS (`ui/`)

- **CS-30** Use plain JavaScript modules. Do not add a framework, a bundler or npm packages.
- **CS-31** Attach events with `addEventListener`. Do not use inline handlers or inline `style` attributes, because
  the Content Security Policy blocks them.
- **CS-32** Use `<dialog>` with `showModal()` for each modal. Return the focus to the control that opened it.
- **CS-33** Content that appears on hover must also appear on keyboard focus. A modal must contain the same facts,
  because touch users cannot hover.
- **CS-34** Animate `transform` and `opacity` only. Do not animate layout properties such as `width` or `top`.
- **CS-35** Define durations and easing curves as CSS custom properties in one place.
- **CS-36** Obey `prefers-reduced-motion`: replace movement with an immediate change or a short fade.
- **CS-37** Every action must work without its animation. Check for `document.startViewTransition` before you call it.
- **CS-38** An animation must not delay input. A new action during an animation must take effect immediately.
- **CS-39** Do not show a status by colour alone. Add text or an icon with a text alternative.

## Tests

- **CS-40** Each behaviour change has a test that fails without the change.
- **CS-41** Tests do not call Plex or TMDb, and do not read or write the real credential store. Use a local mock HTTP server.
- **CS-42** Use invented titles and tokens in fixtures. Do not copy data from a real library.
- **CS-43** Pass the current date into comparison code. A test must not depend on the day when it runs.
- **CS-44** Cover boundary values, missing fields, cancellation and upstream failure, not only the successful path.

## Comments and documentation

- **CS-50** Comments give the reason: a limit, a workaround or an external rule. Do not repeat the code.
- **CS-51** A number has one source. If the README or a comment repeats a limit, it must agree with the constant.

## Completion check

Run the cargo commands in `src-tauri/`. Run `node --test` at the repo root.

1. `cargo fmt --check` exits with code 0.
2. `cargo clippy --all-targets --locked -- -D warnings` exits with code 0.
3. `cargo test --locked` passes.
4. `node --test` passes, if you changed `ui/`.
5. You operated the changed screen with the mouse, with the keyboard and with reduced motion, if you changed `ui/`.
6. You compared the diff with each rule above that applies to the changed files.
