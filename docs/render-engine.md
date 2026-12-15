# Render a sequence

Open a sequence and send one JSON request per line to the [local agent API](agent.md). A render takes a snapshot of the edit, its timing and the active mix. You can keep reviewing and editing during the render. Pass the timeline ID from `timeline` as `if_timeline` to reject a stale render request.

## Inspect framing

Render a PNG at the playhead, or choose a specific timeline millisecond. These two examples let a reviewer compare the framing guide to the processed picture. Wait for the first job to complete before starting the second.

```jsonl
{"op":"render","action":"frame","view":"framing","time_ms":1250,"output":"framing.png"}
{"op":"render","action":"frame","view":"program","time_ms":1250,"output":"picture.png"}
```

| View | Contents |
| --- | --- |
| `program` | The camera move, shot look, transition and global look. This is the default. |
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

Output is 16:9. Width defaults to 960 for frames and ranges, 1920 for exports. Use a multiple of 32 between 32 and 4096. Video uses 30 fps, SDR H.264 and stereo AAC in MP4. The final video frame can extend less than one frame beyond the selected interval. On macOS, video requests try VideoToolbox by default and can fall back to software codecs. Set `hardware` to false to request software codecs. The compositor still requires Metal.

The viewer needs local `ffmpeg` and `ffprobe` executables on its search path, including the libx264 and AAC encoders for software export. Supply a plain filename ending in `.png` for frames or `.mp4` for videos. Omit `output` for an automatic name. Files land in `.clip-review/renders/` under the clip folder. Existing names and symbolic links are refused. The worker publishes a complete output only after encoding succeeds.

## Follow a job

```jsonl
{"op":"render","action":"status"}
{"op":"render","action":"cancel","id":1}
```

A start request returns immediately. The response data and `state.render` contain the same fields. The `render` topic on `watch` tracks changes. The regular viewer `wait` command does not wait for delivery.

| Field | Meaning |
| --- | --- |
| `id` | Numeric job ID in this viewer session. Optional on status and cancel to guard against acting on a newer job. |
| `timeline_id` | Timeline snapshot at submission. |
| `status` | `idle`, `running`, `cancelling`, `cancelled`, `completed` or `failed`. |
| `progress` | Fraction from 0 to 1. Frames report completion in a single step. |
| `output` | Requested or generated filename. Read it when the status is `completed`. |
| `error` | Failure description, otherwise null. |

One job runs at a time. Its final state remains available until another job starts. Cancellation is cooperative. A job that already published can finish as completed. Closing the viewer requests cancellation of its active job.

## Shared rendering and cache

Preview, frame extraction and export sample the same timeline and feed the same Metal compositor. FFmpeg decodes presentation timestamps and BGRA pixels. At most two video sources are active during an overlap. The preview uses reduced decode resolution to limit work. The delivery worker allows higher source resolution for reframing. Fine detail can therefore differ between a small preview and a large export.

The mixer follows the speed curve by resampling camera audio, which also changes pitch. It applies [A1 clip gain and balance](effects.md#adjust-a1-clip-gain) to each placement and evaluates [fades](effects.md#fade-an-a1-clip) at every audio sample in output time. A subrange keeps the shot’s original output boundaries. A dissolve and a clip fade multiply on the same input. Left and right have separate multipliers. A linear crossfade weights the two placements independently. Their sum feeds the A1 track fader. The amplitude multiplier is 10 raised to the power of `gain_db / 20`. Holds, muted clips and stills contribute silence. Muted clips skip source audio decoding. A2 uses the [retained music selection](agent-music.md#trim-and-fade-a2), signed offset and level. For each sample the mixer reads the [volume curve](agent-music.md#automate-music-volume) in source time, multiplies it by the fader, caps the result at unity and then applies the A2 fades. Both range and full renders use the same source keys and full sequence boundaries. Solo uses only that track, including when it is a finished mix. The mixer adds the two tracks per channel, applies Main gain, passes peaks through a soft limiter and quantizes the output to 16-bit PCM. The same stereo 48 kHz WAV feeds processed normal-speed preview and video encoding.

Both tracks use the same [fade shape](effects.md#shape-a-fade). Let `x` be the fraction of the fade duration measured from its silent end and `m` its midpoint percentage divided by 100. Amplitude follows `m * x / (m * x + (1 - m) * (1 - x))`. A midpoint of 0.5 uses the original linear calculation. The drawn curve, waveform, meters and mix use this function. Durations can change without changing the shape.

The [stereo meters](effects.md#balance-tracks-and-read-stereo-peaks) use the same decoder, summing function, limiter and PCM conversion. The viewer holds up to six seconds of separate stereo signals and prefetches an overlapping interval as playback approaches either edge. A seek cancels an obsolete read before another begins. The buffer keeps both sides of a dissolve separate. Previewing an A1 gain, balance or fade change or an A2 fade change reuses decoded samples. Only the selected input’s multipliers change. The Main bars show PCM peaks, while the overload flag checks the input to the limiter. The window releases its buffer when the panel closes.

The local `.clip-review/cache/` directory holds completed four-second video chunks and mixed WAV files. A video key covers sampled scene values, source and LUT file metadata, output dimensions and codec mode. An audio key covers the requested interval, timeline, per-shot left and right gains, effective fade durations and shapes, A1 and Main settings, music level, Solo, effective A2 range, fades, volume keys and relevant media. Picture-only edits can reuse audio. Changing music can reuse picture chunks. Cache entries persist until removed. Close the viewer before clearing the cache. The original media, LUT files in `.clip-review/luts/` and completed renders live separately.

To exercise the real codecs and Metal device with temporary synthetic footage, run `cargo test render:: -- --include-ignored` on a Mac with GPU access.
