# Music commands

Use [Images & Audio](agent.md#photos-and-audio) to discover, import and audition new media at runtime. `assets.set_music` registers the selected track and applies the requested start and level. Use `align_playheads` to line up a paused audio cue with the current timeline frame. The `music` response includes its `file_name`. Use `music.set` to adjust the current mix.

Register local tracks at launch with `--music FILE` and repeatable `--agent-track FILE` options. The music API accepts no file paths. It changes the current preview and leaves the saved version intact. Each line below is a separate JSON request.

```jsonl
{"op":"music"}
{"op":"music","action":"tracks"}
{"op":"music","action":"load","number":1}
{"op":"wait"}
{"op":"music","action":"set","level":25,"enabled":true,"solo":false,"start_ms":-100,"show_hits":true}
{"op":"music","action":"hits","offset":0,"limit":100}
{"op":"music","action":"align"}
{"op":"music","action":"undo"}
{"op":"music","action":"remove"}
```

**State** is the default action. It reports track availability, mix, timing and the number of detected hits. The active track's `number` is null if no registered track is attached. Check `loading` before acting. `missing` indicates an unresolved saved track. Successful changes return the updated state except for `place`, `clip` and `volume`, which return their plans. While someone drags the A2 name strip or a handle, `state.music.drag` holds a live plan. `start_ms` and `clip` change on release. The plan clears on release or cancellation. During saved-version A/B playback only `state`, `tracks`, `hits`, `keys` and `sample` are available.

The `source_muted` and `output_level` fields account for viewer mute, Main mute, music enablement and Solo. Muting the A1 track also sets `source_muted`. The music output level is the A2 control value from 0 to 100 before Main gain. A disabled song can retain its saved Solo preference while source audio plays normally. See the [sequence mixer](effects.md#balance-tracks-and-read-stereo-peaks) for stereo peak readings at the playhead.

**Tracks** returns a `tracks` array of `number` and `file_name` pairs. Numbers start at 1. Files with matching basenames in different directories have distinct numbers. A track restored from an edit can be adjusted without adding it to this list.

**Load** accepts one registered `number`. It pauses playback, enables Source Tape and starts background analysis. Use `wait` and check `state.music.failed` and `state.music.number` before playing. Replacing a track keeps the current mix and offset. A different song starts with its full source, no fades and no volume keys. Relinking a missing track preserves its saved trim, fades and volume keys. A failed load keeps the previous track.

**Set** accepts any nonempty subset of the five fields shown above. Use integers for `level` (0 through 100) and `start_ms`. A positive offset delays the track. A negative offset skips its beginning. A new offset must leave at least one millisecond on the tape. Turning Solo on enables the track. A request to enable Solo and disable music together fails. Viewer mute stays unchanged. Changing the mix during processed playback pauses the old soundtrack at the current frame. Press Play to hear the new mix. Omit unused fields. Invalid settings reject the entire change.

**Hits** returns a page of detected attacks in source order, with `total` and `next_offset`. The default zero-based `offset` is 0 and the default `limit` is 100 (1 through 500). Each hit has a `source_ms` and a `tape_ms`. Hits outside the retained source selection or the timeline have a null `tape_ms`. A null `next_offset` ends pagination.

**Align** moves the nearest hit within 350 ms to the current proposed cut in Compare. Both frames must be ready and hits visible. In state, a positive `cut_offset_ms` means the picture cuts late. A null value means there is no nearby hit or active cut. Repeating Align at the same position keeps it aligned. **Undo** restores the prior placement at that cut. Manually changing the offset clears this undo.

**Remove** detaches the current track or its unresolved reference. The audio file stays on disk.

## Trim and fade A2

Use `music.clip` on a sequence with music attached. Check `capabilities.music_clip` for the supported fields. The following requests keep source audio from 800 to 2700 ms and place the first retained sample at 500 ms. The picture and the playhead stay in place.

```jsonl
{"op":"music","action":"clip","in_ms":800,"out_ms":2700,"tape_ms":500,"fade_in_ms":550,"fade_out_ms":750,"dry_run":true}
{"op":"music","action":"clip","in_ms":800,"out_ms":2700,"tape_ms":500,"fade_in_ms":550,"fade_out_ms":750}
{"op":"music","action":"sample","tape_ms":775}
```

Both clip requests return the same plan if the sequence stays unchanged. Only the second writes to the sequence. Use `if_revision` and `if_timeline` on both requests when working with a collaborator. The clip and sample actions accept `target_sequence` for a background edit.

The response has three parts.

- `start_ms` is the signed timeline position of source zero. In this example it is −300 ms. The **Start** control shows the position of the retained beginning, +500 ms.
- `clip` holds the source selection, requested fade lengths and optional midpoints. Intervals include their first millisecond and exclude their last. An `out_ms` of null in the response means the end of the file.
- `region` describes what fits on the full timeline. It contains `source_in_ms`, `source_out_ms`, `tape_in_ms`, `tape_out_ms`, `fade_in_ms`, `fade_out_ms` and any non-linear midpoints. A song that extends past the picture fades out at the end of the picture. A null region means no overlap. These fields describe timing even when the track is muted.

Supply only the fields to change. Omit `tape_ms` to keep existing beats in sync as you trim. Set `out_ms` to the file's `duration_ms` to restore the tail. Set either fade to zero to remove it. Use `{"op":"music","action":"clip","reset":true}` to restore the entire source and clear both fades while keeping the sync offset and all volume keys. Send reset separately from clip settings.

To [shape either fade](effects.md#shape-a-fade) without changing its length, supply `fade_in_midpoint_pct` or `fade_out_midpoint_pct`. The value is the amplitude percentage halfway through the fade. Integers from 10 to 90 are valid. Omitted patch fields preserve the current curve. Set 50 to straighten it. Removing a fade clears its shape. A key and a fade can overlap. The volume curve and fader are applied first.

```jsonl
{"op":"music","action":"clip","fade_in_ms":1050,"fade_in_midpoint_pct":28,"fade_out_ms":2100,"fade_out_midpoint_pct":76}
{"op":"music","action":"clip","fade_out_midpoint_pct":50}
```

Source times must stay within the file. Keep at least one millisecond on the timeline. Explicit fade lengths must fit together inside the audible interval. A shorter source selection scales existing fades down proportionally when necessary. Moving A2 or shortening V1 can also shorten the effective fades. Extending the visible duration of the music restores the stored lengths. Zooming or exporting a subrange leaves the ramps anchored to the full timeline.

`music.sample` is read-only. It reports the mapped source time and two linear amplitude readings. `gain` is the product of the volume curve and edge fades. For `level_percent`, the mixer multiplies the enabled track level by the curve, caps it at 100% and then applies fades. The reading excludes Main gain and mute, viewer mute and the loudness of the recording. With music enabled at 42% and no volume keys, the last request above returns the following values.

```json
{"tape_ms":775,"source_ms":1075,"gain":0.5,"level_percent":21.0}
```

Times inside the timeline but outside A2 return a null `source_ms` and zero gain. A sample outside the timeline fails. When a reviewer drags an edge, `music.drag.handle` identifies `trim_in`, `trim_out`, `fade_in`, `fade_out`, `curve_in` or `curve_out`. During a curve drag, `music.drag.midpoint_pct` gives the proposed percentage and `music.drag.tape_ms` points to the middle of the fade. Check `music.drag.clip` and `music.drag.region` for the proposed edit. The sample action continues to read the committed mix until release.

## Automate music volume

Open the curve with `{"op":"view","volume_curve":true}`. The switch belongs to the window. An agent can read or edit keys with the curve closed, including on a different `target_sequence`. Check `capabilities.music_volume` for limits and interpolation.

To make room for a line of dialogue, mark the passage with I and O. Preview the proposed keys, then apply the same command without `dry_run`.

```jsonl
{"op":"music","action":"volume","duck":{},"dry_run":true}
{"op":"music","action":"volume","duck":{}}
{"op":"music","action":"keys","offset":0,"limit":100}
```

For a passage chosen by the agent, provide both timeline times. The following request lowers the music to one quarter of its current amplitude between 1.8 and 3.85 seconds. The music falls over the preceding half second and rises over the following half second.

```jsonl
{"op":"music","action":"volume","duck":{"start_ms":1800,"end_ms":3850,"gain_percent":25,"ramp_ms":500}}
{"op":"music","action":"sample","tape_ms":2500}
```

The default is 25% with 250 ms ramps. Use a gain of 0–99% and a positive ramp duration. The passage must overlap A2. The editor uses the overlap, places the shoulders on either side in the original recording and shortens the ramps at the file edges. It scales existing keys in that interval and rounds to whole percentages. Applying the operation twice lowers the music twice. Use undo to return to the previous curve.

### Read and write individual keys

`music.keys` returns keys in source order with `source_ms`, `gain_percent` and `tape_ms`. A null `tape_ms` means the key lies outside the visible edit. Use `total` and `next_offset` to page through the keys. The default page size is 100 and the maximum is 500. Watch `state.music.volume_key_count` and `state.music.volume_id` for changes to the curve.

To visit each retained key, use the A2 arrows or send the following transport actions on the active sequence. They pause on the exact timeline millisecond of the next or previous key, including keys in a cluster. Keys beyond a trim are skipped. Navigation stops at either end. A request without a key in that direction fails without moving the playhead or changing the edit.

```jsonl
{"op":"transport","action":"next_volume_key"}
{"op":"transport","action":"previous_volume_key"}
```

Stepping works with the curve closed and leaves the Inspector section unchanged. With the curve open, the key at the playhead takes precedence over other keys in the same screen area. For an inactive sequence, use `music.keys` and `music.sample` with `target_sequence` to inspect levels without moving the viewer.

Send one operation per `music.volume` request. The examples below replace the curve, adjust one key, move that key, remove it and finally clear the curve. Submitting `keys` replaces **all** keys, including those beyond a trim.

```jsonl
{"op":"music","action":"volume","keys":[{"source_ms":0,"gain_percent":100},{"source_ms":1200,"gain_percent":50}]}
{"op":"music","action":"volume","set":{"source_ms":1200,"gain_percent":40}}
{"op":"music","action":"volume","set":{"from_source_ms":1200,"source_ms":1320,"gain_percent":40}}
{"op":"music","action":"volume","remove_source_ms":1320}
{"op":"music","action":"volume","keys":[]}
```

- `set` accepts either a source time or a `tape_ms` inside A2. It adds or replaces a key. Supply `from_source_ms` to move a key to an unoccupied time.
- Store up to 4,096 keys at strictly increasing whole milliseconds from zero to one millisecond before the file ends. Moving the track moves the keys with it. Trimming hides keys and extending the clip reveals them again.
- Each key specifies an integer percentage of the track fader. The range is 0–200%, with silence at 0%, unity at 100% and about +6 dB at 200%. The curve holds the nearest value before the first and after the last key. Between keys it interpolates linear amplitude. An empty curve holds 100%.
- The reply includes the proposed source `keys` and a `changed` flag. A dry run leaves history and audio unchanged. Use the same timeline and revision guards as for `music.clip`.
- During a gesture, `state.music.drag.handle` is `volume_key` or `volume_segment`. Read `gain_percent` and `volume_keys` on the drag for a live preview. Release commits one edit. Escape discards the proposal.

## Position the attached track

`music.place` moves A2 without replacing the file, changing the mix, seeking the viewer or trimming V1. The preview and export use the same resulting start. Check `capabilities.music_place` before using it.

```jsonl
{"op":"music","action":"place","hit":2,"shot_id":"arrival","dry_run":true}
{"op":"music","action":"place","hit":2,"shot_id":"arrival"}
{"op":"music","action":"place","source_ms":1750,"tape_ms":1050}
{"op":"music","action":"place","source_ms":750}
```

- Choose exactly one source point. `source_ms` counts from the beginning of the song. `hit` is the one-based index in the complete list of detected attacks, even when hit markers are hidden. The first result on a page has index `offset + 1`.
- Use `tape_ms` for an exact output time or `shot_id` for the cut into a shot. The first shot starts at zero. A [fixed cut](timing.md#align-a-transition-to-a-fixed-cut) uses `cut_ms` even when the blend starts or ends on that cut. An `overlap` uses its midpoint. With neither field, the target is the paused playhead or the parked sequence's saved position.
- `start_ms = tape_ms - source_ms`. Use a retained hit or source point. An explicit `source_ms` can also refer to the exclusive end of the retained source if at least one millisecond of music remains on the timeline. `delta_ms` is the change from the committed offset.
- `dry_run:true` returns the same plan without moving A2 or advancing the revision. Both requests support `target_sequence`, `if_timeline` and `if_revision`. Guard the sequence revision when a collaborator might change the audio while the picture stays the same.

For a song starting at −300 ms with its second attack at 1750 ms, placing that attack on a cut at 1050 ms returns the following plan in `data`.

```json
{"source_ms":1750,"hit":2,"tape_ms":1050,"target":"cut","start_ms":-700,"delta_ms":-400}
```

The `target` field identifies a `position`, `cut`, `playhead` or `start`. With [timeline snapping](agent.md#snap-the-playhead-to-a-timeline-target) enabled, a drag can also snap to `end`, `in`, `out`, `marker` or `marker_end`. Hold Option to bypass snapping during a drag. Explicit placement requests use the supplied destination regardless of the magnet. During a drag, listen for `music` changes through `watch` and wait for `drag` to clear before writing to the same sequence.

## Undo in a sequence

Use `{"op":"undo"}` and `{"op":"redo"}` for the shared session history. This covers loading, replacing, removing, moving, trimming, fading, automating and mixing A2. A mix patch or a marked volume change counts as one step. Showing hits, planning a move and reapplying identical settings create no steps. If a picture change switches a finished mix to a separate score, the same undo step restores the original mix and its controls. After a track switch use `wait` and check `music.missing` and `music.failed`. The separate `{"op":"music","action":"undo"}` command applies only to the most recent hit alignment at the current Compare cut.
