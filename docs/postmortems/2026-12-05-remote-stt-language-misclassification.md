# Postmortem: English-only dictation returned Hebrew segments

Date: 2026-12-05
Status: root-caused; patched and deployed to VM 200 and CT 151 on 2026-12-05
System: `voice-cpu` service behind LiteLLM `stt-whisper-local`
Severity: sev3
Owner: OpenCode lead session; deployment performed with operator authorization

## Summary

A recording spoken entirely in English was transcribed with long Hebrew
segments. The remote service's `stt-mixed` mode segmented the audio, ran
per-window language identification, over-weighted Hebrew, and sent misclassified
windows to the Hebrew-only `ivrit` engine. The explicit `language` field was
ignored in mixed mode. The result was mixed English/Hebrew text in Handy's
history.

## Impact

- User-visible incorrect transcript; the recording itself was intact.
- The user could not rely on English-only dictation with the mixed model.
- No data loss or security exposure.
- The defect affects the primary VM 200 path; CT 151 is only a backup.

## Timeline

| Time       | Event                                                                                                                             | Evidence                                                    |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| 2026-12-05 | User reports English-only recording with Hebrew output                                                                            | User message/transcript                                     |
| 2026-12-05 | Server code inspected: `_stt_mixed` ignores `language`; `VOICE_PRIOR_WEIGHT=20`; `MIXED_SWITCH_PENALTY=6`; `ivrit` is Hebrew-only | `/srv/app/main.py`, `config.py`, `langseg.py`, `routing.py` |
| 2026-12-05 | Patch specification prepared                                                                                                      | `docs/2026-12-05-remote-stt-language/server-fix.md`         |
| 2026-12-05 | Deployment blocked: primary VM 200 `192.168.30.98:9500` not reachable from devbox                                                 | SSH publickey denied; operator/PVE access required          |

## Detection

The user reported the transcript. Server logs did not record language decisions
or per-window labels; only health probes and request outcomes were visible. The
nginx access log does not show the language path. The failure would have been
detected automatically by an assertion that an English-only clip never yields
`ivrit`, or by logging `X-STT-Language`/engine per request and alerting on
unexpected language changes.

## Root cause

Direct cause:

- `_stt_mixed(data: bytes)` accepted no `language` parameter and the endpoint
  called it without the form value. Explicit client language could not lock the
  engine.
- `apply_prior()` multiplied `en`, `ru`, and `he` probabilities by
  `PRIOR_WEIGHT=20`. A close English/Hebrew decision became overwhelmingly
  Hebrew.
- `best_path()` used `MIXED_SWITCH_PENALTY=6`, low enough for uncertain windows
  to switch language.
- A window labelled `he` was sent to `ivrit`, a Hebrew-only Whisper model;
  English phonetics were emitted as Hebrew letters.

Enabling conditions:

- The user's model was `stt-mixed` with auto language.
- The user's English has Hebrew-accented phonetics; ECAPA language ID confused
  the two.
- `VOICE_MIXED_LANGS=en,ru,he` allowed Hebrew and Russian.

Why it persisted: no explicit-language test, no English-only auto test, and no
language assertion in QA. The service treated mixed mode as inherently
multilingual, so a single-language recording was not a protected case.

## Why it reached production

- Unit tests: no mixed-mode language tests.
- Integration/e2e: no English-only auto regression.
- QA: remote-STT QA used short mock text, not real multilingual audio.
- Review: the prior weight and switch penalty were treated as tuning, not as a
  correctness boundary.
- Monitoring: no alert on `X-STT-Engine=ivrit` for English input.
- Deployment validation: server code is only in the container; no versioned
  test suite was run before deployment.

## Fix

Prepared in `docs/2026-12-05-remote-stt-language/server-fix.md`:

- `_stt_mixed` takes `language`; an explicit language bypasses per-window
  detection and uses that language's engine chain.
- Lower `PRIOR_WEIGHT` default from 20 to 2.
- Raise `MIXED_SWITCH_PENALTY` default from 6 to 12.
- Add a global dominant-language stickiness threshold so a window with weak
  evidence keeps the global language.
- Restrict the global language to `MIXED_LANGS`.
- Keep `ivrit` only for explicit Hebrew or strong Hebrew evidence.

Regression checks (server-side, run after deployment on 2026-12-05):

- English clip, auto, `stt-mixed` -> English; `parakeet`, no `ivrit` (clean TTS English).
- English clip, `language=en` -> English; `parakeet`, no `ivrit`.
- Hebrew clip, `language=en` -> `parakeet`, not `ivrit`; transliterated English, no Hebrew letters.
- Hebrew clip, `language=he` -> `ivrit`, Hebrew.
- English clip through nginx (`vm200`) and LiteLLM `stt-mixed` -> `parakeet`, English.
- Residual: auto (`language` omitted) on deliberately Hebrew-accented synthetic English still chose `ivrit`; explicit `language=en` is the robust path.

## What worked

- The transcript pattern (English text followed by Hebrew-letter gibberish) and
  the server source identified `stt-mixed`/`ivrit` immediately.
- The exact environment values (`VOICE_FAVOURED_LANGS`, `PRIOR_WEIGHT`,
  `MIXED_SWITCH_PENALTY`) were visible inside the container.
- A live English TTS clip through `stt-mixed` produced English, showing the
  defect is accent/confidence-dependent, not universal.

## What did not work

- Deployment access: the primary VM 200 logs and source are not reachable from
  the devbox; only CT 151 is reachable.
- No server request log records the per-window language path.
- Handy's remote response does not expose the server's detected language to the
  UI beyond the final text.

## Corrective actions

| Priority | Action                                                                           | Owner                        | Due          | Issue/PR      | Done    |
| -------- | -------------------------------------------------------------------------------- | ---------------------------- | ------------ | ------------- | ------- |
| P0       | Apply patch to VM 200 and CT 151, restart both                                   | Operator via PVE/VLAN access | 2026-12-05   | server-fix.md | blocked |
| P0       | Verify English-auto and English-explicit through nginx and LiteLLM on both hosts | Operator + QA                | after deploy | evidence      | blocked |
| P1       | Add server regression tests for English/Hebrew/Russian mixed mode                | Voice service owner          | next deploy  | pending       | no      |
| P1       | Log per-request `X-STT-Language`/engine and alert on English->ivrit              | Voice service owner          | next deploy  | pending       | no      |
| P2       | Consider a non-mixed model default for single-language dictation                 | Handy/voice owner            | next release | pending       | no      |

## Prevention rule

Mixed-language transcription needs an explicit-language lock and a confidence
floor before switching engines. A Hebrew-only engine must never be selected for
an English window. Every language path needs a regression clip and a logged
engine/language outcome, on the primary and the backup.

## Follow-up 2026-12-14

The whole-file `stt-final` path was still using ECAPA with the Hebrew prior and
routed accented English to `ivrit`. It now uses the generic Whisper `turbo`
model's own `detect_language`, which read the 2026-12-14 English clip as English
at 0.99985. Explicit `language=he` still uses `ivrit`; auto Hebrew above the
configured confidence also uses `ivrit`. English final-mode requests try `turbo`
before `parakeet`.

Handy now exposes a Remote STT language selector, separate from the local model
language, and a per-history-entry retry dialog that sends an explicit remote
language for that retry only. Existing stores migrate their old
`selected_language` choice into the new remote setting, and live preview uses
the same remote language as the final request.
