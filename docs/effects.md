# Edit picture and clip audio from code

Start with the [local socket](agent.md). The following examples use a placement named `turn`. Replace it with a `shot_id` read from `timeline`. Source files and clip JSON stay unchanged.

## Inspect a camera

```jsonl
{"op":"effects","action":"list"}
{"op":"camera","action":"recommend","shot_id":"turn"}
{"op":"effects","action":"view","view":"framing","details":true}
{"op":"seek","tape_ms":1250}
{"op":"wait"}
{"op":"effects","action":"sample"}
{"op":"effects","action":"view","view":"program"}
```

Use `{"op":"effects","action":"inspect"}` to read the sequence Inspector at the current playhead. Each module reports `active`, `ready`, `off` or `bypassed`. A ready adjustment is configured and currently neutral. The Inspector follows the same input as the monitor. Use `{"op":"effects","action":"hold","down":true}` to inspect the original temporarily and repeat with `false` to return. The saved recipe remains unchanged.

During [A/B comparison](agent-edits.md#compare-at-the-playhead), `inspect` also returns `data.comparison.a` and `data.comparison.b`. Each side reports `shot_id`, output `tape_ms`, original `source_ms`, shot output `duration_ms`, instantaneous `rate` (zero during a hold), effective `camera`, shot `exposure` and the V1 `opacity` at that frame. The camera reports a zoom factor, normalized `center_x` and `center_y`, and `roll_deg`. Each side follows its own transition input. Inside a blend, that side also has a `transition` object with `kind`, `duration_ms`, `curve`, linear `progress` and `video_progress` from its own snapshot. Otherwise `transition` is null. An unmatched side is null. Outside A/B the entire comparison is null. Open the same table with `{"op":"view","inspector":true,"inspector_section":"history"}`. For changes to layers, scene settings and music, [inspect the frozen pair](agent-edits.md#locate-changes-in-a-comparison) with `edit.changes`.

`list` returns the complete recipe, its `effects_id`, the monitor `view` and the current `timeline_id`. Use `program` for the mix. Switch to `source_follow` or `framing_follow` to inspect the shot selected by the timeline, including while crossing a transition. The incoming shot takes over at the midpoint. The [monitor controls](compositor.md) and the API act on the same viewer. Changing the monitor leaves the saved edit and export view alone. During a transition, `source` and `framing` lock the outgoing shot. Use `source_incoming` or `framing_incoming` to lock the incoming shot. `state.effects.input` reports `outgoing` or `incoming` during the overlap and null elsewhere. A temporary hold from Program follows the timeline. A hold from a locked view keeps that input.

To prepare a view for another tab, open the sequence in the background and set its monitor. When the tab is parked, the result in `data` includes `sequence_id`, `view` and `background: true`. The visible player and both playheads stay put. Omit `details` for a parked tab because it controls the visible Inspector. The `effects` watch topic follows monitor changes.

```jsonl
{"op":"project","action":"open","sequence_id":"short","background":true}
{"op":"wait","rendered":false}
{"op":"effects","action":"view","target_sequence":"short","view":"framing_follow"}
{"op":"effects","action":"list","target_sequence":"short"}
```

During an overlap, `inspect` also returns `data.overlap`. The `outgoing` and `incoming` entries each contain `shot_id`, `source_file` and `source_ms` at one shared timeline position. `kind` identifies the effect. `progress` measures elapsed time and `video_progress` measures the [shaped video transition](timing.md#shape-the-video-transition). `input` identifies the Inspector's side and `locked` distinguishes a fixed side from following the timeline. Outside an overlap the field is null. Use `{"op":"view","inspector":true,"inspector_section":"transition"}` to open the timing controls without changing either input.

Use [transition.inspect](timing.md#overlap-two-shots) to read the active edit even at a hard cut. `effects.loop_join` uses the same edit by default. Pass its one-based `incoming_shot` to loop a specific pair. The Transition Inspector stays on that pair while playback crosses nearby cuts. The viewer continues to show the actual frame at the playhead.

`sample` evaluates the recipe at the playhead or at an optional timeline `time_ms`. It reports the active layers, source and shot times, freeze state, subject guides, normalized crop corners, the transition’s `curve`, `progress`, `video_progress` and sequence look. Corners start at the top left in output order. The geometry calculation uses the clip's recommended source size when given and otherwise assumes 16∶9. The renderer fits the actual decoded dimensions.

In the library, `recommend` accepts a `clip_id` or defaults to the selected clip. The optional clip field `recommended_camera_path` has schema version 1, timebase `source_ms` and a list of camera keyframes. Its optional `framing_guides` are measurements with `time_ms`, `x`, `top_y` and `bottom_y`, or `visible:false` at a gap. The viewer interpolates the available measurements. It cannot infer the extent of equipment outside those measurements.

## Apply a suggestion or choose a composition

```jsonl
{"op":"camera","action":"apply","shot_id":"turn","dry_run":true}
{"op":"camera","action":"apply","shot_id":"turn"}
{"op":"camera","action":"recommend","shot_id":"turn","intent":{"target_x":0.42,"target_y":0.48,"anchor":0.4,"lead":0.05,"zoom":1.35}}
```

Omit `intent` to copy the clip's suggested path. Pass the same intent to `apply` to derive and store a follow path. The solver uses existing measurements, so changing the recipe never launches detection. Each placement keeps its own keys. Reapplying updates that placement when new measurements become available.

| Intent field | Interpretation |
| --- | --- |
| `target_x`, `target_y` | Desired screen position of the anchor in normalized output coordinates. Defaults to the center. |
| `anchor` | Vertical fraction from the measured top to the bottom. Default 0.4. |
| `strength` | Blend from the recommended center at 0 to the follow position at 1. |
| `dead_zone` | Fraction of the screen within which tracking changes need no correction. Default 0.03. |
| `smoothing_ms` | Response time of the position filter. Default 350. |
| `lead` | Horizontal space in the direction of measured motion, from 0 to 0.5. |
| `zoom` | Optional fixed magnification from 1 to 8. |
| `protect_margin` | Requested padding around visible top and bottom, from 0 to 0.4. Default 0.05. |

The solver limits the crop to the available source pixels. A tight zoom, an edge position or a missing measurement can prevent exact placement. Inspect the move before saving.

## Author a move and grade

```json
{
  "op": "shot",
  "action": "patch",
  "shot_id": "turn",
  "patch": {
    "camera": {
      "timebase": "shot_ms",
      "interpolation": "monotone",
      "keyframes": [
        {"time_ms": 0, "center_x": 0.5, "center_y": 0.5, "zoom": 1.1},
        {"time_ms": 900, "center_x": 0.45, "center_y": 0.48, "zoom": 1.4, "roll_deg": 2},
        {"time_ms": 1800, "center_x": 0.52, "center_y": 0.5, "zoom": 1.2}
      ]
    },
    "color": {"exposure": 0.1, "highlights": -0.15, "temperature": -0.06},
    "filters": {"vignette": 0.12, "grain": 0.04}
  }
}
```

Camera time defaults to absolute source milliseconds. `shot_ms` starts at the beginning of the retimed placement, so the move can continue through a hold. When a [fixed transition](timing.md#align-a-transition-to-a-fixed-cut) extends the shot, `shot_ms` holds at the nearest edge during the extra frames. Source time follows the extra media. Keys are strictly increasing. Use `linear`, `ease_in_out` or `monotone` interpolation. The last option uses cubic Hermite interpolation with zero tangents at extrema and endpoints. Outside the keyed interval the camera holds the nearest endpoint. See [camera coordinates and filter parameters](compositor.md).

```jsonl
{"op":"effects","action":"patch","patch":{"look":{"color":{"contrast":0.1},"filters":{"lut":"daylight.cube","lut_strength":0.4}}}}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"grade_keys":[{"time_ms":0,"grade":{"color":{"exposure":0.1}}},{"time_ms":750,"grade":{"color":{"exposure":0.3},"filters":{"glow":0.1}}}]}}
{"op":"effects","action":"bypass","shot_id":"turn","field":"camera","enabled":true}
{"op":"effects","action":"bypass","field":"look","enabled":true}
{"op":"effects","action":"loop_join","incoming_shot":2,"padding_ms":850}
{"op":"transport","action":"pause"}
```

Place a local LUT under `.clip-review/luts/` in the clip folder before referencing it. Each grade key supplies a full grade, with neutral defaults for omitted controls. Numeric values interpolate linearly between keys. The LUT name changes on the key. The base grade applies until the first key, and the last key holds. Shot grade keys use shot output time. Sequence `look.grade_keys` use timeline time. A shot can bypass `camera`, `color`, `filters` or `speed`. The global `look` bypass takes no shot ID.

## Fade a V1 shot

Use `timeline` to select a video or photo placement. Check `capabilities.clip_video` for controls and limits. The following requests set a maximum opacity of 85% with a 450 ms fade in, inspect the result and place the start of a fade out at the playhead. For the last edit, position the playhead inside the shot after the fade in.

```jsonl
{"op":"view","inspector":true,"inspector_section":"video"}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"video":{"opacity_pct":85,"fade_in_ms":450}},"dry_run":true}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"video":{"opacity_pct":85,"fade_in_ms":450}}}
{"op":"effects","action":"sample"}
{"op":"shot","action":"fade_to_playhead","track":"v1","shot_id":"turn","edge":"out"}
```

- `opacity_pct` accepts integers from 0 to 100. The default is 100. `fade_in_ms` and `fade_out_ms` are nonnegative integers in shot output time. Zero clears one fade. Use `"video":null` to clear an existing picture override. The recorded audio and A2 music keep their levels.
- `shot.fade_to_playhead` accepts `in` or `out`. Specify `track:"v1"` for picture. An omitted track still selects A1. Both edits support `target_sequence`, revision guards and `dry_run`. A background edit reads that sequence’s own playhead.
- The two durations must fit the shot after any speed change in the same patch. Trimming or retiming later preserves the original request in `timeline.shots[].video`. The effective pair in `video_fades` shrinks proportionally if needed. Dragging or aligning a handle uses that visible pair.
- `effects.sample` returns a `video` object for each active input. Its `opacity` is the effective multiplier from 0 to 1 before the transition weight. Both inputs keep independent fades. See [frame boundaries](compositor.md#picture-opacity).
- Watch `effects` for committed `state.effects.clip_video` and transient `state.effects.video_drag`. The latter includes the proposed field, values and, for a handle, `fade.tape_ms` and `fade.snapped_to_playhead`. Watch `view` for `state.view.video_input` while someone types. Read `effects.inspect` for `data.inspector.video` with `preview` and `read_only`. A preview does not change the recipe, history, render jobs or export.

## Adjust A1 clip gain

Read `timeline` to choose a placement. A video shot has an `audio` object with `gain_db`, `muted` and optional `balance`, `fade_in_ms`, `fade_out_ms`, `fade_in_midpoint_pct` and `fade_out_midpoint_pct` integers. Missing balance means center (0). Omitted fades are zero. A video without a recorded soundtrack stays silent. A still image has `audio:null`. An audio override on a still rejects the entire edit. Check `capabilities.clip_audio` for the supported range.

For example, lower one windy shot by 8.5 dB and then audition the edit with that shot muted.

```jsonl
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"gain_db":-8.5}},"dry_run":true}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"gain_db":-8.5}}}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"muted":true}}}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"muted":false}}}
```

Gain accepts a number from −60 through +12 dB. Unity is 0 dB. Use `muted:true` for silence. Muting and unmuting preserve volume, balance and fades. Send `"audio":null` to clear an existing override, or reset one field at a time with its default value. Each placement keeps its own settings through moves, trims, undo, redo and saves. The input file remains unchanged.

Balance ranges from −100 (left) to +100 (right). A value of +50 keeps the right channel at the selected volume and halves the amplitude of the left channel. There is no crossfeed. Send an explicit 0 to recenter. Omitted patch fields retain their prior values.

```jsonl
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"gain_db":-6.25,"balance":50}}}
{"op":"view","inspector":true,"inspector_section":"audio","mixer":true}
{"op":"effects","action":"inspect"}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"balance":0}}}
```

`data.inspector.audio` follows the same input as the picture Inspector, including the selected side of an overlap. It reports the shot settings, pre-fade clip `stereo_gain` in left/right order, `preview`, `read_only` and a display `status` when relevant. It is null on stills. During numeric entry, read `state.view.audio_input` for the field, displayed text and validity. Wait for Enter or Escape before writing to that sequence. Edits targeting a different open sequence may proceed.

To adjust multiple shots in one undo step, use a single recipe patch. Supply `target_sequence` for a parked sequence. For concurrent work, send the current `if_effects` or `if_timeline` guard and `if_revision` from the target. A gain edit updates the recipe and timeline identifiers even though the timing stays the same.

```jsonl
{"op":"effects","action":"patch","target_sequence":"short","patch":{"shots":{"turn":{"audio":{"gain_db":-6}},"wide":{"audio":{"muted":true}}}}}
{"op":"effects","action":"sample","target_sequence":"short","time_ms":1250}
```

Each video input of `effects.sample` reports its A1 settings and `audio.mix_gain`. This shared linear multiplier includes shot, A1 track and Main gains, the clip's fade multiplier, transition weight, mute, freeze and A2 Solo. The two `audio.stereo_mix_gain` values include the additional balance adjustment in left/right order. Both calculations exclude viewer mute, the final limiter and the amplitude of the recorded sound. With all gains at unity, each shot contributes half of its original amplitude at the midpoint of a dissolve.

Use `{"op":"view","waveforms":true,"clip_gain":true}` to open the controls on the visible timeline. Watch the `effects` topic for the active shot's committed `state.effects.clip_audio` and a temporary `state.effects.gain_drag`. A drag may refer to another shot. Its `field` is `gain_db`, `balance`, `fade_in_ms`, `fade_out_ms`, `fade_in_midpoint_pct` or `fade_out_midpoint_pct`, and `inspector` identifies the drag surface. A drag updates the stored timeline and history once, on release. Valid typed values affect the meters immediately and commit with Enter.

## Fade an A1 clip

Use `shot.patch` for explicit durations or `shot.fade_to_playhead` for a boundary at the target sequence’s playhead. Both support `dry_run`, revision guards and `target_sequence`. Each edge defaults to a linear change in amplitude over whole milliseconds of shot output time. Set either duration to 0 to remove that fade and its curve. Check `capabilities.clip_audio.fades` for support.

```jsonl
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"fade_in_ms":700,"fade_out_ms":1150}},"dry_run":true}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"fade_in_ms":700,"fade_out_ms":1150}}}
{"op":"shot","action":"fade_to_playhead","shot_id":"turn","edge":"in"}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"fade_out_ms":0}}}
```

For `edge:"in"` the fade ends at the playhead. For `edge:"out"` it starts there. Keep the playhead within the shot and outside the opposite fade. Each side of a dissolve has its own full span. An incoming shot that starts at 2000 ms has a 130 ms fade in when aligned at 2130 ms, even if its waveform occupies the lane only from 2200 ms.

- `timeline.shots[].audio` holds requested durations. A new pair must fit the shot after any simultaneous speed edit. A later trim or retime can shorten both proportionally. Extending the shot restores the requests. The first handle or numeric edit to a fitted fade starts from the displayed pair. To do the same in code, patch both durations together.
- `timeline.shots[].audio_fades` gives the effective pair and the shot’s inclusive `start_ms` and exclusive `end_ms` on the sequence clock. A still has null audio and null fades. `effects.inspect` includes `data.inspector.audio.effective_fades` for the monitored input, including any valid preview.
- `effects.sample` includes effective durations and `fade_gain` on each video's `audio`. The scalar and stereo mix multipliers include this gain. Read `state.effects.gain_drag.fade` for the handle’s `edge`, `tape_ms`, `duration_ms` and `snapped_to_playhead` during a drag.

## Shape a fade

Both A1 and A2 accept `fade_in_midpoint_pct` and `fade_out_midpoint_pct`. Each is an integer from 10 through 90 giving the amplitude at halfway as a percentage of the signal without that fade. Use 50 to restore a straight line. A larger value brings a fade in up faster and holds a fade out higher for longer. The two edges are independent. Set a duration first or in the same request. A non-linear midpoint with zero duration fails validation.

```jsonl
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"fade_in_ms":800,"fade_in_midpoint_pct":78,"fade_out_ms":1300,"fade_out_midpoint_pct":23}}}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"audio":{"fade_in_midpoint_pct":50}}}
{"op":"music","action":"clip","fade_out_ms":2100,"fade_out_midpoint_pct":76}
```

Read `capabilities.clip_audio.fades.curves` and `capabilities.music_clip.curves` for field names and limits. A missing midpoint in a stored clip, region or effective fade means 50. The A1 Inspector, `state.effects.clip_audio` and `effects.sample` report both values explicitly. A shape drag reports the middle of that fade in `state.effects.gain_drag.fade.tape_ms` and the current percentage in `midpoint_pct`. The committed recipe and sample queries stay unchanged until release. Escape cancels the preview.

## Balance tracks and read stereo peaks

Open the mixer for the active sequence, adjust two faders together, then set the music level. Send each request separately. The faders work with the panel closed as well.

```jsonl
{"op":"view","mixer":true}
{"op":"effects","action":"patch","patch":{"mixer":{"a1":{"gain_db":-6},"main":{"gain_db":-1}}},"dry_run":true}
{"op":"effects","action":"patch","patch":{"mixer":{"a1":{"gain_db":-6},"main":{"gain_db":-1}}}}
{"op":"music","action":"set","level":65,"enabled":true,"solo":false}
{"op":"wait","rendered":true}
{"op":"state"}
{"op":"view","reset_mixer_peaks":true}
```

Both `a1` and `main` accept `gain_db` from −60 to +12 and a boolean `muted`. A mute retains the fader position. Use `"mixer":null` to clear an existing A1 and Main override. [A2](agent-music.md) uses the existing music level, enablement, Solo, fades and volume keys. A1 and Main share the recipe guards, dry run and history described above. Use `target_sequence` for a background tab. To inspect its saved mix, read `effects.list` and `music.state` on that target. Metering follows the visible sequence only.

Read `capabilities.mixer` for supported ranges and channel order. In a sequence, `state.mixer` reports the displayed `a1`, `a2` and `main` faders. A2 is null without a loaded song. During a drag, `drag` identifies the channel and the values preview the proposed mix. The recipe and music settings change on release. A saved comparison is read-only. The panel switch and held peaks stay out of history.

| Field | Meaning |
| --- | --- |
| `status` | `hidden`, `loading`, `ready` or `failed`. Check `error` after failure. |
| `tape_ms` | End of the measured interval on the active sequence clock. Null until a reading is available. |
| `peak_dbfs` | `a1`, `a2`, `main` and `before_limiter` each contain a left and right peak in dBFS. A silent channel is null. `over` is a pair of booleans for Main before limiting. |
| `held_dbfs` | Peak values and overloads observed since opening, resetting or changing the mix or timeline. The current sample can immediately set the peak again. |

The meters use up to 80 ms of decoded audio ending at the displayed millisecond. A1 and A2 are post-fader. Main uses the limited stereo PCM sent to the encoder. Monitor volume, viewer mute, playback speed and the output device have no effect on these calculations. These are sample peaks. They do not measure integrated loudness, intersample peaks or the encoded AAC signal.

Use `state` to sample levels during playback. The `playback` watch topic reports paused readings and a change to the held Main overload flags. It skips ordinary frame advances. Closing the panel releases the audio window. Seeking outside the buffered interval temporarily returns `loading` and null readings.

## Edit and verify a batch

`effects.patch` merges a recipe containing `shots` keyed by placement ID, `transitions`, `look` and `mixer`. Objects merge recursively. Arrays replace their predecessors. A null resets an existing field, for example `"camera":null`. Use `effects.replace` with the `recipe` from `list` to restore an entire recipe in one step. The same optional `effects` object can live beside `shots` in a project shot list.

```jsonl
{"op":"effects","action":"patch","patch":{"shots":{"turn":{"color":{"saturation":0.08}}},"look":{"filters":{"grain":0.03}}},"dry_run":true}
{"op":"effects","action":"patch","patch":{"shots":{"turn":{"color":{"saturation":0.08}}},"look":{"filters":{"grain":0.03}}},"if_timeline":"CURRENT_TIMELINE_ID","if_effects":"CURRENT_EFFECTS_ID"}
{"op":"wait"}
{"op":"edit","action":"save"}
```

Replace the placeholders with the IDs read **before** the dry run. A dry run returns the proposed effects ID, duration and the unchanged live timeline ID. A write returns the resulting IDs. Each changed batch takes one undo step. The reviewer can undo or redo in the same window. Watch the `effects`, `timeline` and `render` topics for changes. Saving writes a new version, including timing and effects. [Speed and transitions](timing.md) and [render jobs](render-engine.md) use this same recipe.
