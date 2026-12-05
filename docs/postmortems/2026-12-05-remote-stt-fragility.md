# Postmortem: remote STT fragility and background-job gap

Date: 2026-12-05
Status: root-caused; code fix in `feat/remote-stt-v2` worktree, not deployed
System: Handy fork (`BigFoxMedia/Handy`) + LiteLLM `stt-whisper-local` + `voice-cpu`
Severity: sev2
Owner: OpenCode lead session

## Summary

Long remote dictations failed about one time in ten. When remote transcription
was enabled but no local model was selected, the failure became a visible
"Transcription failed" entry. The Retranscribe button and the UI "Transcribe
File" button also failed with `Model is not loaded for transcription.` because
both paths used the local engine only. The remote endpoint itself was healthy;
the app made one attempt, had no retry, and always fell back to a local model
that did not exist.

## Impact

- Remote-only dictations failed whenever the single HTTP request failed.
- History retranscription failed for every entry when no local model was
  available.
- UI file transcription failed for every file when no local model was
  available.
- The remote feature worked for live dictation and the headless CLI path, so
  the failure looked intermittent rather than systematic.
- No data loss: the WAV recording was saved before transcription.

## Timeline

| Time                               | Event                                                                                                                | Evidence                     |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| 2026-11-27T16:09:07Z               | LiteLLM `stt-whisper-local` request failed with `APIConnectionError`; call id `ee853866-dee1-4949-a383-0d68722fdbfc` | LiteLLM service log, Coolify |
| 2026-11-27T16:10:59Z               | Second `stt-whisper-local` failure; call id `4666d1b3-253b-4617-80da-cd8b8ff2157a`                                   | LiteLLM service log          |
| 2026-12-04 12:46 (user local time) | History entry "Transcription failed" after a long dictation                                                          | User screenshots             |
| 2026-12-04 22:04–23:00 UTC         | Nine successful POSTs through `audio-failover` to `voice-cpu`                                                        | nginx access log             |
| 2026-12-05 02:30, 15:24 UTC        | Two more successful POSTs, all 200                                                                                   | nginx access log             |
| 2026-12-05                         | User reports retranscribe/file failures; code inspection identifies single-attempt remote and local-only jobs        | Repo inspection              |
| 2026-12-05                         | Retry plus remote job path implemented; `cargo test --lib` passes                                                    | Worktree commit pending      |

## Detection

The user discovered the user-visible failure. There was no automatic alert:
Handy logs only the remote error, and the app shows a generic history entry.
LiteLLM logs the Nov 27 connection failures, but the failed dictation request
did not appear in the nginx access log, so it failed before the proxy or after
the client timeout.

The missing signal is a durable per-request outcome record in Handy: remote
attempt number, HTTP status, elapsed time, and final source. The current
LiteLLM service logs are error-only and do not retain every request.

## Root cause

Direct cause:

- `src-tauri/src/remote_stt/client.rs` called `transcribe_with_timeout()` once
  with a 60 s timeout.
- `remote_stt/mod.rs` made one `transcribe()` call.
- `actions.rs` unconditionally fell back to `tm.initiate_model_load(true)` and
  `tm.transcribe_recording(samples)` on any remote error.
- `transcription_jobs.rs` called `tm.transcribe_in_chunks()` for both history
  retries and file jobs. `transcription/job.rs` calls
  `initiate_model_load(false)` then `batch_context`; with no model it returns
  exactly `Model is not loaded for transcription.` at `transcription.rs:1083`.

Enabling conditions:

- Remote-only use with no selected/downloaded local model.
- A transient request-layer failure (connection, timeout, proxy) that did not
  reach the voice server.
- The remote feature's documented scope excluded background jobs
  (`docs/remote-stt.md:70-75`), so the job path was never wired.

Why it persisted: the tests covered the happy path and 401, not retries or the
no-local-model fallback; the remote QA explicitly excluded history and file
jobs. The failure looked like server flakiness because successful requests
were visible in proxy logs and failed requests were not.

## Why it reached production

- Unit tests: no retry test; no remote job test.
- Integration/e2e: no mock endpoint test that fails once and then succeeds.
- QA: `docs/2026-11-14-remote-stt` states background jobs are out of scope.
- Review: the remote path and job path were reviewed separately; the gap was
  documented rather than treated as a defect.
- Monitoring: no alert for failed remote requests; LiteLLM logs are sparse.
- Deployment validation: no update-channel test at the time.

## Fix

Code in `feat/remote-stt-v2`:

- `remote_stt/client.rs`: three attempts, one-second delay, retry on
  connect/timeout/body-read errors and HTTP 5xx/408; no retry on 4xx/429.
  Timeout raised to 90 s. Preview remains one attempt.
- `actions.rs`: local fallback only when `local_model_available()` is true;
  otherwise returns `Remote transcription failed: <detail>`.
- `transcription.rs`: `local_model_available()` checks loaded model or
  selected model on disk.
- `transcription_jobs.rs`: remote branch for `run_job`, covering both Retry and
  Transcribe File; `finish_remote_text`, post-processing, and history update
  are the same as dictation.
- `docs/remote-stt.md`: new retry/fallback/scope text.

Regression checks:

- `transcribe_retries_server_errors` fails on the old one-attempt code because
  the mock expects three requests and the old code makes one.
- `transcribe_does_not_retry_client_errors` proves 400 is not retried.
- `cargo test --lib` passes 379 tests.
- A mock-endpoint QA still needs to prove the retranscribe and file UI flows;
  the code path is now shared.

## What worked

- The nginx access log and LiteLLM model-info dump identified the actual
  endpoint chain.
- A live 88-second clip through LiteLLM succeeded in 8.7 s, excluding a
  server-side outage.
- The exact error string mapped directly to `transcription.rs:1083`.

## What did not work

- The server logs were not sufficient to identify the failed request: no
  per-request trace, no status, no attempt count.
- The remote QA explicitly excluded the two failing flows.
- The fallback message was a local-model error, which misled the user about
  the remote failure.

## Corrective actions

| Priority | Action                                                                          | Owner                  | Due          | Issue/PR           | Done      |
| -------- | ------------------------------------------------------------------------------- | ---------------------- | ------------ | ------------------ | --------- |
| P0       | Merge retry and remote job path                                                 | Handy fork owner       | 2026-12-05   | pending commit     | code done |
| P1       | Add mock-endpoint UI QA for Retry and Transcribe File                           | QA                     | 2026-12-05   | evidence dir       | pending   |
| P1       | Add per-request remote outcome logging (attempt, status, elapsed, final source) | Handy                  | next build   | pending            | no        |
| P2       | Add LiteLLM fallback model group for `stt-whisper-local`                        | llmfleet/LiteLLM owner | next change  | pending            | no        |
| P2       | Add fork update-channel test so upstream updates cannot return                  | Handy CI               | next release | `fork-release.yml` | code done |

## Prevention rule

Any remote-origin feature must have a no-local-model path, a bounded retry with
an explicit retryable-error classifier, and a QA flow for every entry point
that uses it. Background job paths are not exempt because they share the
transcription manager; test them with a mock endpoint and no local model.
