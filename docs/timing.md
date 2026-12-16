# Speed, holds and transitions

Open a sequence, then read `{"op":"timeline"}` through the [agent interface](agent.md). Use its `shot_id` values to address placements. Two placements of the same clip can have independent speed curves and transitions.

## Change speed

The following example slows down a turn, holds the image for 240 ms at source time 13.2 s, then returns to normal speed. The example assumes the placement named `turn` includes that part of the file.

```json
{
  "op": "speed",
  "action": "set_curve",
  "shot_id": "turn",
  "dry_run": true,
  "speed": {
    "rate": 1,
    "keyframes": [
      {"source_ms": 12000, "rate": 1},
      {"source_ms": 13200, "rate": 0.5, "hold_ms": 240},
      {"source_ms": 14000, "rate": 1}
    ]
  }
}
```

Check the proposed `duration_ms` and resend without `dry_run` to apply. For concurrent edits, use the current `effects_id` from `{"op":"effects","action":"list"}` as `if_effects`. A dry run returns the proposed fingerprint. Keep the original fingerprint for the write.

Each `set_curve` replaces the entire speed curve for one shot. Use `"speed":{"rate":2}` for constant double speed or `"speed":{}` to restore normal speed. To hear or see the original timing temporarily, bypass the curve and set `enabled` back to `false` to restore it.

```json
{"op":"effects","action":"bypass","shot_id":"turn","field":"speed","enabled":true}
```

| Field | Meaning |
| --- | --- |
| `speed.rate` | Master playback multiplier. Defaults to 1. |
| `keyframes[].source_ms` | Absolute millisecond in the original file. Keys must be strictly increasing. |
| `keyframes[].rate` | Multiplier applied to the master rate. Defaults to 1. The master and each resulting rate must be in [0.0625, 16]. |
| `keyframes[].hold_ms` | Extra output milliseconds spent on this image before motion resumes. Defaults to 0. Source audio is silent during the hold. |

The speed varies linearly **in source time** between keys. Matching rates at consecutive keys produce a constant-speed section. The nearest rate extends beyond the first and last keys. A trim keeps the original curve and includes holds only for keys in the retained interval, including its start and excluding its end.

Moving time is the integral of reciprocal speed over the source interval. For example, a linear ramp from 1× to 2× over 1,000 source milliseconds lasts about 693 output milliseconds. The clock rounds once per shot, with a minimum length of 1 ms.

## Overlap two shots

Use `transition.inspect` to read the edit at the playhead. Inside an overlap the pair is unambiguous. Between overlaps the nearest edge wins, with ties going to the next edit. During a join loop the pair stays fixed through pre-roll and post-roll. To name an edit, supply both consecutive shot IDs in timeline order. Send one request per line.

```jsonl
{"op":"transition","action":"inspect"}
{"op":"transition","action":"select","from":"turn","to":"runout"}
{"op":"transition","action":"standard","dry_run":true}
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","duration_frames":12,"dry_run":true}
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","duration_ms":400,"inspect":true}
```

- `inspect` is read-only. `select` returns the same information and pauses the active viewer at the midpoint with the Transition Inspector open. It requires an active sequence and rejects `dry_run`.
- `standard` uses a dissolve of up to 1,000 ms. Like `inspect` and `select`, it accepts an optional pair. `set` requires both IDs. The kinds `dissolve`, `fade`, `whip` and `blur` take exactly one positive duration. Choose `duration_ms` or `duration_frames`. Frames use the 30 fps output clock, rounding down to whole milliseconds.
- For writes, use `dry_run` to check the resulting `duration_ms`, `effects_id` and `transition` in `data`. Guard an edit with the current `if_effects`. Add `inspect:true` to reveal the edited pair on commit. Use `target_sequence` with `inspect`, `standard` or `set` to work in the background. A parked sequence cannot reveal an edit.

`inspect` and `select` return the pair in `data`. Writes report the proposed pair in `data.transition`. The pair includes `from`, `to`, one-based `incoming_shot`, `kind`, `start_ms`, `center_ms`, exclusive `end_ms`, `duration_ms`, nearest `duration_frames`, `frame_aligned`, `max_duration_ms`, `max_duration_frames`, `standard_ms` and signed `timeline_delta_ms`. A negative delta shortens the sequence. The exact millisecond duration takes precedence when `frame_aligned` is false.

Each transition overlaps the end of the outgoing shot with the start of the incoming shot. A 400 ms transition between shots lasting 2,000 ms and 3,000 ms produces a 4,600 ms sequence. The incoming and outgoing overlaps on any shot must add up to less than its retimed length. This limit accounts for speed changes, holds and neighboring overlaps. A zero limit permits only a cut.

Restore a hard cut by setting `kind` to `cut` and omitting the duration or setting it to zero.

```json
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"cut"}
```

## Inspect a frame

In the 4,600 ms example, the overlap starts at 1,600 ms. Sample its midpoint with the following request.

```json
{"op":"effects","action":"sample","time_ms":1800}
```

The response includes `first` and `second`, the two contributing shots, along with `transition` and linear `progress`. At the midpoint, progress is 0.5 and the incoming shot becomes the seek target. Outside an overlap, `second` is null and progress is zero. Sampling requires `0 <= time_ms < duration_ms`.

| Clock | Origin |
| --- | --- |
| `time_ms` | Start of the edited output. |
| `shot_ms` | Start of that placement on the output clock, including its incoming overlap. |
| `source_ms` | Original file timestamp. It can be fractional and stays fixed while `frozen` is true. |

The timeline response gives each retained source interval as `start_ms` through `end_ms` and its full output span as `timeline_start_ms` through `timeline_end_ms`. All end points are exclusive. Adjacent output spans can overlap. A source seek to a held image selects the beginning of the hold.

The filmstrip marks overlaps in amber. Hover there to inspect both source times. Its thumbnails and source waveform follow the dominant shot. A/B source matching uses the corresponding source image across versions, while time matching follows output milliseconds. The two-pane cut inspection plays original handles at 1× with music anchored at the proposed join.
