# Clip Review

Clip Review is a local macOS app for browsing video selects, reviewing individual moments, and sharing exact references with an editing agent. The desktop UI uses GPUI 0.3.0. [Zed GPUI](https://github.com/zed-industries/gpui)

## Run locally

Install Rust, Xcode with the Metal toolchain, and an FFmpeg build that provides both `ffmpeg` and `ffplay`. Start the app with Cargo.

```sh
cargo run -- --clips-dir ./clips --source-dir /path/to/source-videos
```

Both directory flags are optional. The clip directory defaults to `./clips`. Choose the source folder in the app if you omit `--source-dir`. Set `CLIP_REVIEW_FFMPEG` or `CLIP_REVIEW_FFPLAY` to the corresponding executable path if needed.

Use **Refresh** or Command-R after adding, editing, or deleting clip files. Command-F focuses search. Select a clip to see its thumbnail, time points, and image quality. **Show JSON** locates that clip's file in Finder. Use playback to review the source interval or start at a time point, and copy the clip or timestamp reference to share feedback. FFmpeg extracts the preview locally, and FFplay opens the selected interval in a player window.

The reviewer makes the editorial choices and sends precise feedback. The editing agent uses those references to assemble or revise the cut.

## Clip files

Save one JSON file per clip in the clip directory. `source_file` is the basename of the original video in the selected source folder. Times are integer milliseconds from the start of that file, with an exclusive `end_ms`. For a ranged time point, add an `end_ms`. `image_quality.score` ranges from 1 through 5. An empty `used_in` list marks an unused candidate.

`editorial_note` and `framing` are optional. Use `rotation_degrees` for a clockwise rotation in 90-degree steps. A `landscape_crop` uses pixel coordinates `x`, `y`, `width`, and `height` after rotation.

```json
{
  "schema_version": 1,
  "source_collection": "sample",
  "segment_id": "clip_001",
  "source_file": "source.mp4",
  "start_ms": 12500,
  "end_ms": 18000,
  "description": "The subject steps through the doorway.",
  "time_points": [
    { "time_ms": 14700, "description": "The door opens." }
  ],
  "image_quality": { "score": 4, "reason": "Clear subject with slight camera motion." },
  "used_in": [],
  "editorial_note": "Possible opening shot."
}
```

Keep the local clip library, source media, and exports outside version control. The repository ignores the default local data directories.
