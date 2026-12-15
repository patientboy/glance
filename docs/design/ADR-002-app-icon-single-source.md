# ADR-002: One app icon source, phone icons generated in CI after project init

Status: accepted (WI-002)  
Date: 2026-12-15

## Context

Desktop bundles read icons from `src-tauri/icons/` (listed in `tauri.conf.json > bundle.icon`).
Android and iOS read them from the generated projects under `src-tauri/gen/`, which is ignored by
git and recreated on every CI build by `tauri android init --ci` / `tauri ios init --ci`. Those
commands use Tauri's template icon. `tauri icon` writes phone icon sets into `gen/` only when the
projects already exist (otherwise into `icons/android` and `icons/ios`, which nothing reads). So
before WI-002 the phone builds shipped Tauri's default icon, and nothing showed it.

## Decision

- One source: `src-tauri/icons/source/` holds the full-tile SVG, a mark-only foreground SVG for
  Android's adaptive icon, and a `tauri icon` manifest (`icon.json`). Every icon file in the
  repository is generated from it with `npx tauri icon src-tauri/icons/source/icon.json`;
  generated files are committed, never edited by hand.
- In `build.yml`, the Android and iOS jobs run the same command right after `init --ci`, so the
  icons are written into the freshly generated projects. A failure fails the job.
- `icons/icon.icns` is listed in `bundle.icon` so macOS uses the full size range.

## Alternatives

- Commit `src-tauri/gen/android` and `gen/apple`: icons would persist, but the projects would
  drift from the Tauri version and every CLI upgrade would need a manual re-init. Rejected.
- Copy `icons/android` / `icons/ios` into `gen/` with shell steps: works, but duplicates paths
  the CLI already knows. Rejected for the one-command step.

## Consequences

A new icon means editing the source and re-running one command. Phone icons are only proven by a
CI build (log paths and artefacts), not by `checks.yml`. Linux has no CI build, so its PNG icons
are generated but unverified.
