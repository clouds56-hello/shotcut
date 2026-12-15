# Edit the picture from code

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

During [A/B comparison](agent-edits.md#compare-at-the-playhead), `inspect` also returns `data.comparison.a` and `data.comparison.b`. Each side reports `shot_id`, output `tape_ms`, original `source_ms`, shot output `duration_ms`, instantaneous `rate` (zero during a hold), effective `camera` and shot `exposure`. The camera reports a zoom factor, normalized `center_x` and `center_y`, and `roll_deg`. Each side follows its own transition input. An unmatched side is null. Outside A/B the entire comparison is null. Open the same table with `{"op":"view","inspector":true,"inspector_section":"history"}`.

`list` returns the complete recipe, its `effects_id`, the monitor `view` and the current `timeline_id`. Use `program` for the mix. Switch to `source_follow` or `framing_follow` to inspect the shot selected by the timeline, including while crossing a transition. The incoming shot takes over at the midpoint. The [monitor controls](compositor.md) and the API act on the same viewer. Changing the monitor leaves the saved edit and export view alone. During a transition, `source` and `framing` lock the outgoing shot. Use `source_incoming` or `framing_incoming` to lock the incoming shot. `state.effects.input` reports `outgoing` or `incoming` during the overlap and null elsewhere. A temporary hold from Program follows the timeline. A hold from a locked view keeps that input.

To prepare a view for another tab, open the sequence in the background and set its monitor. When the tab is parked, the result in `data` includes `sequence_id`, `view` and `background: true`. The visible player and both playheads stay put. Omit `details` for a parked tab because it controls the visible Inspector. The `effects` watch topic follows monitor changes.

```jsonl
{"op":"project","action":"open","sequence_id":"short","background":true}
{"op":"wait","rendered":false}
{"op":"effects","action":"view","target_sequence":"short","view":"framing_follow"}
{"op":"effects","action":"list","target_sequence":"short"}
```

During an overlap, `inspect` also returns `data.overlap`. The `outgoing` and `incoming` entries each contain `shot_id`, `source_file` and `source_ms` at one shared timeline position. `kind` and `progress` describe the transition. `input` identifies the Inspector's side and `locked` distinguishes a fixed side from following the timeline. Outside an overlap the field is null. Use `{"op":"view","inspector":true,"inspector_section":"transition"}` to open the timing controls without changing either input.

`sample` evaluates the recipe at the playhead or at an optional timeline `time_ms`. It reports the active layers, source and shot times, freeze state, subject guides, normalized crop corners, transition progress and sequence look. Corners start at the top left in output order. The geometry calculation uses the clip's recommended source size when given and otherwise assumes 16∶9. The renderer fits the actual decoded dimensions.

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

Camera time defaults to absolute source milliseconds. `shot_ms` starts at the beginning of the retimed placement, so the move can continue through a hold. Keys are strictly increasing. Use `linear`, `ease_in_out` or `monotone` interpolation. The last option uses cubic Hermite interpolation with zero tangents at extrema and endpoints. Outside the keyed interval the camera holds the nearest endpoint. See [camera coordinates and filter parameters](compositor.md).

```jsonl
{"op":"effects","action":"patch","patch":{"look":{"color":{"contrast":0.1},"filters":{"lut":"daylight.cube","lut_strength":0.4}}}}
{"op":"shot","action":"patch","shot_id":"turn","patch":{"grade_keys":[{"time_ms":0,"grade":{"color":{"exposure":0.1}}},{"time_ms":750,"grade":{"color":{"exposure":0.3},"filters":{"glow":0.1}}}]}}
{"op":"effects","action":"bypass","shot_id":"turn","field":"camera","enabled":true}
{"op":"effects","action":"bypass","field":"look","enabled":true}
{"op":"effects","action":"loop_join","incoming_shot":2,"padding_ms":850}
{"op":"transport","action":"pause"}
```

Place a local LUT under `.clip-review/luts/` in the clip folder before referencing it. Each grade key supplies a full grade, with neutral defaults for omitted controls. Numeric values interpolate linearly between keys. The LUT name changes on the key. The base grade applies until the first key, and the last key holds. Shot grade keys use shot output time. Sequence `look.grade_keys` use timeline time. A shot can bypass `camera`, `color`, `filters` or `speed`. The global `look` bypass takes no shot ID.

## Edit and verify a batch

`effects.patch` merges a recipe containing `shots` keyed by placement ID, `transitions` and `look`. Objects merge recursively. Arrays replace their predecessors. A null resets an existing field, for example `"camera":null`. Use `effects.replace` with the `recipe` from `list` to restore an entire recipe in one step. The same optional `effects` object can live beside `shots` in a project shot list.

```jsonl
{"op":"effects","action":"patch","patch":{"shots":{"turn":{"color":{"saturation":0.08}}},"look":{"filters":{"grain":0.03}}},"dry_run":true}
{"op":"effects","action":"patch","patch":{"shots":{"turn":{"color":{"saturation":0.08}}},"look":{"filters":{"grain":0.03}}},"if_timeline":"CURRENT_TIMELINE_ID","if_effects":"CURRENT_EFFECTS_ID"}
{"op":"wait"}
{"op":"edit","action":"save"}
```

Replace the placeholders with the IDs read **before** the dry run. A dry run returns the proposed effects ID, duration and the unchanged live timeline ID. A write returns the resulting IDs. Each changed batch takes one undo step. The reviewer can undo or redo in the same window. Watch the `effects`, `timeline` and `render` topics for changes. Saving writes a new version, including timing and effects. [Speed and transitions](timing.md) and [render jobs](render-engine.md) use this same recipe.
