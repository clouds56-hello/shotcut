# Render a sequence

Open a sequence and send one JSON request per line to the [local agent API](agent.md). A render takes a snapshot of the edit, its timing and the active mix. You can keep reviewing and editing during the render. Pass `timeline_id` from `timeline` as `if_timeline` to guard shot order, trims and effects. The timeline guard excludes A2. For a sequence with embedded history, pass the reviewed branch head as [`if_revision`](sequence-files.md#agent-requests) to guard the music edit at submission too. Check `is_current` when the job finishes to catch a mix change during the render.

Program draws the [sequence scene](scene.md), including pinned animations and all visible layers, before the final look. Source and framing views inspect the primary shot. To compare a composition with its input, request the same frame in Program and Source. The live monitor, A/B, PNG, range and export paths use the same renderer.

## Inspect framing

Render a PNG at the playhead, or choose a specific timeline millisecond. These two examples let a reviewer compare the framing guide to the processed picture. Wait for the first job to complete before starting the second.

```jsonl
{"op":"render","action":"frame","view":"framing","time_ms":1250,"output":"framing.png"}
{"op":"render","action":"frame","view":"program","time_ms":1250,"output":"picture.png"}
```

| View | Contents |
| --- | --- |
| `program` | The camera move, shot look, [V1 opacity and fades](compositor.md#picture-opacity), transition and global look. This is the default. |
| `source` | Full source picture, following the speed curve. |
| `framing` | Full source with the animated camera boundary and available subject guide. |
| `source_incoming` | Incoming source during a transition. |
| `framing_incoming` | Incoming framing during a transition. |
| `source_follow` | Original picture of the shot selected by the timeline, switching at the midpoint of an overlap. |
| `framing_follow` | Camera guide for the same shot as `source_follow`. |

During a transition, `source` and `framing` show the outgoing shot. Both incoming modes show the current shot when there is no overlap. A subject guide comes from the clip metadata. A gap marked invisible interrupts interpolation between measurements. Selecting a view for a render leaves the live monitor unchanged.

## Render a range or the full sequence

```jsonl
{"op":"render","action":"range","start_ms":800,"end_ms":2300,"width":960,"view":"framing","output":"move.mp4"}
{"op":"render","action":"export","width":1920,"hardware":true,"output":"cut.mp4"}
```

Times are integer milliseconds measured from the start of the edited timeline. The start is inclusive and the end exclusive. A frame defaults to the playhead. Range requires both endpoints. Export uses the full sequence. All actions support the views above. Leave the view at `program` for a clean delivery without guides.

A range that starts on a 30 fps sequence frame uses the same samples as that part of the full movie. For example, 66–200 ms includes four frames at 66, 100, 133 and 166 ms. A range starting between frames keeps the requested millisecond and counts frames from there. A start at 250 ms samples 250, 283, 316 and 350 ms. The audio selection keeps the supplied endpoints.

Output is 16:9. Width defaults to 960 for frames and ranges, 1920 for exports. Use a multiple of 32 between 32 and 4096. Video uses 30 fps, SDR H.264 and stereo AAC in MP4. The final video frame can extend less than one frame beyond the selected interval. On macOS, video requests try VideoToolbox by default and can fall back to software codecs. Set `hardware` to false to request software codecs. The compositor still requires Metal.

The viewer needs local `ffmpeg` and `ffprobe` executables on its search path, including the libx264 and AAC encoders for software export. Supply a plain filename ending in `.png` for frames or `.mp4` for videos. Omit `output` for an automatic name. Files land in `.clip-review/renders/` under the clip folder. Existing names and symbolic links are refused. The worker publishes a complete output only after encoding succeeds.

## Keep an original soundtrack

Export normally for the edited mix, including A1, level changes, fades, automation and the output limiter. To keep a finished song intact, Option-click the full export button or request `copy_music` explicitly.

```json
{"op":"render","action":"export","audio":"copy_music","output":"original-song.mp4"}
```

This copies the first stereo AAC stream from an M4A or MP4 without decoding, resampling or limiting it. Enable A2 at 100%, solo it or mute A1, and leave the main output enabled at 0 dB. The song must start at zero with no trims, offset, fades or volume keys. Its length must match the picture to within one 30 fps frame. A short audio tail can extend past the last picture. The selected picture range and output history still use the sequence clock.

Only a full export accepts `audio`. The default is `mix`. The viewer rejects incompatible edits before starting a copy. Invalid files or clocks fail the job before video encoding. Neither case switches audio modes automatically. Watch `render.status` for errors. Check `capabilities.export_audio` for support. The job and its `history.outputs` entry report `audio`. Frames and older records without an audio mode have a null value.

## Follow a job

```jsonl
{"op":"render","action":"status"}
{"op":"render","action":"cancel","id":1}
```

A missing reply leaves the job state unknown. On a viewer timeout, the server returns `ok: false`, `code: "viewer_timeout"` and a read-only `status_request`. Send that request to the same viewer session. Status and cancellation queries retain their job ID. After a lost start reply, check the latest job against the intended output, sequence and revision before submitting anything else. The server never repeats the submission.

A start request returns immediately. The response data and `state.render` contain the same fields. The `render` topic on `watch` tracks changes. The regular viewer `wait` command does not wait for delivery.

| Field | Meaning |
| --- | --- |
| `id` | Numeric job ID in this viewer session. Optional on status and cancel to guard against acting on a newer job. |
| `sequence_id` | Sequence that supplied the edit. A standalone edit has no sequence ID. |
| `revision` | Input revision at submission, including the selected side of a frozen A/B comparison. Null without a document revision. |
| `output_id` | Permanent ID of the completed render in that sequence. Null while running or when no render record was written. |
| `timeline_id` | Timeline snapshot at submission. This ID excludes A2. |
| `kind` | `frame`, `range` or `export`. |
| `range` | Frozen timeline interval in milliseconds, with inclusive `start_ms` and exclusive `end_ms`. A PNG samples `start_ms` and spans one millisecond in this field. |
| `frame_grid` | `sequence` for aligned frame starts or `relative` for samples counted from the in point. Saved renders without this field use their original relative timing. |
| `frame_count` | Number of picture samples in the job or saved render, including one for a PNG. |
| `width`, `height`, `view` | Output dimensions in pixels and the monitor view used for this file. |
| `is_current` | True if the target edit still matches the snapshot, false after a relevant edit, null when there is no job or a comparison is unavailable. |
| `changed_inputs` | Array of changed inputs. `timeline` includes shots, visual effects, A1 and Main. `music` covers A2. An empty array indicates a match. Null means the comparison is unavailable. |
| `status` | `idle`, `running`, `cancelling`, `cancelled`, `completed` or `failed`. |
| `progress` | Fraction from 0 to 1. Frames report completion in a single step. |
| `output` | Requested or generated filename. Read it when the status is `completed`. |
| `error` | Failure description, otherwise null. |

One job runs at a time. Its final state remains available until another job starts. Cancellation is cooperative. A job that already published can finish as completed. Closing the viewer requests cancellation of its active job.

### Check whether an output still matches

Check both `status == "completed"` and `is_current == true` before presenting a file as the current cut. Changing an A2 fade, level or volume key can turn `is_current` false while the job stays completed and `timeline_id` stays the same. Undoing the change restores the match. The Inspector keeps the earlier file available in Finder and marks it in amber. With an Inspector section open, the folder and result share a row with the export controls so the active controls stay put. Hover over the link or folder button for the filename, view, time and dimensions.

The check follows the target sequence even when another tab is in front. It compares the whole edit, so a change outside a rendered range can also flag the file. Video includes the active soundtrack. A PNG compares the picture edit only. Seeking, changing the monitor and muting viewer playback leave the match intact. The check does not read the file again or detect media and LUT replacements on disk. If the target is closed or its soundtrack is still resolving, the comparison can return null.

## Revisit an earlier render

Open **Renders** from History or the Inspector's render controls. The newest entries appear first. Scroll for older work. The folder icon reveals an existing local file. Click an entry to inspect the input revision in the monitor. The preview opens on the sampled frame or the beginning of the marked video range and uses the saved monitor view. **Return to edit** (or **Return to r…** for a different head) restores the working timeline with its own playhead, monitor, marks and undo history. The back arrow or Escape closes the list and keeps the current view.

Click the split icon beside a render to compare the **file on the left** with its **input revision on the right**. The left side decodes the local image or movie. The right side uses the revision's media and recorded monitor view. Only the revision plays audio. A movie opens at the current position if it lies inside the exported range. Otherwise the monitor goes to the first saved frame. While paused, click the difference value to inspect the same area on both pictures. The arrow beside the revision takes you back to work.

A missing or replaced file can still have a valid input revision. Click its row to inspect that revision alone. The list updates when another render finishes. When you have selected an output or scrolled down, a dot on Refresh announces new renders and keeps your place. Use Refresh to show them or check moved files.

```jsonl
{"op":"history","action":"outputs","sequence_id":"short","limit":20}
{"op":"history","action":"outputs","sequence_id":"short","before_id":11,"limit":20}
{"op":"history","action":"outputs","sequence_id":"short","output_id":3}
{"op":"history","action":"preview_output","sequence_id":"short","output_id":3}
{"op":"history","action":"compare_output","sequence_id":"short","output_id":3}
{"op":"wait"}
{"op":"history","action":"resume","sequence_id":"short"}
```

- Use `output_id` from the completed job or a row in `outputs`. IDs are local to one sequence and survive a restart. The session's job ID is separate. The read-only list defaults to 25 entries, accepts 1–100, and returns a `next_before_id` cursor or null. `invalid` counts skipped entries in that page. A single-ID lookup omits paging fields in the request.
- The list reports `available`, `missing`, `unsafe` or `unreadable` in `file_status`. A single-ID lookup and the visible list also check the file length and up to 16 sampled blocks totaling at most 2 MiB. With a saved sample, the result is `quick_match` or `changed`. A quick match cannot detect a change entirely between samples. Older records without samples stay `available` when present. Their movies use `kind: "video"` because the record did not distinguish a range from a full export.
- `timeline_matches` compares the stored timeline ID with the recorded revision's shots and effects. It excludes A2, and two different revisions can share the same ID. A missing ID gives null. A mismatch disables automatic preview. Inspect the recorded revision separately in History. Earlier records stay unchanged.
- `compare_output` requires `timeline_matches:true` and `file_status:"quick_match"`. Opening the comparison checks both again. After `wait`, inspect `state.view.output_comparison`. Its `status` is `pending`, `ready`, `outside` or `unavailable`. A changed file drops out on the next sample. Refresh Renders to check its status.
- The file caption counts frames from one. The API reports a zero-based `frame_index` and the same `frame_count` and `frame_grid` as the render record. `file_ms` is the playhead offset from the in point. `file_frame_ms` is the timestamp of the displayed frame in the file. `sample_ms` is the sequence time that produced it. At 99 ms in the 66–200 ms example, the offset is 33 ms, the file frame starts at 0 and the sequence sample is 66 ms. At 100 ms both panes advance to the second frame, at 33 ms in the file and 100 ms in the sequence.
- Stepping, jogging, mark navigation and playback follow the recorded grid. Hold B to inspect the original temporarily. Choosing a monitor tab exits the pair and keeps the input revision open. A PNG only matches its exact time. Outside the half-open range the frame index and three sample times are null and the left pane offers a jump back.
- During A/B review, an unscoped render records the side selected at submission. A render with `target_sequence` uses the working cut, even after the Agent has advanced it beyond the compared pair. `history.preview_output` and `history.compare_output` for a parked tab prepare that preview without switching the reviewer away from their current sequence.

## Shared rendering and cache

Preview, frame extraction and export sample the same timeline and feed the same Metal compositor. FFmpeg decodes presentation timestamps and BGRA pixels. At most two video sources are active during an overlap. The preview uses reduced decode resolution to limit work. The delivery worker allows higher source resolution for reframing. Fine detail can therefore differ between a small preview and a large export.

During playback a worker opens the next recording, seeks with preroll and decodes the first frame needed by the selected view. It keeps that decoder for subsequent frames. At the end of a dissolve the incoming decoder becomes the primary decoder. The worker closes the outgoing process in the background. Source-matched reference pictures can jump between distant shots, so only time-matched comparisons predict the second stream.

A paused single monitor over the full timeline requests just one picture per input. FFmpeg seeks with the same preroll as streaming, rounds presentation timestamps down to milliseconds and selects the requested instant before scaling and transferring pixels. If the filter is unavailable or the request falls past the last available picture, the worker retries with the streaming decoder. Playback, comparisons and export retain their streaming paths.

For paused navigation the viewer prepares neighboring clip entries and V1 edits after 220 ms of idle time. The first or last included picture of a marked range can also prime the other end, including an implied mark. Times that coincide share a picture. A clip or edit step gives priority to repeating that command in the same direction. Otherwise a jump to a mark gives priority to the opposite mark. The viewer gives an uncached request a head start of up to 140 ms. It can start one such prediction as soon as the first picture is ready or the head start expires. It skips the delay when taking over a prepared or pending picture. It delivers the requested picture without waiting for the prediction.

Each paused request budgets two simultaneous input decodes. A Program transition uses both slots for its outgoing and incoming pictures. When either the requested picture or the prediction needs both inputs, prediction starts after delivery. A single-input view can prepare the next step while waiting for a claimed result.

A matching jump can take ownership of the in-progress result and its cancellation flag. Only the new worker waits for that result. A new seek cancels unclaimed work and can carry the displayed picture into a matching return slot. Reuse requires the same position, view, resolution, sampled scene, source file metadata and lookup tables. If a prediction fails, the monitor still tries the requested input. See [preview diagnostics](agent.md#check-preview-preloading) for the current pass.

During a V1 drag or valid number entry, the paused Program preview reuses the decoded inputs for that frame. Release or confirm the edit before rendering. The cache key includes each sampled input’s effective opacity and the [transition curve](timing.md#shape-the-video-transition). A picture-only fade leaves the audio mix unchanged.

The mixer follows the speed curve by resampling camera audio, which also changes pitch. It applies [A1 clip gain and balance](effects.md#adjust-a1-clip-gain) to each placement and evaluates [fades](effects.md#fade-an-a1-clip) at every audio sample in output time. A subrange keeps the shot’s original output boundaries. A dissolve and a clip fade multiply on the same input. Left and right have separate multipliers. A linear crossfade weights the two placements independently of the video transition curve. Their sum feeds the A1 track fader. The amplitude multiplier is 10 raised to the power of `gain_db / 20`. Holds, muted clips and stills contribute silence. Muted clips skip source audio decoding. A2 uses the [retained music selection](agent-music.md#trim-and-fade-a2), signed offset and level. For each sample the mixer reads the [volume curve](agent-music.md#automate-music-volume) in source time, multiplies it by the fader, caps the result at unity and then applies the A2 fades. Both range and full renders use the same source keys and full sequence boundaries. Solo uses only that track, including when it is a finished mix. The mixer adds the two tracks per channel, applies Main gain, passes peaks through a soft limiter and quantizes the output to 16-bit PCM. The same stereo 48 kHz WAV feeds processed normal-speed preview and video encoding.

Both tracks use the same [fade shape](effects.md#shape-a-fade). Let `x` be the fraction of the fade duration measured from its silent end and `m` its midpoint percentage divided by 100. Amplitude follows `m * x / (m * x + (1 - m) * (1 - x))`. A midpoint of 0.5 uses the original linear calculation. The drawn curve, waveform, meters and mix use this function. Durations can change without changing the shape.

The [stereo meters](effects.md#balance-tracks-and-read-stereo-peaks) use the same decoder, summing function, limiter and PCM conversion. The viewer holds up to six seconds of separate stereo signals and prefetches an overlapping interval as playback approaches either edge. A seek cancels an obsolete read before another begins. The buffer keeps both sides of a dissolve separate. Previewing an A1 gain, balance or fade change or an A2 fade change reuses decoded samples. Only the selected input’s multipliers change. The Main bars show PCM peaks, while the overload flag checks the input to the limiter. The window releases its buffer when the panel closes.

The local `.clip-review/cache/` directory holds completed four-second video chunks and mixed WAV files. A video key covers sampled scene values, source and LUT file metadata, output dimensions and codec mode. An audio key covers the requested interval, timeline, per-shot left and right gains, effective fade durations and shapes, A1 and Main settings, music level, Solo, effective A2 range, fades, volume keys and relevant media. Picture-only edits can reuse audio. Changing music can reuse picture chunks. Cache entries persist until removed. Close the viewer before clearing the cache. The original media, LUT files in `.clip-review/luts/` and completed renders live separately.

To exercise the real codecs and Metal device with temporary synthetic footage, run `cargo test render:: -- --include-ignored` on a Mac with GPU access.
