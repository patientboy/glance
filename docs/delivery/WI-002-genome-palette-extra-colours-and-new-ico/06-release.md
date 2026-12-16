# WI-002 Release: Genome palette, extra colours and new icons

Gate: MERGED (pull request #10 into main as 759b451, after #9; all six checks green on f827e79 including the macOS, Android and iOS builds; released as v0.5.0)

Pull request #10 on patientboy/glance, branch `wi-002-genome-palette-icons` at `341d581`, base
`wi-001-warn-unverified-login` (#9). Stacked: #8 (base `main`) ← #9 ← #10. Not merged. Results
below are as reported by the coordinator from GitHub; I couldn't run `gh` here.

## CI
| Check | Result | Run |
|---|---|---|
| Checks / Rust lint and tests (Windows) | pass (13m57s) | #10 checks |
| Checks / TypeScript and pipeline (type-check, pipeline tests, new `check:style` and `test:style`, frontend build) | pass (21s) | #10 checks |
| Build / Windows, macOS, Android, iOS | not run | `build.yml` only runs on pull requests into `main`; #10's base is #9's branch |

Local, from `05-implementation.md` and `05-code-review.md` (Windows, 2026-12-15): typecheck,
`check:style`, style tests 17/17, pipeline tests 8/8, frontend build, clippy 0 errors,
`cargo test --lib` 49/49. The code reviewer regenerated the desktop icons from the source and got
byte-identical files.

Workflows (checked in the repo): `checks.yml` runs the two new style steps in the `web` job.
`build.yml` runs `npx tauri icon src-tauri/icons/source/icon.json` right after
`tauri android init --ci` and `tauri ios init --ci`, with no `env`, no secrets and no `|| true`;
the Android signing secrets stay on the later `Sign APK` step. No new npm or Rust package. The
generated `src-tauri/icons/android/` and `icons/ios/` are git-ignored; `src-tauri/gen/` already was.
Security condition SEC-2 is still open on one point: the Android and iOS job logs must show the
icons written into `gen/...`. Only a Build run can show that.

## Platforms
| Platform | Built | Tested how | Not tested |
|---|---|---|---|
| Windows | yes, by Checks (Rust and frontend); no installer | style checks; browser preview in Dark and Light; 32 px PNG looked at | the installed app, taskbar/installer/tray icon, high DPI |
| macOS | not built | none | `icon.icns` (newly listed in `tauri.conf.json`): Dock, Finder, menu-bar tray |
| Android | not built | the generated launcher image looked at before commit | the new CI icon step; adaptive icon on a device (no clipping) |
| iOS | not built | none | the new CI icon step; home-screen icon |
| Linux | not built (no Linux job) | none | icons generated, never built or seen: owner accepted (REL-04) |

## What changes for people
- New look across every screen: Genome's black and white with one orange-red accent, in Dark and
  Light, replacing the blue. Extra colours for warnings, errors, success and information.
- Every in-app icon redrawn in one line style; six now show a clearer meaning.
- New app icon (a screen on a stand with a small light in the corner) on Windows, macOS, Android
  and iPhone; Linux too, untested.
- Accessibility: a visible focus ring on every control, reduced motion respected, toasts read out
  by screen readers, toggle buttons announce on/off.

## Release notes (for the next version)
- **A new look.** Glance has a new black-and-white design with a single orange-red accent, in both
  Dark and Light, and clearer colours for warnings, errors and status.
- **New icons.** A new app icon, and all icons inside the app redrawn in one consistent style.
- **Easier to use with a keyboard or screen reader.** Every control shows where the focus is,
  animations calm down when your system asks for reduced motion, and notifications are read aloud.
- Linux: the new app icon is included but hasn't been checked on Linux yet.

## For the owner
1. Merge after #9 (see WI-001's `06-release.md` for the order and the squash-merge rebase). After
   #9 merges, set #10's base to `main`; the Build workflow then runs on #10. Before merging, check:
   all four jobs pass, and the "Generate Android app icons" and "Generate iOS app icons" steps log
   paths under `src-tauri/gen/`. If you can, install the `Glance-Android` APK artefact and look at
   the launcher icon, and open the `Glance-macOS` .dmg to see the Dock icon.
2. Nothing is tagged. Decide: (a) whether WI-001 and WI-002 go out together in the next release
   (recommended: one visual change, one behaviour change, both on `main` by then); (b) the
   version: last tag `v0.4.1`; a new design and icon suits `v0.5.0`. Tag only after the Build run
   on `main` is green:
   ```
   git switch main && git pull
   git tag v0.5.0
   git push origin v0.5.0
   ```
   The tag build signs the updater artefacts and writes `latest.json` for Windows and macOS; paste
   the release notes above (with WI-001's) over the generated notes.
3. One-time: none. The APK is still signed with the same key, so phones update over the old app.
4. Risks: the phone icon step has never run in CI; if it fails, the Android and iOS jobs fail (and a
   tag build would publish nothing). Desktop users updating in place may see the old icon until the
   OS refreshes its icon cache. Not tried in the real Tauri window or at high DPI. Linux untested.

## Merged and released (2026-12-16)
- Merged: #8 as 3f698b2, #9 as 6137c97, #10 as 759b451 (merge commits), each after its full CI passed.
- Security condition SEC-2 closed: the #10 Build logs show 25 Android launcher icons and 18 iOS app
  icons written after `init --ci` created the projects under `src-tauri/gen/`.
- Tagged `v0.5.0` on 759b451 with the owner's approval. The macOS job twice got no GitHub Mac runner
  ("not acquired by Runner"; capacity, not code), so Publish skipped; the third rerun of the same run
  passed and published "Glance 0.5.0" with the Windows installer, macOS .dmg and updater bundle,
  Android .apk, unsigned iOS .ipa, signatures and `latest.json` (version 0.5.0 for Windows and both
  macOS architectures, read back from the live release).
- Still not tried on a real Mac, phone, high-DPI screen or Linux; the tray icon is unseen.
