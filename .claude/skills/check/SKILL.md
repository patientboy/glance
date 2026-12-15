---
name: check
description: Runs Glance's local quality gates (TypeScript type-check and build, pipeline tool tests, Rust lint and tests) and the browser preview, the same checks CI runs on a pull request, and reports each result plainly. Use before committing, at the end of a work item's verify stage, when the owner asks whether the project is healthy, or to reproduce a CI failure.
---

# Checking Glance

The same gates as the `Checks` workflow (`.github/workflows/checks.yml`), run here so a pull request
goes up green. Run them from the repository root; read every output to the end.

| # | Gate | Command | Takes |
|---|---|---|---|
| 1 | TypeScript | `npm run typecheck` | ~10 s |
| 2 | Pipeline tool | `npm run test:pipeline` | ~1 s |
| 2a | Style (contrast, signal roles, colour literals, status distinctness, icon sources) | `npm run check:style` | ~1 s |
| 2b | Style check tests | `npm run test:style` | ~1 s |
| 3 | Rust lint | `cargo clippy --all-targets` (in `src-tauri`) | 1-3 min |
| 4 | Rust tests | `cargo test --lib` (in `src-tauri`) | 1-3 min |
| 5 | Frontend build | `npm run build` | ~10 s |

On Windows, cargo is at `%USERPROFILE%\.cargo\bin\cargo.exe` if it isn't on the PATH.

Rules:
- Clippy must report no **errors**. Warnings are reported, not yet a failure (21 style warnings
  existed when the gate was introduced; see `docs/process/operating-model.md`). Don't add new ones.
- `check:style` prints every token pair and ratio in Dark and Light; read the failures at the end.
  A new colour is a token in both blocks of `src/style.css`, never a literal; the allowlist and
  the signal roles live in `scripts/check-style.mjs`, each with its reason.
- `cargo fmt` is not a gate yet: the code predates it, and reformatting everything at once is a
  separate change.
- A failing test is a defect in the change. Report the test, the assertion and what it means;
  never skip, weaken or delete it to get a pass.
- These run on Windows here and in CI; macOS, Linux, Android and iOS are only **built** by the
  `Build` workflow. Say which platforms a result covers.

## The browser preview (anything a person sees)

1. `npx vite --port 1431 --strictPort` in the background.
2. Open `http://localhost:1431/` with the browser preview tools. Tauri isn't there, so before
   loading the app, define `window.__TAURI_INTERNALS__` with `invoke(cmd, args)` returning what
   each command the screen needs would return (`platform`, `list_peers`, `probe`,
   `plugin:app|version`, `plugin:event|listen`, ...), `transformCallback`, and
   `metadata.currentWindow.label = "main"`; then `await import('/src/main.ts?mock=1')`.
3. Walk the flow; check Dark and Light, 375 px, keyboard only, and the console.
4. Stop the server by the process listening on port 1431 when done.

A preview proves the UI's logic and look with mocked answers. It doesn't prove the native side or
real servers: say so when reporting.

## Reporting

One line per gate: passed / failed (with the first failing line) / not run (why). Then what the
results cover and what they don't (platforms, real machines).
