# Compose a sequence

Every sequence has a 16:9 output canvas. Existing single-track edits open with a full-frame primary picture and a neutral camera. V1 continues to define the output duration, cuts, transitions, shot framing, audio and source match. A scene adds picture tracks over that clock. Hiding V1 hides its picture only. Additional layers and child sequences contribute picture only. Mix sound on A1 and A2 in the receiving sequence.

## Review a frame

Sequences with a composition open on **Layers**. A plain cut opens on the shot inspector. Use the layers icon to switch. The inspector lists the placements at the playhead from front to back. Track numbers match the timeline even when the camera changes depth order. The count excludes hidden, transparent and behind-camera surfaces. Occlusion and cropping can still hide pixels.

- **Expand the list** with the vertical arrows beside **Layers**. This gives the list the whole Inspector and keeps the timeline in place. Click a name to inspect that layer's properties, or the arrows again to restore the split. **All** lists placements throughout the sequence with their start times.
- In the current frame list, each small picture shows the paused input before placement. Its thumbnail fits the nontransparent region. Hover for the complete input and time. Click the picture to compare with Program, click another to switch inputs, or click the same picture to close the comparison. The eye still controls preview visibility. A checker indicates an empty input and a crossed image indicates unavailable media. Playback uses a comparison icon in place of the paused still.
- When the shared camera has keys, **Scene** shows them across cuts. **V1 cam** shows framing for each shot. Click the Scene label or a diamond to inspect the camera. Use the arrows or Option-Up and Option-Down to step through closely spaced keys. Click a count such as **×12** to enlarge that part of the timeline while keeping the playhead in place. If the visible interval has no camera keys, click an edge timestamp on Scene to reach the previous or next one. The Curves button hides or shows all motion rows.
- To make room among V2 and higher tracks, open Timeline view options and click the filter. The list follows the visible time interval and retains the original track numbers. A hidden picture still takes a row when its placement overlaps the interval. The filter never changes visibility or the exported picture.
- Use the picker in **Layers** to pause and inspect a picture directly in Program. Option-click for a single pick, even during playback. The player pauses, checks the clicked point against the paused frame and briefly outlines the result. Repeat at the same point to cycle through overlapping inputs. The colored outline shows the selected plane, including transparent areas. Drag to pan a magnified picture. Press Esc to leave the picker.
- In a composition the Media Pool shows **V1** for shots and **Layers** for additional placements in start order. Layer cards show a representative frame before the parent transform. Search by track number, name, input, revision, time or hidden state. Clicking a placement preserves the playhead inside it and jumps to its start otherwise. Option-click a loaded layer card to select the layer and jump to the picture on the card. Its tooltip gives the exact sequence time.
- Click a video track number to browse that track at the playhead. V1 opens the shots. Higher numbers open placements, including hidden ones. In a gap the list centers on the next placement or the last one at the end. Wide artwork uses the full list width. Click the number again or use the back arrow to restore the previous Media Pool. Clicking the adjacent layer name still inspects the closest input.
- When a layer input appears more than once, click the reuse icon next to its duration or input time in the Inspector. The Media Pool lists each placement of that input on V2 and above, including hidden layers. The selected placement keeps its own timing, pose and opacity. Choose another card to inspect it, then use Back or Esc to restore the previous list and search.
- V1 samples the midpoint of each shot in the edit, including trims and speed changes. At fit zoom, filmstrip mode loads the current shot first and then fills the row across the edit. Each video track has a budget of 128 pictures. Shots narrower than three points or beyond the overview budget can still be inspected by hovering or zooming in. A narrow V1 reorder grip shows the same picture with its drag and selection controls.
- V2 and higher show each placement's own timed input. A checkerboard marks transparency. The grid behind a layer thumbnail is lighter for dark art and darker for bright titles. It stays steady across the strip. For sparse, faint artwork the card and timeline boost contrast against the grid. Use the isolated input or its alpha view for the actual opacity. The isolated input pane keeps its own grid, black and white controls. A gap has no strip. Hidden pictures stay dimmed so you can find and restore them. A thin color line identifies the input type and small markers indicate pose keys. The track can be empty at the playhead even when other parts contain pictures.
- When a whole layer row is in a gap, the arrows at its edges go to the preceding or following input on that track. The times show their starts. The links follow the visible timeline window even when you pan away from the playhead. Hidden inputs stay hidden. An empty track has no links.
- A small clock in a filmstrip means a thumbnail is waiting. Pause playback to let the editor fill the visible strips. A crossed image means a preview could not be read. These symbols occupy time that already has a shot or placement. They never fill a gap or alter the cut.
- In **Timeline view options**, choose filmstrip for motion, head and tail to check both edges, or no thumbnails to collapse the layer rows. Adjust the video height to change their size. Zoom in for more samples on short placements. Filmstrip repeats a single cached picture across a still, static title, solid or light. Head and tail keeps one centered picture for these holds. A pinned sequence includes its own composition. Input tiles omit the parent camera, pose and effects. New samples load while paused. The selected input and the playhead come first, followed by a spread of placements across the visible timeline. On short displays, automatic height fits four upper tracks above V1. Pause and rest the pointer on a narrow placement for a larger picture of the isolated input. The tip includes the track, source, visibility, time range and layer poster time. It leaves the selected layer and playhead in place.
- Panoramic layers such as caption artwork get wider tiles once the decoder reports their dimensions. The timeline removes only the viewing margins added to fit a wide source. It keeps the entire artwork, including transparent edges. Hover for the name. A short strip uses one poster when the full placement fits in a single filmstrip tile. Head and tail still uses the two edit edges when they fit.
- A layer poster normally samples the midpoint. When it is nearly transparent, the editor tries up to eight nearby times within the visible duration of the placement. It keeps the midpoint unless another sample is substantially clearer. An upper dot on a wide or active placement locates a poster away from the midpoint. The small squares below still mark pose keys. Option-click the loaded strip to go to the poster. On shallow rows, hover for the name. Very short flashes can fall between samples. Zoom in or step frame by frame to check timing. When the dot is in view, the filmstrip uses that input frame in the one cell containing its time. Other cells keep their midpoint samples. Head and tail, playback and export keep their own timestamps.
- The first pass saves small posters for video layers, mesh animations and PNG sequences under `.clip-review/cache/layer-posters` in the clip folder. Reopening the project or moving a placement can reuse its picture. Changing the artwork, animation controls, duration or source clock produces a new entry. The editor checks the image files that can contribute to a poster and rebuilds missing or damaged entries. Timed filmstrips and export still sample their own frames. You can omit the cache from backups.
- Click a picture on the timeline or a layer row to inspect its input. Selecting a placement outside the current time goes to its start. The list icon includes other times. The list and tracks scroll independently. Across a cut, selection follows the next picture on that track. Click a track name to inspect its current picture or go to the closest picture across a gap. The arrows beside the placement range and **Option-Shift-Up** or **Option-Shift-Down** jump to the previous or next placement on that track.
- An amber line along the top of a layer marks where the last input frame is held after the source runs out. Click the frame with a pause symbol in the inspector to jump to the first such output frame. The clock reads **Held** there. The edit stays unchanged. Shorten the placement, slow down the input or loop it to change the result. This indicator skips stills, procedural artwork, loops and explicit time keys.
- Use the range buttons to jump to the start or the last millisecond of a placement. **Input** follows its own clock, including speed changes, loops and holds. Animation and image sequence counters start at one. An individual PNG or a still clip shows its placement duration instead of an input clock. A still can move using pose keys. The locator reveals a clip in the Media Pool without moving the playhead. On a direct video layer, **File** shows the absolute recording time alongside the local input clock. The recording button opens [that frame in Files](agent.md#trace-a-clip-or-recording-to-a-layer). Press **Shift-F** there to return to the layer. The source identity in `scene.sample` and `scene.placements` includes `recording_ms` for video clips. The mesh icon opens the [placed animation](mesh.md#inspect-a-placed-animation).
- Use the split icon beside an input to see it on the left and **Program** on the right. Both use the same playhead. Scroll, pinch or drag either picture to inspect both at the same magnification and center. V1 shows the edited primary picture before layers and the output look. An additional track shows its timed source before the parent transform, mask, opacity and look. Select another layer to switch the left pane. During comparison, a gap keeps the Inspector on that track with edits disabled. Use the arrows in the empty pane to jump to a neighboring placement even with the Inspector hidden. A pin preview can take you back to the previewed placement only. Outside comparison the Inspector can follow another picture through a gap. Choose **Program** or close the pair to return.
- **Option-click** the eye of a timeline track or a current placement to compare its contribution. The right pane keeps Program. The left pane shows **Without V3** when V3 is visible, or **With V3** when the track or its current placement is hidden. The comparison follows the selected track across cuts, respects transforms, effects and occlusion, and skips gaps. Option-click the same eye again to close. A plain click changes preview visibility only.
- The layers icon above the left picture switches between the isolated input and the contribution comparison. Switching or closing these previews leaves the soundtrack, saved visibility and edit history alone.
- Use the swatches above an isolated upper input to check transparency on a checkerboard, black or white. Use black to inspect highlights and white to inspect shadows and dark edges. The white circle on black shows **Alpha**. White pixels are opaque, black pixels are transparent and gray pixels are partially transparent. The matte follows the input clock before any mask or opacity on the placement. Use the contribution comparison to see the result of those settings. The choice stays with this timeline in the local session. It leaves Program, exports and edit history unchanged. A gap shows navigation arrows in place of the swatches.
- Pause on **Alpha** to see the input over time. This works for video, PNG sequences and mesh animations. Click the graph to inspect an output frame. Taller bars mean greater average opacity in the fitted picture. The graph scales to the current interval. Hover to read the input name, sampled time and percentage. The scan uses a small preview, so check very fine edges in the picture.
- Gold marks show runs of transparent frames between visible frames. Click the gold count to visit the next one, or Shift-click to go back. Both directions wrap. A disappearing object may be intentional. Check the adjacent frames and Program before changing the cut. Clear frames at the beginning or end of the interval do not count. The graph covers up to ten seconds of the placement at a time. Seek elsewhere and pause to check another interval.
- To check a flash within a moving input, click the pulse on its [Shots row](storyboard.md), press **Option-C** after picking it in Program, or click **Inspect frame changes** above the isolated picture. **Esc** closes the pair before leaving the shot list. Pause to scan. The left graph shows the average change in color or transparency from the preceding frame. It follows the V1 shot or the isolated input through speed changes, reversals and loops. On V1 it stops at each change of dominant shot. Click the pulse again to return to the title or the alpha graph.
- Hover over the graph for neighboring frames without moving the playhead. Click to visit a frame in both panes. Gold marks indicate one or two transparent frames or a detail that changes abruptly and comes back. Hover over the gold count to preview the next change. The top row shows the isolated input, the bottom row shows Program at the same times. The gold rectangle estimates where the detail changed in the input. Click the count to jump, or Shift-click for the previous change. Frames at each end of an input have no neighbors outside it. A flash of light or a quick gesture can also produce a mark. Check the pictures and Program before changing the cut. For longer disappearances, use **Alpha**.
- A child sequence shows its pinned revision and the current head or draft. Opening its tab keeps the pin. The paired screens beside the head compare a proposed replacement on the left with the pinned Program on the right. Both include the parent composition. The preview stays fixed if the child changes during review. Preview the newer revision before updating a stale comparison. A parent edit cancels the preview. The refresh button explicitly replaces the pin in one undo step. An offline source document leaves its snapshot available as long as the necessary media resolves.
- In a paused contribution, pin or side-by-side version comparison, **Same frame** applies only to the visible preview time and resolution. The Δ label gives the mean absolute difference across RGB channels on a 0–255 scale. Hover for the exact pixel count, including alpha changes. Click to frame the changed area on both sides. When changes span most of the picture, the button zooms to the 32 × 32 preview tile with the largest total channel difference. Click again to fit.
- **Shift-click** an eye to inspect one track at full size in Program. In **Solo**, click other eyes to add or remove whole tracks. A teal eye includes a track even if its saved switch is off. Individually hidden placements stay hidden. **Gap** means the selected tracks have no enabled placement at the playhead. The camera, masks, timing, final look and sound still apply. Hold **B** to check the primary source. Choose **Program**, click the close icon beside **Solo** or press **Esc** to leave. Solo follows this sequence tab and never changes the edit, output files or undo history.
- **Click an eye to preview visibility**. The timeline eyes cover entire tracks. V1 has a single shared surface, so its inspector eye also covers all shots. An upper inspector eye covers just the indicated placement. If the whole track is off, choose **Show V2** (or the displayed track number) beside the placement to reveal the track in the preview. This leaves individually hidden placements alone. For a track saved as hidden, **Reset V2** returns just that track to its saved visibility. The same controls work while the timeline is collapsed. A crossed eye marks a hidden input. A teal outline marks an override for this preview.
- **Preview only** identifies changed tracks or shows a count when space is tight. Hover over the text to check the switches. Click the close icon, choose **Program** or press **Esc** to restore the edit. A second click on the same eye restores that switch alone. The preview stays with the open tab across seeks and tab switches. Holding **B**, inspecting a comparison or using **Solo** temporarily suspends it. Clicking an eye in a comparison returns to Program and changes just that switch, keeping the other temporary settings. Exports, saved compositions, undo and the hidden-range overview still reflect the edit.
- To keep these switches in the cut, choose the pencil beside **Preview only**, then confirm with the checkmark. The whole group becomes one undo step and affects exports. **Esc** during confirmation keeps the temporary preview. A change to the scene cancels confirmation. Closing the application drops temporary visibility overrides.
- Click **All layers hidden** above Program to inspect visibility at the playhead. The message opens the layer stack and leaves all switches as they were. In A/B and wipe, the crossed eye follows each side's own time.
- Gold marks in the timeline overview locate ranges with all layers switched off. The number beside the crossed eye counts ranges across the whole sequence. Click it to seek to the first output frame of the next range. Shift-click goes back. Both directions wrap and leave the edit alone. A deliberate fade to black or a black end card can look identical to a hidden picture. Use A/B to check before changing visibility.
- The header camera selects the scene camera. The camera on a surface toggles world space. Use the diamond to add or remove a pose or camera key. The adjacent arrows or **Option-Up** and **Option-Down** move between keys. The sliders icon expands the properties and keeps the key controls above the scrolling fields. Click a number to see its full value. Type a decimal or use the arrow keys. Shift takes larger steps. A valid change appears in **Program** as an **Edit preview**. During input comparison only the right picture changes. Enter applies, Esc or a click outside cancels. A red outline means the entry is invalid and restores the committed picture. Return to Program from a source, framing or proposed pin comparison to preview an edit. **End key** identifies a key at the out point while Program shows the last visible frame.
- The history shortcut shows the affected placements and settings. When previewing an earlier revision, the panel shows layer changes from the working head to the preview. Editing a preview starts a branch.

Layer selection, expanded properties, list mode and comparison stay with the tab and can resume with the workspace. Browsing leaves edit history and [rendering](render-engine.md) unchanged. The comparison pane contributes no audio. **V1 source** and **Framing** inspect the primary shot. Documents with no spatial edits omit the scene from their stored recipe.

## Start with the API

Send one JSON object per request using the [local socket](agent.md). Use `capabilities` for supported actions, edits and source kinds. Read `scene.list` for the current scene, duration and guards. During an interactive pick, `state.view.layer_pick` reports the normalized point, time and pending status. On resolution it includes the placement ID, one-based index and hit count. An empty hit has a null ID and index. Changing the frame clears the result. See [placement navigation](agent.md#step-between-layer-placements) for moving along a track. `scene.assets` lists available animation sources and sequence heads. `scene.sample` evaluates camera, placement time, projection, depth and blur at an output time. Its `composite_order` lists surfaces submitted for drawing from back to front after visibility and near-plane tests.

Use `scene.placements` for an index of additional inputs without the full nested recipes. It returns `total` and `placements` sorted by start and track. Use a zero-based `offset` and a `limit` of 1 to 500. Active inputs report the frame at the playhead. Inactive inputs report the frame at their start. With `pool:true`, select the current Layers tab first. Without that flag, a background sequence works too.

Pass a track ID, a search, or both to filter the index before pagination. For example, `{"op":"scene","action":"placements","track":"subtitles","query":"hidden title"}` searches a single track without changing the viewer. The query uses the same rules as the Layers search box. A separate `v2` term selects V2 exactly. A plain number matches a whole number in a caption or ID. Include the separator to search a timecode, as in `00:12`. Clip names, descriptions, notes and time point descriptions are searchable. Use `pool:true` alone to read the current list with its existing filters.

Use `{"op":"scene","action":"placements","same_input_as":"logo"}` to find all direct uses of the input on the placement named `logo`, including the placement itself. Combine this with `track`, `query` or `target_sequence` for a read-only search. The match uses the clip ID, the full ordered list of PNG hashes, the animation ID with its manifest and images, or the pinned sequence ID with its revision and content ID. Playback rate, animation controls and layer settings are independent. Generated text, lights and fills have no asset to look up. The search stays in the requested sequence and skips V1 and the contents of nested sequences.

To show the list in the current viewer, send `{"op":"media_pool","action":"input_uses","placement_id":"logo"}`. The lookup follows the placement through edits and history. A revision without that placement shows an empty list. Use `{"op":"media_pool","action":"back"}` to return.

Use `scene.visibility` to scan the whole sequence without decoding frames or moving the playhead. Pass `target_sequence` for a background timeline. Each item in `ranges` contains `start_ms`, exclusive `end_ms`, `frames` and `first_frame_ms` for seeking. Only intervals containing a full-export frame are listed. The result includes `fps`, `hidden_frames`, `primary_hidden` and the edit guards. A separate range export starts at its own in point, which can land between full-export frames.

Both `scene.placements` and `scene.sample` give each placement separate `track_hidden` and `placement_hidden` flags. Their logical OR is `hidden`. Read `primary.hidden` for V1. In `scene.sample`, `all_hidden` means V1 is switched off and every other track is off, in a gap or on a hidden placement. Zero opacity, camera position and image content do not affect this flag. During A/B, `effects.inspect` reports `all_hidden` for each matched picture in `comparison.a` and `comparison.b`.

After picking in Program, `state.view.layer_pick.kind` reports the same input category as the shot board. An animation pick supports **Option-Y** to [inspect that part](mesh.md#inspect-a-placed-animation). **Shift-Y** opens the separate study list.

Pass `point:[x,y]` to `scene.sample` for `hits` from front to back with placement ID, track number and source UV. Coordinates are normalized from the top left of the full Program picture. The `texture` result uses the paused frame's decoded input dimensions and alpha at the nearest texel, before blur and grading. It includes covered layers below the first hit. The `surface` result for other times or unopened pictures uses projected surfaces, crop, mask and estimated aspect without decoding media. Treat those hits as candidates.

`primary.inputs` identifies each participating shot, clip and source time, including both sides of a transition. Each active placement has a track number, range and compact `source`. A single PNG or a still clip reports `source.still: true`. A PNG sequence keeps the `frames` kind and its input timing fields. A sequence source includes `revision`, `head`, `dirty` and `changed`. A missing child document gives a null head and change status. Animations and rendered frames include a zero-based `frame_index`, count and rate. Read `scene.list` for the full snapshot. The local selection and paired track appear under `state.view.scene_inspector` and `state.view.layer_comparison`. During a contribution comparison, `state.view.layer_contribution` reports `with`, `without` or `gap` for the left pane. It is null otherwise. During upper input comparison, `state.view.layer_background` reports the preferred `grid`, `black`, `white` or `alpha` display even while crossing a gap. It is null for other views. The same state exposes `layer_picker`, `pin_preview` and `frame_difference`. Pixel bounds use normalized left, top, right and bottom coordinates with exclusive far edges. The `effects.inspect` response includes `history` and `preview_layer_changes`.

```jsonl
{"op":"scene","action":"assets"}
{"op":"scene","action":"list"}
{"op":"scene","action":"placements","offset":0,"limit":20}
{"op":"scene","action":"visibility"}
{"op":"scene","action":"sample","time_ms":400,"point":[0.75,0.25]}
```

### Adjust a pose or camera

Use `scene.apply` with an `adjust` edit to change only the listed fields. The Inspector uses the same operation. Select `primary`, `camera` or a placement ID. Times are in output milliseconds, even on a retimed layer. A placement from 400 to 1900 ms stores a key at output 1200 ms as local 800 ms. The out point is a legal control time for the named placement. It remains exclusive for playback. If there are keys at both the last visible millisecond and the out point, the Inspector edits the first one. Use the exact output time to address either with the API.

```jsonl
{"op":"scene","action":"apply","edits":[{"action":"adjust","id":"camera","time_ms":1200,"values":{"rotation_y":1.5,"zoom":1.08},"key":true}]}
{"op":"scene","action":"apply","edits":[{"action":"adjust","id":"detail","time_ms":1200,"values":{"rotation_z":-7.625,"crop_left":0.15,"crop_right":0.85}}]}
{"op":"scene","action":"apply","edits":[{"action":"key","id":"detail","time_ms":1400,"enabled":true}]}
```

With no keys, an adjustment changes the constant value. Pass `key:true` to start animation. An animated target receives a key at that time when a value changes. All other fields come from its evaluated pose or camera. Setting a key explicitly also works at an unchanged value. Removing an absent key has no effect. Removing the last key keeps its value as the constant.

| Target | Fields |
| --- | --- |
| Both | `x`, `y`, `z`, `rotation_x`, `rotation_y`, `rotation_z` in degrees for rotation |
| Camera | `zoom`, `focus_z`, `aperture` |
| Primary or placement | `width`, `height`, `opacity`, `exposure`, `saturation`, `glow`, `blur`, `crop_left`, `crop_top`, `crop_right`, `crop_bottom` |

Read `capabilities.scene_adjust_fields` for the complete lists. Use one values object to move both edges of a crop together. The full crop must fit inside the source with positive area. Unknown fields, wrong targets, out-of-range values and invalid times reject the entire batch. Read `scene.list` for `effects_id` and send it as `if_effects` on the batch. A dry run leaves history untouched. A successful change is one undo step.

### Move a layer in Program

In Layers, select V1 or a placement and click the four-way arrow. Drag inside the gold outline in Program. In a comparison, move the picture on the right. The left side keeps showing the chosen reference. Release to apply one edit, or press Esc to discard the move and exit the tool. A click without a drag leaves playback and the edit untouched. With viewer zoom above 1×, use the middle mouse button to pan while moving layers.

Use `move_point` to place a chosen point directly. Both points are normalized within the full Program frame. The upper left is `[0,0]` and the lower right is `[1,1]`, independent of viewer zoom, pan and letterboxing. For example, to move the center of the top right picture in the four-view layout below, send this request.

```json
{"op":"scene","action":"apply","edits":[{"action":"move_point","id":"detail","time_ms":1200,"from":[0.75,0.25],"to":[0.65,0.4]}]}
```

The target is explicit. The starting point must lie inside its projected plane, including any transparent padding. Use `scene.sample` with a `point` to find the frontmost visible content first. Hidden targets, off-plane starts, invalid projections and points outside the frame reject the batch. The editor accounts for camera perspective and tilt at the grabbed point. It changes only pose X and Y and preserves depth, scale, rotation and the camera. An earlier edit in the batch can move the camera or layer before this operation.

Time and `key` follow the same rules as `adjust`. When targeting the exclusive out point, sample the last visible millisecond and compensate for interpolation into the end key. If a different key already controls that entire frame, move that visible key instead.

### Four simultaneous views

This example uses V1 for the top left picture. Replace the other three IDs with IDs from `clips`. Send the whole object in one request. Each source starts at its own in point. The bottom left runs at half speed and the bottom right loops. The primary returns to full frame at 4 seconds.

```json
{
  "op": "scene",
  "action": "apply",
  "edits": [
    {"action":"primary","patch":{"keys":[
      {"time_ms":0,"pose":{"x":0.25,"y":0.25,"width":0.5,"height":0.5}},
      {"time_ms":3999,"pose":{"x":0.25,"y":0.25,"width":0.5,"height":0.5}},
      {"time_ms":4000,"pose":{}}
    ]}},
    {"action":"track","id":"right","name":"Detail"},
    {"action":"insert","track":"right","placement":{
      "id":"detail","start_ms":0,"end_ms":4000,
      "source":{"kind":"clip","clip_id":"close"},
      "surface":{"pose":{"x":0.75,"y":0.25,"width":0.5,"height":0.5}}
    }},
    {"action":"track","id":"left","name":"Wide"},
    {"action":"insert","track":"left","placement":{
      "id":"landscape","start_ms":0,"end_ms":4000,
      "source":{"kind":"clip","clip_id":"wide"},"time":{"rate":0.5},
      "surface":{"pose":{"x":0.25,"y":0.75,"width":0.5,"height":0.5}}
    }},
    {"action":"track","id":"lower","name":"Reverse angle"},
    {"action":"insert","track":"lower","placement":{
      "id":"angle","start_ms":0,"end_ms":4000,
      "source":{"kind":"clip","clip_id":"reverse"},"time":{"repeat":true},
      "surface":{"pose":{"x":0.75,"y":0.75,"width":0.5,"height":0.5}}
    }}
  ]
}
```

Use `dry_run: true` to validate the complete batch. Supply the last `effects_id` as `if_effects`, or guard the edit with `if_timeline` or `if_revision`. A successful batch produces one undo step. A failed operation leaves the entire batch unapplied. The same commands accept `target_sequence` for a prepared background tab. Save with `{"op":"edit","action":"save"}`. A pinned source stays fixed when its original advances.

## Pin a source

```jsonl
{"op":"scene","action":"pin","sequence_id":"opening","revision":3}
{"op":"scene","action":"pin","motion_id":"walk","use_preview":true}
{"op":"scene","action":"pin","motion_id":"walk"}
```

Each request returns `data.source` and `duration_ms`. Put the whole source in a placement. Omitting `revision` captures the current branch head. The snapshot includes its own primary edit, layers and look. Its content digest detects accidental partial edits. Use another pin and a `patch` containing the entire new `source` to change revisions. If the linked sequence has advanced, the inspector offers the current revision with a refresh button. Updating the pin preserves placement timing and transform. Cycles are rejected.

A motion pin uses the [attached animation](mesh.md) and optionally its current preview settings. Use an explicit `target_sequence` for concurrent `scene.apply` requests. The placement can override `source.animation.strengths` by parameter ID, `hidden` by layer ID and `solo` by one layer ID. Animation settings and poses are independent for each use. The original study stays editable separately.

### Check for held frames

Check `data.auto_holds` on a `scene.apply` dry run before writing. It lists the top-level placements that would hold their final frame in the proposed edit, including hidden and unchanged layers. Each entry identifies a `track`, `placement_id`, `start_ms` and exclusive `end_ms`. The editor leaves these holds in place. An empty array means there are no automatic holds in this cut. Pinned sequences keep their own internal clocks. The same summary is available on commit and on effects changes, including speed and transition plans.

Each placement in `scene.placements` and layer in `scene.sample` includes `auto_hold`. A non-null value contains `start_ms` and `end_ms` in sequence time. The start is the first output frame where the input clock has reached the exclusive source out point. The end is the earlier of the placement end and the end of the cut. The field describes the range even if the playhead is elsewhere. Query all pages of placements to check hidden layers and the rest of the cut without moving the playhead. A placement can still move or change opacity while its input is held.

### Recover the original PNG

Select an embedded still or image sequence in Layers. The export icon beside the input clock or still duration saves a separate PNG in the clip folder's `Artwork` directory and reveals the copy in Finder. It preserves the original resolution and alpha. It excludes the layer transform, effects and other tracks. For a library photo, the locator in the same row finds its source in Clips.

```json
{"op":"scene","action":"export_png","placement_id":"orbit","time_ms":960}
```

Choose a time inside a `frames` placement, or omit it to use the playhead. The same request accepts `target_sequence` and `if_revision` for a parked sequence. It follows the input clock through holds, loops and time remapping. The response includes `directory` relative to the clip folder, a fresh `file_name`, zero-based `frame_index` and the original `sha256`. The digest is also available in the source returned by `scene.sample` and `scene.placements`. Saving a copy leaves the edit and previous copies unchanged. To use revised artwork, import it and patch the placement's source.

### Blender and other rendered frames

Render a PNG sequence with RGBA and transparent film. Supply an ordered array of absolute local paths to `scene.import_frames`. One call accepts 1–3600 regular PNG files at 1–120 fps. Each frame must have the same dimensions, at most 8192 by 8192 pixels and 64 MiB. The viewer checks and copies the images in the background. Equal frames share a digest and retain their individual positions.

Keep the request open for the returned source. One PNG import may run per viewer. Allow up to 15 minutes after acceptance. Other connections can scrub, edit, open a different sequence or follow the `render` watch topic. `state.frame_import` gives `completed` and `total` while the viewer checks files and returns to null when idle. An error identifies the first invalid frame. A failed import may leave validated images in the shared store. No import places images on a timeline. Apply the source to the intended sequence after checking its current timeline and revision.

```ts
const { data } = await request({ op: "scene", action: "import_frames", paths, fps: 24 })
await request({
  op: "scene", action: "apply",
  edits: [
    { action: "track", id: "fx", name: "Render" },
    { action: "insert", track: "fx", placement: {
      id: "orbit", source: data.source, start_ms: 0, end_ms: data.duration_ms,
      surface: { world: true, pose: { z: 0.1, width: 0.4, height: 0.65 } }
    } }
  ]
})
```

The sequence embeds the used frames and animation artwork by content digest. Reopening a parent requires its linked media, even if the child document is absent. Blender owns geometry, lighting and object animation inside rendered frames. Clip Review treats their result as a plane. It cannot edit a `.blend` scene, recover the hidden sides of objects or compute intersections from a depth pass.

## Time, space and appearance

- Choose a unique track ID for each additional track. The name `primary` is reserved. Placement IDs are unique across the entire scene, including separate tracks and time ranges. Placements reserve both `primary` and `camera`. A track holds non-overlapping placements with inclusive `start_ms` and exclusive `end_ms`. Adjacent placements can share a boundary. A cut change can leave part of a layer outside V1. Only the interval inside V1 appears in playback and export.
- Both preflight and live edits report the conflicting tracks and millisecond ranges for duplicate placements and overlaps. Rename a duplicate placement ID. Move an overlap to a separate track or change the range. A numbered location such as `#2` refers to the second track or placement in the proposed scene when its identifier cannot be displayed safely.
- Placement `time` accepts `in_ms`, `out_ms`, `rate` and `repeat`. Source time is relative to the clip or child start. The default speed is 1. A short source holds its last frame unless looped. For a time remap use increasing `keys` with `time_ms` and `source_ms` at rate 1. Repeated or descending source values create holds or reverse motion.
- A surface has a base `pose` and optional `keys` of `{time_ms, pose}`. Use local placement time for overlays and output time for V1 and the camera. Keys hold complete values with defaults for omitted fields. The base supplies the start until the first key, values interpolate linearly and the last key holds.
- X and Y are normalized center coordinates with the origin at top left. Width and height are fractions of the canvas. The default fills the frame at (0.5, 0.5). Rotation is an array of XYZ angles in degrees. Crop uses normalized left, top, right and bottom edges. Fit accepts `contain`, `cover` or `stretch`.
- Set `world: true` for perspective. At the neutral camera (0.5, 0.5, 1) with zoom 1, a plane at Z = 0 matches the canvas. Positive Z moves toward the lens. Larger zoom narrows the field of view. Camera rotation changes the optical axis. `focus_z` locates the focus plane and `aperture` controls defocus, with zero disabling it. Depth sorting and defocus use each plane's center. A flat V1 is the backdrop. World layers draw far to near with track order breaking ties. Screen overlays draw last in track order.
- A projected picture can end between pixels. On devices with four-sample Metal support, the renderer samples coverage at four positions and blends the layers at each position before combining them. This keeps adjacent panels joined, including the edges of pictures fitted inside wider planes.
- Set `surface.mask` with `shape` of `ellipse` or `rectangle`, normalized `rect`, `feather` and `invert`. Choose `normal`, `screen`, `add` or `multiply` for `surface.blend`. Pose controls include `opacity`, `exposure`, `saturation`, `glow` and `blur`. Blur and glow sample image pixels. Use the size and color of a procedural light to set its falloff.
- Use `text` placements for timed subtitles and titles. Use a locally installed font, a size in 1080p pixels and RGBA components in the range 0–1. The default is centered white text. Explicit line breaks are supported.

```json
{
  "op":"scene","action":"apply","edits":[
    {"action":"camera","camera":{"focus_z":0,"aperture":6},"keys":[
      {"time_ms":1800,"camera":{"x":0.53,"zoom":1.08,"focus_z":0.2,"aperture":6}}
    ]},
    {"action":"track","id":"light"},
    {"action":"insert","track":"light","placement":{
      "id":"sun","start_ms":0,"end_ms":2000,"source":{"kind":"light","color":[1,0.6,0.2,0.6]},
      "surface":{"world":true,"blend":"screen","pose":{"x":0.25,"y":0.3,"width":0.4,"height":0.6,"z":0.2}}
    }},
    {"action":"track","id":"type"},
    {"action":"insert","track":"type","placement":{
      "id":"line","start_ms":300,"end_ms":1800,"source":{"kind":"text","text":"At first light","size":54},
      "surface":{"pose":{"y":0.85}}
    }}
  ]
}
```

## Edit operations

| Action | Fields and behavior |
| --- | --- |
| `move_point` | Picture `id`, output `time_ms`, normalized `from` and `to` points, optional `key`. See [moving a layer](#move-a-layer-in-program). |
| `adjust` | Target `id`, output `time_ms`, nonempty `values` and optional `key`. See [precise controls](#adjust-a-pose-or-camera). |
| `key` | Target `id`, output `time_ms` and `enabled` to set or remove a single pose or camera key. |
| `replace_shot` | Replace a V1 input by `shot_id`, `clip_id`, `start_ms` and `end_ms`. See [replacing inputs together](#replace-inputs-together). |
| `primary` | `patch` merges surface fields into V1. |
| `camera` | `camera` sets base values. Omitted `keys` preserve existing camera keys. An empty array clears them. |
| `track` | Create or update by `id`, with optional `name` and `hidden`. |
| `insert` | `track` and a full `placement` including its source and time bounds. |
| `patch` | Placement `id` and a recursive `patch`. Arrays replace, null resets optional fields and a source with `kind` replaces the source. |
| `move` | Placement `id`, destination `track` and new `start_ms`. Preserves duration. |
| `reorder` | `track` and zero-based `index` counted from the back. |
| `remove` | Placement `id`. |
| `remove_track` | Track `id` including its placements. |
| `replace` | Full `scene` object. A `solid` source takes an RGBA color for a flat background. |
| `clear` | Restore the neutral scene and keep the primary cut. |

A batch accepts up to 512 edits. A scene accepts 48 additional tracks and 2048 placements. The renderer also bounds nesting and active texture memory. Use shorter rendered sections when a composition would exceed these budgets.

## Replace inputs together

For a new still, [register the image](agent.md#register-a-still-for-compositing) and use its clip ID below. Registration does not change the target sequence or its transitions.

Use `replace_shot` when a new plate and one or more overlays must land on the same frame. Read `timeline` and `scene.list` for the same `target_sequence`. Copy the shot IDs, placement IDs and current guards from that sequence. This example assumes a 1200 ms retained source range and a replacement overlay that covers the existing placement.

```json
{
  "op":"scene","action":"apply","target_sequence":"short",
  "if_revision":4,"if_timeline":"CURRENT_ID","if_effects":"CURRENT_EFFECTS_ID",
  "dry_run":true,
  "edits":[
    {"action":"replace_shot","shot_id":"arrival","clip_id":"empty-street","start_ms":800,"end_ms":2000},
    {"action":"patch","id":"passing-bike","patch":{"source":{"kind":"clip","clip_id":"bike-matte"}}}
  ]
}
```

Review `changed` and `replaced_shots` in the plan. A dry run reports the current cut in `prior_timeline_id` and the proposed result in `timeline_id` and `effects_id`. Replacing a V1 input can change only the timeline ID. Resubmit with `dry_run: false` and the original guards. Match the returned timeline ID to the plan and use it as `if_timeline` when saving. One undo restores the previous inputs and scene together.

- Use absolute source times within the new clip. Match the previous retained source duration before speed changes. The playhead, shot order, speed settings, transitions and scene keys stay in place. A1 follows the replacement source audio. The separate music mix stays in place.
- Name each shot only once. Several shots can use the same new clip. An identical interval on the same clip contributes zero to `replaced_shots`.
- An unknown ID, an invalid range, insufficient transition handles or a failed layer edit rejects the batch. Use a separate trim to change the length of a cut.

## Point notes

In a sequence with embedded history, Option-click in **Program** and press N on the paused frame. Repeat the click first to choose a layer underneath another one. Check the layer name beside the note field. The highlighted picker icon detaches the point before saving. Without a pick, N leaves a whole-frame note.

Click a point note to select the layer and reveal the ring in Program. At high viewer zoom, a point outside the visible area temporarily pans the picture. Closing Notes returns to the previous framing. The ring never appears in an export.

Click the track name beside a point note to open its layer at the reviewed frame. You can also jump to the note and open **Layers**. The inspector shows the comment and holds the temporary framing steady while you move the layer. Click the note icon to check the updated position. The close icon drops the temporary framing and leaves the layer selected. Any manual pan or zoom takes priority.

The point follows the original input coordinates through changes to the layer pose, crop and scene camera. It stays on the same reviewed input frame. Changing the input or its playback time, hiding the layer, or moving the point outside the picture puts the comment under **Off cut**. Use the history icon to see what the reviewer saw. This tracks the input surface only. It does not estimate motion inside a video or reconstruct a moving subject.
