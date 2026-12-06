# Self-hosted CI builds

Date: 2026-12-06

Handy's fork builds should not consume GitHub-hosted Actions minutes. GitHub
Actions remains the orchestrator; the jobs run on self-hosted runners.

## Current runners

- `handy-linux` — registered on `ci-runner` (`192.168.30.70`), labels
  `self-hosted, Linux, X64, handy-linux`. This is the default Linux build,
  test, lint, and Nix runner.
- `handy-windows` — not registered yet. A Windows runner is required for the
  MSI build (WiX only runs on Windows) and for the normal Windows NSIS build
  path. Register it on a Windows host with labels
  `self-hosted, Windows, X64, handy-windows`.

## Workflow behaviour

- `build.yml` accepts an optional `runner` input; empty keeps the old
  platform value, so existing GitHub-hosted jobs still work.
- `fork-build.yml` is manual only and builds Linux on `handy-linux`. Windows is
  opt-in with the `build-windows` dispatch input and uses
  `HANDY_WINDOWS_RUNNER` when set.
- `fork-release.yml` creates the release and builds Linux on `handy-linux`.
  Windows uses the repository variable `HANDY_WINDOWS_RUNNER`; until a Windows
  runner is registered it falls back to `windows-latest` (GitHub-hosted).
- `main-build.yml` is manual only. Its Linux jobs use `handy-linux`; macOS,
  ARM, and Windows still need their own runners or GitHub-hosted minutes.
- `test.yml`, `code-quality.yml`, and `nix-check.yml` run on `handy-linux`.

## Windows runner

On a Windows host:

1. Install a GitHub Actions runner for `BigFoxMedia/Handy`.
2. Configure it with labels `self-hosted, windows, x64, handy-windows`.
3. Run it as a service.
4. Set the repository variable `HANDY_WINDOWS_RUNNER=handy-windows`.
5. Verify a Fork Release Windows job reports the runner name
   `handy-windows`, not `windows-latest`.

Do not put signing keys or other secrets in the runner workspace; keep them in
GitHub Actions secrets.
