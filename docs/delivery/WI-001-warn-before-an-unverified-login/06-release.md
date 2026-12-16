# WI-001 Release: Warn before an unverified login

Gate: MERGED (pull request #9 into main as 6137c97, after #8 as 3f698b2; all six checks green on ff5c779 including the macOS, Android and iOS builds; nothing tagged or released)

Pull request #9 on patientboy/glance, branch `wi-001-warn-unverified-login` at `8b92718`, base
`foundation/operating-model-and-trust` (#8). Stacked: #8 (base `main`) ← #9 ← #10 (WI-002).
Not merged. Results below are as reported by the coordinator from GitHub; I couldn't run `gh` here.

## CI
| Check | Result | Run |
|---|---|---|
| Checks / Rust lint and tests (Windows) | pass (20m41s) | #9 checks |
| Checks / TypeScript and pipeline (type-check, pipeline tests, frontend build) | pass (23s) | #9 checks |
| Build / Windows, macOS, Android, iOS | not run | `build.yml` only runs on pull requests into `main` (`on.pull_request.branches: [main]`), and #9's base is #8's branch |

Local, from `05-implementation.md` and `05-code-review.md` (Windows, 2026-12-15): typecheck,
pipeline tests 8/8, frontend build, clippy 0 errors (20 warnings, all in untouched code),
`cargo test --lib` 49/49 (12 new). No failing test.

Workflows: this change adds no source folder, dependency or generated file that CI misses. It
writes one new runtime file (`unverified-logins.json`, in the app's data folder, not the repo).
No workflow change in this pull request.

## Platforms
| Platform | Built | Tested how | Not tested |
|---|---|---|---|
| Windows | yes, by Checks (Rust build, clippy, tests); no installer | unit and handshake tests against fake servers; browser preview of the dialog with mocked commands | the installed app; a real Mac (ARD) or VNC-password server |
| macOS | not built for this change (#8 built macOS earlier) | none | everything; pure Rust/TypeScript, no platform code, so low risk |
| Android | not built | none | the dialog on a phone: 44 px checkbox row, soft keyboard, Android back = "Don't connect" (UX review: not checked) |
| iOS | not built | none | as Android |
| Linux | not built (no Linux job; REL-04) | none | everything |

## What changes for people
- Before Glance sends a Mac (Screen Sharing) password or a VNC password to a server it has
  never verified, it stops and asks: "Glance can't confirm this server's identity". Nothing is
  sent until you choose "Connect anyway"; "Don't connect" is the default button and Escape.
- On a Tailscale address you can tick "Don't warn me again for this machine". On any other
  address it asks every time.
- When a server offers both, Glance now picks the encrypted (RSA-AES) login over Apple's.
- "Forget server identity" also forgets the "don't warn me again" choice.
- Reconnect doesn't ask again for the login you just approved.
- Servers with an encrypted login or no password: no change.

## Release notes (for the next version)
- **Safer logins to Macs and VNC servers.** Apple Screen Sharing and VNC-password logins can't
  prove which machine is answering. Glance now warns you before sending your password to a
  server it hasn't verified, and sends nothing unless you choose "Connect anyway".
- On Tailscale addresses you can turn the warning off for a machine; elsewhere it always asks.
- When a server offers an encrypted login as well, Glance now uses it.
- "Forget server identity" also clears the warning choice for that machine.

## For the owner
1. Merge in order: #8, then #9, then #10. Use the same merge method each time. If #8 is
   squash-merged, #9 will still carry #8's original commit; before merging #9, rebase it onto
   `main` (`git fetch && git rebase --onto origin/main origin/foundation/operating-model-and-trust wi-001-warn-unverified-login`
   then `git push --force-with-lease`) and do the same for #10 onto #9.
2. After #8 merges, set #9's base to `main` (GitHub does it automatically only if #8's branch is
   deleted on merge). The full Build workflow (Windows, macOS, Android, iOS) then runs on #9: wait
   for all four before merging it. That is the first time this change is built off Windows.
3. Nothing is tagged. To release, once #8 to #10 are on `main` and the Build run on `main` is green,
   you decide: (a) whether this ships in the next release (recommended together with WI-002);
   (b) the version. The last tag is `v0.4.1`; this is a user-visible behaviour change, so `v0.5.0`
   would fit (or `v0.4.2`). Then:
   ```
   git switch main && git pull
   git tag v0.5.0
   git push origin v0.5.0
   ```
   The tag build sets the version in `tauri.conf.json` and `package.json`, signs the updater
   artefacts, writes `latest.json` (Windows, macOS Apple Silicon and Intel) and creates the release
   with generated notes: paste the release notes above over them.
4. One-time: none. Risks: real Mac/VNC servers not tried; phones not built; a Mac user who
   connects off Tailscale will now see the warning every time (owner's decision).
5. Repo housekeeping, not blocking: committed versions say `0.3.0` (CI takes the version from the
   tag; `src-tauri/Cargo.toml` is never updated).

## Released (2026-12-16)
Shipped in v0.5.0 together with WI-002 (tag on 759b451). See WI-002's `06-release.md` for the run.
Still not tried against a real Mac (ARD) or VNC-password server.
