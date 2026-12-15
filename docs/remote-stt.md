# Remote speech-to-text

Handy can send recordings to an OpenAI-compatible speech-to-text server
instead of running the local model. It is opt-in: with remote transcription
disabled, behavior is unchanged. By default the full recording is sent once
at stop; an optional Live preview sends chunks while recording and displays
the returned text in the Live overlay.

## Settings

Settings → Remote STT:

- **Remote transcription** — enable the feature.
- **Live preview** — send chunks during recording and show live text. Requires
  the Live overlay style. Preview audio is uploaded while recording; the
  final text still comes from the full recording. Default off.
- **Provider** — OpenAI, Groq, Speaches, faster-whisper-server, LocalAI, or
  Custom (OpenAI-compatible).
- **Base URL** — editable only for the local/custom providers. Enter the
  endpoint including its version path, for example `http://server:9100/v1`.
- **Health check path** — optional path appended to the base URL for the
  pre-flight probe. Blank means `/models`.
- **API key** — optional. Empty means no `Authorization` header.
- **Model** — the server's model name. The refresh button fetches `/models`
  from the endpoint.
- **Language** — Auto (default) lets the server detect the language. Picking a
  language sends that code as the `language` field. This is separate from the
  local model's language setting and applies to both final and live-preview
  remote requests.
- **Test connection** — probes the health path.

The default Custom and LocalAI providers are intentionally empty: the user
fills in the base URL and model for their own server. No endpoint address is
hardcoded.

## Retry with a language

Each History entry's retry button opens a small dialog when Remote STT is on.
The dialog defaults to the current Remote STT language setting. Choosing Auto
sends `auto`, so the client omits the `language` field and lets the server
detect; choosing a language sends it for that retry only. The background job
overrides the remote language for that one run; if remote fails and Handy falls
back to a local model, that fallback keeps the local language setting. If the
server reports its language in the `X-STT-Language` header, History records
that; for a translation request it records `en`.

## Request contract

Remote transcription sends 16 kHz mono PCM as a WAV upload:

```text
POST {base_url}/audio/transcriptions
Content-Type: multipart/form-data
Authorization: Bearer <key>      # omitted when the key is empty

fields: file=audio.wav, model=<model>, response_format=json,
        language=<code>          # omitted for auto
        prompt=<custom words>    # omitted when empty
```

With translation enabled it posts to `/audio/translations` instead.

Live preview uses the same endpoint with bounded, growing windows: it sends
the current speech window as a WAV every ~1.5 s of new audio, and commits text
at a detected pause or a 12 s ceiling. Preview text is approximate; the final
full-recording batch request is authoritative. A preview failure stops the
live preview only, it does not trigger the local fallback.

## Fallback and retries

A final remote request is attempted up to three times. Transport failures
(connect/timeout/body read) and HTTP 5xx/408 responses are retried with a
short delay; configuration and client errors (400/401/403/404/413/422/429)
are returned at once. Preview requests are not retried.

If every remote attempt fails, Handy falls back to the local engine only when
a local model is loaded or selected and available on disk. If remote
transcription was enabled without such a local model, the remote error is
reported through the app's notice system instead of attempting a local model
that cannot run. This also applies to background history re-transcription and
file jobs.

Preview uploads count toward the endpoint's request/quota usage: enabling Live
preview sends audio during recording, not only at stop.

The remote health monitor polls the configured endpoint every 30 seconds and
drives the footer Remote/Local status badge. A green Remote badge means the
health probe succeeds; a failed probe does not prevent the transcription
request from being attempted.

## Scope

The remote path covers live dictation, the headless `--transcribe-file` path,
background history re-transcription, and file jobs. A background remote job
sends the whole recording in one request; its progress is reported as 0 then
100 rather than by chunk. Live preview applies only to dictation with the Live
overlay style.

## LiteLLM endpoint

The whisper slot is exposed through the fleet-facing LiteLLM as the model
`stt-whisper-local`. Handy can use:

```text
Base URL: https://litellm.apps-prod.enpraise.com/v1
Model:    stt-whisper-local
API key:  your LiteLLM key
```

This avoids putting the LAN IP into Handy. LiteLLM internally points the model
at the whisper endpoint; Live preview works because the LiteLLM model forwards
the same OpenAI-compatible `/v1/audio/transcriptions` requests.

## Build artifacts

Linux (amd64 `.deb`) from the dev container:

```bash
./scripts/dev bun run tauri build --bundles deb \
  --config src-tauri/tauri.fork.conf.json
```

The fork version is 0.10.4 (upstream base v0.10.3). Release installers and the updater manifest are
produced by `.github/workflows/fork-release.yml`; it uses
`tauri.fork-release.conf.json` to sign updater artifacts. Checksums are recorded
with the release.

The ordinary `.github/workflows/fork-build.yml` remains artifact-only: it uses
`tauri.fork.conf.json` to disable updater artifacts and makes the Windows
signing command a no-op. Upstream's signed/Azure build is unchanged.

Historical 0.10.1 artifacts:

```text
Handy_0.10.1_amd64.deb
sha256 7cd66476944ba53ef17644d6c7f9449bc7cc269ec21446090a3f8898c21e6911

Handy_0.10.1_x64-setup.exe   # NSIS
sha256 1e5952c9b847a74d7e2a884a7b888c43ce00c7a0b9fcf26755a59bcbfa445eb9

Handy_0.10.1_x64_en-US.msi   # MSI
sha256 692a9add44e7a3a6d99213e5cb859d2573af9bd1c3040bfbf4b6edf5a4ff123a
```

Because the 0.10.1 Windows installers were unsigned, SmartScreen may warn on
first launch. The 0.10.4 fork release still uses a no-op Windows signing command
but signs the updater payloads separately.
