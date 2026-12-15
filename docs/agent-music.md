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

**State** is the default action. It reports track availability, mix, timing and the number of detected hits. The active track's `number` is null if no registered track is attached. Check `loading` before acting. `missing` indicates an unresolved saved track. Successful changes return the updated state except for `place` and `clip`, which return their plans. While someone drags the A2 name strip or a handle, `state.music.drag` holds a live plan. `start_ms` and `clip` change on release. The plan clears on release or cancellation. During saved-version A/B playback only `state`, `tracks`, `hits` and `sample` are available.

The `source_muted` and `output_level` fields describe the monitor mix for A1 and A2 after applying master mute, music enablement and solo. The music output level is an integer from 0 to 100. These readings describe the controls, independent of playhead position or instantaneous signal strength. A disabled song can retain its saved solo preference while source audio plays normally.

**Tracks** returns a `tracks` array of `number` and `file_name` pairs. Numbers start at 1. Files with matching basenames in different directories have distinct numbers. A track restored from an edit can be adjusted without adding it to this list.

**Load** accepts one registered `number`. It pauses playback, enables Source Tape and starts background analysis. Use `wait` and check `state.music.failed` and `state.music.number` before playing. Replacing a track keeps the current mix and offset. A different song starts with its full source and no fades. Relinking a missing track preserves its saved trim and fades. A failed load keeps the previous track.

**Set** accepts any nonempty subset of the five fields shown above. Use integers for `level` (0 through 100) and `start_ms`. A positive offset delays the track. A negative offset skips its beginning. A new offset must leave at least one millisecond on the tape. Turning Solo on enables the track. A request to enable Solo and disable music together fails. Master mute stays unchanged. Omit unused fields. Invalid settings reject the entire change.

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
- `clip` holds the source selection and the two requested fade lengths. Intervals include their first millisecond and exclude their last. An `out_ms` of null in the response means the end of the file.
- `region` describes what fits on the full timeline. It contains `source_in_ms`, `source_out_ms`, `tape_in_ms`, `tape_out_ms`, `fade_in_ms` and `fade_out_ms`. A song that extends past the picture fades out at the end of the picture. A null region means no overlap. These fields describe timing even when the track is muted.

Supply only the fields to change. Omit `tape_ms` to keep existing beats in sync as you trim. Set `out_ms` to the file's `duration_ms` to restore the tail. Set either fade to zero to remove it. Use `{"op":"music","action":"clip","reset":true}` to restore the entire source and clear both fades while keeping the sync offset. Send reset separately from clip settings.

Source times must stay within the file. Keep at least one millisecond on the timeline. Explicit fade lengths must fit together inside the audible interval. A shorter source selection scales existing fades down proportionally when necessary. Moving A2 or shortening V1 can also shorten the effective fades. Extending the visible duration of the music restores the stored lengths. Zooming or exporting a subrange leaves the ramps anchored to the full timeline.

`music.sample` is read-only. It returns the mapped source time, linear amplitude gain and A2 level after track enablement and the fade. The level excludes master mute. It describes the volume control independently of the waveform's loudness. With the music enabled at 42%, the last request above returns the following values.

```json
{"tape_ms":775,"source_ms":1075,"gain":0.5,"level_percent":21.0}
```

Times inside the timeline but outside A2 return a null `source_ms` and zero gain. A sample outside the timeline fails. When a reviewer drags an edge, `music.drag.handle` identifies `trim_in`, `trim_out`, `fade_in` or `fade_out`. Check `music.drag.clip` and `music.drag.region` for the proposed edit. The sample action continues to read the committed mix until release.

## Position the attached track

`music.place` moves A2 without replacing the file, changing the mix, seeking the viewer or trimming V1. The preview and export use the same resulting start. Check `capabilities.music_place` before using it.

```jsonl
{"op":"music","action":"place","hit":2,"shot_id":"arrival","dry_run":true}
{"op":"music","action":"place","hit":2,"shot_id":"arrival"}
{"op":"music","action":"place","source_ms":1750,"tape_ms":1050}
{"op":"music","action":"place","source_ms":750}
```

- Choose exactly one source point. `source_ms` counts from the beginning of the song. `hit` is the one-based index in the complete list of detected attacks, even when hit markers are hidden. The first result on a page has index `offset + 1`.
- Use `tape_ms` for an exact output time or `shot_id` for the cut into a shot. The first shot starts at zero. An overlap uses its midpoint. With neither field, the target is the paused playhead or the parked sequence's saved position.
- `start_ms = tape_ms - source_ms`. Use a retained hit or source point. An explicit `source_ms` can also refer to the exclusive end of the retained source if at least one millisecond of music remains on the timeline. `delta_ms` is the change from the committed offset.
- `dry_run:true` returns the same plan without moving A2 or advancing the revision. Both requests support `target_sequence`, `if_timeline` and `if_revision`. Guard the sequence revision when a collaborator might change the audio while the picture stays the same.

For a song starting at −300 ms with its second attack at 1750 ms, placing that attack on a cut at 1050 ms returns the following plan in `data`.

```json
{"source_ms":1750,"hit":2,"tape_ms":1050,"target":"cut","start_ms":-700,"delta_ms":-400}
```

The `target` field identifies a `position`, `cut`, `playhead` or `start`. A drag can also snap to `end`. During a drag, listen for `music` changes through `watch` and wait for `drag` to clear before writing to the same sequence.

## Undo in a sequence

Use `{"op":"undo"}` and `{"op":"redo"}` for the shared session history. This covers loading, replacing, removing, moving, trimming, fading and mixing A2. A mix patch counts as one step. Showing hits, planning a move and reapplying identical settings create no steps. If a picture change switches a finished mix to a separate score, the same undo step restores the original mix and its controls. After a track switch use `wait` and check `music.missing` and `music.failed`. The separate `{"op":"music","action":"undo"}` command applies only to the most recent hit alignment at the current Compare cut.
