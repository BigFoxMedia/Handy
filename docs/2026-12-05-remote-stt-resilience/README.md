# Remote STT resilience QA — 2026-12-05

Environment: Handy 0.10.3 fork built from `feat/remote-stt-v2`, run under
Xvfb inside the `handy-dev` container with a fresh `HOME=/tmp/handy-qa`. Remote
STT points at a local mock (`http://127.0.0.1:9100/v1`), not production. No
local model is selected. The mock returns 503 on the first transcription
attempt and 200 on the second, so a successful result proves the retry path.

## Flows

| Flow                                                                                                                                      | Evidence                                                                              | Verdict         |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- | --------------- |
| History with remote enabled and no local model; failed/file entries show Retry icons                                                      | `01-history-before.png`                                                               | PASS            |
| Re-transcribe a failed history entry: mock 503 then 200; entry updates to `REMOTE QA OK`                                                  | `02-retranscribe-remote-retry.png`, `mock-stt.txt` (attempt 1 = 503, attempt 2 = 200) | PASS            |
| File-entry job through the same background job path: retry a `qa-history.wav` entry; mock returns 200 and entry updates to `REMOTE QA OK` | `03-file-entry-remote.png`, `mock-stt.txt` (attempt 3 = 200)                          | PASS (job path) |
| UI "Transcribe File" picker itself                                                                                                        | Not exercised in this Xvfb run; the dialog did not open under the mock desktop        | BLOCKED         |
| Remote failure with no local model shows the remote error detail                                                                          | Covered by code path; not separately screenshotted                                    | PENDING         |
| Updater fork channel                                                                                                                      | Fork release workflow/config changed; no fork release published yet                   | BLOCKED         |

The mock server log is the proof that the retry path actually made two
attempts. The screenshots show the resulting history text, not an assertion
from the UI.
