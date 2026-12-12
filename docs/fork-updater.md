# Fork-only updater

Handy's updater must never install upstream `cjpais/Handy` releases into this
fork. The fork build uses its own updater endpoint, public key, and release
manifest.

## Why 0.10.2 replaced the fork

The 0.10.1 fork build inherited the upstream updater config:

```text
endpoint: https://github.com/cjpais/Handy/releases/latest/download/latest.json
pubkey:   upstream cjpais minisign key
```

So the in-app update check downloaded official 0.10.2 and replaced the fork
binary. That installation now embeds the upstream endpoint and key; it cannot
switch itself to the fork channel. Install a fork build once manually.

## Current fork config

`src-tauri/tauri.conf.json` now points at:

```text
endpoint: https://github.com/BigFoxMedia/Handy/releases/latest/download/latest.json
pubkey:   the fork minisign public key
```

The public key is committed; the private signing key is not.

`src-tauri/tauri.fork.conf.json` still disables updater artifacts for ordinary
artifact-only builds, so a routine build without a signing key never fails.

`src-tauri/tauri.fork-release.conf.json` enables updater artifacts for the
release workflow.

## Signing key

A fork keypair was generated at:

```text
/home/dev/.config/handy-fork/updater.key       # private, never commit
/home/dev/.config/handy-fork/updater.key.pub   # public, already in tauri.conf.json
```

The private key has no password. To use CI, add the contents of
`updater.key` as the GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` on
`BigFoxMedia/Handy`. If you regenerate the key with a password, add that as
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Never commit either.

If the key is lost, existing fork installs cannot verify future updates; keep a
backup.

## Publishing a fork release

1. Bump the fork version above the official one. This branch uses `0.10.4` (upstream base `v0.10.3`).
2. Run the **Fork Release** workflow
   (`.github/workflows/fork-release.yml`) from GitHub Actions. It:
   - creates a draft `v<version>` release;
   - builds Linux (`deb`, `appimage`) and Windows (`nsis`, `msi`) with
     `tauri.fork-release.conf.json`;
   - signs updater artifacts and uploads `latest.json`.
3. Inspect the draft assets and publish the release. The updater endpoint only
   serves a non-draft latest release.
4. Install the fork build once on the machine that currently has official
   0.10.2. From that build onward, update checks use the fork manifest.

The ordinary **Fork Build** workflow remains artifact-only; it must not publish
releases or updater manifests.

## Verification

- `curl -sS https://github.com/BigFoxMedia/Handy/releases/latest/download/latest.json`
  returns the fork manifest, not upstream.
- A fork build's update check reports no upstream 0.10.2.
- After publishing a newer fork version, the app downloads it, relaunches, and
  keeps the remote STT/updater modifications.
- Portable installs use the fork releases page and the matching installer URL
  from the fork manifest.
