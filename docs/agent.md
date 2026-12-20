# Local editing API

The running viewer owns playback and the active timeline. An agent can build a draft, inspect its cut frames, adjust the music and save versions without sending keyboard events. A reviewer can play the draft or leave a frame note in that same window. Use [watch](#watch-the-open-viewer) to follow changes from either side.

Use the [scene API](scene.md) for multi-picture edits, spatial transforms, a scene camera, titles, rendered frames and nested sequence revisions. A single batch can lay out four views in one undo step.

Use [mesh.inspect with a Program point](mesh.md#inspect-a-placed-animation) to trace a paused picture into the corresponding animated part. Use [motion review](mesh.md#local-api) for synchronized playback, mesh overlays, parameter strengths and layer isolation. To change one existing animation, [inspect the placement](mesh.md#inspect-a-placed-animation) from the timeline and apply its controls in place. During a human review, send `scene.apply` with an explicit `target_sequence` and a revision guard to keep the reviewer on the same frame. [Reconcile edits](mesh.md#concurrent-changes) in the preview with `mesh.rebase`. Use `mesh.locate` to [find the displayed frame in the cut](mesh.md#find-the-frame-in-the-cut).

## Open a private connection

Build once with `cargo build`. Start the viewer with a project manifest to share one source library and several named sequences in the same window. One local socket controls that window.

```sh
mkdir -p ./local
session=$(mktemp -d ./local/viewer-XXXXXX)
socket="$session/review.sock"
./target/debug/clip-review --project ./local/project.json --agent-socket "$socket" &
```

For standalone clip review, replace `--project ./local/project.json` with `--clips-dir ./clips --source-dir ./media`. A project supplies both directories and its music paths. The `.cutproj` and standalone `.cut` formats also accept a `--source-dir` override to relink media. See [sequence documents](sequence-files.md) for migration and verification.

The socket directory must belong to the current account, have mode 0700 and contain no symlink components. Use a new socket name of at most 103 bytes including its directory. The viewer checks the peer account and creates the socket with mode 0600. Other processes under that account with access to the socket can read the clip data and change the review. The endpoint refuses commands after a switch to another clip folder. Closing the viewer ends the connection. Use a fresh directory after an unclean exit.

After the viewer opens, run these commands in the same shell.

```sh
./target/debug/clip-review agent --socket "$socket" '{"op":"capabilities"}'
./target/debug/clip-review agent --socket "$socket" '{"op":"wait"}'
./target/debug/clip-review agent --socket "$socket" '{"op":"clips","limit":10}'
```

The CLI accepts a JSON object as its final argument or from standard input. For private notes, prefer standard input. Each invocation prints a JSON reply and exits unsuccessfully on an error. A direct Unix stream client sends one compact JSON object followed by a newline, reads one newline-terminated response, then closes. The maximum command size is 1 MiB.

For the editing commands, see [camera and effects](effects.md), [speed and transitions](timing.md) and [render jobs](render-engine.md). Use `wait` after changing the view or playhead. Send `{"op":"render","action":"status"}` to check a background export.

## Resume a workspace

Launch with `--resume` to restore a paused workspace. Check `state.view.page` for `files`, `clips`, `sequence` or a temporary `preview`. The `view` watch follows page changes. With `{"op":"project","action":"list"}`, each sequence includes its `playhead_ms` in output time, or null if it has no remembered position. A timeline can have a saved position before its tab is loaded.

After a settled wait, `{"op":"session"}` returns the current session snapshot without writing to disk or changing the command revision. The top-level `segment_id` and `source_ms` describe the Clips selection, even when it is parked. Read `workspace.page`, `workspace.sequence_id` for a named timeline, `workspace.positions_ms` by sequence ID and `workspace.files.recording` for the separate recording bookmark. The selected version and an explicitly pinned reference are UI preferences. Automatic reference selection stays automatic. The project key scopes these preferences to one manifest.

Check `capabilities.sequence_monitors`. Each working sequence in `project.list` has a `monitor` value, including tabs that have yet to load. In a session, `workspace.monitors` maps sequence IDs to non-default modes. Missing entries use `program`. `workspace.clip_monitor` belongs to Clips. A temporary hold and a history preview leave the working view intact. The [monitor API](effects.md#inspect-a-camera) also accepts a parked target.

The optional `workspace.source_viewer` bookmark is shared across timeline tabs. On resume the app looks up the recording by name and the clip by ID when present. It restores the paused frame, visibility preference, focus and mute setting. Bookmarks saved before focus support default to the timeline. Marks return only when the media bounds still match. A missing recording or clip leaves the timeline usable.

When Images & Audio is open, `workspace.assets` also remembers the browser or dock, search, selected asset ID, keyboard target, image hold duration and audio position. Relaunching prepares only that exact ID, always paused. If it no longer exists, the panel keeps the search with no selection. Close the panel to return to the underlying source and shot board. A closed panel has no bookmark and will stay closed on resume.

Saved A/B comparisons have `workspace.page` set to `comparison` and a [comparison bookmark](agent-edits.md#resume-a-comparison). While comparing, the live `state.view.page` remains `preview` and `state.edit.mode` is `compare`. Cut inspection, paired cut playback and pick previews keep the last usable workspace. Historical previews reopen at the working head. A missing tab falls back to Clips. Offscreen windows may read a session but never save it.

## Photos and audio

Read `capabilities.assets_actions` and `state.assets`. The viewer scans the top level of the project source folder and managed inputs on startup. Refreshing Files also refreshes this list. Hidden entries, symbolic links and subdirectories are skipped. `files.list` and File Tape remain limited to recordings.

| Request | Result |
| --- | --- |
| `{"op":"assets","action":"list","offset":0,"limit":100}` | Return `total` and rows with `asset_id`, `kind` (image or audio), `file_name`, `bytes` and `imported`. Use a zero-based offset and a limit of 1–500. Set `filtered` to true to page through the current search results. |
| `{"op":"assets","action":"refresh"}` | Rescan in the background without reloading sequences. Import and refresh keep a current selection, search and audition clock. A changed or missing selection clears the preview. |
| `{"op":"assets","action":"register_image","asset_id":"<id>"}` | Add a reusable image to Clips. No sequence or viewer preparation is required. Read [the registration result](#register-a-still-for-compositing) after waiting. |
| `{"op":"assets","action":"reveal_image","clip_id":"<still>"}` | Show the registered still in Clips. This explicit navigation closes Images & Audio. On a sequence, read `state.view.library_reveal` and use `media_pool.back` to return to the previous list. |
| `{"op":"assets","action":"open"}` | Pause playback and show Images & Audio. An open timeline uses the dock when available. Request `layout` explicitly to choose `dock` or `browser`. Use `close` to end auditioning and restore the workspace. |
| `{"op":"assets","action":"focus","viewer":"timeline"}` | Set the dock's keyboard target to `source` or `timeline`. Transport requests always use their explicit player. |
| `{"op":"assets","action":"search","query":"audio wav"}` | Filter by filename, type (`image`, `audio`) and origin (`imported`, `source`). All words must match. Send an empty string to clear. Read `query` and `matches` in `state.assets`. |
| `{"op":"assets","action":"prepare","asset_id":"<id>"}` | Prepare a photo or analyze audio. This can run with the browser closed. |
| `{"op":"assets","action":"seek","position_ms":1200}` | Seek the prepared audio in its own clock. With the browser open, use `play` and `pause` to audition it. Offscreen playback uses a silent clock. |
| `{"op":"assets","action":"state"}` | Read the selection and job state. The `view` watch topic includes the media list identity, selection and transport state. |

Read `capabilities.assets_layouts` before choosing a presentation. A dock requires an open timeline outside cinema and comparison. It temporarily uses the left panel and source viewer. The right viewer, Inspector, timeline and active tab remain available. Inspect `state.assets.layout` and `focus` for the current presentation and key target. Both are null when closed. The video source retains its position and marks. A search in Images & Audio leaves the video pool query alone. Changing the video library scope or leaving the timeline dismisses the dock. Preparing a file alone never opens the browser or changes the active tab.

To import external files, pass 1–100 absolute paths to the local socket. Use paths only in the import request. This example constructs the request in TypeScript.

```ts
import { resolve } from "node:path"

const request = {
  op: "assets",
  action: "import",
  paths: ["cover.jpg", "score.m4a"].map(file => resolve(file)),
}
```

After `import`, `refresh` and `prepare`, issue `{"op":"wait"}` and check `state.assets.error` before proceeding. Resolve imports through `state.assets.imported_ids` in request order. List rows expose basenames only. Input copies use a SHA-256 directory, so same-name files with different bytes stay distinct. A replacement in the source folder gets a new ID on refresh. Preparation pins a local copy for playback. Reuse the prepared ID only while `ready` is true and `selected.asset_id` still matches.

### Register a still for compositing

Use an image ID from `assets.list` or `state.assets.imported_ids`. This library operation works with the browser closed and leaves any current preview and sequence alone. Omit `target_sequence`.

```jsonl
{"op":"assets","action":"register_image","asset_id":"<photo>"}
{"op":"wait"}
```

While the image is being prepared, `state.assets.registering` holds the requested ID. Check that `state.assets.pending` is false and `state.assets.error` is null. Match `state.assets.registered_image.asset_id` to the request and read its `clip_id`, `max_hold_ms` and `created`. Repeating the same request reuses the clip and reports `created: false`. Each accepted registration replaces the previous result. The independent `state.assets.selected_clip_id` identifies an already registered image in the viewer.

Use the clip ID for V1 or a clip layer in [one scene edit](scene.md#replace-inputs-together). Snapshot the target timeline and effects IDs, try `scene.apply` with `dry_run: true`, then apply the same edits with both guards. Undo restores the cut and leaves the still available for another edit.

### Place a photo and attach a score

[Run the Bun example](../examples/add-media.ts) with `bun examples/add-media.ts SOCKET SEQUENCE PHOTO MUSIC` from the repository root. It appends a three-second still, replaces A2 and exports the selected open sequence. Each edit is recorded separately. The example prints the output name only while the file matches the target edit. If the edit changes during delivery, inspect the render status before sharing the file. Use a test sequence and inspect the timeline before rerunning after a failure.

Open an editable sequence first. The example assumes two IDs from the list. Replace them with the real IDs. Each line is one request.

```jsonl
{"op":"assets","action":"prepare","asset_id":"<photo>"}
{"op":"wait"}
{"op":"assets","action":"insert_image","asset_id":"<photo>","shot_id":"title","before_shot_id":"opening","duration_ms":2400}
{"op":"wait"}
{"op":"assets","action":"prepare","asset_id":"<score>"}
{"op":"wait"}
{"op":"assets","action":"set_music","asset_id":"<score>","start_ms":150,"level":25}
{"op":"wait"}
{"op":"render","action":"export","width":1920,"output":"review.mp4"}
{"op":"render","action":"status"}
```

- `insert_image` accepts 1–60000 ms. Supply one of `before_shot_id` and `after_shot_id`, or omit both to append. Omit `shot_id` to generate a unique name such as `cover-1` from the filename. The returned `clip_id` identifies the underlying photo. The reply gives the one-based shot, shot ID and clip ID. Each insertion is one undo step. Inserting across a transition removes that join. Undo restores it. The same photo can be placed again with a different duration. Timeline rows report `kind` as `image` or `video`.
- In `clips`, the `kind` field identifies `image` and `video`. For images, `max_hold_ms` is a placement limit. Read `retained_output.end - retained_output.start` for the hold shown on V1 when a [fixed cut](timing.md#align-a-transition-to-a-fixed-cut) extends the photo. Otherwise use `timeline_end_ms - timeline_start_ms`. An unrated image has `image_quality` set to null. This also applies to older imported stills with the automatic placeholder score. Explicit ratings remain available and the original metadata stays on disk.
- `set_music` replaces the sequence's single music track, enables it and clears solo. A negative start skips the beginning of the song. The default is 0 ms at level 25. See [music controls](agent-music.md) for subsequent adjustments. The default placement ignores the audition position.
- When `capabilities.assets_align_playheads` is true, send `{"op":"assets","action":"set_music","asset_id":"<score>","align_playheads":true}` to place the paused audio sample at the target sequence's playhead. Omit `start_ms` in this mode. Seek both players and wait for them to settle first. With a timeline at 500 ms and audio at 750 ms the resulting start is −250 ms. `state.assets.aligned_start_ms` previews the offset for the active edit when both positions are valid. A parked target uses its own saved playhead. The response contains the applied `start_ms`.
- When the prepared song matches the current A2 file, `state.assets.a2` contains `start_ms`, `level`, `source_range_ms` and `preview`. The range uses source milliseconds with an inclusive `start` and exclusive `end`. A null range means the song is outside the current edit. During a drag, `preview:true` describes the proposed placement. A null `a2` means the selection has no matching track.
- When `capabilities.assets_reposition` is true, send `{"op":"assets","action":"set_music","asset_id":"<score>","align_playheads":true,"reposition":true}` to align the current song and keep its level, solo, enablement, hit visibility, trim and fades. The audio cursor must be inside the retained selection when aligning. You can also supply `start_ms` instead of `align_playheads`. Omit both to place the retained start at zero (`start_ms = -in_ms`). The viewer rejects a mismatched file or a simultaneous `level` setting. Without `reposition:true`, the existing replace behavior still applies.
- To reposition the attached A2 track and keep its mix, use [music.place](agent-music.md#position-the-attached-track). Check `capabilities.music_place` and use `dry_run:true` to inspect a proposed offset before applying it.
- Use [music.clip](agent-music.md#trim-and-fade-a2) to set source bounds, timeline placement, fade durations and [midpoints](effects.md#shape-a-fade) in a single edit. `music.sample` reads the gain at an output time. `state.music.clip` stores the source trim and fade settings. `state.music.region` shows which part fits on the timeline.
- Use [music.volume](agent-music.md#automate-music-volume) to adjust a passage between timeline marks, set a key or replace the whole curve. Read the current points with `music.keys`.
- Both writes accept `target_sequence`, `if_timeline` and `if_revision`. For a background edit, open the target in the background and leave the photo browser closed. Prepare each input, wait, then specify the target on the write. Refresh timeline and revision guards after each edit.
- Follow the [render job](render-engine.md#follow-a-job) until completion. Keep the sequence and output IDs to [compare the saved file with its input revision](render-engine.md#revisit-an-earlier-render) after a restart. Use `history.compare_output` for both pictures or `history.preview_output` for the revision alone. Return with `history.resume`. Check `state.render.is_current` before handing off the file. The `render` watch topic also reports a change in this field when the mix is edited. Audio remains continuous over stills. The default export uses the program view.

## Browse source files

`state.source_proxy` and `state.source_viewer.proxy` indicate a local playback copy in the main source player and the separate source monitor. For alpha and RGB video that macOS cannot play natively (including lossless RGB H.264), opening the input prepares an H.264 preview under `.clip-review/cache`. The fallback supports even dimensions up to 4096 on each axis. It preserves the recording clock and shows a grid only behind transparent pixels. Wait for the player to be ready before seeking. Skimming, reading headers, drawing thumbnails and reading clip waveforms can use the original without generating the movie. An RGB clip without an audio track shows **No audio**. Continue to reference the original filename and clip ID for all edits. Program and exports always composite the original alpha channel.

A file is a complete recording. A clip is a saved source range or a photo added to Clips explicitly or at its first placement. A shot is one placement of a clip in a sequence. The `files` commands work in project and folder windows. You can read both `files.list` and `clips` during playback. `assets.list` includes photos and audio even before their first use.

| Request | Result |
| --- | --- |
| `{"op":"files","action":"list","offset":0,"limit":100}` | Return `total` and `files`. Each row includes `source_file`, `available`, `bytes`, `clip_count` and the linked `clips` in source order with their IDs and bounds. By default, recordings stay in filename order. Set `visible:true` for the Files page's filtered rows in display order or `pool:true` for the Files tab of a sequence Media Pool. The page size is 1 to 500. |
| `{"op":"files","action":"open","source_file":"take.mp4","source_ms":2400}` | Open the full recording and pause at the requested position. Use the exact filename from the list. Omitting the time starts at the marked In when browsing Marked or the first playable video sample otherwise. Omit both fields to resume the previous Files playhead, zoom and match. |
| `{"op":"files","action":"sort","by":"duration","direction":"desc"}` | Sort the filtered recordings longest first in both layouts and File Tape. |
| `{"op":"files","action":"reveal","source_file":"take.mp4"}` | Scroll to a recording without loading it. Omit the name to reveal the loaded file. |
| `{"op":"files","action":"match"}` | Show the same frame in the full recording and zoom to the retained range. Clear file filters that would hide the recording. |
| `{"op":"files","action":"focus_match"}` | Reframe the match with room on both sides. Preserve the playhead and marks. |
| `{"op":"files","action":"mark_match"}` | Use the matched range as source In and Out. Keep the playhead in place. |
| `{"op":"files","action":"clear_match"}` | Dismiss the match while keeping the ruler and marks. |
| `{"op":"files","action":"filter","query":"","scope":"clipped","usage":"unused"}` | Find recordings that have saved clips but no shots in the working timelines. Omitted fields keep their previous values. Filtering leaves the playhead alone. |
| `{"op":"files","action":"review_clips","scope":"visible"}` | From Files, open the saved clips from the matching recordings as a paused Source Tape. Use `current` for the loaded recording alone. |
| `{"op":"files","action":"end_review"}` | From Clips, restore the filters, selection, marks and tape mode from before the group was opened. |
| `{"op":"view","file_mode":"grid","skim":true}` | Switch the Files panel to a thumbnail grid and enable skimming. Use `file_mode:"list"` to return to rows. Files and Clips share the skim toggle. |
| `{"op":"files","action":"skim","source_file":"take.mp4","source_ms":2400}` | Temporarily show a frame in the paused source viewer. Omit both fields to dismiss it. |
| `{"op":"files","action":"refresh"}` | In Files, rescan the source folder while preserving parked edits and the current recording when available. |
| `{"op":"seek","source_ms":5200}` | Seek inside the open file, including time outside all saved ranges. Use the standard transport actions for playback, frame steps, previous and next file. |
| `{"op":"files","action":"show_shots","source_file":"take.mp4"}` | Show this recording's working shots in the Inspector. Keep the loaded frame and zoom if already open. For a different recording, frame its earliest retained shot in source order. |
| `{"op":"files","action":"locate_shot","sequence_id":"main","shot_id":"turn-2","clip_id":"turn"}` | Stay in Files, frame the specified placement and seek to its first retained instant. Keep the source marks. |
| `{"op":"files","action":"locate","clip_id":"turn"}` | Show a linked clip as the match, frame its full range and seek to its start. Keep the marks. |
| `{"op":"files","action":"mark_clip","clip_id":"turn"}` | Copy the linked range to In and Out in the open recording. Keep the playhead in place. |
| `{"op":"files","action":"clips","clip_id":"turn"}` | Open a linked clip at the current frame if retained, otherwise at the clip start. Omit the ID to resume the previous Clips selection. |

### Inspect audio in Files

```jsonl
{"op":"view","waveforms":true,"waveform_scale":"normal","viewport_span_ms":5000}
{"op":"wait"}
{"op":"files","action":"waveform","columns":50}
```

The waveform follows the visible source interval. Reading begins near the playhead. The viewer shares the waveform toggle and scale across Files and Clips. Heights of `normal`, `double` and `quadruple` affect the drawing only.

Check `state.files.waveform` after the seek. `wait` lets playback settle while audio loading continues. While the status is `reading`, use `watch` on the view or repeat the read-only `files.waveform` request. `ready_ms` counts the decoded duration within the view. Sections can finish out of order. For automation without a visible window, a waveform request also starts any missing reads. `absent` means no enabled audio track, `failed` means a read failed, `hidden` means the display is off or cinema mode is active, and `unavailable` means the recording is not ready.

For `ready` and `silent`, the response includes aligned arrays of `peak` and `rms` magnitudes from 0 to 32768 across all channels of the first enabled track. Request 1 to 512 columns, default 64. Each covers an equal part of `[start_ms, end_ms)`. At 50 columns over 5 seconds, each covers 100 ms. Use the array indices and returned bounds to seek. The routine state response omits the arrays. No audio samples are sent.

### Inspect the range that led to Files

After `files.match`, `files.locate` or `files.locate_shot`, read `state.files.origin`. Its `clip_id`, original `source_ms` and `retained` interval identify the match. A match leaves the teal selection in `state.range` alone. Wait for the recording to load before reading `state.view.viewport` or copying the match to In and Out.

- `kind:"shot"` includes the working `sequence_id`, `shot_id` and one-based `shot`. The bracket and playback watch cursor track trims and reorders while you stay in Files. A removed shot or a reassignment to another clip clears the match. The original frame, current playhead, ruler and source marks stay independent.
- `kind:"preview"` reports the retained range of a preview, including a detached historical edit, and its shot ID and row.
- `kind:"clip"` reports the saved clip range. The first and last playable frames can be inside that range if the video track is shorter.

Opening a file by name starts a fresh view with a null origin. A tab resume can restore a zoomed view even when the playhead lies outside it. Use `{"op":"view","zoom":"center"}` to see the playhead.

### Find markers in a recording

Read `{"op":"files","action":"markers","source_file":"take.mov","offset":0,"limit":100}` from any page without changing the viewer. Omit `source_file` for the loaded recording. The default page size is 100, with a maximum of 500. The result includes `source_file`, `offset`, `total` and `markers`. Both `files.list` and `state.files` report `marker_count`.

Add `"query":"wide turn"` to `files.markers` to match every word across the individual marker description and clip ID. Matching ignores case. The search runs before paging, preserves the original numbers and returns the match count as `total`. Omitting the query returns all markers, independent of the visible search.

Set `{"op":"view","file_inspector":"markers","inspector":true,"file_marker_query":"turn"}` to show results. Read `state.view.file_marker_query` and `state.files.marker_match_count`. The query stays in the field across file changes until cleared with an empty string. The previous and next commands follow the filter while the marker list is visible. Direct jumps by number, ruler bookmarks and the recording list stay independent. Shift-clicking a bookmark clears a filter that hides the target.

Each clip time point appears once, even if a sequence omits it or uses it several times. The one-based `file_marker` follows source time, then clip order and original point order. The one-based `marker` identifies the point within `clip_id`. Each row includes `description`, absolute `source_ms` and optional exclusive `end_ms`. Read the list again after changing the metadata.

Open the recording and wait for a playable frame. Use `{"op":"view","inspector":true,"file_inspector":"markers"}` to see the list. Send `{"op":"marks","action":"marker","number":3}` with the recording's `file_marker` number to pause at its source time. Add `"range":true` to set both In and Out from a ranged marker. A point without a range rejects that option. The actions `previous` and `next` stay in the loaded recording, including in File Tape. A jump preserves existing marks unless you request the range. Read `state.files.marker` for the highlighted recording number. Moving between simultaneous markers wakes playback watchers.

Set `{"op":"view","file_markers":false}` to hide bookmarks on the recording ruler. Read `state.view.file_markers` for their visibility preference in Files. It is null elsewhere. The Inspector, marker navigation and paused viewer overlay remain independent.

### Match a recording to a timeline shot

To inspect several placements without switching timelines, send `files.show_shots`, wait for the recording to load and send `files.locate_shot` for each placement. The Inspector needs a working shot and no open clip form on that recording. A lookup uses the current trim after a background edit. It rejects an obsolete link, even if another clip now occupies the same row. To open the timeline itself, use `project.match_frame`.

In a project, each linked clip in `files.list` includes `project_uses` for the working sequences. Each use identifies a sequence, a shot, its one-based row and the retained source interval. Open a recording, wait for its frame and use `state.files.matches` to find every shot that retains that frame, including shots linked to a different overlapping clip. Use the identifiers from a single match together.

```jsonl
{"op":"view","inspector":true,"file_inspector":"shots"}
{"op":"wait"}
{"op":"project","action":"match_frame","sequence_id":"main","shot_id":"return","clip_id":"turn","source_ms":2400}
{"op":"wait"}
```

With several matches, choose by sequence and shot ID. Supply the observed `source_ms` to reject a stale match if the frame has been trimmed out. Without it, a shot outside the current frame opens at its start. `files.match` returns to the full recording from a shot. Use `file_inspector:"clips"` to see saved ranges again.

Read `state.files.shot_count` for V1 shots and `layer_count` for layer references in working cuts. The `usage_id` of the open recording tracks changes to either set, including retiming a direct layer or replacing a pinned revision. It is null when there are no uses. The `watch` playback cursor includes this ID and the matching shots. A background change to a working cut updates the list without moving the source playhead.

### Trace a clip or recording to a layer

In Clips, the Inspector lists individual layer references and V1 shots. **Shift-F** matches a unique V1 frame or opens the sole layer of a clip used only in that layer. In Files, click the usage count or send `files.show_shots`. When the recording has both kinds of uses, the **Uses** tab separates **Shots** and **Layers**. The current group is in `state.files.use_kind`. The blue range strips and `state.files.matches` describe V1 intervals only.

Read `layer_uses` on the clip in `clips` or `files.list`. Each entry has the parent `sequence_id`, `track`, `placement`, parent interval, `hidden`, and its own `usage_id`. A non-null `pin` identifies the referenced child sequence and revision. A pin can contain this clip even if the parent uses a different part of the child. Multiple clips from the same recording inside one pin count as a single recording use. Hidden layers still count.

Select the clip or its recording. Pass the entry's `placement` as `placement_id` and its `usage_id` as `if_usage` to reject changed links. This opens Program on the working cut and selects the layer in the Inspector. Omit `tape_ms` to go to the start of the placement. A time outside its interval is rejected.

```jsonl
{"op":"project","action":"open_layer","sequence_id":"main","placement_id":"inset","clip_id":"turn","if_usage":"<layer usage_id>","tape_ms":1200}
{"op":"wait","rendered":true}
{"op":"files","action":"match_layer","placement_id":"inset"}
{"op":"wait","rendered":true}
```

`files.match_layer` follows the clock of a direct video layer back to the full recording in Files, including speed changes, reverse keys, holds and loops. The bracket shows the linked clip range. Source marks remain independent. On this frame, **Shift-F** returns to the originating placement and time even if a V1 shot also uses the footage. To return by API, use `sequence_id`, `placement_id`, `clip_id`, `tape_ms` and `usage_id` from `state.files.origin` when its kind is `layer`. A changed reference clears that origin. Use `files.match` for V1.

### Sort and locate files

Open Files before sending `files.sort`. Choose `by` from `capabilities.file_sort_by` (`name`, `duration`, `created`, `size`, `clips`, `filename_time`) and `direction` from `capabilities.file_sort_directions` (`asc` by default or `desc`). The default is ascending filename order. Duration uses the full recording even under Marked. Clip count updates as you save new ranges. Equal values keep ascending filename order. Missing values go last in either direction.

The list, grid, file navigation and File Tape share this order for the window. A different sort returns the scroll position to the top. It preserves the source frame, source zoom, marks and selection. Clips and the sequences keep their own order. Read File Tape again after sorting and guard subsequent seeks with the new `if_file_tape`.

Use `wait` after a sort. Sorting by duration or creation time reads missing track metadata for the filtered recordings in the background, using the same cache as File Tape. Read `state.files.sort`, `sorting`, `headers_remaining` and the one-based selected `row` (null outside the filter). The embedded creation time is `created_ms` in Unix milliseconds, or null when unavailable. The viewer displays it in UTC. It never substitutes a copy or modification date.

Use `{"op":"files","action":"sort","by":"filename_time"}` to compare the clock readings written in filenames. Each `files.list` entry and `state.files` expose `filename_time` as `YYYY-MM-DD HH:MM:SS` without a time zone. The folder scan recognizes one complete date and time, including `YYYYMMDDHHMMSS`, `YYYYMMDD_HHMMSS` and `YYYY-MM-DD HH.MM.SS`. Missing, invalid and ambiguous values are null. No media read is needed for this field. Check both dates in the File Inspector if they disagree. In wide list layouts this sort replaces the Created UTC column with Filename time.

`files.reveal` opens the file pane if hidden. It clears the search and filters only when they hide the requested file. Use a rendered wait to read `state.view.file_rows` with inclusive, one-based `first` and `last` positions in the filtered results, including partially visible tiles. This is null when no rows are on screen. `file_list_columns` lists the column headings in the current list layout. Use `{"op":"view","file_sort_menu":true}` to open the sort menu. The `view` watch cursor includes these fields, `file_sort` and `file_sort_pending`.

### Size thumbnail grids

Use `{"op":"view","file_mode":"grid","file_grid_columns":1}` in Files for a full-width thumbnail. Use `{"op":"view","library_mode":"grid","library_grid_columns":3}` in a sequence to compare three tiles across. Both fields accept the range in `capabilities.grid_column_range` (0 through 6). Zero returns to automatic sizing. Each grid keeps its preference when switching tabs or showing a list. Neither setting modifies the project or the timeline.

After a rendered wait, read `state.view.file_grid_columns` or `library_grid_columns` for the preference. Use `file_columns` or `library_columns` for the actual layout. The panel can limit the displayed count to `grid_max_columns` without changing the preference. `file_rows` and `library_rows` report the first and last visible items in the filtered order, counting from one and including partially visible items. An empty or hidden pool returns null, as does the Edit Index. Zooming keeps the selected item visible when possible. After scrolling away it keeps the first visible item in view instead. Watch `view` for changes.

### Inspect the loaded recording

Use `wait` after opening or seeking. Check `state.files.active`, `state.files.source_file`, `state.files.start_ms`, `state.files.end_ms`, `state.files.dimensions` and `state.source_ms`. While a file is open, `state.duration_ms` covers the video track. The clip, shot, sequence and tape position are null. Use `target_sequence` to keep editing a parked sequence. The `watch` playback cursor follows file selection and paused seeks. The view cursor follows the filename search, scope and number of marked recordings.

Read `state.files.active_clip_id` for the clip under the playhead and `state.files.marked_clip_id` for an exact match to the marks. Either can be null. Among overlapping clips at a frame, the Inspector and skim caption prefer an exact match to the marks, then the shortest span. The most recent successful save breaks a tie. The playhead can move outside the marks.

Combine the case-insensitive filename substring `query` with `scope` (`all`, `clipped`, `unclipped` or `marked`) and `usage` (`all`, `used` or `unused`). The recording filter is independent of the Clips filter. To reset all three fields send `{"op":"files","action":"filter","query":"","scope":"all","usage":"all"}`. An explicit open or match outside the results clears the filters.

Check `capabilities.file_scopes` and `capabilities.file_usage` for supported values. Read `state.files.scope`, `state.files.usage` and `state.files.visible_count` for the current results. `usage_counts` counts recordings after search and scope, before the usage filter. `clipped_count` and `unclipped_count` cover the entire folder. Use `files.list` with `visible:true` for the filtered rows.

Each recording in `files.list` includes `used`, `shot_count` and `layer_count`. Repeated V1 shots count separately. Each [layer reference](#trace-a-clip-or-recording-to-a-layer) counts once per recording. In a standalone folder, `used` follows linked clips' `used_in` labels and both placement counts are null. Scope and usage apply to the entire recording, including in Marked. The blue line on a marked thumbnail is clipped to its displayed interval. Watch the `view` cursor for changes to `state.files.pool_usage_id`, including a trim on a different recording. The open recording has its own `usage_id` in the `playback` cursor.

The older `unclipped` boolean selects `unclipped` when true or `all` when false. Supply only one of `scope` and `unclipped`. In Marked, the thumbnail covers the marked interval. Previous and next file start at the marked In. Explicit source times for open, seek and skim still address the full recording. Clearing marks removes that row from Marked while leaving its recording loaded.

Read `state.view.file_mode` and `state.view.file_columns` after layout. The column count is null when the file pane is hidden. Each `files.list` row gains `start_ms`, `end_ms`, `duration_ms`, `created_ms` and `dimensions` once track information is available. Until then these fields are null.

A `files.skim` request needs Files open, skimming enabled and playback paused. Use `wait`, then read `state.files.skim` for `source_file`, `requested_ms`, the displayed `source_ms` clamped to the track, `pending`, `ready`, `error` and `pinned`. The playback cursor in `watch` includes this preview. The inspector, `reference`, `state.source_ms` and marks still refer to the loaded recording. To load the preview, pass its filename and displayed time to `files.open`. To get back to the original picture, send `{"op":"files","action":"skim"}`. The preview also clears on a seek, source change or Escape. A pointer preview disappears when the pointer leaves the thumbnail. An agent preview stays pinned until dismissed or replaced.

The scan uses directory entries and sizes in the configured media folder. It does not recurse or decode every movie. Hidden files and camera proxy sidecars such as `.LRF` are skipped. Links to unavailable media remain visible as offline. Playback depends on native video support. `unclipped` counts saved ranges independently of whether a sequence uses them.

### Review full recordings without creating clips

File Tape is off by default. Open Files, choose a filter and enable File Tape. The option is local to Files and stays enabled when you return to that tab in the same window. While enabled, the viewer obtains the playable video track bounds of the filtered files in the background. Cached track information is reused. No metadata files or timeline changes are needed.

```jsonl
{"op":"files","action":"open"}
{"op":"files","action":"filter","scope":"unclipped","usage":"all","query":""}
{"op":"view","file_tape":true,"skim":true}
{"op":"wait"}
{"op":"files","action":"list","visible":true}
{"op":"files","action":"skim","tape_ms":4200}
{"op":"seek","tape_ms":4200}
{"op":"transport","action":"play"}
{"op":"transport","action":"pause"}
{"op":"view","file_tape":false}
```

Check `capabilities.file_tape`, `state.view.file_tape` and `state.files.tape`. The last field is null outside File Tape. While reading, `status` is `reading` and `remaining` counts unprocessed paths. After `wait`, check for `ready` or `empty`. Use `file_count`, `skipped_count`, `duration_ms` and `id` to identify the playable set. Each `files.list` row has a half-open `tape_range` or null if excluded. Marked filters membership only. File Tape includes the complete recordings.

`state.files.tape.section` is the one-based position in the playable list. Its `tape_ms` is the loaded position on the combined clock. Both are null for a file outside the results. `skim_section` and `skim_ms` follow the preview, so a skim over a different recording leaves `section` and `tape_ms` intact. The top-level `state.source_ms`, `duration_ms`, `range` and `view.viewport` keep their single-file meanings. The top-level `tape_ms` stays null in Files. Seeking to a boundary opens the incoming file at its first video sample. The final endpoint is accepted for seek only. Use `files.skim` without a position to dismiss the preview.

Send the observed `id` as `if_file_tape` to guard a position against a change of file order or track bounds. The `view` watch cursor follows the tape ID, and `playback` tracks the loaded recording and preview. A change of filters keeps the loaded frame. If the file falls outside a nonempty tape, explicit forward playback starts at the beginning and reverse starts at the end. Playback stops naturally at either end. Clip creation and marks still use source times in the loaded recording.

#### Frame a recording on File Tape

```jsonl
{"op":"files","action":"tape_view","source_file":"take.mp4"}
{"op":"files","action":"tape_view","start_ms":3500,"span_ms":2000}
{"op":"files","action":"tape_view","center_ms":4500}
{"op":"files","action":"tape_view","zoom":"center"}
{"op":"files","action":"tape_view","zoom":"fit"}
```

Choose one of the following options per request. Only the upper strip changes. The current file, source time, lower ruler, marks and tape ID stay in place.

- Pass `source_file` from a playable `files.list` row to frame the whole recording with a little context on either side. The filmstrip button beside each filename does the same.
- Pass `start_ms` on the tape clock to pan. Supply a positive `span_ms` to change scale at the same time. The window stays within the tape and has a one-second minimum unless the tape is shorter.
- Pass `center_ms` to inspect the footage around a tape time. Optional `span_ms` overrides the current or previous detail scale. The first inspection uses the middle of the logarithmic zoom slider. Check `capabilities.file_tape_center_ms` for support.
- Use a value from `capabilities.file_tape_zoom`. The `recording` and `center` actions frame the loaded file and center the playhead respectively. Both require a loaded file on the tape. Use `in` or `out` for a factor of two, anchored at the playhead when visible and the middle otherwise. Use `fit` for the full tape. Send `{"op":"files","action":"tape_view","zoom":"toggle_fit"}` to toggle the upper ruler. Its independent return scale is in `state.files.tape.zoom_return`.

Read `state.files.tape.viewport` for the visible `start` and `end` in tape milliseconds and `visible_files` for the number of recordings intersecting that window. The `view` watch cursor tracks this window while paused. A change to the filtered set fits the new tape. The lower ruler still uses `view.zoom` and `state.view.viewport` in source time.

### Review saved clips from matching recordings

```jsonl
{"op":"files","action":"open"}
{"op":"files","action":"filter","scope":"clipped","usage":"unused","query":""}
{"op":"files","action":"review_clips","scope":"visible"}
{"op":"clips","visible":true}
{"op":"filter","score":4}
{"op":"filter"}
{"op":"files","action":"end_review"}
```

Check `state.files.visible_clip_count` for the number of saved clips in the full Files result. The default `visible` scope opens all of them in library order, starting at the first clip. The `current` scope uses `state.files.clip_count` and opens the highlighted clip at the current frame, falling back to the first clip. Both reject an empty group without moving the playhead. Even in Marked, each clip keeps its full saved range.

The group remembers the recordings that contributed clips. Changing Files filters or editing a timeline in the background leaves this set intact. A new clip from a member recording joins the group. Clip filters operate inside it. `{"op":"filter"}` clears only those filters. The ordinary `files.clips` action resumes the current Clips view, including any open group.

Read `capabilities.file_review_scopes` for supported values. While a group exists, `state.view.file_review` reports its scope, a stable ID for the file set, file and clip counts before clip filters, and `source_file` for a single recording. Inspect `in_review` on `files.list` rows for membership and watch `view` for changes. Opening another group replaces the current one. Ending the review restores the original Clips view with any new clips, decisions and working usage applied. Opening an explicit clip outside the group or reloading the clip library also ends the review. The group is local to the window.

### Inspect the Source Tape by recording

Enable the tape in Clips with `{"op":"view","source_tape":true}`. Use `{"op":"source_tape","action":"overview","offset":0,"limit":100}` to read consecutive recording sections in the current filtered order. The offset starts at zero. Pages accept 1 to 500 sections. Each entry includes the one-based section number, filename, first clip ID, clip count, tape range and visibility. A recording can occupy multiple sections.

`state.view.tape_overview` reports the visible clip and section counts, the first visible section, the filmstrip detail (`clips`, `recordings` or evenly spaced `samples`) and the lower lane (`waveforms`, `recordings`, `ruler` or `none`). It is null outside the enabled Clips tape. For grouped and sampled views, the response also includes the current strip's thumbnail targets in tape and source milliseconds. Pagination only affects `sections`. A target can be present before its image loads.

Use `{"op":"source_tape","action":"frame_recording","section":3}` to frame a section without changing selection, marks or playback. Send the observed `if_timeline` token when acting on a prior listing. Read `state.view.viewport` or watch `view` for the new span. Use `{"op":"view","zoom":"fit"}` to return to the full tape.

### Skim the Source Tape

Pause in Clips with skimming enabled. Send `{"op":"source_tape","action":"skim","tape_ms":12500}` with a position in the filtered tape, strictly before its end. The preview can be outside the current viewport. It works with the media pool hidden. The viewer fits the still to the available space while the inspector, marks, lower strip and copied references remain on the loaded clip.

After `wait`, check `state.tape_skim` for `clip_id`, `source_file`, `section`, the requested `tape_ms` and source `requested_ms`, the displayed `source_ms` and `displayed_tape_ms`, plus `pending`, `ready`, `error` and `pinned`. The playback cursor in `watch` follows this preview. Read the displayed times after decoding. Use `seek` with the displayed tape time to move there.

Send `{"op":"source_tape","action":"skim"}` to dismiss the preview. A pointer preview ends on leaving the filmstrip. An agent preview stays pinned across pointer movements. Escape, a seek, a filter change or turning skimming off clears it.

### Find the source of a shot

Use `{"op":"media_pool","action":"reveal"}` to show the current clip among its recording's saved ranges. The viewer keeps its shot, playhead and monitor mode. During a dissolve this follows the active input, including a locked side. For a still image, the default `clips` destination reveals the exact clip. Images have no recording in `files`.

Use `{"op":"media_pool","action":"reveal","shot_id":"turn","destination":"files"}` to find a specific shot's recording without seeking. Both fields are optional. The default destination is `clips`. The command works with the Media Pool hidden and from the Edit Index. Pass `if_timeline` to guard the request. After a rendered wait, `state.view.library_reveal` contains `source_file`, `clip_id` and one-based `row` in the filtered results. A later search can hide this result, in which case `row` is null.

Click the video track number or use `{"op":"media_pool","action":"track","track":"overlay"}` to browse a track by ID. Use `primary` for V1. The list follows the playhead without seeking or changing the inspector. Read `state.view.library_reveal.track` and its one-based `row`, which is null for an empty or filtered-out target. Changing sequences ends this lookup. For a read-only search, including another sequence, use `{"op":"scene","action":"placements","track":"overlay","query":"v3 title"}`. See [placement search](scene.md#review-a-frame).

Send `{"op":"media_pool","action":"back"}` to return to the list, search, scroll position and pool visibility from before the first lookup. Subsequent finds replace the target and keep that return point. Manually choosing a pool tab, another recording or the Edit Index leaves lookup mode.

The V1 context menu offers the same two destinations. Agents can call `reveal` directly. To display the menu, use `{"op":"media_pool","action":"menu","shot_id":"turn"}`. Omit `shot_id` to dismiss it. Read `state.view.source_menu` for the targeted shot and clip IDs and the highlighted choice. The menu closes when the shot changes under it.

### Step between edit points

Read `state.edit_points` in an active sequence. The object contains `previous`, `current` and `next`. The field is null in the library and in cut comparison. A missing neighbor and an in-between position have null entries.

```jsonl
{"op":"transport","action":"previous_edit","if_timeline":"<timeline_id>"}
{"op":"transport","action":"next_edit"}
```

Both commands pause on a strictly earlier or later V1 boundary, including the start and exclusive end of the timeline. The first Up from inside a shot returns to its head. A second Up goes to the previous boundary. Requests past either end fail without wrapping. Marks, zoom level, source position in the separate viewer, snapping and the edit history stay unchanged. Use the `playback` watch topic for changes and `wait` for the paused frame.

At the cut between two shots the `current` entry can look like this.

```json
{"target":"cut","tape_ms":320,"from_shot_id":"intro","to_shot_id":"turn"}
```

A `start` has no outgoing shot and an `end` has no incoming shot. The corresponding ID is null. An aligned dissolve can begin at 320 ms and change the dominant shot at 420 ms. In that case `next_edit` from 80 ms goes to 320 ms, while `next` in Program jumps to the incoming shot at 420 ms. Use `previous` and `next` for existing shot navigation. The `cut` commands play a preview around an edit.

### Step between layer placements

In a composition, `state.view.layer_navigation` describes the inspected track. Its `previous`, `current` and `next` entries contain a placement ID and its start and exclusive end in milliseconds. Missing entries are null. The field is null when no additional track is selected.

```jsonl
{"op":"transport","action":"next_placement","track":"titles","if_timeline":"<timeline_id>"}
{"op":"transport","action":"previous_placement"}
```

These commands pause at the start of the neighboring placement, skipping the current placement and any gap. Omit `track` to stay on the inspected track. Use a track ID to select a different track. Missing neighbors fail without moving. In a comparison gap, `scene_inspector` is null and the compared track still provides navigation. If `outside_pin` is true, stepping toward the pin returns to it without changing the proposed revision. The comparison preserves the viewer layout and zoom. `state.view.frame_difference` is available for two decoded, paused pictures of the same size. It is null in a gap and outside a previewed pin. Use `mean_abs_rgb` for the average absolute channel difference from 0 to 255. `changed_pixels` counts every unequal pixel, including one-level changes and alpha. `bounds` covers all differences. `detail_center` locates the preview tile with the greatest accumulated difference.

### Read input alpha during a layer comparison

Check `capabilities.layer_alpha`. When the reviewer chooses **Alpha** on a timed video, PNG sequence or mesh input, `state.view.layer_alpha` reports the inspected interval. The field is null outside that view. The scan starts on pause and runs independently of the playback wait fence. Its status is `deferred` during playback without a scan, `scanning`, `ready` or `unavailable` if the input cannot be read. Watch the `view` cursor for completion.

For a ready scan, `placement_id`, `start_ms`, exclusive `end_ms` and `frame_count` describe at most ten seconds on the sequence frame grid. A true `partial` means the placement extends outside this interval. The value of `coverage` is mean alpha from 0 to 1 in a fitted 256 × 144 input preview at `sample_ms`. Both fields are null before the first sampled frame. The scan follows source timing and excludes the placement's mask, opacity and visibility switches.

`fully_transparent` describes the sampled interval. Each entry in `gaps` has a `start_ms` and exclusive `end_ms` for clear frames bounded on both sides by visible frames. These intervals can include intentional changes. Seek to a start time to inspect one. An unreadable input has no coverage or gaps. The scan never marks or edits the sequence.

### Inspect brief changes within a shot or layer

Check `capabilities.layer_continuity` and `capabilities.scene_actions`. The pulse in [Shots](storyboard.md) or above an isolated input opens the [frame change graph](scene.md). The two views share the same check, including V1 in a cut without authored layers. Read `state.view.layer_continuity` for its interval and status. As with the alpha graph, the view cursor reports completed scans. A paused seek updates `sample_ms` and `delta`. A change of swatch affects the picture only. The graph always measures both color and transparency.

For a private check without seeking, pausing playback or changing either monitor, send one of these requests.

```json
{"op":"scene","action":"continuity","placement_id":"foreground"}
{"op":"scene","action":"continuity","shot_id":"crossing","target_sequence":"alternate"}
```

Supply one ID. A placement uses its own clock before the parent transform, mask and look. A primary shot uses its dominant interval with the same retiming, looks and transitions as V1 before the upper layers and output look. Poll the same request while `status` is `scanning`. The agent has one independent check at a time. A different request replaces the previous interval. If a file becomes available after an `unavailable` result, add `refresh:true` once. An edit invalidates the result. Compare `timeline_id` before using it to guide an edit.

The report includes `sequence_id`, `fps`, `sample_size`, `start_ms`, exclusive `end_ms`, `frame_count` and `partial`. Long inputs are read in pages of up to ten seconds. Use `time_ms` to choose a page or pass the preceding page's `next_ms` until it is null. The default is the first page. Each event belongs to the page of its first changed frame. Neighboring pictures can extend beyond that page within the same input.

A ready response contains `deltas` in output frame order. The first frame of an input has no preceding picture and reads null. Each later value is the mean over the fitted 128 × 72 image of the larger of the absolute alpha difference and mean absolute difference of premultiplied RGB, on a 0–255 scale. Use the absolute sequence frame grid when mapping indices to time.

Each entry in `changes` gives the changed interval, `frame_count`, `before_ms`, `after_ms`, `kind`, `peak` and a normalized input rectangle `region:[left,top,right,bottom]`. A `transparent` entry is a short hole between visible samples. A `return` indicates a local or overall jump that reverses within two frames, judged against nearby motion. The rectangle and peak are estimates from 8 × 8 tiles. Check the neighbors in context. Intentional flashes may trigger a mark and subtle, sustained or fast-moving changes can escape detection.

### Check shots together

Check `capabilities.storyboard_actions` for `check` and `checks`. A batch populates [temporary badges in Shots](storyboard.md#check-a-shot-or-the-filtered-set). Use `scene.continuity` for a private input measurement. The batch has a separate queue. None of these commands seek, change tabs, write project files or advance the edit history.

```json
{"op":"storyboard","action":"check","shot_id":"opening"}
{"op":"storyboard","action":"check","all":true,"target_sequence":"alternate"}
{"op":"storyboard","action":"checks","target_sequence":"alternate","offset":0,"limit":100}
{"op":"storyboard","action":"checks","shot_id":"opening"}
{"op":"storyboard","action":"check","shot_id":"opening","refresh":true}
{"op":"storyboard","action":"stop_checks","target_sequence":"alternate"}
{"op":"storyboard","action":"clear_checks","target_sequence":"alternate"}
```

- Request exactly one `shot_id` or use `all:true` for the full sequence regardless of the open filters. Requests add work to that cut and reuse completed pages. Use `refresh:true` to repeat completed measurements. A page shared by several shots updates them together.
- Poll `checks` on the same target. The cut can be `idle`, `queued`, `scanning`, `deferred` during playback or `ready`. Verify `timeline_id` before using times. The list includes requested shots in cut order. The default page has 100 shots, with a maximum of 500. A single-shot request omits pagination and includes the input clocks and changes for that shot. An unrequested shot has a null `shot` summary.
- Totals count input occurrences across shots. A change is counted once per input in the shot owning its first frame. A missing input or a range with no sample is unavailable. Disabled moving inputs are included. Check the isolated picture against Program before interpreting a return or a short transparent interval.
- Stopping drops unfinished shots. Clearing drops all results for this cut. The queue, measurements and navigation are separate from the authored shot list. The same summary is available at `state.view.storyboard.checks` when the board and results are present.

### Jog by frames

Check `capabilities.jog` for the accepted signed frame count. Positive values move forward and negative values move backward. Use a nonzero integer and wait for each seek to settle.

```jsonl
{"op":"transport","action":"jog","frames":3,"if_timeline":"<timeline_id>"}
{"op":"wait","rendered":true}
{"op":"source_viewer","action":"jog","frames":-2}
{"op":"wait","rendered":true}
```

The primary transport uses the output frame grid on a sequence or rendered tape. For example, a jog of two frames from 313 ms on a 30 fps sequence goes to 366 ms. In a native Files or Clips viewer it stays inside the current recording or clip and uses its sample boundaries. The independent Source viewer uses recording samples even when the sequence is retimed. A jump clamps at the relevant boundary, pauses the requested viewer and preserves marks, keyboard focus and the other playhead. Timeline snapping does not affect it.

During a manual drag, `state.jog` reports `viewer` (`primary` or `source`), `clock` (`timeline` or `source`), `origin_ms`, `requested_frames` and the clamped `target_ms`. The offset is relative to the original pointer position. Moving back to zero restores the exact original timestamp, including between output frame boundaries. Watch the `playback` domain. Wait for `state.jog` to return to null before changing the active view.

### Snap the playhead to a timeline target

Check `capabilities.snapping` and `state.view.snapping` in a sequence. The magnet starts enabled. Set `{"op":"view","snapping":false}` to turn it off across sequence tabs. This is a viewing preference saved with the session. It leaves the edit and export unchanged.

```jsonl
{"op":"timeline_snap","tape_ms":314}
{"op":"timeline_snap","tape_ms":314,"tolerance_ms":12,"seek":true,"if_timeline":"<timeline_id>"}
```

The first request reads the nearest playhead target without moving the viewer or advancing the revision. The second resolves again and pauses at the resulting time. For a cut into shot 2 at 320 ms, the second request returns these fields in `data`.

```json
{"timeline_id":"<timeline_id>","requested_ms":314,"tape_ms":320,"snapping":true,"tolerance_ms":12,"snap_target":{"target":"cut","tape_ms":320,"number":2}}
```

- Use a time inside the visible viewport of a single active sequence. The default radius is seven track pixels at the current zoom, capped at 350 ms. Set `tolerance_ms` to any integer from 0 through 350. A disabled magnet or a miss returns the requested time and a null `snap_target`. Ordinary `seek` and explicit edit times stay exact.
- Targets include `start`, `end`, `cut`, `in`, `out`, `marker`, `marker_end`, `hit`, `music_start` and `music_end`. The optional one-based `number` identifies the incoming shot, Edit Index marker or music hit. A plain overlap uses its midpoint. An aligned transition uses the V1 edit boundary. Hiding clip markers or music hits removes those targets. Zoom in to resolve crowded beats.
- During a native scrub or In/Out drag, watch `view` for `state.view.snap_target`. An edge can also land on the parked `playhead`. The field clears on release. Watch `music` for A2 gestures. See [music placement](agent-music.md) for explicit song alignment.
- A click keeps normal precision. Hold Option while dragging to bypass the magnet. Option-N toggles it between gestures. The magnet affects horizontal timing and leaves vertical gain and fade shape controls independent.

### Find reused footage

Send `{"op":"edit_index","filter":"reused","offset":0,"limit":100}` to read the current sequence or add `target_sequence` for a parked tab. Each item in `reused` is one occurrence in timeline order. The response includes `timeline_id`, `group_count`, unfiltered `reuse_count`, matching `total` and the one-based `active_reuse` under the playhead, or null. Pages contain up to 500 rows.

The index finds source intervals used by at least two placements of the same recording. Linked clips use the linked file path. Other clips use the source collection and filename. Separate recordings, still images, clips that only touch at a cut and a single shot holding one frame do not count. This check uses source timestamps and never decodes media or compares pixels.

- Each result includes one-based `index_reuse`, `group` and `shot`, plus `shot_id`, `clip_id` and `source_file`. Groups are numbered by first appearance. A connected range of overlapping uses can contain different trims. Check the per-shot `start_ms` and `end_ms` before comparing the shots.
- `timeline_start_ms`, `timeline_end_ms` and `duration_ms` include speed changes, holds and transition handles. Both clocks use exclusive ends. The two sides of a dissolve can have overlapping record times.
- Send `{"op":"seek","index_reuse":2,"if_timeline":"CURRENT_ID"}` with the returned ID to pause at `seek_ms` on the requested input. Add `inspect:true` to reveal the row. The viewer clears a search that would hide the target. Read the index again after an edit because the occurrence and group numbers can change.
- Check `next_match` for the next shot containing the current source time, including its `index_reuse`, `shot_id`, `source_ms` and destination `tape_ms`. The field is null away from a match. Send `{"op":"transport","action":"match_reuse","if_timeline":"CURRENT_ID"}` to pause at that moment in the active sequence. The search wraps in timeline order and skips any trims missing that instant. This action leaves the panel and its search alone. The match button in the Reused header also reveals the destination in the list.
- Use `{"op":"view","media_pool":true,"library_mode":"index","index_filter":"reused","library_query":"turn"}` to search shot IDs, clip IDs and filenames. Read `{"op":"edit_index","pool":true}` for the filtered list. Paging and searches preserve the original occurrence numbers.
- Set `{"op":"view","timeline_reuse":false}` to hide the bars on V1. The default is on and the preference persists with `--resume`. The index remains available. Watch `view` for `timeline_reuse`, `reuse_count` and `index_reuse`. These are null outside sequences.

### Find clip markers in the edit

Read `{"op":"edit_index","filter":"markers"}` for the open sequence, or include `target_sequence` for a parked sequence. Each row in `markers` represents one retained use of a clip time point. A repeated shot can have its own trim and speed. The response includes `marker_count` before filtering, matching `total`, `active_marker` and the usual zero-based `offset` and `limit` pagination. A plain `edit_index` still returns shot and transition events with their original numbers.

Use `{"op":"view","media_pool":true,"library_mode":"index","index_filter":"markers","library_query":"turn"}` to search time point descriptions, shot IDs, clip IDs and recording names. Read `{"op":"edit_index","pool":true}` for the displayed results. An explicit `filter` overrides the tab while `pool:true` retains the search. The other filters are `all` and `transitions`.

The one-based `index_marker` identifies the occurrence across pages and searches. The one-based `marker` identifies the original time point within the clip. Ranges use exclusive ends. The source interval (`start_ms`, `end_ms`) reflects the trim. Its output interval (`timeline_start_ms`, `timeline_end_ms`) and `duration_ms` include speed changes and holds. For a single time point the ends and duration are null.

Send `{"op":"seek","index_marker":2}` with the observed `if_timeline` to pause at `seek_ms` on the owning shot. The monitor locks to that input when the other side would win a transition. Read `state.view.index_marker` for the current occurrence. Refresh the list after a metadata reload. `{"op":"marks","action":"previous"}` and `{"op":"marks","action":"next"}` follow the visible marker search, or the entire sequence with that list hidden. Review notes and clip markers are independent.

Short filmstrips and dense groups use small blue ticks in place of full-height bookmarks. Hover to expand a tick. The click target and cycling order stay the same. Set `{"op":"view","timeline_markers":false}` to hide V1 bookmarks. `state.view.timeline_markers` follows the preference and is null outside sequences. The list and navigation remain available while bookmarks are hidden. To reveal a marker in the index as well as seek it, send `{"op":"seek","index_marker":2,"inspect":true}`. This opens the Markers tab and clears the search only if it would hide the result.

Send `{"op":"view","viewer_markers":true}` to show marker text on the paused viewer. Files and Clips share a source viewer setting. The sequence viewer has its own setting. Both start off. This is separate from the V1 bookmarks. After `wait`, `state.view.viewer_marker` contains the displayed marker's full `description`, `clip_id`, `marker`, `source_ms` and, for a sequence, `shot_id`, `index_marker` and `tape_ms`. A point matches its native source frame in Clips or Files or its 30 fps output frame in a sequence. A range still ends at its exact exclusive boundary. The value is null during playback, skimming, comparison or when there is no marker on the current input. In Files, the overlay also supplies `file_marker`. It follows `state.files.active_clip_id` except at an explicitly selected marker from an overlapping clip.

### Use the source viewer alongside the timeline

Check `capabilities.source_viewer_actions`. Open a sequence outside cinema and comparison. `source_viewer` controls the original on the left independently of the timeline on the right. `source_ms` is an absolute recording timestamp in milliseconds. Wait for the loaded item or a seek to settle before marking a frame.

Send `{"op":"source_viewer","action":"go_start"}` or `go_end` to pause at the loaded clip or recording boundary. These use the same source clock as Home and End. They leave both the source marks and the timeline playhead in place. The Source row uses `reverse`, `pause` and `forward` for its three shuttle controls.

The keyboard target is independent of agent commands. Use `transport`, `seek` and `timeline_marks` for the timeline, and `source_viewer` actions for the source. Loading or seeking from code preserves the current target. The first agent load leaves keyboard control on the timeline. Selecting a clip in the side-by-side viewer by hand activates Source.

Read `state.source_viewer.focus` for `source` or `timeline` while both pictures are visible and null while the source is hidden. To change the keyboard target explicitly, send `{"op":"source_viewer","action":"focus","viewer":"source"}` or use `"viewer":"timeline"`. The accepted values are in `capabilities.source_viewer_focus`. This changes neither playhead and leaves text input and window activation alone.

```jsonl
{"op":"source_viewer","action":"load","source_file":"take.mov","source_ms":3400}
{"op":"wait"}
{"op":"source_viewer","action":"in"}
{"op":"source_viewer","action":"seek","source_ms":5100}
{"op":"wait"}
{"op":"source_viewer","action":"out"}
{"op":"source_viewer","action":"reference"}
{"op":"source_viewer","action":"play_range"}
```

- Supply exactly one of `source_file` or `clip_id` for `load`. Omit `source_ms` to start at the beginning of the recording or clip. Use `match` for the source frame at the timeline playhead, or `load_skim` to keep a ready Media Pool preview. Loading a different item clears the marks.
- Use `play`, `pause`, `step_back`, `step_forward` and `seek` for the left picture. Use `forward` and `reverse` to shuttle at 1×, 2× and 4× with repeated calls. Use `mute` with `muted:true` or `false` for its audio. The timeline has audio priority during playback. The master mute applies to both viewers.
- `capabilities.source_viewer_seek` lists the accepted fields. Send exactly one of `source_ms` or `source_time`. For example, `{"op":"source_viewer","action":"seek","source_time":"-500"}` moves the left picture back half a second. `"+0.500"` moves it forward half a second. An unsigned timestamp is absolute. The player accepts both endpoints of the loaded range and rejects seeks outside it. The top-level `seek` still controls the timeline.
- `in` includes the displayed frame and `out` sets the exclusive end just past it. An unset edge uses the loaded item's boundary unless a [preview mark](#preview-a-three-point-edit) is shown. `go_in` and `go_out` pause on the first and last included frames. `mark_all` selects the full item. `clear_in`, `clear_out` and `clear` remove one mark or both.
- `play_range` plays the selection once. `loop` starts or stops repeating it. `play_around` plays through the source playhead and returns to it. Optional `before_ms` and `after_ms` each default to 2000 and the preview stays inside the loaded item. Read `rate`, `looping` and `play_around` for the playback speed, repetition and any temporary preview bounds and anchor.
- The read-only `reference` action returns `data.source_file`, optional `data.clip_id`, `data.start_ms` and `data.end_ms`. With no marks it returns the entire loaded item. Load or dismiss an on-screen skim first. The top-level `reference` operation still addresses the timeline.
- `hide` pauses the source and keeps its marks for `show`. `close` unloads it. Switching to A/B temporarily hides the source.

Read `state.source_viewer` for the loaded item or null. Inspect `visible` and the explicit `hidden` preference, `ready`, `pending`, `error`, `source_file`, `clip_id`, `start_ms`, `end_ms`, `source_ms`, `source_time`, `playing`, `playing_range`, `skimming`, `muted` and effective `silent` state. The raw `in_ms` and `out_ms` marks are optional. A non-null `range` contains the resolved `start_ms` and `end_ms`. The `playback` watch follows changes and paused seeks, skipping clock ticks during playback.

#### Inspect the two pictures independently

Use `view.source_monitor` to adjust the left picture with both viewers open. The top-level `viewer_zoom`, `viewer_center`, `viewer_guides` and `viewer_markers` fields still address the main picture. A single request can set both. Validation happens before either side changes. The command preserves keyboard focus, marks, playback and the cut.

```jsonl
{"op":"source_viewer","action":"match"}
{"op":"wait"}
{"op":"view","source_monitor":{"zoom":3.5,"center":[0.45,0.56],"guides":{"thirds":true},"markers":true},"viewer_zoom":1,"viewer_tools":true}
{"op":"wait","rendered":true}
```

- `capabilities.source_monitor` lists the supported fields. Zoom runs from 1 (fit) to 8. The normalized center and guide settings use the [same conventions as the main picture](#review-and-transport). A fit resets the center. Each picture uses its own aspect ratio. Timeline Framing suspends guides only on the right.
- Read `state.view.source_monitor` for `zoom`, `center`, `guides`, `markers` and the visible `marker`. After a rendered wait, `region` and `guide_region` are normalized to the source image. Both are null when Source is hidden or skimming. The guide rectangle is also null with guides disabled. Source marks, transport and focus remain in `state.source_viewer`.
- The shared tools row follows keyboard focus. While it controls either picture in dual view, `state.view.viewer_tools_target` is `source` or `timeline`. Otherwise it is null. Watch `view` to follow changes. A skim temporarily disables Source controls. Dismiss or load it before sending `source_monitor`.
- Switching loaded items, hiding Source or entering A/B keeps the Source settings. Closing Source clears them and makes `state.view.source_monitor` null. A/B uses the shared main projection across both versions.

#### Find a source frame in the open timeline

Pause Source and wait for the frame to settle. Dismiss or load a skim first. The read-only `matches` action returns `data.sequence_id`, `timeline_id`, `source_file`, `source_ms`, `uses` and `matches`. The lookup follows the open edit, including unsaved trims or a revision preview. Two clips from the same recording can match even when their IDs differ.

- `uses` lists shots whose retained footage overlaps the loaded item in timeline order. Each entry includes the one-based `shot`, `shot_id`, `clip_id` and full source interval from `start_ms` to the exclusive `end_ms`.
- `matches` lists only the shots retaining the displayed source frame. Each adds `tape_ms` on the output clock, accounting for speed changes. A playhead inside a hold on that frame keeps its position. At the loaded item's end the viewer holds its last picture.
- `state.source_matches` exposes the same frame matches. An empty list means the frame is unused. Null means the viewer is unavailable or busy. The `playback` watch includes paused match changes.

```jsonl
{"op":"source_viewer","action":"matches"}
{"op":"source_viewer","action":"reverse_match","shot_id":"turn","source_file":"take.mov","source_ms":3400}
{"op":"wait"}
{"op":"source_viewer","action":"mark_match","shot_id":"turn","source_file":"take.mov","source_ms":3400}
```

Use values from the lookup. Both actions require `shot_id` when more than one shot matches. Optional `source_file` and `source_ms` reject a changed source or timestamp. Send the returned `timeline_id` as `if_timeline` to guard against changes to the edit.

- `reverse_match` pauses the timeline at the match and follows the requested input during a transition. Source and both sets of marks stay in place.
- `mark_match` sets Source In and Out to the retained range clipped to the loaded item. Both playheads stay in place. Neither agent action changes keyboard focus.
- To offer the choice in the viewer, send `{"op":"source_viewer","action":"match_menu","open":true}`. Optionally supply `shot_id` to highlight a row or `mark:true` to offer source ranges. Read `state.view.source_match_menu` for the highlighted `shot_id` and `mark` flag, or null when closed. Send `open:false` alone to dismiss. The menu closes if its source frame, timeline selection or matches change.

### Preview sources in a sequence

Pause on a timeline outside comparison with `{"op":"view","skim":true}`. Address the source directly even with the Media Pool hidden or filtered. With both viewers open, the preview temporarily replaces the left picture. Otherwise it replaces the timeline picture. The playhead, Inspector, loaded source and marks stay in place.

| Request | Preview |
| --- | --- |
| `{"op":"media_pool","action":"skim","source_file":"take.mov","source_ms":3450}` | A whole recording. The decoder clamps to the playable track. |
| `{"op":"media_pool","action":"skim","clip_id":"ridge","source_ms":3700}` | A saved clip at an absolute source time inside its range. |
| `{"op":"media_pool","action":"skim","shot_id":"turn","tape_ms":2100}` | One placement at an absolute sequence time inside its output range. This follows speed changes, holds and the specified input during a dissolve. |
| `{"op":"media_pool","action":"open_skim"}` | Open the displayed frame in Files or Clips, or seek to the previewed output instant for a shot. |
| `{"op":"media_pool","action":"skim"}` | Dismiss the preview and restore the monitor. |

Use `if_timeline` to guard against intervening edits. Range ends are exclusive. After `wait`, read `state.pool_skim` for the scope, source and any clip and shot IDs, requested source time `requested_ms`, displayed `source_ms`, and `pending`, `ready`, `in_viewer`, `in_source_viewer`, `error` and `pinned`. For shots, `tape_ms` and `displayed_tape_ms` distinguish output instants even inside a freeze. The playback cursor in `watch` tracks the preview. The main `state.source_ms`, `state.tape_ms` and `reference` still describe the edit.

Pointer previews leave the viewer when the pointer leaves a thumbnail. During playback they update only the thumbnail. Agent previews stay pinned until dismissed, replaced, or cleared by navigation or a pool change. Escape dismisses a preview before it clears the pool search. The `skim` toggle is shared with Files and Clips.

### Mark a range on the timeline

Use `timeline_marks` for a sequence or the active A/B version. Its clock is the sequence output in milliseconds. Marks in Files, Clips and the side-by-side source viewer are independent of the timeline.

```jsonl
{"op":"timeline_marks","action":"set","start_ms":1300,"end_ms":2900}
{"op":"timeline_marks","action":"zoom"}
{"op":"timeline_marks","action":"loop"}
{"op":"transport","action":"pause"}
{"op":"timeline_marks","action":"adjust","edge":"out","tape_ms":2499}
{"op":"wait"}
{"op":"timeline_marks","action":"play"}
```

| Action | Behavior |
| --- | --- |
| `state` | Read the current marks without changing the revision. The result is null when there are no marks. |
| `in`, `out` | Set the edge from the current output frame. Out includes that frame. Crossing the opposite mark clears it. |
| `shot` | Mark the V1 block under the playhead, bounded by fixed cuts or the midpoints of plain overlaps. |
| `set` | Use literal `start_ms` and exclusive `end_ms` within the sequence. |
| `adjust` | Move `edge` (`in` or `out`) to the frame containing `tape_ms`. Keep the opposite edge and pause on the included picture in the active sequence. |
| `go_in`, `go_out` | Pause on the first or last included picture. |
| `zoom` | Frame the marked interval without seeking. The fixed playhead stays centered. |
| `play`, `loop` | Play once through the last included picture or repeat the selection. Stop with `transport.pause`. |
| `clear_in`, `clear_out`, `clear` | Remove one edge or both. A missing edge defaults to the corresponding timeline boundary. |

Check `capabilities.timeline_marks_actions` for support. The command result and `state.timeline_marks` include the explicit `in_ms` and `out_ms` (nullable), the single-viewer `range` with `start` and exclusive `end`, `duration_ms`, `frames`, `last_frame_ms`, `sequence_id` and `playback` (`once`, `loop` or null). The frame count includes an exact initial seek followed by output frame starts inside the interval. For a single pass, wait for `playing` to become false. A ready picture can appear before playback ends.

The `playback` watch cursor covers mark changes in active and parked tabs. Specify `target_sequence` to read or change a parked tab's marks without moving either playhead. Seek, zoom and playback require the active tab. Use `if_timeline` on writes to guard against a different edit. Changes to the edit keep marks at their timeline times, clipping or clearing them if the sequence gets shorter. Marks last for the open view and stay out of undo history, drafts and exports.

### Preview a three-point edit

With Source and Timeline open, set both marks on one side and one on the other. The missing edge follows the duration of the complete pair in milliseconds. Use the active sequence and guard writes with `if_timeline`. These operations never insert or overwrite footage.

```jsonl
{"op":"timeline_marks","action":"set","start_ms":1200,"end_ms":3200}
{"op":"source_viewer","action":"load","source_file":"take.mov","source_ms":1800}
{"op":"wait"}
{"op":"source_viewer","action":"clear"}
{"op":"source_viewer","action":"in"}
{"op":"preview_marks","action":"state"}
{"op":"preview_marks","action":"go"}
```

Check `capabilities.preview_marks_actions`. The read-only `state` action and `state.preview_marks` return null without three points or when the source is unavailable. The `playback` watch cursor tracks changes.

- `viewer` is `source` or `timeline`. `edge` is the implied `in` or `out`. `at_ms` is that boundary, with Out exclusive. `go` pauses at the first or last included picture in that viewer.
- `start_ms`, `end_ms` and `duration_ms` describe the available interval on that viewer's clock. `required_ms` describes the requested length. A positive `shortfall_ms` reports how much is missing. `fit` shortens the other viewer's selection to match, leaving three points.
- `{"op":"preview_marks","action":"adjust","duration_ms":1500}` moves the corresponding explicit edge on the other side. Use 1 through `max_duration_ms`. Both In points stay fixed when adjusting Out, and both Out points stay fixed when adjusting In. During a pointer drag `dragging` is true and the reported interval is tentative.
- `adopt` sets the fourth mark exactly and clears the preview. It fails while there is a shortfall. The original `state.source_viewer.range` and `state.timeline_marks.range` always describe each viewer's own explicit marks with open ends extended to the media bounds.
- When `visible` is true, marked playback, looping, timeline zoom, snapping and the Source `reference` action follow the previewed interval on the affected side. A change to the interval stops an outdated loop. Use `{"op":"view","preview_marks":false}` to hide preview marks and use the single-viewer ranges again. The preference persists. `go_in` and `go_out` can still navigate to an implied edge while hidden.

### Adjust a mark under a viewer

Send `{"op":"source_viewer","action":"adjust","edge":"out","source_ms":2450}` to adjust an existing source selection. Use an absolute sample position within the loaded clip or recording. The source player pauses and seeks to the chosen frame. In uses the sample start. Out uses the exclusive sample end and previews the last included frame. The other edge stays fixed, even when the request would cross it. Read `state.source_viewer.range` after `wait` for the resulting times. The equivalent operation on the other side is `timeline_marks.adjust` with `tape_ms`.

The solid grips on both mini rulers adjust the corresponding viewer. The hollow grip adjusts the three-point preview. While dragging in Source, `state.source_viewer.mark_drag` reports the active edge. Timeline grips share snapping and output frame rules with the main ruler. The mini rulers always use the full item duration.

### Compare and match viewer durations

Use `viewer_durations` with the active sequence and its Source viewer. Check `capabilities.viewer_durations_actions`. The read-only `state` action returns the same object as `state.viewer_durations`. The object is null outside dual video view. Its `source` field is null while skimming or waiting for a usable source. The `playback` watch cursor follows changes.

```jsonl
{"op":"viewer_durations","action":"state"}
{"op":"viewer_durations","action":"match","viewer":"timeline","edge":"out"}
```

- Each side has `start_ms`, exclusive `end_ms`, `duration_ms` and a formatted `display`. Both durations use milliseconds. A `kind` of `full` covers the whole item. A `partial` range runs from one explicit edge to the opposite boundary. A `preview` range follows the highlighted three-point selection, including a pending drag. A `marked` range has both edges set explicitly.
- With four explicit marks, `difference_ms` is Source duration minus Timeline duration. Positive means Source is longer. Zero means a match. With fewer marks this field is null.
- Check `can_match` and the target viewer’s `match_in_ms` or `match_out_ms`. A null target means moving that edge cannot match the ranges or no adjustment is needed. Both viewers must be paused. The example moves only Timeline Out to `timeline.match_out_ms`, keeping Timeline In fixed. Use `viewer:"source"` to adjust the source selection. Guard writes with `if_revision` and `if_timeline`.
- Matching preserves both playheads, keyboard focus, speed, edit history and the other three marks. A request that exceeds a boundary fails without moving any mark. The `view.preview_marks` preference hides the on-picture controls without disabling the command.

### Mark a range in a recording

Use the same `marks` operations in Files and Clips. The current range is available in `state.range`. A single In or Out extends to the opposite source edge. In Files each recording retains its own range in memory, independently of clip marks. A rescan drops ranges for removed or changed files. `files.list` includes the optional `range` on each row and `state.files.marked_count` counts marked files. No clip metadata is written.

```jsonl
{"op":"marks","action":"set","start_ms":2000,"end_ms":3400}
{"op":"marks","action":"go_in"}
{"op":"wait"}
{"op":"marks","action":"go_out"}
{"op":"wait"}
{"op":"reference"}
```

To move one edge of an existing range, send `{"op":"marks","action":"adjust","edge":"out","source_ms":3125}` and then `wait`. Use `in` to set the first included frame or `out` to set the last included frame. Supply a time inside the source in either case. The viewer pauses on the included frame. A move past the opposite mark stops on its sample and preserves that mark's exact timestamp. Use `set` for literal millisecond boundaries.

The teal handles on the filmstrip use the same frame rules. Watch `playback` for the live range and `state.mark_drag` (`in`, `out` or null). Wait for null before sending commands that change the active viewer. Esc restores the original range and playhead.

In Files, `reference` returns just `source_file`, `start_ms` and `end_ms`. Without marks it covers the whole video track. The end is exclusive. `go_out` lands on the last included video sample. To review it repeatedly, send `{"op":"marks","action":"loop"}` and stop with `{"op":"transport","action":"pause"}`. Marker navigation remains specific to Clips.

In Files use `{"op":"view","zoom":"clip"}` to frame the marked range, a matched shot containing the playhead, the active clip, or one second in that order. When a saved clip contains a shorter action, use `focus_match` to return to the original match. The `frames`, `in`, `out`, `fit` and `center` zoom actions also work in Files. A request such as `{"op":"view","viewport_span_ms":5000}` sets a five-second view around the playhead. All zoom requests leave the playhead and marks unchanged. `state.view.viewport` gives the visible filmstrip interval in source milliseconds. The overview still covers the entire recording.

To inspect another part of a paused recording without seeking, send `{"op":"view","viewport_start_ms":12500,"viewport_span_ms":3200}`. Omit the span to pan at the current scale. Supply an absolute start within the playable track. The viewer keeps at least one second visible when possible and shifts the interval back at the end of the recording. Combine the start with a span or use a named zoom action on its own. Check `capabilities.file_viewport_start_ms` for support.

To center on a source timestamp, send `{"op":"view","viewport_center_ms":12500}`. This uses the same source clock as `viewport_start_ms`, including any offset at the beginning of the recording. You can also specify `viewport_span_ms`.

Read `state.view.viewport` for the resulting interval and query `files.waveform` to inspect its audio. With the playhead outside that interval the paused picture and marks stay put. Seeking or resuming playback restores playhead following. These controls also respond to scrolling and pinching on the source filmstrip.

## Save a source range

To save an action without switching tabs, use the exact filename from `files.list` and integer source milliseconds. The first command below starts a write. The second waits for it to finish.

```jsonl
{"op":"files","action":"create_clip","source_file":"take.mp4","start_ms":2000,"end_ms":3400,"clip_id":"turn","description":"The skier crosses the ridge.","image_quality":{"score":4,"reason":"Sharp edges with slight camera roll."},"time_points":[{"time_ms":2680,"description":"The skis clear the ridge."}]}
{"op":"wait"}
```

- To use the marks on a named recording, omit both times. To use the marks on the open recording, also omit `source_file`. Explicit times require the filename and both edges. The start is inclusive and the end is exclusive.
- Supply a nonempty description, an integer score from 1 to 5 and a reason. Optional `time_points` use source times within the clip. Each needs a description and a `time_ms`, with an optional exclusive `end_ms`. You can also supply `editorial_note` and `source_collection`. The default collection comes from the recording's other clips if they agree, then from the library if it agrees, then from `source`.
- The default ID is derived from the filename and range. A custom `clip_id` accepts up to 128 ASCII letters, digits, dots, dashes and underscores with no leading dot. The viewer never replaces an existing clip or JSON file.
- Check the receipt in `data` for `clip_id`, `source_file`, `start_ms` and `end_ms`. After `wait`, verify that `state.files.creation` has the same ID, `pending:false` and `error:null`. A failure leaves the library unchanged. Wait for each save before starting the next one.
- A successful save adds one JSON file to the configured clip directory. The Files list keeps its current sort, which can move a row if its clip count changes. New clips append to the source tape when they match its filters. Reloading sorts the library again. Use clip IDs for references. Saving does not place a shot, change a sequence revision or copy video.

To prepare a clip for review, open Files and mark a range first. Use `files.compose_clip` to open the Inspector. The following requests demonstrate a prefilled form and a check of its final frame.

```jsonl
{"op":"files","action":"compose_clip","description":"The skier enters from the right.","image_quality":{"score":4,"reason":"Steady framing and clean focus."}}
{"op":"files","action":"form_frame","edge":"out"}
{"op":"wait"}
```

Both prefill fields are optional. Omit them to resume an existing form. A form captures the original range and survives tab changes in the same window. Inspect `state.files.clip_form` for `start_ms`, `end_ms`, `last_frame_ms`, `has_description`, `score`, `has_reason`, `pending` and `error`. Use `edge:"in"` for the first frame. For an exact match to a saved range, use `files.clips` with `state.files.marked_clip_id` to open it.

Send `{"op":"files","action":"save_clip"}` to save the form and check the receipt as above. Use `{"op":"files","action":"cancel_clip"}` to discard the form and keep the marks. The `watch` view cursor follows form and save status. The playback cursor follows the active clip in Files.

## Work in one project

When relaunching a working editor after a local update, use `--no-activate` with its original project, session and socket arguments. The window opens without a focus request. Reconnect to the private socket after the old process releases the project lock. A covered window may defer drawing. Use `{"op":"wait","rendered":false}` to check its media and playback state without requiring a paint. Check the restored page, monitor, comparison and playhead before making any changes. Workspace edits already recorded at the branch head do not need a new checkpoint for an update.

In a `.cutproj` workspace the [history API](sequence-files.md#agent-requests) can inspect or switch branches, preview a revision and restore a cut. Use [history.diff](sequence-files.md#compare-stored-edits) to locate changed shots and layers in either revision without moving the playhead. Use `project.snapshot` to remember all heads together. Read `project.list` for the snapshot map and each sequence's current head, branch and media check.

Send one JSON object at a time. The `capabilities` response lists `project_actions`. Each project request returns the project summary in `data`.

| Request | Result |
| --- | --- |
| `{"op":"project","action":"list"}` | Read the project name, clip count, active sequence ID and each sequence's duration, shot count, last output position (`playhead_ms`, null until visited), latest version and export filename. |
| `{"op":"project","action":"menu","open":true,"sequence_id":"short"}` | Show the timeline menu in an active window with multiple timelines. Omit the ID to highlight the active timeline or the first one. Send `"open":false` without an ID to close. Highlighting keeps the viewer and agent edit target unchanged. |
| `{"op":"project","action":"next"}` | Switch the viewer and agent target to the next timeline in project order, wrapping at the end. Use `previous` for the reverse direction. From Files or Clips these open the first or last timeline respectively. |
| `{"op":"project","action":"focus"}` | Bring the existing interactive window forward. Offscreen instances stay hidden. |
| `{"op":"project","action":"open","sequence_id":"short"}` | Resume the open tab for `short` or load its latest saved version, falling back to its manifest shot list. Add `"base":true` to open that original list directly. |
| `{"op":"project","action":"source"}` | Match the selected shot's frame in Clips. Add `"shot_id":"return"` to target another shot at its retained start or `"segment_id":"turn"` to open a library clip, including one outside the cut. Filters hiding the source are cleared. |
| `{"op":"project","action":"match_frame","clip_id":"turn","sequence_id":"main","shot_id":"return"}` | From Clips or Files, open this placement of the selected clip or recording in the working cut. Uses the current source time if retained, otherwise the shot start. Optional `source_ms` must lie inside the retained interval. Resumes the working tab from history. In a transition the viewer selects the matching input if Program favors the adjacent shot. |
| `{"op":"project","action":"library"}` | Return to Clips at its previous selection. |
| `{"op":"project","action":"reload"}` | Refresh the manifest, shot lists, library and versions. Reopen the active named sequence if it still exists. Changing either directory requires reopening the project. |

Use `state.project`, `state.sequence_id`, `state.shot_id` and `state.clip_id` to identify what the reviewer sees. A clip is a source range. A shot is one use of a clip in a sequence. Keep its ID stable across moves and trims. Two shots can use the same clip, including overlapping frames.

`state.view.sequence_tabs.visible` lists fully visible timeline IDs after layout. `state.view.sequence_tabs.menu` reports the highlighted ID while the menu is open and null when closed. Read `state.sequence_id` for the timeline actually playing. The entire `sequence_tabs` value is null outside projects.

To replace an existing named sequence, send its **complete** shot list. Every entry requires all four fields below. Use clip IDs from `clips` and times within their source bounds.

```jsonl
{"op":"project","action":"replace","sequence_id":"short","shots":[{"shot_id":"opening","clip_id":"wide","start_ms":1200,"end_ms":2700},{"shot_id":"return","clip_id":"wide","start_ms":3500,"end_ms":4800}]}
{"op":"wait"}
{"op":"timeline"}
{"op":"edit","action":"save"}
{"op":"wait"}
```

`replace` validates the list before opening it as an unsaved draft. Read `timeline` for the live shot list. The project summary describes the branch head in a sequence document or the latest saved or base cut in a legacy project. Opening another project tab keeps the draft in memory. A reload requires all drafts to be saved or discarded. Replacing a sequence or opening its base requires resolving changes on that sequence only. See [saved edits and project audio](agent-edits.md#named-sequences).

## Edit while the reviewer browses

Use `background: true` on `project.open` or `project.replace` to prepare a named sequence without navigating to it. Then pass `target_sequence` on each editing request, even if the reviewer is currently watching that sequence. Keep the target ID stable across calls. An open draft stays attached to its tab while the reviewer browses Files, Clips or other sequences.

An explicit `target_sequence` addresses the working cut even while an earlier revision of the same sequence is on screen or parked in a tab. This applies to reads, edits, marks, saves and renders. An unscoped command follows the visible preview. Editing an older preview directly starts a branch. To continue on the working branch, read the timeline and its guards with the same explicit ID you use for the edit. The preview keeps its playhead and comparison until the reviewer returns to the updated head.

To swap a shot and its overlays together, use [`scene.apply` with `replace_shot`](scene.md#replace-inputs-together). The same sequence targeting and revision guards apply to the whole batch.

For example, this trims the second shot in the [sample project](../README.md#open-a-project). Substitute the ID from the timeline response before submitting the trim. Use the new timeline ID from the trim response when saving.

```jsonl
{"op":"project","action":"open","sequence_id":"short","background":true}
{"op":"wait","rendered":false}
{"op":"timeline","target_sequence":"short"}
{"op":"trim","target_sequence":"short","if_timeline":"CURRENT_ID","shots":[{"shot_id":"return","end_ms":4700}]}
{"op":"wait","rendered":false}
{"op":"edit","action":"export","target_sequence":"short"}
{"op":"edit","action":"save","target_sequence":"short","if_timeline":"NEW_ID"}
{"op":"wait","rendered":false}
{"op":"project","action":"list"}
```

- The response `state` describes the visible player. Read the requested sequence's result in `data`. Use `state.edit.draft_sequences` for unsaved tabs and `project.list` for each sequence's `open`, `draft`, `latest_version`, `history.head` and `preview_revision`. A background save returns a pending acknowledgement. Wait for completion and check `state.edit.error` and the saved version.
- `target_sequence` supports `timeline`, `timeline_marks`, `edit_index`, `trim`, `move`, `remove`, `undo`, `redo`, `shot`, `speed`, `transition`, `camera`, `scene`, effects list/sample/keys/view/patch/replace/bypass, assets insert_image/set_music, music state/hits/sample/keys/load/set/place/clip/volume/remove, edit export/save and render frame/range/export. Render status and cancellation use the job ID. Each job reports its sequence ID.
- Playback, seeking, focus and cut comparison belong to the visible player. Leave them alone when editing in the background. A pending proposed cut must be resolved on its tab before further background writes.
- A missing target or an unsupported targeted operation fails. The viewer checks `if_timeline` and `if_effects` against the addressed sequence. After the reviewer switches tabs, an unscoped edit can fail if the last agent target differs from the visible sequence. Keep using explicit IDs to prevent an edit from landing on another sequence with matching shot names.
- The viewer records applied changes in each `.cut` document. Use Save to assign a version number. In a legacy project drafts live in memory until saved. Explicitly discarding the visible draft leaves other tabs intact.

## Make a draft

[The Bun example](../examples/rough-cut.ts) reads the current picks, takes up to two seconds from each of the first three, waits for the preview and prints the exported edit. It leaves the sequence open and unsaved.

```sh
bun examples/rough-cut.ts "$socket"
```

For a standalone draft, start in source review and use clip IDs from `clips`. Substitute real IDs and times in the following example.

```sh
./target/debug/clip-review agent --socket "$socket" <<'JSON'
{
  "op": "sequence",
  "shots": [
    {"shot_id": "opening", "clip_id": "wide", "start_ms": 1200, "end_ms": 2700},
    {"shot_id": "return", "clip_id": "wide", "start_ms": 3500, "end_ms": 4800},
    {"shot_id": "detail", "clip_id": "close", "end_ms": 4200}
  ]
}
JSON
```

The viewer validates the complete list before switching to a paused preview. Times are integer milliseconds in the original file, including the start and excluding the end. An omitted edge uses the clip boundary. Unknown clips, duplicate shot IDs, empty or reversed intervals and out-of-bounds trims reject the whole list. Check the response state for offline media and decoding failures.

For `sequence`, `trim`, `move`, `remove` and `seek`, the legacy field `segment_id` is an alias for `clip_id`. Use one spelling per request entry. In `sequence`, an omitted `shot_id` defaults to the clip ID. For the other operations, a clip ID alone must identify exactly one visible shot. Use `shot_id` to target a repeated clip. If you supply both IDs, they must match the same shot.

Send dependent requests one at a time. These examples show individual payloads.

```jsonl
{"op":"wait"}
{"op":"timeline"}
{"op":"move","shot_id":"detail","to_shot":2}
{"op":"remove","shot_id":"return"}
{"op":"undo"}
{"op":"redo"}
{"op":"cut","action":"compare","incoming_shot":2}
{"op":"wait"}
{"op":"cut","action":"step","side":"incoming","forward":true}
{"op":"wait"}
{"op":"cut_reference"}
{"op":"edit","action":"export"}
{"op":"cut","action":"apply"}
{"op":"wait"}
{"op":"edit","action":"save"}
{"op":"wait"}
```

Shot and marker numbers start at one. A move targets the final slot. The sequence must keep at least one shot. Undo and redo follow the order of picture, effects and music edits in a sequence. One A2 drag or mix update makes one step. In source review, undo and redo apply to flags.

During cut comparison, `timeline` shows the retained intervals and tape positions. The cut reference and edit export include the proposed adjustments. Send `{"op":"cut","action":"apply"}` to adopt both edges as one undoable change and stay in Compare. This leaves the draft unsaved. Saving directly with an adjusted cut also adds the adjustment to undo history and creates a new version. See [saved edits and A/B](agent-edits.md) and [music and hit alignment](agent-music.md).

## Trim an active sequence

Use `trim` in an editable preview. Check `state.edit.can_trim` first. In A/B, `edit_active` continues at the active frame for a pair opened in Clips or at the corresponding B frame for a timeline comparison. If Compare has a pending adjustment, apply, save or reset it first.

Identify each shot by `shot_id` and specify at least one edge in absolute source milliseconds. An omitted edge keeps the **current retained bound**. You can extend a shot up to its original clip boundaries. The request can list a subset of shots in any order. The viewer preserves the existing shot order.

The viewer validates the batch before changing any shot. An empty list, unknown or ambiguous target, duplicate request for one shot, missing edges, empty or reversed range, or an edge outside the original clip rejects the entire request.

First read `data.timeline_id` from `timeline` or the response to `sequence`. Replace `CURRENT_ID` in both commands below with that value. Use IDs and times from the active sequence.

```jsonl
{"op":"trim","if_timeline":"CURRENT_ID","dry_run":true,"shots":[{"shot_id":"detail","end_ms":4000},{"shot_id":"opening","start_ms":1400}]}
{"op":"trim","if_timeline":"CURRENT_ID","shots":[{"shot_id":"detail","end_ms":4000},{"shot_id":"opening","start_ms":1400}]}
{"op":"wait"}
```

Inspect the first response before sending the second command. A dry run leaves the timeline, history and revision unchanged. Its `data.timeline_id` describes the proposed result. For the write, use the original ID from `data.prior_timeline_id`.

| Trim response field in `data` | Meaning |
| --- | --- |
| `timeline_id`, `duration_ms`, `shots` | Proposed or applied timeline, in the same format as `timeline`. |
| `prior_timeline_id`, `prior_duration_ms` | Timeline ID and total length before this batch. |
| `changes` | Each change has `shot_id`, `clip_id`, legacy `segment_id`, one-based `shot`, and `before` and `after` objects containing `start_ms` and `end_ms`. |
| `applied` | Whether the viewer applied the changes. A dry run returns `false`. |

An applied batch counts as one undo or redo step. Later shots shift to close gaps. In single view, if the current source frame remains in the shot, the viewer keeps it selected at its new tape time. Save explicitly with `{"op":"edit","action":"save"}` to create a version.

## Synchronization

A successful command returns `ok`, `data` and `state`. A rejection returns `ok: false` and `error`. Transport errors can omit state. The interface distinguishes accepting a command from finishing its work.

- `timeline` and `sequence` return `data.timeline_id`. Treat it as an opaque SHA-256 fingerprint of the sequence ID, ordered shot IDs, source identities, original source bounds, retained intervals and the effects recipe. Playback, notes and the saved version number leave it unchanged.
- Add an optional top-level `if_timeline` to any write or a `trim` dry run to require a matching timeline ID. A stale ID rejects the command before it changes the viewer. Read `timeline` again and review the changed shots before retrying. The check covers the shot list and timing only.
- `state.revision` counts accepted agent writes in this window. `state.rendered_revision` records the latest such revision handled by the GPUI view after its required work finished. Neither number is a saved edit version. Reviewer actions can change the timeline or notes while both counts stay the same.
- `{"op":"wait"}` waits for loading, seeks, playback handoffs between shots, comparison frames and pending writes. While the window is visible, it also waits for the updated view. A hidden window or sleeping display can suspend drawing. In that case, editing continues and the next draw uses the latest state.
- `{"op":"wait","rendered":true}` requires a view update even if obscured. `rendered:false` waits only for the model. A wait times out after three seconds. Retry the read if necessary. Check state before repeating a write, especially a save.
- `settled` means background work for the model is complete. Check `media`, `load_failed`, `flag_error`, `edit.error`, `notes.error`, `music.failed` and each cut pane's `failed` value. Playback, thumbnail generation and screen presentation are independent of this barrier.
- After external JSON changes, use `{"op":"project","action":"reload"}` in a project or `{"op":"reload"}` in standalone source review. Follow with `wait`. Direct agent commands require no reload. Finish dragging or writing a note before handing control to the agent.

### Check preview preloading

Read `state.preload` with `{"op":"state"}`. Preloading is automatic. It does not change the edit, advance a revision, wake a watcher or block `wait`. Use `handoff_pending` to tell when the native player is waiting at a boundary.

| Viewer | Fields |
| --- | --- |
| `kind: "native"` | `ready` indicates a prepared adjacent clip or recording. `used` tells whether the current selection adopted a prepared player. A seek inside that selection can still need a new frame. |
| Files and Clips | `previous` and `next` describe first frames for manual navigation. Values are `preparing`, `ready`, `failed` or null for no active request. A reverse playback handoff prepares the last frame and does not count as a manual target. |
| `kind: "monitor"` | `started` counts decoder preparations for upcoming V1 and upper video track cuts in this playback pass. Simultaneous layer starts can count separately. Cold opens for the current frame are excluded. `hits` counts decoders ready at first use. `late` counts requests still in progress at first use. Time-matched comparisons include both pictures. The counts reset when the monitor restarts. |
| Paused monitor | `previous_ready_ms` and `next_ready_ms` give the prepared shot entries. `previous_edit_ready_ms` and `next_edit_ready_ms` give prepared V1 boundary times in a sequence. `paired_mark_ready_ms` gives the prepared picture at the other end of a marked range. A field stays null until ready or if there is no image, such as at the exclusive end. |
| Prepared pictures | `ready_ms` lists distinct prepared positions in ascending order. `preparing_ms` is the position currently being prepared in the background or null. These are timeline positions in milliseconds. |
| First picture | `first_ready_ms` measures elapsed time from monitor startup until the worker queues its first picture. `first_picture_ms` measures elapsed time until the monitor accepts it, before display. Both fields are null until their respective events. |
| Reuse | `used_picture` reports a match after rechecking the scene and input files. Paused comparisons can reuse the last four complete pairs at 720p or two at 1080p. Both sides must match. Playback and leaving comparison release them. `joined_picture` is true if the monitor took over an unfinished prediction and used its result. |

Use `{"op":"view","preload_indicators":true}` to show the status under the Previous and Next buttons in Files and Clips. Each blue line means the corresponding player has completed its initial seek. Red means the seek or file open is in progress. A failed preload leaves manual selection available to retry. A manual switch can leave the return direction ready immediately when the old player was paused at its start. Both slots follow the visible order. On a timeline, add `"playback_options":true` to inspect the frame cache. The ruler shows one short mark per predicted time, red while preparing and blue when ready. A mark covers a single picture. Set `preload_indicators` to false to hide the marks. Preloading and diagnostics continue. Check `capabilities.preload_indicators` and `state.view.preload_indicators` for availability and visibility.

After a paused `previous`, `next`, `previous_edit` or `next_edit` command the monitor prioritizes the destination of another step in the same direction. A clip entry can differ from a V1 edit during a dissolve. When you jump between adjacent clip entries, edits or the two ends of a marked range, the monitor can reuse the picture you just left for the return trip. It checks the view, resolution, rendered scene and input files again on return. It keeps no list of past jumps.

For example, mark 197 through 982 ms on a 30 fps timeline with effects, then send `timeline_marks.go_in`. A paused monitor can prepare 966 ms for `go_out`, the last included frame. The same rule covers implied marks. After a jump to Out, look for `paired_mark_ready_ms:197`. On a subsequent jump to In, `used_picture:true` confirms reuse. The ready time describes the cached picture and can outlast a mark change until the next seek.

During forward playback each primary stream prepares at most one additional input up to 2.5 seconds before it will appear. Program starts using an incoming shot at the start of a dissolve. Follow switches at the midpoint. An outgoing lock keeps the first shot through the end of the overlap. The viewer evaluates speed changes on the sequence frame grid. A paused jump instead uses the exact navigation time. Export and still-frame requests do no speculative decoding.

The scene renderer also looks up to 1.25 seconds ahead for incoming layer movies and the next group of mesh animations. It prepares artwork for up to four placements starting together. All preview workers share a 192 MiB limit on decoded sprites waiting for a cut. The remaining sprites load on demand. Each animation starts sampling when its placement becomes visible. Reading the artwork leaves the layer list, playhead, draft and export unchanged.

For a sequence of still images, the player can read the next image during the current composition. This uses the placement’s source time, so playback rate and repeats still apply. A skip or seek discards an unmatched read. The player uses at most two of the existing layer readers for this work at preview widths up to 960 pixels, one up to 1440 and none above that.

### Adjust timeline playback resolution

```jsonl
{"op":"view","playback_options":true,"playback_resolution":"quarter"}
{"op":"transport","action":"play"}
{"op":"state"}
{"op":"transport","action":"pause"}
{"op":"wait"}
{"op":"view","playback_resolution":"auto","playback_options":false}
```

Set either field independently while a sequence is open. Read `state.view.playback_options` and `state.view.playback_resolution`. Opening the settings closes timeline view options and vice versa. A request to open both at once fails before applying changes. The resolution travels in the window's session layout. Only the resolution is restored. The settings bar starts closed.

| Mode | Forward | Reverse or A/B | Explicit seek |
| --- | --- | --- | --- |
| `auto` | Native when available, otherwise 960 × 540 | 640 × 360 on the effects monitor | Native or 1280 × 720 |
| `full` | 1920 × 1080 | 1920 × 1080 | 1920 × 1080 |
| `half` | 960 × 540 | 960 × 540 | 1920 × 1080 |
| `quarter` | 480 × 270 | 480 × 270 | 1920 × 1080 |

In `auto`, a pass started in Canvas, Scene or a single-shot loop uses 640 × 360 for each picture. Switching perspectives in the same pass preserves the decoder resolution and playhead. A new pass uses the current perspective to choose its size. The settings bar beside the ruler shows **Live** during playback and **Next** when paused, in all three timeline layouts. Read `playback_stats.width` for the running pass and `playback_preview.forward_width` for a new one.

Manual modes use the effects monitor. Changing the working size during playback restarts decoding at the current position with the same rate and loop. Pausing a proxy requests a sharp image at the held time. Wait for `settled` before reading that image. The last included picture remains visible at a range's exclusive end. Export jobs and the adjacent source viewer have independent resolutions. While comparing individual cut frames, a resolution change takes effect on return to the timeline and keeps both proposed edges intact.

`state.playback_preview` is null outside a sequence. It reports `kind` (`native`, `monitor` or `cut`), `resolution`, the monitor's planned `forward_width`, `reverse_width` and `still_width`, and the actual `image` and `reference_image` as `[width, height]` or null. During a seek the displayed picture may still belong to the preceding request. A change to the preference wakes `view` and `playback` watchers without changing the edit, history or render status.

### Measure playback in the viewer

`state.playback_stats` covers the current or most recent 1× monitor run. Pause retains the counters. A new seek or a different monitor starts over. Native playback, shuttling and a single still return `null`. Read `capabilities.playback_stats` for the target rate, stall threshold and supported states.

- `width` and `height` describe one picture of the measured pass, including when a sharper still is on screen after Pause.
- `fps` is the effective rate of pictures handed to the viewer, up to `target_fps`. It uses a rolling second of wall time, updates about four times per second and stays null until half a second of playback. Each A/B pair counts once. An offscreen window uses the same monitor clock. Physical screen refresh and GPU usage are outside this measurement.
- `status` starts at `measuring`. It reads `on_time` for steady playback and `slow` after a skipped frame, a long gap or a rate more than one frame per second below target. It reads `stalled` when more than 140 ms have elapsed since the last picture.
- `presented` counts pictures passed to the viewer. `skipped` counts queued pictures replaced by a newer one during a single update. `stalls` counts completed gaps longer than 140 ms. `longest_gap_ms` is the longest completed gap. `gap_after_ms` is the timeline position of the frame immediately preceding it.
- After pausing, send `{"op":"transport","action":"seek_gap"}` to inspect the frame before the longest measured interval. This uses the exact time in `state.playback_preview.gap_target_ms`, including at a transition or hold. The target is null during playback and until at least two pictures have been measured. This action keeps the report available. A normal seek or the next play starts a fresh pass.
- Poll `state` to measure a pass. The counters alone do not change a watch cursor. Capture test screenshots in a separate pass because scene readback can block presentation.

## Watch the open viewer

Use `wait` to check when work finishes. Use the read-only `watch` operation to learn what changed, including changes made in the GPUI window. One watch can wait per viewer. Other clients and the reviewer can continue editing while it waits.

The [Bun watcher](../examples/watch.ts) prints one line per changed reply with the topic names and the two revision counts. It leaves note text, IDs and the cursor out of the output.

```sh
bun examples/watch.ts "$socket" 1
bun examples/watch.ts "$socket"
```

The optional positive integer counts changed replies, including the initial snapshot. Use `1` for a quick check. Omit the number to watch until Ctrl-C.

1. Send `{"op":"watch"}`. The reply includes `state`, a `data.cursor` object with one value per topic and a `data.changed` array listing all ten topic names.
2. Pass the entire cursor back as `since`. For an immediate check, send the JavaScript object `{ op: "watch", since: cursor, timeout_ms: 0 }`. Omit `timeout_ms` to wait up to 1500 ms for a change. The maximum is 2500 ms.
3. Keep the latest `data.cursor` for the next request. An empty `data.changed` array means no difference was observed. This is a successful reply and the example skips it.

| Topic | What to check |
| --- | --- |
| `effects` | Recipe ID, active and parked monitor modes, Inspector, A1 clip settings, A1 and Main faders, live gain drag and loop state. Read `effects` with action `list` for the complete recipe. |
| `render` | Job ID, progress, status, output name and any worker error. |
| `timeline` | Shot order, retained bounds and effects. `data.cursor.timeline` equals `data.timeline_id` from `timeline` for the same snapshot. |
| `notes` | Note contents, resolution and panel state. |
| `edit` | Active sequence, draft markers, saved versions and background edits. To inspect a changed draft, request its timeline with `target_sequence`. |
| `cut` | Comparison panes and adjustments. |
| `decisions` | Review flags across all clips. |
| `view` | Filters, panels and timeline view. |
| `playback` | Current shot, transport transitions, marks, active range handle paused playhead, paused mixer readings and held output overload flags. Normal frame advance during playback is omitted. |
| `music` | Track, selection, fades, effective region, volume key count and curve ID, mix settings and the live A2 drag preview. |

The viewer compares snapshots roughly every 120 ms. Several changes can appear together, and a change reversed between samples can go unseen. There is no event replay. A reply can show work in progress. Use `wait` when you need a settled result, then read the relevant details again.

Before a write, you can pass the reviewed timeline's `cursor.timeline` as `if_timeline`. For a note update or resolution, read `{"op":"notes","action":"list"}` and use the individual note's `note_revision` as `if_note`. The `notes` cursor covers the entire topic.

## Review and transport

### Inspect the sequence from outside the camera

Use `view` on an open sequence. The three perspectives follow one playhead, including during playback. `camera` shows the edited picture. `canvas` shows the area around its frame. `scene` gives the observer an independent position from which to see the camera, layers and the current shot's path. The Camera inset is the Program picture sampled at the same time.

```json
{"op":"view","perspective":"canvas","timeline_mode":"shots"}
{"op":"view","perspective":"scene","observer":{"yaw_deg":48,"pitch_deg":20,"pan":[-0.05,0],"zoom":1.25}}
{"op":"view","observer":{"spread":true,"guides":true,"camera_inset":true}}
{"op":"transport","action":"play"}
{"op":"view","perspective":"camera"}
{"op":"transport","action":"pause"}
```

Drag in Canvas to pan. Drag in Scene to orbit. Shift-drag or middle-drag to pan in either view. Scroll or pinch to zoom around the pointer. Option-click a projected plane to inspect it. Repeat to cycle through overlapping plane bounds. Drag the Camera inset to reposition it or click to return to Camera. In Scene, select a track number in the World or Screen group for direct inspection. The legend shows counts when the monitor is narrow. Shift-G opens observer tools, including Front, Side and Top in Scene. Option-G toggles guides. Command-0 or the reset button restores the current observer's position. Use `{"op":"view","observer":{"reset":true}}` for the same action. Each sequence remembers its perspective, separate Canvas and Scene positions, guides, inset and timeline layout in the local workspace. Changing these values advances the viewer command revision. It leaves the timeline ID, edit history, drafts and export unchanged.

The observer accepts zoom from 0.15 to 10 and pan in fractions of the viewing rectangle from −4 to 4 along each axis. Positive pan moves the image right and down. Set `observer.inset_position` to `[x,y]` in the available monitor space from `[0,0]` at top left to `[1,1]` at bottom right. The position applies to both outside views. Scene accepts yaw in degrees, elevation from −89 to 89 degrees and `spread` to separate screen layers for inspection. Only world planes have authored depth. Screen graphics follow the taking camera. With spacing enabled, a line connects each separated plane to its original corner. The plane's `inspection_offset` is its temporary displacement in observer image fractions. Its `projection` includes that offset. World layers and V1 stay in place. For a flat source the camera represents the actual source crop and roll. A baked picture provides no geometry behind its pixels.

Scene fits the camera path and visible world surfaces over the shot before applying the observer zoom. The gold wireframe marks the taking camera, teal marks its frame, coral traces its movement and violet marks the focus plane when distinct and active. With Shift-G open, gold and coral corners show the first and last framing within the shot, including zoom-only moves. Corners coinciding with the current frame are omitted. A flat crop also has these marks in Canvas. The external view shows individual surfaces. Check the Camera inset for final grading, lens blur and the exact composite. During a dissolve Canvas shows the blended V1 picture.

Read `state.view.observer.displayed` for the sampled time, lens, camera, normalized gate corners and projected planes on the current frame. A plane's `track` starts at 1. Its `world` flag distinguishes scene geometry from screen graphics. Check `state.view.observer.frame_matches` before using the displayed geometry for the requested time and lens. It is false while a seek holds the previous sample or a prior projection is still in flight. A paused `wait` settles the latest request. At the exclusive end of a sequence the playhead stays at the end and `displayed.at_ms` is the last included millisecond.

At normal speed the player reads independent layer movies and pictures in parallel. When playback falls behind it can skip up to two overdue preview samples at a time within a shot. The monitor counts these in `state.playback_stats.skipped`. Paused seeks, frame steps, comparisons, loops and exports retain their original sampling.

### Navigate by shot

The timeline switches between `tracks` for full editing, `shots` for a row of Program pictures above the time-proportional cut and `shot` to follow the current shot. Click a card to visit its beginning or double-click to follow it. Scroll the cards while paused to browse without seeking. When a shot guide has chapter names, click a chapter on the proportional strip to jump to its first shot. Separate appearances of the same chapter stay separate. Narrow chapter cells use the first shot number. Hover on the time strip to read the shot title and position without seeking. In Shot detail the pointer shows both local and sequence times. The local ruler starts at zero. Click near a Camera or Speed diamond to land on the exact key. Scrub the ruler or another lane for continuous time. Playback crosses cuts and updates the displayed layers. A caption or piece of music spanning a cut keeps its original clock and remains a single placement.

```json
{"op":"view","timeline_mode":"shot"}
{"op":"seek","shot_id":"turn","shot_ms":200}
{"op":"media_pool","action":"shot_inputs"}
{"op":"seek","shot_ms":0}
{"op":"media_pool","action":"back"}
{"op":"view","timeline_mode":"tracks"}
```

Click the input count to follow a shot's inputs in the Media Pool beside the viewer. This leaves the time ruler and tracks in place. The panel follows cuts, including jumps, playback and scrubbing. Click a row to inspect its source and placement. The full shot browser remains available from the top Shots tab. Esc or `media_pool.back` returns to the prior pool. `state.view.storyboard.inputs_only` reports this compact layout. Opening the mixer or timeline options switches to Tracks.

Use the loop icon beside the shot number to repeat its visible interval in any perspective. Click it again or pause to stop. Existing timeline marks stay in place. Send `{"op":"transport","action":"loop_shot"}` for the current shot, or add a `shot_id` to start another one. Repeating the same request keeps the loop running. Read `state.view.shot.looping` and `state.effects.loop` for the active interval. Loops up to 1.5 seconds can reuse matching pictures within a 96 MiB replay budget. Switching back to Camera reuses the output from a cached pair. Changing the projection resumes rendering at the first affected frame.

Read `state.view.shot` for the current ID, one-based number, `start_ms`, exclusive `end_ms`, `duration_ms` and `local_ms`. The shot modes also report input and camera key counts, track numbers and placements extending across a cut. A transition belongs to the shot that dominates the blend at each instant. The incoming and outgoing sources may both contribute to the picture. `shot_ms` is an offset on the edited clock, including holds and speed changes. It must be smaller than the shot duration. Omit `shot_id` for the current shot.

Use `{"op":"view","timeline_collapsed":true}` in a sequence to keep the picture, Media Pool and Inspector above a full-length scrub bar. Read `state.view.timeline_collapsed` for the current setting. Send `false` to restore the tracks. Track zoom, the fixed playhead, audio and edit history are independent of this preference. The full-length bar always seeks, including on cuts shorter than the minimum zoom span. Opening the mixer or either timeline or playback options restores the tracks. Requests to collapse and open one of those tools together fail before applying any change. A cut comparison temporarily needs the expanded tracks.

Use `capabilities.preview_visibility` to check support for the same temporary overrides as the timeline and Inspector eyes. Read IDs with `scene.list`. Each `view` request replaces both maps on the open sequence. A value of `true` shows that input and `false` hides it. An upper placement needs both its track and its own switch on. Use `primary` for V1.

```jsonl
{"op":"view","preview_visibility":{"tracks":{"primary":false,"titles":true},"placements":{"intro-title":false}}}
{"op":"view","preview_visibility":{}}
```

Read `state.view.preview_visibility` for effective differences from the edit. Matching and removed IDs drop out automatically. Unknown IDs reject the whole request. Set `solo_tracks` separately. Solo and paired comparisons temporarily suspend the overrides. Holding the source also suspends them. The `view` cursor reports changes. With a point, `scene.sample` reports hits in the monitored composition. Stored layer switches, `composite_order`, `scene.visibility`, frame exports, movies, pins and undo still follow the edit. For an intentional change, use `scene.apply` with a primary patch, a track change or a placement surface patch. Its `hidden` field is the inverse of the preview map's visible value.

Check `capabilities.solo_tracks`. Use `{"op":"view","solo_tracks":["primary","titles"]}` to inspect V1 together with the upper track whose ID is `titles`. Read IDs with `{"op":"scene","action":"list"}`. Each call replaces the selection on the open sequence. A duplicate or unknown ID fails the request. Use `{"op":"view","solo_tracks":[]}` to exit. This affects only the monitor. Frame and movie exports, revision comparisons, nested sequences and saved visibility continue to use the authored composition.

Read `state.view.solo_tracks` for the displayed track IDs and `state.view.solo_gap` for a selection without any enabled placement here. Solo can reveal a hidden track while keeping individually hidden placements off. The selected IDs survive a reorder or a tab switch. A removed track leaves the selection. With a point, `scene.sample` reports hits on the displayed tracks and identifies them in `solo_tracks`. Its layer switches and `composite_order` still describe the edit.

Each line is one command. The viewer accepts the same operations from the CLI and a socket client.

```jsonl
{"op":"state"}
{"op":"clips","visible":true,"offset":0,"limit":50}
{"op":"filter","query":"turn","score":4,"usage":"unused","decision":"pick"}
{"op":"filter"}
{"op":"flag","segment_id":"wide","decision":"pick"}
{"op":"picks"}
{"op":"seek","segment_id":"wide","source_ms":3200}
{"op":"seek","tape_ms":900}
{"op":"seek","timecode":"00:00:01:23"}
{"op":"transport","action":"mute","muted":true}
{"op":"transport","action":"step_forward"}
{"op":"marks","action":"set","start_ms":2000,"end_ms":3400}
{"op":"marks","action":"marker","number":1,"range":true}
{"op":"reference"}
{"op":"view","source_tape":true,"filmstrips":true,"zoom":"clip"}
```

- **Clips** returns library records in pages of 100 by default, with a limit of 500. Offset starts at zero. Use `visible:true` for the filtered or preview order. In a preview each visible item includes its `shot_id` and full source bounds. Read `timeline` for retained bounds. Source descriptions and review text can contain private information.
- **Usage** is available as `used` on each clip. In a project, `project_uses` lists every placement in sequence and shot order. Each entry has `sequence_id`, `shot_id`, a one-based `shot` and a `retained` range with inclusive `start` and exclusive `end` in source milliseconds. This includes current edits in background tabs and excludes detached previews. Restoring a revision changes the working cut and updates the library. The original `used_in` array is preserved and determines usage only in standalone folders.
- **Filter** replaces the previous query. Omit fields to clear them. Usage accepts `all`, `used` and `unused`. Filter decisions accept `any`, `new`, `pick`, `maybe` and `reject`. The legacy filter value `clear` also selects unflagged clips. The separate `flag` command uses `clear` to remove a flag. `state.view.flag_counts` reports the number of clips matching each decision after search, usage and quality filters. Unreadable flags contribute only to `any`. These counts are null while viewing a sequence. Send `{"op":"filter"}` to reset all four filters. **Picks** exports all ready picks independent of filters.
- **Timecode** in a sequence uses the output frame rate in `capabilities.timecode` (30 fps, non-drop). `state.timecode` identifies the frame at `tape_ms`. Supply `timecode` alone to seek to the start of an output frame. For example, `00:00:01:23` lands at 1766 ms. With `capabilities.timecode.compact`, `"123"` also addresses that frame. Click the clock or press Enter to pause the active viewer and type HHMMSSFF with optional leading zeroes. Press Enter to seek or Esc to cancel. While `state.view.timecode_entry` is true, wait for the user to finish before changing the visible edit. The **SRC** or **Timeline source** readout shows the original timestamp at the timeline playhead.
- **Relative timecode** uses a leading sign. From 66 ms, `{"op":"seek","timecode":"+00:00:00:01"}` or `{"op":"seek","timecode":"+1"}` advances one output frame to 100 ms. This follows the sequence through speed changes and holds.
- **Source time** in Files and Clips accepts `{"op":"seek","source_time":"02:02.307"}` or `{"op":"seek","source_time":"-00:00.500"}` for half a second earlier. Hours are optional. With `capabilities.source_time.compact`, unpunctuated digits fill from the right in milliseconds. The clock uses the original recording timestamp, including in Source Tape. Supply the field alone, within the loaded recording or clip. A clip's end is exclusive. Read `state.source_time` for the display string and `state.source_ms` for the corresponding integer.
- **Viewer time entry** exposes `state.view.clock_input` while focused. The fields are `clock` (`source` or `timeline`), `text`, `valid` and `target_ms` on that clock. On a sequence with both viewers open, `source` addresses `state.source_viewer.source_ms` and `timeline` addresses `state.tape_ms`. A/B comparison retains one linked timeline clock. An invalid destination is null. Reading this state does not move the playhead. Commands that would interrupt typing are rejected.
- **Seek** pauses on a tape time or a source time. An ID alone selects the retained start. A source time alone uses the active shot. For example, `{"op":"seek","shot_id":"return","source_ms":3700}` selects one placement of a repeated clip.
- **Transport** supports `play`, `play_around`, `pause`, `mute`, `step_back`, `step_forward`, `previous`, `next`, [`previous_edit`, `next_edit`](#step-between-edit-points), [`previous_placement`, `next_placement`](#step-between-layer-placements), `previous_recording`, `next_recording`, `previous_key`, `next_key`, `previous_volume_key`, `next_volume_key`, `forward` and `reverse`. Repeating a shuttle direction increases speed. Master mute applies to source and music. During a handoff the outgoing player can be paused while `state.handoff_pending` is true. The signed `state.rate` includes queued playback. Repeating `play` preserves its speed and direction. Use `pause` to cancel it.
- **Play around** with `{"op":"transport","action":"play_around","before_ms":800,"after_ms":1200}`. Each side defaults to 2000 ms. A side may be zero. The preview must contain some playable time after clipping to the file, clip or sequence. It ignores In/Out and stays within a single recording or clip even in tape mode. In a sequence it follows output time across cuts, speed changes and holds.
- **Return position** appears in `state.play_around` as `anchor_ms` with `clock` (`source` or `timeline`) and the bounded interval `start_ms` to `end_ms` (exclusive). The playback watch reports changes. On natural completion the viewer pauses at the anchor. Pause, shuttle, step or seek to cancel the return. A repeat uses the original anchor. When inactive the field is null.
- **Recording navigation** works in Clips with either tape mode. Send `{"op":"transport","action":"next_recording"}` or `previous_recording` to pause at the first visible clip in the adjacent section. Each section contains consecutive clips linked to the same file. The operation skips filtered clips and rejects a missing neighbor without wrapping. It also works from an offline clip. Read `state.recording` for the resolved `source_file`, one-based `section`, `section_count`, `tape_range` in milliseconds, `first_clip_id` and the neighboring sections' `previous_clip_id` and `next_clip_id`. Missing neighbors are null. The playback cursor in `watch` includes these fields.
- **Marks** supports `in`, `out`, `go_in`, `go_out`, `set`, `clear`, `marker`, `previous`, `next`, `play` and `loop`. The out mark includes the displayed frame. Use **reference** for the resulting interval and selected marker.
- **Frame a recording** with `{"op":"view","source_tape":true,"zoom":"recording"}` in Clips. This frames the current section's saved ranges with a little room on either side. It leaves the playhead and clip filters unchanged. Use `zoom:"fit"` to see the whole tape again.
- **View** accepts `media_pool`, `inspector`, `cinema`, `skim`, `waveforms`, `waveform_scale` (`normal`, `double`, `quadruple`) and `zoom` (`in`, `out`, `clip`, `fit`, `toggle_fit`, `center`, `frames`). Clips also accepts `source_tape` and `filmstrips`. Files accepts `file_mode` and `file_inspector` (`clips` or `shots`). The actual panels in `state.view.visible_panels` depend on available width, cut comparison, notes and cinema mode. The library and sequence keep independent panel preferences.
- Magnify the monitor with `{"op":"view","viewer_zoom":2.5,"viewer_center":[0.7,0.4],"viewer_tools":true}`. All three fields are optional. The scale ranges from 1 (fit) to 8. The center is a normalized point in the whole picture, measured from the upper left. Fit resets it to the middle. The source and sequence views keep separate settings for this session. Playback, effects, rendered media and the tape viewport stay unchanged.
- Read those settings in `state.view`. After a rendered wait, `viewer_region` gives the visible rectangle as normalized `[left,top,right,bottom]`, excluding black bars. The requested center is constrained at picture edges for display. Saved A/B comparisons use the active pane's coordinates in split view and a shared rectangle for an [image wipe](agent-edits.md#compare-across-a-divider). The rectangle is null during skimming or two-up cut inspection.
- Set individual monitor guides with `{"op":"view","viewer_guides":{"aspect":"9:16","thirds":true,"center":true,"action_safe":true,"title_safe":false}}`. Supported aspects are `original`, `9:16`, `4:5` and `1:1`. Safety margins are 5% for action and 10% for titles, measured inside the chosen aspect. Changing the selection shows the guides until the last guide is removed. Use `{"op":"view","viewer_guides":{"enabled":false}}` to hide them while keeping the selection. Enabling an empty selection starts with thirds.
- `state.view.viewer_guides` holds that selection. `viewer_guide_region` is the centered guide area in normalized full-picture coordinates before magnification. It is null when the guides are hidden, including in Framing, which has its own grid. The overlays are local to the monitor and never appear in renders.
- Set panel widths in logical pixels with `{"op":"view","media_pool_width":345,"inspector_width":310,"notes_width":330}`. Any subset is valid. Use `0` to reset a width. The library minima are 292 for Media Pool and 240 for Inspector. Sequence minima are 200 and 250. Notes starts at 292 in both modes. All three accept up to 640. Read `capabilities.panel_widths` for the ranges. A width change alone leaves hidden panels closed.
- The three width fields in `state.view` report preferences. `state.view.panel_widths` gives the current widths of `media_pool`, `inspector`, `notes` and `viewer`. A hidden side has zero width. `notes_below` indicates a bottom panel. The viewer keeps space for transport controls, so a narrow window can temporarily compress or hide a panel. `library_columns` is the visible sequence grid column count, 1 for list or index mode and null outside the visible sequence pool. Watch `view` to follow live resizing.
- **Media Pool** shows a grid by default. Try `{"op":"view","library_scope":"in_cut","library_mode":"list","library_query":"wide"}`. The search field (⌘F) matches all terms across shot IDs in the cut, numbered sources in Clips, filenames and clip metadata. In Files, a recording matches its filename or the searchable metadata of a single linked clip. Esc or an empty query clears the search. Use `library_mode:"grid"` for thumbnails or `"index"` for the Edit Index. Switching views keeps the active shot in sight and preserves the source review filters and playhead.
- **Shots** expands the Program pool into a [shot board](storyboard.md) under the same monitor. Use `{"op":"storyboard","action":"list"}` and `{"op":"storyboard","action":"inspect","shot_id":"opening"}` to inspect the cut without moving the playhead. `media_pool.storyboard` opens the view and `media_pool.back` returns to the previous pool.
- **Program** uses `{"op":"view","library_scope":"program","library_mode":"grid","media_pool":true}` to show the current edit before monitor-only switches. The screen button sits beside **In cut** or **V1**. List and grid use the same frame. The default poster time is halfway between the shot’s dominant start (the transition midpoint for an overlap) and its exclusive dominant end. Search by shot or clip metadata, the output timecode, a track number such as `v3`, a track name, placement ID, title or animation anywhere in that interval. When the midpoint misses a layer, the pool uses the middle of the longest matching span, preferring the nearest one on a tie. Multiple required layers must be active together. Use a qualified number like `v3 12` to look for a numbered input on one track. A single match can be inspected with Shift-click outside A/B. Hidden and zero-opacity upper inputs are excluded. This describes the layers submitted for composition, including covered layers.
- **Layer inputs** use `{"op":"view","library_scope":"layers","library_query":"v2"}` and `{"op":"scene","action":"placements","pool":true}`. Composed sequences label the original `in_cut` scope **V1**. See [Inspect a composition](scene.md#review-a-frame) for point lookup, pin comparisons and shared magnification.
- **Pool results** are available through `{"op":"clips","pool":true}` with the same pagination as `clips`. Use `pool` and `visible` separately. In-cut and Program results include the original one-based `shot`, `shot_id` and `retained` source range in milliseconds (end exclusive). Program adds `program.tape_ms`, `program.source_ms`, `program.primary_active` and `program.layers` (track number, track ID and name, placement ID, label, optional animation ID, start and exclusive end in output milliseconds and `local_ms` measured from the placement start). When upper layers determine a match, `program.match` holds the matching `start_ms`, exclusive `end_ms` and `placement_ids` ordered by track number. Other matches have a null `program.match`. Use `seek.tape_ms` in Program to go to the poster, or `source_viewer.load` with the clip ID and the mapped source time to inspect V1. The Clips tab keeps the existing `all` scope and returns each saved range once.
- **Whole recordings** use `{"op":"view","library_scope":"files","library_mode":"grid"}` and `{"op":"files","action":"list","pool":true}`. The list includes files with no clips and stays independent of the Files page's sort, filter and marks. Use `files.match` for the current recording or `files.open` with `source_file` to open another. In this scope, `clips` with `pool:true` returns an error.
- **Clips from one recording** use `{"op":"view","library_source_file":"take.mov"}`, equivalent to clicking the recording's clip count. This selects Clips, clears the old pool query and lists the recording's saved ranges in source order. Read them with `{"op":"clips","pool":true}`. The filename must match a `files.list` result exactly. Include `library_query` to narrow those results. Set `library_source_file` to an empty string to remove the filter while keeping the text search. Switching to In cut or Files also removes it. Read the filter in `state.view.library_source_file`.
- **Edit Index** lists shots and non-cut transitions in timeline order. Send `{"op":"edit_index","offset":0,"limit":100}` to read the open sequence or supply `target_sequence` for a parked tab. The maximum page size is 500. Each one-based `event` is stable for that `timeline_id` across paging and filtering. The response includes `active_event`, unfiltered `event_count`, matching `total` and `events`.
- Set `{"op":"view","media_pool":true,"library_mode":"index","index_filter":"transitions","library_query":"dissolve"}` to show only matching transitions. Read `{"op":"edit_index","pool":true}` for the same filter. Search looks at both shots in a transition. Clear the filter with `index_filter:"all"` and `library_query:""`. Grid and list keep their previous `library_scope`. The `clips` request always returns clips.
- **Event timing** uses exclusive ends. A shot's `start_ms` and `end_ms` refer to source media. Every event includes `timeline_start_ms`, `timeline_end_ms`, `duration_ms` and `seek_ms`. Transition events include `alignment` and `cut_ms`. The visual midpoint `seek_ms` can differ from the cut used by music placement. Record ranges include overlapping frames, so their durations do not add up to the sequence length. Use `{"op":"seek","event":2,"if_timeline":"CURRENT_ID"}` to pause on the first instant of a shot outside the incoming overlap or at the middle of a transition. Add `inspect:true` to the event seek to open the Inspector on Transition or the shot overview. The V1 transition button uses this operation. Event seeks require a visible sequence in single view.
- **Saved edits** show both sequence and version in Clips. `{"op":"edit","action":"list"}` returns `version_sequences`, keyed by the project-wide version numbers. Use `{"op":"edit","action":"select","version":5}` to set B without starting playback or leaving Clips. A defaults to the previous save in that sequence, then the next, or stays empty. Pass an explicit `reference` version to select another pair, including different sequences. Read `selected_version`, `selected_sequence`, `reference_version` and `reference_sequence` under `state.edit`. Use `{"op":"edit","action":"compare","a":3,"b":5}` to open a comparison.
- **Compare at the playhead** with `{"op":"edit","action":"compare_timeline"}` on an open project sequence. Check `state.edit.timeline_reference` and `state.edit.timeline_reference_revision`. To pick A, pass a save number in `reference` or a revision of the open sequence in `reference_revision`. For another timeline, use `reference_sequence` with an optional `reference_revision`. The split viewer opens on B and preserves the working tab. Use `edit.changes` and `edit.locate_change` to [navigate the differences on both timelines](agent-edits.md#locate-changes-in-a-comparison). See [timeline comparison](agent-edits.md#compare-at-the-playhead) for source matching, background edits and return behavior.
- **Return from review** using `state.view.return_target.request` when available. Send that object unchanged. It names the operation for the current comparison or revision preview and guards the [destination and parked playhead](agent-edits.md#return-to-the-parked-cut). `state.view.media_pool_origin` identifies the timeline and comparison side in the pool. Both are view state.
- **Timeline zoom** accepts `{"op":"view","zoom":"frames"}` to inspect one second or `{"op":"view","viewport_span_ms":6000}` to center six seconds on the playhead. Pass one field per request. The span must be a positive integer. The viewer clamps it to the range from one second to the full tape, fitting tapes shorter than one second. Read the actual value in `state.view.viewport_span_ms`. The `capabilities` reply lists `zoom` and `min_viewport_span_ms`.
- **Return to a zoom** with `{"op":"view","zoom":"toggle_fit"}`. From a close or fixed view it fits the timeline. At full extent it restores the last detail view, centered on a new playhead if you moved it. `state.view.zoom_return` reports the saved `viewport_span_ms` and `fixed_playhead`, or null when there is no return view available. `zoom:"fit"` always fits, even on repeated requests. Send any explicit `fixed_playhead` change separately from `toggle_fit`. In Files this controls the recording ruler.
- **Pan without seeking** with `{"op":"view","viewport_start_ms":12500,"viewport_span_ms":3200}`. In a sequence or enabled Source Tape the start is in tape milliseconds. Omit the span to keep the scale. The viewer clamps the window at the end. Pass `fixed_playhead:false` to release a pinned playhead before panning. Read `state.view.viewport` and watch `view` for changes. Check `capabilities.tape_viewport_start_ms` for support. In Files this command uses the loaded recording clock. Use `{"op":"files","action":"tape_view","start_ms":12500,"span_ms":3200}` for the upper tape.
- **Inspect around a time** with `{"op":"view","viewport_center_ms":12500}`. This uses the same scale as clicking the overview. It keeps the current zoom or reuses the previous detail scale. With neither available, it starts halfway along the logarithmic zoom slider, showing about eight seconds of a one-minute timeline. To set an exact span, add `viewport_span_ms`. Use only one of `viewport_center_ms`, `viewport_start_ms` and `zoom` per request. Check `capabilities.viewport_center_ms` for support.
- **Fixed playhead** accepts `{"op":"view","fixed_playhead":true}` in a sequence. Read `state.view.fixed_playhead` (null in the library). `viewport` gives the visible interval clipped to media bounds. `viewport_span_ms` includes empty space before and after the sequence. A pinned view maps the current `tape_ms` to the center at any zoom. Fit releases the playhead unless the same request explicitly fixes it. The `view` watch topic reports zoom and paused seeks without sending a notification for every playback tick.
- **Layer track filter** accepts `{"op":"view","timeline_occupied_only":true}` in a sequence. The filter in Timeline view options lists V2 and higher tracks containing a placement in the visible time interval. `state.view.timeline_layer_rows` gives the original V numbers in top-to-bottom order, including rows reachable by scrolling. Hidden inputs still qualify. Use `timeline_occupied_only:false` to show all rows. This display preference leaves the monitor, history and export unchanged.
- **Timeline display** accepts `{"op":"view","timeline_options":true,"timeline_thumbnails":"head_tail","video_height":80,"audio_height":36}` in a sequence. The bar can stay closed while applying the other fields. Choose `filmstrip`, `head_tail` or `none`. Heights in logical pixels accept 32–128 for video and 18–72 for audio. Pass 0 for automatic sizing. The preferred heights and thumbnail mode persist with `--resume`. The same thumbnail mode applies to V1 and every additional picture track. Upper rows scale with the video height and show [timed layer inputs](scene.md#review-a-frame), including when a layer is hidden. Read the actual sizes in `state.view.track_heights` (`video`, `source_audio`, `music`). A small window can limit them and hidden source audio has height 0. These changes appear under the `view` watch topic.
- **Layer list** reports `state.view.scene_stack_expanded` when the list fills the Inspector. A thumbnail click selects the corresponding input comparison. Read `state.view.layer_comparison` for its track and `state.view.scene_inspector` for the placement at the current time. A gap keeps the track and clears the placement.
- **Scene properties** use [scene.apply](scene.md#adjust-a-pose-or-camera) for precise placement, primary and camera edits. Check `state.view.scene_properties` for the expanded Inspector. During numeric entry, `state.view.scene_input` reports the selected `id`, output `time_ms`, `field`, `text` and `valid`. Its `preview` field is `pending`, `ready`, `error` or null when there is no provisional Program image. `scene_input` returns to null after commit or cancellation. The temporary image stays out of the recipe, render plan used for export and edit history. Reads and dry runs still work against the committed scene during entry. The editor rejects writes to that view until the reviewer finishes. Edits with an explicit `target_sequence` on another open tab can continue.
- **Moving a layer** uses [move_point](scene.md#move-a-layer-in-program) in `scene.apply`. Check `capabilities.scene_move_point` for the coordinate system. When the reviewer arms the move tool, `state.view.scene_move` reports `id`, `time_ms` and `dragging`. During a drag it includes normalized `from` and `to`, proposed X and Y under `values` and the same `preview` states and write protection as numeric entry. Releasing a changed position commits one edit. Esc clears the preview and disarms the tool. A new session starts with the tool off.
- **V1 picture** accepts `{"op":"view","inspector":true,"inspector_section":"video"}`. Use [shot.patch](effects.md#fade-a-v1-shot) for opacity or fade durations on videos and photos. Use `shot.fade_to_playhead` with `track:"v1"` and `edge:"in"` or `edge:"out"` to set a boundary at the playhead. Read `state.effects.clip_video` for the committed values, `state.effects.video_drag` for a proposed drag and `state.view.video_input` for number entry.
- **V1 transitions** support `inspect`, `select`, `standard`, `align`, `set`, `set_curve`, `preview_trim`, `commit_trim` and `cancel_trim`. Check `capabilities.transition` and [transition timing](timing.md#overlap-two-shots) for units, limits and examples. Use `{"op":"transition","action":"inspect"}` for the committed edit. For a live preview, read `data.inspector.transition` from `effects.inspect`, `state.effects.transition_drag` during a drag and `state.view.transition_input` while typing. The Inspector includes `preview`, `read_only` and the pending `preview_ms` during an adjustment. A cut has one jump target. An overlap shows start, middle and end together.
- **Video curves** use `transition.select` with `show_curve:true` and `transition.set_curve` with a preset or two endpoint slopes. Read `capabilities.transition.curve` for the ranges and `state.view.transition_curve` for visibility. [Shape the video transition](timing.md#shape-the-video-transition) describes the controls, the recipe format and the two progress values.
- **Transition alignment** uses `overlap`, `start`, `center` or `end`. Read `limits_ms` and `cut_ms` from `transition.inspect`. To preserve a beat, [use clip handles](timing.md#align-a-transition-to-a-fixed-cut). For example, `{"op":"transition","action":"align","alignment":"center","fit":true,"inspect":true,"at":"end"}` centers the blend and reveals the first frame after it. `select` and writes with `inspect:true` accept `at` values from `capabilities.transition.positions`.
- **Trim for a transition** with `{"op":"transition","action":"preview_trim","alignment":"center","duration_frames":12}`. Check `state.effects.transition_trim` for the adjusted edges, timeline delta, soundtrack change and validity. Use `commit_trim` or `cancel_trim` on the active timeline. For a background plan, use `set` with `trim:true` and `dry_run:true`. See [Make room for a transition](timing.md#make-room-for-a-transition) for both workflows.
- **A1 clip gain** accepts `{"op":"view","waveforms":true,"clip_gain":true}` in a sequence. The switch is local to the window. Use [shot.patch](effects.md#adjust-a1-clip-gain) to change a placement's gain, balance, mute or [clip fades](effects.md#fade-an-a1-clip), including their [curves](effects.md#shape-a-fade). Use `shot.fade_to_playhead` with `edge` set to `in` or `out` to align a fade to the sequence cursor. Open the Audio Inspector with `{"op":"view","inspector":true,"inspector_section":"audio"}` even if waveforms are hidden. `effects.inspect` reports the selected input and any pending adjustment in `data.inspector.audio`. `state.view.audio_input` tracks numeric entry.
- **Mixer** accepts `{"op":"view","mixer":true}` on a sequence. Read `state.mixer` for A1, A2 and Main faders, stereo sample peaks and overloads. Reset the held readings with `{"op":"view","reset_mixer_peaks":true}`. See [track settings and meter fields](effects.md#balance-tracks-and-read-stereo-peaks).
- **Music volume** accepts `{"op":"view","volume_curve":true}` to expand the A2 lane and show its keyframes. This setting changes the window and leaves sequence history intact.
- **Tracks** in the sequence viewer share the timeline ruler. V1 opens the shot overview, A1 opens the Audio Inspector and A2 toggles the music hits. Click Camera or Speed to open that Inspector section at the playhead. Sequences with scene camera keys label the shot control **V1 cam** and add a **Scene** row for the shared camera. The Curves button and `{"op":"view","curves":false}` collapse the motion lanes without changing playback, the recipe or the audio. Read the preference in `state.view.curves`. Hovering over a motion diamond updates `state.view.hovered_key` and the `view` watch cursor. It reports `shot_id`, `inspector_section`, `key_index`, `tape_ms` and the formatted `value`, or null away from a diamond. Clicking a shot key uses the same target as a key seek with `inspect:true`. Dragging scrubs continuously.
- **Scene camera** diamonds use sequence time. Hover reports `inspector_section:"scene_camera"` and a null `shot_id`. Select the camera in Layers or click a scene diamond, then use `{"op":"transport","action":"next_key"}` or `previous_key` with no section argument. Author camera keys through [scene edits](scene.md). Hover over grouped keys for `group` with `count`, `start_ms` and `end_ms`. Click the adjacent count to zoom to the group when there is space to expand it.
- `state.view.monitor_sections` lists the Inspector shortcuts currently available above the sequence viewer. An overlap offers `transition`. Other frames offer `camera`, `speed` or both when space allows. A small viewer may have none. Use `{"op":"view","inspector":true,"inspector_section":"speed"}` to inspect any supported section regardless of available space. The `view` watch cursor follows these changes.
- In a sequence use `{"op":"view","library_scope":"in_cut","inspector":true,"inspector_section":"camera"}`. `capabilities.library_scopes` lists `in_cut`, `program`, `all`, `files` and `layers`. The Inspector overview shows the source and timeline intervals also returned as `inspector.retained` and `inspector.output` by `effects.inspect`, each with an exclusive end in milliseconds. The Inspector accepts `overview`, `video`, `audio`, `camera`, `speed`, `color`, `filters`, `look`, `transition` and `history`. Include a one-based `key_index` to scroll to a row while keeping the playhead fixed. After a visible draw, `state.view.first_visible_key` includes a partially visible top row. It is null when no key rows are visible.
- Read `{"op":"effects","action":"keys","shot_id":"turn","inspector_section":"camera","target_sequence":"edit-1"}` to find the retained keys on a specific placement without changing the active view. The required section can be `camera`, `speed`, `color` or `filters`. Omit `target_sequence` for the visible sequence. The response includes the sequence and timeline IDs, the shot's output range, `keys_ms` in sequence time after retiming and `key_navigation` relative to that sequence's playhead at `time_ms`. An empty list has null navigation. Use the returned `timeline_id` as `if_timeline` for a later seek in the visible sequence.
- Use `{"op":"seek","inspector_section":"camera","key_index":3,"shot_id":"turn","inspect":true}` to pause at a key. The index starts at one (`capabilities.seek_key_base`), counts the retained keys in time order and is independent of timeline zoom. Omit `inspector_section` to keep the selected section. Omit `shot_id` to use the current input. Only `camera`, `speed`, `color` and `filters` accept a shot ID. For `transition` and `look`, the index refers to the current Inspector list. Set `inspect:true` to open the panel. A key seek accepts `if_timeline` and requires a visible sequence in single view.
- `{"op":"transport","action":"previous_key"}` and `next_key` pause on the strictly earlier or later key in the selected section. Add `"inspector_section":"speed"` to step through another section on the current shot. A successful jump selects that section and keeps the panel open or folded as before. This also works when the motion tracks are hidden. Equal times are skipped. No matching key returns an error without moving the playhead. `effects.inspect` returns `key_navigation` for that section, or null without keys. Its one-based `current_index` identifies the last key at or before the playhead. `exact_index` is null between keys. When several keys coincide, both indices prefer the last one. `previous_ms` and `next_ms` are nullable and `seek_ms` lists the target for each row. A key jump locks the input if the current viewer mode would select another shot during a transition. Framing keeps its guides. Program switches to the matching source in that case. A plain `seek.tape_ms` keeps the current mode. Stored `keys_ms` can contain the exclusive shot end. The corresponding local target stays just inside the shot. Transition edges and global keys can cross cuts.
- `{"op":"effects","action":"inspect"}` returns the selected shot, current timing, section values, output key times, version, and session undo groups in reverse order. Values are formatted for review. Use `sample` for numeric layers and `list` for stored settings. `watch` reports panel and key list changes under `view`.
- **Cut** accepts `compare`, `select`, `step`, `apply`, `reset`, `single`, `original`, `play`, `previous`, `next` and `pair`. Compare defaults to the nearest cut. Select and step take `side` set to `outgoing` or `incoming`. Step requires a boolean `forward`. Use `state.cut` for the active pane and both frame intervals. Pair plays corresponding cuts across A/B versions.

## Review notes

```jsonl
{"op":"notes","action":"add","text":"Hold until the next downbeat."}
{"op":"wait"}
{"op":"notes","action":"list"}
{"op":"notes","action":"jump","id":"NOTE_ID"}
{"op":"notes","action":"original","id":"NOTE_ID"}
{"op":"history","action":"resume","sequence_id":"main"}
{"op":"notes","action":"previous"}
{"op":"notes","action":"next"}
{"op":"notes","action":"update","id":"NOTE_ID","if_note":"REVISION_FROM_LIST","text":"Keep the last two frames."}
{"op":"wait"}
{"op":"notes","action":"resolve","id":"NOTE_ID","if_note":"REVISION_FROM_UPDATE","resolved":true}
{"op":"wait"}
{"op":"notes","action":"panel","open":true,"all_versions":true,"resolved":false}
{"op":"notes","action":"export"}
```

Add pauses on the current frame. In cut comparison it captures the selected side. On the effects monitor it uses the displayed shot and its mapped source time. A note inside a freeze keeps its exact timeline position while that position still shows the same source frame. Jumping between notes on either side of a dissolve selects the corresponding picture in Source and Framing. Program keeps the blended picture. Use the ID from the add response or list. Resolve with `false` to reopen. List includes all local notes, `on_tape`, and the original and current sequence and shot IDs. Export shares open notes in the current filter with both placements. The clipboard is untouched.

Notes on a named sequence follow the same shot through reorders and trims. Removing that shot or trimming away the frame keeps the note off the timeline even if another shot contains the frame. Named sequences have separate notes. With `all_versions` enabled, source and legacy notes appear only when a single placement contains the frame. Jump rejects missing or ambiguous frames.

The panel groups unavailable notes under **Off cut** in the owning sequence, even if the checkpoint changed. The Open and Done tab totals include these notes. The transport arrows, timeline markers and export use only mapped frames. **All versions +N** reveals additional notes that still match a frame but belong to a different version or scope.

- `state.notes.open_count` and `done_count` count mapped notes in the current filter. Add `off_cut_open_count` or `off_cut_done_count` for the corresponding panel total. `filtered_open_count` and `filtered_done_count` count additional mapped notes hidden by the version filter.
- `notes.list` sets `filtered_out` on a mapped note hidden by that filter. `off_cut_reason` can be `shot_removed`, `source_replaced`, `frame_trimmed`, `ambiguous` or `unmapped`. It is null on mapped frames and outside the owning sequence.
- For embedded notes, `original_revision` and `original_actor` come from the first annotation event. Updating, resolving or reopening the note preserves that origin. Source notes and older imports can have a null revision.
- Open the owning sequence and leave A/B before using `notes.original`. The History button on a note and the body of an off-cut note do the same thing. They preview the recorded revision, check the original shot and frame, and select the note. Missing or mismatched links leave the current view intact. The response includes `id`, `revision` and `tape_ms`. Use **Return to r…** or `history.resume` with that sequence ID to recover the working tab, including its marks, undo history and edits made in the meantime. Use `target_sequence` for concurrent work on the head.

### Points on layers

Pause a sequence with embedded history in Program and wait for a rendered frame. Use normalized picture coordinates from the top left, independent of window size or viewer zoom.

```jsonl
{"op":"scene","action":"sample","point":[0.75,0.25]}
{"op":"notes","action":"add","text":"Check this corner.","point":[0.75,0.25],"placement_id":"inset"}
{"op":"wait","rendered":true}
{"op":"notes","action":"list"}
```

Choose an ID from the sampled hits, including `primary` for V1. Omitting `placement_id` uses the frontmost hit. A missing hit, an unavailable alpha mask or an ID that does not cover the point rejects the write. Omitting both fields always creates an ordinary frame note, independent of any picker selection.

- `notes.list` returns `original_point` with the placement ID, label, one-based track number, Program point, normalized input coordinates (`uv`) and optional input time in milliseconds. `current_point` reports the projected point and track number on this cut. Both are null for ordinary notes.
- `notes.jump` selects that input and shows the point on the paused Program frame. `state.notes.marker` is the active ring and `writing_point` identifies an attachment in the composer. `notes.export` includes `placement_id` and `program_point` on mapped point notes.
- Use `{"op":"notes","action":"inspect","id":"note-id"}` to open the layer inspector at an attached point. Read `state.notes.inspecting_id`, `state.view.scene_inspector` and `state.view.viewer_region`. The temporary view stays still during a move. `notes.inspect` leaves the edit history untouched and rejects whole-frame notes, missing points and A/B sessions. Use `notes.jump` to reopen the list at the current projection of that point. Use `notes.original` for the original revision.
- A missing point can have an `off_cut_reason` of `layer_removed`, `layer_hidden`, `layer_source_changed`, `layer_time_changed`, `point_clipped` or `unreadable_point`. Use `notes.original` to see a valid attachment at its original revision. A damaged attachment retains its comment without being assigned to another input.

### Navigate and update notes

`previous` and `next` follow the panel's filter, using open notes when the panel is closed. They visit notes at the same frame in list order once one is selected. They return the selected ID and reject a missing neighbor without wrapping. Read `state.notes.selected_id` to follow the highlighted note.

When collaborating, pass the note's `note_revision` as `if_note` on update or resolve. The guard is optional for backward compatibility. It checks the saved text, resolution status, ID and original frame, independently of timeline placement. A mismatch rejects the request. Re-read the note and decide whether the change still makes sense.

Add, update and resolve return the proposed `data.note_revision`. Wait for the write to finish and check `state.notes.error` before using that value. Substitute the actual revision strings in the examples above.

## Test the native workflow

Run `cargo test` for model and socket tests. The macOS integration suite generates silent footage with FFmpeg and libx264. Set `CLIP_REVIEW_FFMPEG` if FFmpeg is outside the executable search path. Use one test thread to bound concurrent decoders and GPU work.

```sh
cargo test --features visual-tests --test agent_live -- --include-ignored --test-threads=1
```

The test harness always launches the native viewer with `--offscreen`. That option requires a private agent socket. The process runs without a Dock icon or visible window, keeps local audio outputs silent and ignores requests to bring the window forward. In offscreen mode native players disable audio tracks before their first seek. Soundtracks still decode and the monitor checks the rendered mix without starting the hardware output queue. Logical mute, mix settings and exported audio are unchanged. These checks do not measure audible output or hardware synchronization. With `--resume`, an offscreen viewer can read an existing session without overwriting it. Edits still write to disk. Use temporary media and an isolated project copy.

For a visual check, start a dedicated offscreen viewer in one terminal. Substitute your test clip and media folders.

```sh
cargo build --features visual-tests
mkdir -m 700 ./test-control
./target/debug/clip-review --offscreen --agent-socket ./test-control/viewer.sock --clips-dir ./test-clips --source-dir ./test-media
```

Send commands to the private test socket from a second terminal. Check that `state.offscreen` is true and both `window_visible` and `window_active` are false.

```sh
./target/debug/clip-review agent --socket ./test-control/viewer.sock '{"op":"wait","rendered":true}'
./target/debug/clip-review agent --socket ./test-control/viewer.sock '{"op":"window_frame"}'
```

In offscreen mode a rendered wait draws a GPUI scene on demand without displaying it. This is the default for `wait`. Use `rendered:false` for model-only checks. The `visual-tests` feature adds `window_frame`, which returns a PNG filename under the clip folder’s `.clip-review/ui-checks/`. Keep these files local. For a paused offscreen capture, the viewer draws for up to two seconds to load thumbnails and waveforms. Use `{"op":"window_frame","wait_previews":false}` to capture the next draw during thumbnail or waveform loading. If `data.previews_pending` is true, request another frame for a complete strip. To check a narrow placement under the playhead, send `test_monitor` with `control` set to `hover-v1-shot`, `hover-scene-track-first`, `hover-scene-track-second` or `hover-scene-track-last` for V1, V2, V3 or the highest video track. Allow the native tooltip delay before the next capture. These gestures are available only in the offscreen test viewer. The scene includes processed frames and viewer overlays. For a paused native player, the offscreen capture decodes a still from the loaded video asset at the playhead. This checks source framing and layout. It does not capture the separate AVPlayer surface during live playback.

To test a rendered handle, set marks, wait for the scene and send `{"op":"marks","action":"test_drag","edge":"in","delta_px":60,"cancel":true}`. This test action requires `visual-tests` and a hidden, inactive offscreen viewer. It dispatches a drag from the measured handle inside GPUI, optionally presses Esc before release and leaves system input alone. Wait again before checking the result.

With `visual-tests` in a settled offscreen window, `{"op":"source_tape","action":"test_pointer","anchor":0.7}` moves over the upper filmstrip. The anchor is in the half-open interval from zero to one. Add `"click":true` to seek or omit the anchor to leave the strip. Use `files.test_click` with row one and `open_tape_skim` or `end_tape_skim` to exercise the pinned preview controls.

In a paused offscreen sequence, use `{"op":"test_monitor","control":"studio-framing"}` to click a measured monitor tab. Other controls include `studio-program`, `studio-source`, `studio-a`, `studio-b`, `studio-transition`, `studio-camera`, `studio-speed` and `key-g`. With playback settings open, use `preload-indicators` to toggle the frame marks. In Files and Clips, use `previous-clip` and `next-clip` to exercise both navigation buttons. Use `source-grip-in`, `source-grip-out`, `record-grip-in` or `record-grip-out` with `drag_px` on a mini ruler. Prefix the control with `cancel-` to test Escape. For unequal four-point ranges use `match-source-in`, `match-source-out`, `match-timeline-in` or `match-timeline-out`. Send `{"op":"test_monitor","control":"hold-source","down":true}` and then repeat with `false` to exercise the eye button. Use `key-b` with the same booleans for the keyboard. These events stay inside the hidden GPUI scene. Wait for a rendered frame between gestures.

With an attached A2 track, send `{"op":"test_monitor","control":"music-move","drag_px":-40}` to drag from the center of the visible name strip. Add `"down":true` to hold the preview, read `state.music.drag`, then send `{"op":"test_monitor","control":"music-move","down":false}` to release or `key-escape` to cancel. The `cancel-music-move` control exercises a drag and Escape in one call.

Use `music-trim-in`, `music-trim-out`, `music-fade-in` and `music-fade-out` with the same drag and release sequence. Keep the relevant handle visible and use the same control name for release. The `reset-` prefix exercises a double-click on one handle. Use `music-clear-clip` to click the combined reset button once a trim or fade is present.

Use `test_monitor` with `clip-gain` to expand A1. The gutter offers `clip-mute` and `clip-gain-reset` at the playhead. To exercise an individual line, send `{"op":"test_volume","shot_id":"turn","dy":12,"hold":true}` with the target waveform visible. Use `test_monitor` with `clip-gain-line` and `down:false` to release, or `key-escape` to cancel. Send `{"op":"test_volume","shot_id":"turn","toggle_mute":true}` to click the shot's own volume badge. Use `double:true` in place of `toggle_mute` to reset just the gain.

To drag a fade midpoint, send `{"op":"test_volume","shot_id":"turn","curve":"in","dy":-12,"hold":true}` and release with `{"op":"test_monitor","control":"clip-curve-in","down":false}`. Use `curve:"out"` with `clip-curve-out` for the other end. Test the Inspector with `audio-curve-in-value`, `audio-curve-out-value`, `reset-audio-curve-in` and `reset-audio-curve-out`. On A2 use `test_monitor` with `music-curve-in` or `music-curve-out` and a vertical `drag_px`. Prefix either name with `reset-` to double-click. The waveform must show the midpoint with room for the control. If a key coincides, collapse the A2 volume curve first.

For an A1 fade drag, send `{"op":"test_volume","shot_id":"turn","fade":"in","dx":60,"hold":true}`. Use `fade:"out"` with a negative distance for the right handle. The visible waveform must have room for both controls. Set `alt:true` for free movement. Release with `{"op":"test_monitor","control":"clip-fade-in","down":false}` or `clip-fade-out`. Use `key-escape` to cancel. A double-click with no movement clears the selected fade.

Use `test_monitor` with `music-curve` to expand A2, then `music-key` at the playhead, `music-duck` over timeline marks or `music-clear-volume` to exercise the track controls. Use `music-key-back` and `music-key-next` to visit the previous or next retained key. The following commands drag a point in the visible A2 region. Set `alt` to insert a new key and `double` alone to remove an existing key. Omit `hold` for automatic release. For a held drag, check `state.music.drag`, then release with `music-volume` or cancel with `key-escape`.

```jsonl
{"op":"test_volume","tape_ms":650,"dx":-12,"dy":5,"alt":true,"hold":true}
{"op":"test_monitor","control":"music-volume","down":false}
```

On an offscreen project timeline, use `test_monitor` with `compare-timeline` for the toolbar or `compare-revision` for the default reference row in Changes. `compare-parent` and `strip-compare-parent` click the direct parent in Changes and the History strip respectively. Use `key-compare-timeline` for Shift-V, `key-edit-active` for E and `back-to-review` for the return button. In A/B, `inspect-changes` opens the comparison table and `inspect-overview` returns to the shot.

In A/B, `pair-list` opens the change list from the toolbar. `pair-changes` opens it from the Inspector. Scroll with `pair-scroll-down` and `pair-scroll-up`. Use `pair-change-a` and `pair-change-b` on the first group and `pair-frames` to return to frame values. `pair-here-a` and `pair-here-b` jump to the displayed group. `pair-change-time` and `pair-here-time` compare by elapsed time when available. `pair-previous` and `pair-next` step between change times.

In a paused A/B comparison, `test_monitor` can click `version-layout`, `wipe-vertical`, `wipe-horizontal`, `wipe-reverse`, `wipe-reset`, `wipe-side-a` and `wipe-side-b`. Use `key-version-layout` for D and `key-version-wipe` for Shift-D. Send `{"op":"test_monitor","control":"wipe-divider","drag_px":40}` to move the divider right or down in logical pixels. Use `cancel-wipe-drag` with the same distance to press Escape before release.

In a hidden project with multiple timelines, use `test_monitor` controls `sequence-menu` and `sequence-choice` to click the picker and its highlighted row. Use `key-up`, `key-down`, `key-home`, `key-end`, `key-enter` or `key-escape` inside the menu. With the menu closed, `key-next-sequence` and `key-previous-sequence` simulate the reviewer's Control-Tab shortcuts and preserve the agent's edit target.

With a shot Inspector visible, the `test_monitor` controls `inspect-camera`, `inspect-speed`, `inspect-color`, `inspect-filters`, `inspect-look` and `inspect-transition` toggle their sections. Use `inspect-changes` to open the session history and `inspect-overview` to go back. Check `state.view.inspector_section` after the click. The controls `render-still`, `render-shot` and `render-all` start real jobs in the disposable project. Wait for `render` with `"action":"status"` to report completion.

On a sequence with two or more shots, use `transition-select` on a visible hard cut, `double-transition-select` for a dissolve or `key-transition` for Command-T. The Inspector has `transition-previous`, `transition-next`, `transition-loop`, `transition-go-start`, `transition-go-middle` and `transition-go-end`. Choose a type with `transition-cut`, `transition-dissolve`, `transition-fade`, `transition-whip` or `transition-blur`. The four alignment buttons are `align-overlap`, `align-start`, `align-center` and `align-end`. Buttons marked with an amber dot open a trim preview. An alignment with insufficient room even after trimming is unavailable.

Click `transition-curve` to switch between timing and curve controls. Choose `transition-linear`, `transition-ease-in`, `transition-ease-out` or `transition-ease-in-out`. Click `transition-graph` to seek to the midpoint. Drag `transition-curve-start` or `transition-curve-end` vertically with `drag_px` and `down:true`. Positive distances move down. Read `state.effects.transition_drag.curve` and `preview_ms`, then release with `down:false` and no distance, or cancel with `key-escape`.

Click `transition-trim` for the scissors. Use `trim-align-start`, `trim-align-center` or `trim-align-end`, click `trim-frames` or `trim-ms` and enter digits with `transition:12`. The three `transition-go-*` buttons change the preview frame. Click `trim-apply` to commit or `trim-cancel` to discard. Enter and Escape have the same actions.

For a drag, send `{"op":"test_monitor","control":"transition-start","drag_px":16,"down":true}`. Read the proposed timing, then release the same control with `down:false` or cancel with `key-escape`. The right handle is `transition-end` and the Inspector slider is `transition-duration`. Only the moving edge is available for one-sided alignments. Select `transition-go-start` or `transition-go-end` first to follow that edge during a resize. Check `state.effects.transition_drag.preview_ms` against the new edge time. For number entry click `transition-frames` or `transition-ms`, type with `transition:12` and accept with `key-enter`.

Use `A1` to open clip audio or `inspect-audio` to toggle the section. Drag `audio-gain` or `audio-balance` horizontally with `drag_px`. Set `down:true` to hold, then send the same control with `down:false` and no distance to release it. Click `audio-gain-value` or `audio-balance-value`, send `audio:-6.25` or `audio:50`, and finish with `key-enter` or `key-escape`. Use `audio-fade-in-here` and `audio-fade-out-here` to place fades at the playhead. Enter integer milliseconds in `audio-fade-in-value` or `audio-fade-out-value`. Clear a fade with `reset-audio-fade-in` or `reset-audio-fade-out`. The remaining controls are `audio-mute`, `reset-audio-gain`, `reset-audio-balance` and `audio-reset`.

In a hidden sequence, use `test_monitor` with `previous-edit`, `next-edit`, `key-up` and `key-down` for V1 navigation. Use `play-reverse`, `stop-playback`, `play-forward` and `play-cut` to test playback. In a dual viewer, the left controls are `source-start`, `source-reverse`, `source-stop`, `source-play` and `source-end`. Wider viewers also show `step-back`, `step-forward`, `source-step-back` and `source-step-forward`. After starting playback, send `{"op":"wait","rendered":true}` to draw the active controls before pressing Stop in a hidden window.

With three points in a hidden dual viewer, click `toggle-preview-marks` for visibility or `preview-mark-action` for fit or adoption. Click `preview-source`, `preview-timeline` or `preview-ruler` to jump to the implied edge. Use `drag_px` and `down:true` to inspect a pending adjustment. Release with `down:false` and no distance or cancel with `key-escape`.

In a paused hidden sequence, click `timeline-snapping` or use `key-snapping` to exercise Option-N. Send `{"op":"test_monitor","control":"timeline-ruler","drag_px":-80,"down":true}` to drag from the ruler center and inspect `state.view.snap_target`. Release with `{"op":"test_monitor","control":"timeline-ruler","down":false}`. For an Option drag, start with `free-timeline-ruler` and use the same release.

In the hidden viewer, use `test_monitor` with `key-toggle-fit` for Shift-Z or click `fit-tape`, `fit-file` or `file-tape-fit` for the timeline, recording or separate File Tape. Click `tape-navigator` to inspect the midpoint of the overview or include `drag_px` for a horizontal drag starting there. A fixed playhead turns the same gesture into a scrub. Use `v1-first-handle` with `drag_px` to drag the reorder grip of the first visible shot on a fitted timeline. On a timeline with all layers hidden for one or more output ranges, use `hidden-ranges` and `shift-hidden-ranges` for the next and previous ranges. Click `playhead`, `show-file-time` or `file-tape-center` to recenter the corresponding ruler when zoomed.

With `visual-tests` and a paused, settled offscreen sequence, use `{"op":"test_motion_key","shot_id":"turn","inspector_section":"camera","key_index":3}` to click a visible Camera or Speed diamond. Use `hover_only:true` to move the pointer or `drag_px:48` for a horizontal drag. Hidden and grouped keys without their own marker are rejected.

Use `{"op":"test_motion_key","inspector_section":"scene_camera","key_index":2}` to click a visible scene camera key. Omit `shot_id`. The `test_monitor` controls `scene-camera-track`, `scene-camera-key-back`, `scene-camera-key-next` and `scene-camera-group` exercise the heading, arrows and count. Use `key-previous-key` or `key-next-key` for the keyboard equivalents. Open `timeline-options` to reach `timeline-occupied-only`. In an empty filtered interval use `show-all-layer-tracks`.

The `test_monitor` controls `camera-key-back`, `camera-key-next`, `speed-key-back` and `speed-key-next` exercise enabled track buttons. Use `camera-track` or `speed-track` to open the corresponding Inspector section.

With `test_monitor`, click `source-clock` in Files, Clips or the left source viewer. Use `program-clock` for a sequence. `key-enter` starts time entry in the active viewer. Clicking the other clock discards the pending value and switches targets. Send `clock:+500` to type a signed value into the focused field. Test input is limited to digits, separators and signs. Use `key-enter`, `key-backspace` and `key-escape` for editing. These actions never access the system clipboard.

With `test_monitor`, click `sequence-frame-rate` on the timeline or `preview-rate` during effects playback. In a hidden viewer send `{"op":"wait","rendered":true}` first to measure live controls, then use a regular click. Use `playback-auto`, `playback-full`, `playback-half`, `playback-quarter` and `close-playback-options` in the settings bar. After pausing a measured run, click `seek-playback-gap` to inspect the largest interval.

Use `play-around` with `test_monitor` for the transport button. Use `key-around` and `key-alt-around` for `/` and `Option-/` in a paused viewer. A marked source uses `/` to play its selection once. `Option-/` always previews around the playhead.

On a paused offscreen sequence, use `test_monitor` with `pool-program`, `in-cut`, `pool-layers`, `all-sources` or `pool-files` to exercise Media Pool tabs. In the Files scope, `{"op":"files","action":"test_click","button":"pool_clips","row":1}` clicks the first result's clip count. Use `pool_recording` for its thumbnail. The `clear-pool-recording` monitor control removes the recording filter.

Use `studio-readout`, `shift-studio-readout`, `shift-studio-a`, `shift-studio-b`, `key-find-source`, `pool-destination` and `pool-back` with `test_monitor` to exercise source lookup and return.

Use `{"op":"media_pool","action":"test_menu","shot_id":"turn"}` for a secondary click on a visible V1 cell. With the menu open, add `dismiss:true` for a primary click over a different cell. The `test_monitor` controls `find-pool-clip`, `find-pool-recording`, `key-up`, `key-down`, `key-enter` and `key-escape` exercise the menu actions and keyboard navigation.

In the same test scene use `{"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5}` to move across a rendered thumbnail. Rows count filtered results starting at one. Omit `anchor` to leave the picture or set `open:true` with an anchor to Shift-click. For an ordinary or Option-click, pass `click:"select"` or `click:"source"` with an anchor and omit `open`. Use `test_monitor` with `pool-skim`, `key-s`, `key-escape`, `open-pool-skim` and `end-pool-skim` to exercise the toggle, keyboard and pinned preview buttons.

With `test_monitor`, use `dual-viewer`, `match-source-viewer`, `key-dual-viewer` and `key-match-viewer` to toggle or match the source. Use `source-ruler` or `record-ruler` with `drag_px` for a scrub. Source controls include `source-play`, `source-step-back`, `source-step-forward`, `source-in`, `source-out`, `source-clear`, `source-play-range`, `source-loop` and `source-mute`. A pinned preview exposes `load-source-skim` and `dismiss-source-skim`.

Drag `jog` or `source-jog` with `drag_px` in a hidden viewer. Four logical pixels move one frame. Use `down:true` to hold, repeat with another signed displacement from the last pointer location, then send `down:false` without a distance to release. Use `key-escape` to restore the original time during a hold. The single-call variants `cancel-jog` and `cancel-source-jog` drag and then cancel.

Use `reverse-match` or `key-reverse-match` for Option-D. Use `mark-source-match` or, with Source focused, `key-mark-match` for Shift-X. With multiple matches, move the highlight using `key-up`, `key-down`, `key-home` or `key-end`. Click `source-match-choice` or press `key-enter` to choose. Use `key-escape` to dismiss.

For picture magnification, click `source-zoom` or `timeline-zoom` to open tools for that pane. The strip exposes `viewer-in`, `viewer-out`, `viewer-fit` and `viewer-markers`, plus `viewer-2x`, `viewer-4x` and `viewer-8x` when wide. Use `key-viewer-tools`, `key-viewer-guides`, `key-viewer-fit` or `key-viewer-markers` to target the focused picture. On a settled offscreen sequence, `scroll-source-picture`, `pinch-source-picture`, `scroll-primary-picture` and `pinch-primary-picture` zoom toward an off-center point. Drag a magnified `source-picture` or `primary-picture` with `drag_px`. Use `cancel-source-pan` or `cancel-primary-pan` with the same distance to press Escape before releasing.

In the same scene, click `focus-source` or `focus-timeline` or send `key-switch-viewer` for Q. Use `key-compare-cut` for Shift-Q. Check the focused side with `key-space`, `key-left`, `key-right`, `key-reverse`, `key-stop`, `key-forward`, the mark shortcuts and `key-loop`. In a disposable fixture, `key-delete` and `key-move-left` can verify that source focus protects the edit.

In a settled offscreen thumbnail grid, send `{"op":"test_grid_slider","start":0.4,"end":1.0}` to drag the rendered slider to the largest thumbnail. Fractions run from 0 to 1. Omit `end` to click, or pass `reset:true` without `end` for a double-click. This requires `visual-tests`.

Use `files.test_click` with `button:"sort_menu"` or `"reveal_file"` and row one to click the sort or locator icon. For `"sort_option"` and `"sort_column"`, use the one-based position in `capabilities.file_sort_by`. Only rendered targets accept clicks.

For File Tape, click its toolbar icon with `{"op":"files","action":"test_click","button":"file_tape","row":1}`. Use `{"op":"files","action":"test_tape_pointer","anchor":0.75}` for a hover, include `"click":true` to seek or omit the anchor to leave the strip. Use `{"op":"files","action":"test_click","button":"frame_file","row":3}` for the third filtered row in either layout.

Test the recording ruler with `{"op":"files","action":"test_ruler","anchor":0.25,"pinch":0.5}` or `{"op":"files","action":"test_ruler","anchor":0.25,"pixels":120,"alt":true}`. Add `"file_tape":true` to target the upper ruler. The anchor is a fraction of the measured strip width. Omit `alt` to pan. These events are likewise restricted to a settled offscreen test scene.

Use `files.test_click` with `button:"marker_pin"` and the one-based recording marker number at the start of a visible group. Add `"shift":true` to reveal the target. Use `"file_marker"` or `"marker_range"` with a visible marker number for the row and its range action. Use row one for `"toggle_markers"`, `"marker_tab"`, `"previous_marker"` and `"next_marker"`. While Files is paused, `test_monitor` accepts `file-marker-search`, `key-enter`, `key-escape`, `key-marker-back` and `key-marker-next`.

Use `{"op":"files","action":"test_click","button":"usage","row":1}` to click a visible recording's shot count in the filtered list or grid. Use `button:"locate_shot"` for the source button in the Shots list. Use `button:"frame_recording"` with a one-based section number to click its visible band below the Source Tape. Other rows start at one in display order. These test actions use measured button positions in a settled hidden viewer with `visual-tests` enabled.

Stop the test process when finished.
