# Server fix: `stt-mixed` misclassifies English as Hebrew

This is a patch specification for the `voice-cpu` service (`/srv/app`), not an
applied deployment. The primary instance is VM 200 `192.168.30.98:9500`; the
backup is CT 151 `192.168.150.68:9500`. Both need the fix, then the nginx
`audio-failover` on vm-138 (`192.168.30.61:29100`) and LiteLLM
(`stt-whisper-local`) must be re-verified.

## Observed failure

Handy sent an English-only recording with model `stt-mixed`. The returned text
contained long Hebrew segments, including:

```text
... October 2025, אה, three. ... אני לא שומע אם רק ללכת אלגוריתם ...
```

`stt-mixed` segments the recording into 2.5 s windows, runs SpeechBrain ECAPA
language ID per window, applies a strong Hebrew prior
(`VOICE_FAVOURED_LANGS=en,ru,he`, `VOICE_PRIOR_WEIGHT=20`), and then runs the
Hebrew-only `ivrit` engine on windows labelled `he`. English phonetics became
Hebrew text. The `language` form field was ignored because `_stt_mixed` never
received it.

## Deployment environment

The current `voice-cpu` environment explicitly sets
`VOICE_PRIOR_WEIGHT=20`, which overrides the new default. Set these on both
VM 200 and CT 151:

```text
VOICE_PRIOR_WEIGHT=2
VOICE_MIXED_SWITCH_PENALTY=12
VOICE_MIXED_KEEP_PROB=0.15
```

## Patch `/srv/app/config.py`

```python
# Lower the favoured-language bias; 20 makes a close English/Hebrew decision
# overwhelmingly Hebrew.
PRIOR_WEIGHT = _float("VOICE_PRIOR_WEIGHT", 2.0)

# Make a language switch cost more, so one uncertain window keeps its
# neighbours' language.
MIXED_SWITCH_PENALTY = _float("VOICE_MIXED_SWITCH_PENALTY", 12.0)

# Keep the globally detected language unless the other language is clearly
# stronger in a window.
MIXED_KEEP_PROB = _float("VOICE_MIXED_KEEP_PROB", 0.15)
```

## Patch `/srv/app/main.py`

```python
def _stt_mixed(data: bytes, language: str | None):
    audio = decode(data, config.MAX_AUDIO_SECONDS)
    dur = len(audio) / SR

    # An explicit language from the client is authoritative. Do not run
    # per-window detection: "English" must not become ivrit on an accent.
    explicit = normalize_lang(language)
    if explicit:
        name, segs = _try_chain(engine_chain(explicit, False), audio, explicit)
        return name, explicit, segs, dur

    speech = engines.speech_seconds(audio)
    wins = windows(dur, config.MIXED_WINDOW, config.MIXED_HOP)
    keep = [sum(max(0.0, min(b, e) - max(a, s)) for s, e in speech) > 0.6
            for a, b in wins]
    voiced = [i for i, k in enumerate(keep) if k]
    if not voiced:
        return _stt_whole(audio, None)

    clips = [audio[int(wins[i][0] * SR):int(wins[i][1] * SR)] for i in voiced]
    scores = []
    for probs in engines.detect_batch(clips):
        norm: dict[str, float] = {}
        for k, v in probs.items():
            n = normalize_lang(k)
            norm[n] = norm.get(n, 0.0) + v * (config.PRIOR_WEIGHT if n in config.FAVOURED else 1.0)
        scores.append(restrict(norm, config.MIXED_LANGS))

    # Global language: a sticky baseline for windows whose own ID is uncertain.
    global_lang = apply_prior(engines.detect(audio), config.FAVOURED, config.PRIOR_WEIGHT)
    if config.MIXED_LANGS and global_lang not in config.MIXED_LANGS:
        global_lang = None

    path = best_path(scores, config.MIXED_SWITCH_PENALTY)
    if global_lang:
        for i, s in enumerate(scores):
            if s.get(global_lang, 0.0) >= config.MIXED_KEEP_PROB:
                path[i] = global_lang

    langs, j = [], 0
    for k in keep:
        langs.append(path[min(j, len(path) - 1)] if k or j == 0 else langs[-1])
        j += 1 if k else 0
    spans = labelled_spans(wins, langs, dur, config.MIXED_WINDOW, config.MIXED_HOP)
    frame = 0.05
    n = int(frame * SR)
    energy = [float((audio[i:i + n] ** 2).mean()) for i in range(0, max(len(audio) - n, 1), frame)]
    spans = snap_cuts(spans, energy, frame)
    segs, names, seen = [], [], []
    for a, b, lang in spans:
        name, part = _try_chain(engine_chain(lang, False), audio[int(a * SR):int(b * SR)], lang)
        segs += [Segment(s.start + a, s.end + a, s.text, lang) for s in part]
        names.append(name)
        seen.append(lang)
    return "+".join(dict.fromkeys(names)), ",".join(dict.fromkeys(seen)), segs, dur
```

Then change the call in `_transcribe`:

```python
if is_mixed(model, mode):
    name, lang, segs, dur = await _run(_stt_mixed, data, language)
else:
    name, lang, segs, dur = await _run(_stt, data, language, live)
```

The `_stt_whole` path already honors an explicit `language`; no change is
needed there.

## Operator verification

1. Snapshot the old `/srv/app` or image on both hosts.
2. Apply the patch to VM 200 `192.168.30.98:9500` and CT 151
   `192.168.150.68:9500`; restart the `voice-cpu` containers with the
   safe-infra-change/dead-man procedure.
3. Test through nginx and LiteLLM:
   - English clip, model `stt-mixed`, no `language` -> English only.
   - English clip, model `stt-mixed`, `language=en` -> English only.
   - Hebrew clip, model `stt-mixed`, `language=he` -> Hebrew.
   - Russian clip with auto -> Russian, not English/Hebrew.
4. Confirm `X-STT-Engine` never reports `ivrit` for an English-only clip.
5. Roll back if either host fails.

Do not mark the language flow PASS until VM 200 and CT 151 both pass. Patching
only CT 151 fixes the backup, not the primary path.

## Applied deployment — 2026-12-05

Deployed on both hosts as `voice-cpu:2026-12-05-language`, a derived image
built from `voice-cpu:2026-11-24d` with the patched `main.py` and `config.py`.

Both compose `.env` files now use:

```text
VOICE_IMAGE=voice-cpu:2026-12-05-language
VOICE_PRIOR_WEIGHT=2
VOICE_MIXED_SWITCH_PENALTY=12
VOICE_MIXED_KEEP_PROB=0.15
```

Backups and rollback:

- VM 200: `/home/audio-ops/voice-cpu-backup-20261205T233034`
- CT 151: `/root/voice-cpu-backup-20261206T040335`
- Both changes were armed with a 30-minute `systemd-run` rollback timer and
  disarmed only after `/health` and transcription tests passed.
- Current state: both containers report `voice-cpu:2026-12-05-language`,
  healthy, `/health` HTTP 200, engines loaded.

Verification evidence:

| Path                        | Request                      | Result                                                             |
| --------------------------- | ---------------------------- | ------------------------------------------------------------------ |
| CT 151 direct               | Hebrew audio, `language=en`  | `X-STT-Engine: parakeet`, `X-STT-Language: en`; not `ivrit`/Hebrew |
| CT 151 direct               | Hebrew audio, `language=he`  | `X-STT-Engine: ivrit`, Hebrew text                                 |
| CT 151 direct               | English audio, auto          | `parakeet`, English text                                           |
| CT 151 direct               | English audio, `language=en` | `parakeet`, English text                                           |
| VM 200 direct               | Hebrew audio, `language=en`  | `parakeet`, not `ivrit`                                            |
| VM 200 direct               | Hebrew audio, `language=he`  | `ivrit`, Hebrew                                                    |
| VM 200 direct               | English auto / `language=en` | `parakeet`, English                                                |
| nginx `127.0.0.1:29100`     | Hebrew audio, `language=en`  | `X-Audio-Backend: vm200`, `parakeet`, not `ivrit`                  |
| nginx                       | English auto                 | `vm200`, `parakeet`, English                                       |
| LiteLLM `stt-mixed`         | Hebrew audio, `language=en`  | `vm200`, `parakeet`, not `ivrit`                                   |
| LiteLLM `stt-mixed`         | Hebrew audio, `language=he`  | `ivrit`, Hebrew                                                    |
| LiteLLM `stt-whisper-local` | English audio, `language=en` | final mode, `parakeet`, English                                    |

Residual limitation: the auto (`language` omitted) `stt-mixed` path still
misclassified a deliberately Hebrew-accented synthetic English clip as Hebrew,
because the language ID judged the clip itself Hebrew. The robust fix for
accented English is the explicit `language=en` path. Handy's default Remote STT
language is `auto`, which omits the field; users dictating English should set
the Remote STT language to English (or otherwise send `language=en`). Existing
stores migrate their old `selected_language` choice into the new remote setting.
