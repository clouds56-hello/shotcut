# Reviewing shots in a sequence

## Follow the cut during playback

Use the three controls at the left of the timeline to switch layouts. **Tracks** keeps the editing lanes. **Shots** shows a row of finished pictures with shot numbers, durations and input counts. The strip below uses the real running time. A chapter name there takes you to its first shot. Short chapter cells show the first shot number when the name does not fit. Hover on the time strip to identify a short shot without moving the playhead. Scroll the cards while paused to browse, click to seek, or double-click to open **Shot detail**.

The detail ruler starts at zero for each shot. Look across the same time on the source strip, layer rows, camera keys and sound. Hover to see local time and sequence time together. Click a camera or speed diamond to land on its key. Play through a cut and the lanes follow the next shot. Use the loop icon beside the shot number to repeat a single shot while inspecting the camera. Click again to stop. The loop leaves any existing In and Out points in place. Captions, layers and music that span cuts continue from their original positions. The input count above the ruler opens the current shot's source list alongside the timeline.

Above the viewer, **Camera** shows the finished picture. **Canvas** reveals the area around the frame. **Scene** shows the camera and the placement of the scene's layers. Drag to orbit, Shift-drag to pan or scroll to zoom. Press Shift-G to inspect the taking camera and the framing at both ends of the shot. The teal frame follows playback. The gold and coral corners show where framing starts and ends. Use the stacked layers icon in Scene to fan out overlapping screen graphics. A line points to each original position. Select the V number above the scene to inspect its source. Drag the small Camera picture to move it out of the way. Click it to return to the output. The [observer controls](agent.md#inspect-the-sequence-from-outside-the-camera) change only the local view. They leave the cut, its history and any existing draft alone.

## Browse all shots

Choose **Shots** in the top bar. The pictures below the monitor follow the current cut. Select a picture to seek, then choose an input on the left to find a frame where it is enabled. The bars span the shot, so a layer near the end can be found even when it is missing from the poster. The mesh button opens the placed animation. Folder buttons reveal linked files. A missing file leaves the picture and the rest of the inputs available.

The timeline keeps the track name beside its V number. At editing zoom, each current or selected strip shows the input name over its pictures. The V1 handle and time display use the shot title when one is available. Hover a strip to read the full name and placement, or a V1 handle to find the shot ID. Short strips leave the picture clear until you hover. Choose labels only in timeline display to read neighboring names without thumbnails.

Each row on the left shows the input before scene transforms. The thumbnail samples the longest enabled interval inside this shot. For a disabled input it samples the middle of the overlap. A V1 dissolve can have two numbered source shots with independent clocks. The small pictures of upper layers enlarge the artwork within transparent margins. Hover to see its framing, the full name and the sample time. A checkerboard icon means the sampled frame is transparent. A crossed picture means that the frame could not be read.

Click to inspect the input at the playhead when it is enabled there. Otherwise the viewer seeks to the picture time. **Option-click** always seeks to the pictured instant. These actions leave the cut, visibility and edit history unchanged.

Click the pulse on an input row or **Shift-click** its thumbnail to [check brief changes](scene.md) alongside Program. The check keeps the current frame inside the placement, even when a visibility switch is off. Outside it, the check moves to the pictured instant. On V1 the pulse follows the dominant shot and includes the blend before upper layers. Static overlays do not have a pulse. Hover the gold count to compare neighboring frames. Click it to visit the next change or Shift-click to go back. Press **Esc** or click the active pulse to return to the same shot list and filters.

To trace a detail in the main picture, **Option-click in Program** to pick a layer. If it is animated, press **Option-Y** or choose its highlighted mesh button to [inspect the picked part](mesh.md#inspect-a-placed-animation). For a moving input, press **Option-C** to check it. Press **Esc** to return. If you stayed at the picked frame, **Option-Y** can still open that part. Repeated clicks in Program cycle through overlapping inputs. The same gesture on a thumbnail still seeks to its picture time.

Use **Chapters**, the input filter and **⌘F** together. Try a shot number such as `#12`, a title, an input label, a clip name or a placement ID. Use the reset button to clear the filters. The comparison button appears for sequences with a reference. It uses timeline time, which is useful when both versions follow the same soundtrack. **Esc** leaves the comparison at the original shot. Close Shots to return to the previous pool. Resuming the project restores the shot search, filters and previous pool.

Shot pictures use the same compositor as the paused monitor. The viewer can read finished pictures while it renders missing ones. It chooses the next pictures from the visible rows, so a fast scroll changes the priority. `.clip-review/shot-posters` in the clips directory holds up to 512 disposable pictures. Exclude this directory from backups.

## Check a shot or the filtered set

With playback paused, click the pulse beside the input count on the left to check one shot. The pulse above the grid checks **all shots matching the current search and filters**, including those below the fold. Starting a check leaves the playhead and panels alone. A shot can use the same layer as another shot. A change appears only in the shot containing its first frame.

- The grid shows completed shots. The input panel shows progress within this shot. Playback defers work. The square stops the queue for this sequence and keeps completed shots. Option-click the grid control to clear its checks. The circular arrow refreshes a finished set.
- A gold number counts brief changes in individual inputs. Two inputs may change at the same time. Click a gold badge on a shot to go straight to its next change. Click the gold number beside the grid to step through the visible results, or the one above the input rows to stay within this shot. Shift-click goes back. The order includes ties and wraps.
- A gold number on an input opens its first change. Shift-click the thumbnail to check at the playhead. Compare with Program before deciding whether to change the edit. Fast moves, a light switching off and a foreground wipe can all produce a mark.
- A muted pulse means the check is pending. An exclamation mark indicates that an input could not be sampled. A tick means all eligible inputs were checked and no brief changes were found. The check covers V1 and moving picture inputs, including disabled layers. It does not evaluate the final composite.
- Results stay with the open cut as you switch tabs. A change of picture, relink or restart discards the temporary checks. Checking never writes to sequence history.

## Read the cut without moving the viewer

```json
{"op":"project","action":"open","sequence_id":"main","background":true}
{"op":"storyboard","action":"list","target_sequence":"main","filter":"layer_video","offset":0,"limit":50}
{"op":"storyboard","action":"inspect","target_sequence":"main","shot_id":"opening"}
```

Use the sequence and shot IDs returned by the project and list calls. Omit `target_sequence` for the displayed sequence. List defaults to 100 rows and accepts up to 500. An optional `chapter` matches the whole chapter name. `total` is the result count. `counts` and `chapters` describe the whole cut. Shot numbers always refer to positions in the unfiltered cut.

- Use `all`, `video`, `layer_video` (video above V1), `animation`, `still`, `frames`, `model` (linked source model), `world` (a layer in 3D space), `light`, `text` or `sequence`. A shot can match several categories.
- `no_video` requires no direct video and no unresolved or nested input in the enabled spans. `unknown` flags shots with an unresolved or nested input and no known direct video. The counts concern picture inputs. Audio, per-pixel occlusion, creative quality and temporary preview eyes have no effect.
- Inspect includes disabled placements. Each input's `visible` array holds enabled ranges on the timeline in milliseconds, end exclusive. A placement crossing a cut can appear in both shots with different ranges. An empty array means disabled throughout this shot. `sample_ms` follows an ordinary click. `poster_ms` is the output time depicted on the input row and the destination of Option-click. Inspect also reports the track, kind, source identifiers, part or frame count where applicable, coordinate space and attached files.

## View controls

```json
{"op":"media_pool","action":"storyboard","filter":"model","chapter":"Interior"}
{"op":"view","library_query":"west wall"}
{"op":"clips","pool":true}
{"op":"media_pool","action":"back"}
```

These calls affect the current view. Read `state.view.storyboard` to check the current shot, result count and reference. The same Program pictures are available in the regular Media Pool. No guide is required for browsing, input classification or search.

## Optional project annotations

Keep captions and source links alongside the sequence entry in the project manifest. Clip Review derives shot order, input spans, previews and counts from the sequence being viewed. The guide is shared across revisions of that sequence. It does not create a timeline revision or a draft.

```json
{"op":"storyboard","action":"guide","sequence_id":"main"}
```

Merge changes into the returned guide. Use the current `guide_id` as `if_guide`. Copy each input key from `inspect.inputs[].input_id`. Reusing a source keeps its label. Replacing the source with different artwork can change the key.

```json
{
  "op": "storyboard",
  "action": "set_guide",
  "sequence_id": "main",
  "if_guide": "<current guide_id>",
  "dry_run": true,
  "guide": {
    "reference_sequence_id": "original",
    "shots": {
      "opening": {"title": "The stairwell", "chapter": "Interior", "keywords": ["sunrise"]}
    },
    "inputs": {
      "<input_id>": {
        "label": "West wall",
        "files": [{"label": "Room", "path": "art/room.blend", "role": "model"}]
      }
    }
  }
}
```

Inspect the proposed ID, then send the same request with `dry_run` set to `false`. This replaces the whole guide. Use `null` to remove it. A stale ID requires a fresh read and merge. The reference must be another sequence in the same project. Optional file roles are `model`, `artwork`, `notes` and `alternate`. Use paths relative to the project file. Each reveal checks that the target still resolves to a file inside that folder. Inspect reports `available` per link.
