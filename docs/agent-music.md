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

**State** is the default action. It reports track availability, mix, timing and the number of detected hits. The active track's `number` is null if no registered track is attached. Check `loading` before acting. `missing` indicates an unresolved saved track. Successful changes return the updated state. During saved-version A/B playback only `state`, `tracks` and `hits` are available.

The `source_muted` and `output_level` fields describe the monitor mix for A1 and A2 after applying master mute, music enablement and solo. The music output level is an integer from 0 to 100. These readings describe the controls, independent of playhead position or instantaneous signal strength. A disabled song can retain its saved solo preference while source audio plays normally.

**Tracks** returns a `tracks` array of `number` and `file_name` pairs. Numbers start at 1. Files with matching basenames in different directories have distinct numbers. A track restored from an edit can be adjusted without adding it to this list.

**Load** accepts one registered `number`. It pauses playback, enables Source Tape and starts background analysis. Use `wait` and check `state.music.failed` and `state.music.number` before playing. Replacing a track keeps the current mix and offset. A failed load keeps the previous track.

**Set** accepts any nonempty subset of the five fields shown above. Use integers for `level` (0 through 100) and `start_ms`. A positive offset delays the track. A negative offset skips its beginning. A new offset must leave at least one millisecond on the tape. Turning Solo on enables the track. A request to enable Solo and disable music together fails. Master mute stays unchanged. Omit unused fields. Invalid settings reject the entire change.

**Hits** returns a page of detected attacks in source order, with `total` and `next_offset`. The default zero-based `offset` is 0 and the default `limit` is 100 (1 through 500). Each hit has a `source_ms` and a `tape_ms`. Hits outside the tape have a null `tape_ms`. A null `next_offset` ends pagination.

**Align** moves the nearest hit within 350 ms to the current proposed cut in Compare. Both frames must be ready and hits visible. In state, a positive `cut_offset_ms` means the picture cuts late. A null value means there is no nearby hit or active cut. Repeating Align at the same position keeps it aligned. **Undo** restores the prior placement at that cut. Manually changing the offset clears this undo.

**Remove** detaches the current track or its unresolved reference. The audio file stays on disk.
