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

Check the proposed `duration_ms` and resend without `dry_run` to apply. For concurrent edits, use the current `effects_id` from `{"op":"effects","action":"list"}` as `if_effects`. The dry run returns the proposed `effects_id` and `timeline_id`, including any changes to retained ranges. Keep the original effects ID for the write. To guard the whole cut, pass `prior_timeline_id` as `if_timeline`.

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

- `inspect` is read-only. `select` returns the same information and pauses the active viewer with the Transition Inspector open. Use `at` to select `start`, `first_third`, `middle` (default), `last_third` or `end`. The end is the first frame after the blend. It requires an active sequence and rejects `dry_run`.
- `standard` uses a dissolve of up to 1,000 ms. Like `inspect` and `select`, it accepts an optional pair. `set` requires both IDs. The kinds `dissolve`, `fade`, `whip` and `blur` take exactly one positive duration. Choose `duration_ms` or `duration_frames`. Frames use the 30 fps output clock, rounding down to whole milliseconds.
- For writes, use `dry_run` to check the resulting `duration_ms`, `effects_id` and `transition` in `data`. Guard an edit with the current `if_effects`. Add `inspect:true` to reveal the edited pair on commit and optionally supply `at` to choose the viewing position. Use `target_sequence` with `inspect`, `standard`, `align`, `set_curve` or `set` to work in the background. A parked sequence cannot reveal an edit.

`inspect` and `select` return the pair in `data`. Writes report the proposed pair in `data.transition`. The pair includes `from`, `to`, one-based `incoming_shot`, `kind`, `curve`, `start_ms`, `center_ms`, exclusive `end_ms`, `duration_ms`, nearest `duration_frames`, `frame_aligned`, `max_duration_ms`, `max_duration_frames`, `standard_ms` and signed `timeline_delta_ms`. A negative delta shortens the sequence. The exact millisecond duration takes precedence when `frame_aligned` is false.

The default `overlap` mode brings the incoming shot forward. A 400 ms overlap between shots lasting 2,000 ms and 3,000 ms produces a 4,600 ms sequence. The duration limit leaves at least one millisecond of each retained shot clear of adjacent blends. A zero limit permits only a cut in that mode.

Restore a hard cut by setting `kind` to `cut` and omitting the duration or setting it to zero.

```json
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"cut"}
```

### Shape the video transition

Use `transition.set_curve` on an existing blend to change only how the effect progresses. Pass both shot IDs or use the edit at the playhead. Use `transition.set` with `curve` to choose the type, duration and shape in one undo step. Resizing, realigning, trimming and changing the type preserve the curve by default. A hard cut discards it.

```jsonl
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","duration_frames":12,"curve":"ease_in"}
{"op":"transition","action":"select","from":"turn","to":"runout","show_curve":true,"at":"first_third"}
{"op":"transition","action":"set_curve","curve":"ease_out","dry_run":true}
{"op":"transition","action":"set_curve","curve":{"start_slope_pct":0,"end_slope_pct":85},"inspect":true,"at":"last_third"}
```

| `curve` | Start slope | End slope | Video progress halfway through |
| --- | ---: | ---: | ---: |
| `linear` | 100% | 100% | 50% |
| `ease_in` | 0% | 200% | 25% |
| `ease_out` | 200% | 0% | 75% |
| `ease_in_out` | 0% | 0% | 50% |

For a custom cubic Bézier, supply both integer slopes in the range 0–300. The control points are at one third and two thirds of the duration. Their vertical positions are `start_slope_pct / 300` and `1 - end_slope_pct / 300`. This keeps progress between 0 and 1 and prevents reversals. Values matching a preset read back as its name. Recipes and Edit Index events omit the default linear curve. Older edits retain their original playback and cache keys.

`select` with `show_curve:true` opens the graph without writing an edit. `set_curve` with `inspect:true` opens it after applying a change. Otherwise the viewer stays on the current page. Both actions require a blend. Use `effects.inspect` to read `data.inspector.transition.show_curve` and the proposed curve during a gesture. `transition.inspect` reads the committed curve.

### Align a transition to a fixed cut

For a cut at 2,000 ms between the same two shots, the three fixed alignments keep the second shot on its beat and the sequence at 5,000 ms. The start is inclusive and the end is exclusive.

| `alignment` | 400 ms blend | Extra media used | `cut_ms` |
| --- | --- | --- | --- |
| `start` | 2,000–2,400 | 400 ms after the first out point | 2,000 |
| `center` | 1,800–2,200 | 200 ms before the second in point and 200 ms after the first out point | 2,000 |
| `end` | 1,600–2,000 | 400 ms before the second in point | 2,000 |
| `overlap` | 1,600–2,000 | None. The next shot starts 400 ms earlier. | 1,800 |

```jsonl
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","alignment":"center","duration_frames":12,"dry_run":true}
{"op":"transition","action":"align","from":"turn","to":"runout","alignment":"end","fit":true,"inspect":true,"at":"start"}
{"op":"transition","action":"select","at":"end"}
```

- `set` and `standard` keep an existing alignment when omitted. A fresh cut defaults to `overlap`. Older recipes without an alignment use the same timing. Converting an overlap to a fixed cut restores the previous overlap duration to the timeline.
- `align` changes the location of an existing effect and keeps its type and duration. It fails if the duration exceeds the new limit. Use `fit:true` to shorten it if needed, as the Inspector buttons do. On a hard cut it adds a standard dissolve up to the available limit.
- `limits_ms` reports the maximum blend duration for each alignment. `max_duration_ms` applies to the selected one. `cut_ms` is the cut used for music placement. `center_ms` is the visual midpoint. The viewer follows the midpoint by default or the selected boundary while resizing. The proposed time is available in `preview_ms` during the gesture.
- `incoming_head_ms` and `outgoing_tail_ms` are output durations drawn from the unused portion of each clip. Each side continues at the speed of its trimmed edge. Source video stays inside the original clip bounds. A still holds its edge frame. A centered blend needs at least 2 ms and assigns an odd extra millisecond to the incoming head.
- A1 uses the extended source audio during the blend. A2 keeps its own clock. Changing a fixed alignment preserves the retained shot timing, global key times and sequence length. A trim or speed change that would run out of media is rejected.

### Make room for a transition

`transition.inspect` and `transition.select` give three measurements in output milliseconds.

| Field | Meaning |
| --- | --- |
| `handles_ms` | The outgoing tail and incoming head available at the current edge speeds. A still has a null limit. |
| `limits_ms` | Maximum blend length using the existing trims, including restrictions from adjacent edits. |
| `trim_limits_ms` | Maximum blend length with permission to shorten the retained ranges. Only fixed alignments can use this option. The overlap value is zero. |

For a cut at 2,400 ms with no spare media at either edge, a 12-frame centered dissolve at 30 fps uses 200 ms from each shot at normal speed. The new cut lands at 2,200 ms, the blend spans 2,000–2,400 ms and a 12-second sequence becomes 11.6 seconds. If either clip already has enough spare media, its trim stays intact. A ramp changes how much source material the edge needs. Removing a freeze can change the output length by more than the duration of the blend.

Use a dry run to inspect the exact source and output changes. Both shot IDs are required for `set`. Supply the observed timeline ID when writing. The guard covers source trims and effects. The default leaves trims alone.

```jsonl
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","alignment":"center","duration_frames":12,"trim":true,"dry_run":true}
{"op":"transition","action":"set","from":"turn","to":"runout","kind":"dissolve","alignment":"center","duration_frames":12,"trim":true,"if_timeline":"CURRENT_ID"}
```

Both requests work on a parked tab with `target_sequence`. Inspect `data.transition.trim` for the source edges `outgoing` and `incoming`. Each includes `before_ms`, `after_ms` and `removed_output_ms`. Compare `trim.previous_cut_ms` with `transition.cut_ms`. The signed `timeline_delta_ms` also accounts for removing a previous overlap. Read `transition.soundtrack_change` to anticipate switching to the independent score (`score`), restoring a finished mix (`mix`) or dropping an out-of-sync mix without a replacement (`remove`). Null means the current settings stay in place.

To let someone check the pictures in the active viewer, open a temporary preview instead. Choose one of the two actions following the preview.

```jsonl
{"op":"transition","action":"preview_trim","from":"turn","to":"runout","alignment":"center","duration_frames":12,"at":"middle"}
{"op":"transition","action":"commit_trim","if_timeline":"CURRENT_ID"}
{"op":"transition","action":"cancel_trim"}
```

- Omit the pair to use the nearest edit. Omit the duration to fit the current effect or a new dissolve of up to 1,000 ms. An explicit duration must fit. Choose `at` from `start`, `middle` or `end`. Repeat `preview_trim` to change the proposal.
- Read `state.effects.transition_trim` for the current preview, including `trim_limit_ms`, `preview_ms`, `valid`, `field` and `text`. An invalid entry keeps the last valid numbers for reference and disables confirmation. The preview shows the proposed Program frame. The committed tape, soundtrack and history stay unchanged.
- Finish with `commit_trim` to save both edges and the effect in one undo step or `cancel_trim` to discard the proposal. Switching timelines closes the preview. These viewer actions require an active sequence and reject `dry_run`. Use the guarded `set` operation for background edits.

## Inspect a frame

In the 4,600 ms example, the overlap starts at 1,600 ms. Sample its midpoint with the following request.

```json
{"op":"effects","action":"sample","time_ms":1800}
```

The response includes `first` and `second`, the two contributing shots, along with `transition`, `curve`, linear `progress` and eased `video_progress`. The incoming shot becomes the seek target at 0.5 linear progress. A1 uses linear progress for its crossfade. Outside an overlap, `second` is null and both progress values are zero. Sampling requires `0 <= time_ms < duration_ms`.

| Clock | Origin |
| --- | --- |
| `time_ms` | Start of the edited output. |
| `shot_ms` | Elapsed output time since the retained placement began. Extra frames use zero before it starts and its duration after it ends. |
| `source_ms` | Original file timestamp. It can be fractional and stays fixed while `frozen` is true. |

The timeline response gives each retained source interval as `start_ms` through `end_ms` and its full output span as `timeline_start_ms` through `timeline_end_ms`. When the blend draws extra media, the shot also includes `retained_output` with `start` and `end` for the original placement on the output clock. All end points are exclusive. Adjacent output spans can overlap. A source seek to a held image selects the beginning of the hold.

The filmstrip marks overlaps in amber with a cyan line at fixed cuts. Hover there to inspect both source times. Its thumbnails and source waveform follow the dominant shot. A/B source matching uses the corresponding source image across versions, while time matching follows output milliseconds. The two-pane cut inspection plays original handles at 1× with music anchored at the proposed join.
