# Postmortem: official 0.10.2 replaced the fork build

Date: 2026-12-05
Status: root-caused; fork channel fix implemented, release not yet published
System: Handy fork (`BigFoxMedia/Handy`) / Tauri updater
Severity: sev2
Owner: OpenCode lead session

## Summary

The fork's 0.10.1 build still used upstream's updater endpoint and public key.
When the user clicked "check for updates", Handy fetched
`cjpais/Handy`'s `latest.json`, saw official 0.10.2, and installed it over the
fork. The fork's remote-STT and updater modifications disappeared. The
official installation now embeds the upstream endpoint and key, so it cannot
switch itself to the fork channel; it needs a manual fork install once.

## Impact

- The user lost the fork build and its modifications.
- The in-app updater became an upstream delivery mechanism.
- The fork's version 0.10.1 was older than official 0.10.2, so the update was
  always offered.
- No data loss; the change was to the application binary.

## Timeline

| Time       | Event                                                                          | Evidence                       |
| ---------- | ------------------------------------------------------------------------------ | ------------------------------ |
| 2026-11-15 | Fork 0.10.1 artifacts built; `tauri.fork.conf.json` disables updater artifacts | `dist-artifacts/`, fork config |
| 2026-12-05 | User clicks update check, downloads official 0.10.2                            | User report/screenshot         |
| 2026-12-05 | `tauri.conf.json` updater endpoint and pubkey confirmed upstream               | Repo inspection                |
| 2026-12-05 | Fork endpoint, pubkey, version 0.10.3, and release workflow implemented        | Worktree                       |

## Detection

The user detected the overwrite after the fact. No automatic gate checked
which repository the updater endpoint pointed at. The fork build QA did not
exercise the update checker, and the fork build workflow only uploaded
artifacts, not a fork `latest.json`.

## Root cause

Direct cause:

- `src-tauri/tauri.conf.json` used
  `https://github.com/cjpais/Handy/releases/latest/download/latest.json` and
  the upstream minisign public key.
- `src-tauri/tauri.fork.conf.json` disabled updater artifacts but did not
  override the updater endpoint or key.
- No fork release existed, so no fork `latest.json` could be served.

Enabling conditions:

- The fork version (0.10.1) was below the official release (0.10.2).
- The updater plugin compares versions and downloads whichever manifest the
  endpoint serves.
- The fork's CI built installers but did not publish a fork release or manifest.

Why it persisted: the updater endpoint is a static config value; a fork build
inherits it unless explicitly overridden. There was no CI assertion that the
endpoint was fork-owned.

## Why it reached production

- Unit tests: no updater endpoint assertion.
- Integration/e2e: no fork-build update-check test.
- QA: update checker and fork channel were not in the remote-STT QA scope.
- Review: `tauri.fork.conf.json` was treated as a build-signing concern, not an
  update-channel concern.
- Deployment validation: no manifest ownership check.
- Monitoring: none.

## Fix

- `src-tauri/tauri.conf.json`:
  - endpoint now `https://github.com/BigFoxMedia/Handy/releases/latest/download/latest.json`
  - pubkey now the fork minisign public key
  - version bumped to `0.10.3` (above official 0.10.2)
- `src-tauri/tauri.fork-release.conf.json`: updater artifacts enabled for the
  release workflow.
- `.github/workflows/build.yml`: `sign-updater` input and updater-signing env,
  independent of Authenticode/Apple signing; `includeUpdaterJson` only when
  requested.
- `.github/workflows/fork-release.yml`: draft fork release, Linux and Windows
  builds, signed updater artifacts and `latest.json`.
- `src/components/update-checker/portableInstaller.ts`: fork releases page and
  fork installer URLs.
- `docs/fork-updater.md`: key, secret, release, and one-time reinstall runbook.

Regression checks:

- The fork manifest URL must return a fork manifest, not upstream.
- A fork build's update check must not offer official 0.10.2.
- A fork release must download, relaunch, and keep remote-STT changes.
- The portable installer test asserts the fork release URL.

## What worked

- The repo remote (`origin = BigFoxMedia/Handy`) and public release URL made a
  fork-owned channel possible.
- Tauri's updater supports a fork-specific minisign key and endpoint.
- `tauri-action` can include `latest.json` in a release.

## What did not work

- The fork build disabled updater artifacts but left the upstream endpoint.
- The fork build had no release step, so no fork manifest existed.
- The update checker had no ownership check or error message that the endpoint
  was upstream.

## Corrective actions

| Priority | Action                                                    | Owner      | Due            | Issue/PR           | Done      |
| -------- | --------------------------------------------------------- | ---------- | -------------- | ------------------ | --------- |
| P0       | Add fork `TAURI_SIGNING_PRIVATE_KEY` and password secret  | Repo owner | before release | GitHub secrets     | no        |
| P0       | Run Fork Release, publish `v0.10.3`, verify fork manifest | Repo owner | 2026-12-05     | `fork-release.yml` | pending   |
| P0       | Install fork 0.10.3 manually on the affected machine      | User       | 2026-12-05     | installer          | pending   |
| P1       | Add CI assertion that the updater endpoint is fork-owned  | Handy CI   | next build     | workflow           | code done |
| P2       | Add a release-channel check to QA                         | Handy QA   | next build     | evidence           | pending   |

## Prevention rule

Every fork build must override the updater endpoint and public key, and CI must
fail if the endpoint points at upstream. A fork release workflow must publish a
signed `latest.json`; artifact-only builds are not an update channel. The
official app cannot be converted in place when it already embeds upstream
credentials; a one-time fork install is required.
