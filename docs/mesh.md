# Motion review

Open a local set of layered shots in the native macOS viewer.

```sh
cargo build
target/debug/clip-review --mesh ./motion/mesh.json
```

Opening a study alone uses an empty temporary library. Add `--project` or `--clips-dir` to keep an edit available in the same window. With a project named `film.cutproj`, place a file or symlink called `film.mesh.json` beside it to enable the mesh button beside the library tabs. A clip folder uses `.clip-review/mesh.json`. These attachments are discovered when opening the project or folder. An explicit `--mesh` takes precedence and opens the study immediately.

## Inspect a shot

Choose the stacked motion studies button or press **Shift-Y** with the player focused. Playback of the edit pauses. Each shot first opens two thirds of the way through.

For a study with several shots, the header shows the current animation and its position in the list. Click the name or press **Cmd-F** to search. Each row shows a name, ID, source time and length in frames. Search terms can match across the name and ID. Use **Up** and **Down** to highlight a result, then click or press **Enter** to switch. **Esc** dismisses the list without changing shots. The check mark stays on the current shot while you browse.

Use **[** and **]** to move between adjacent sources. Returning to a shot within the same review restores its frame, parameter settings and layer visibility. The comparison mode, wireframe and backdrop follow you between shots. A placed animation stays tied to one placement and has no source switcher.

| Control | Result |
| --- | --- |
| **1** | Show the animated layer stack at the full viewer size. |
| **2** | Compare the original recording and animated layers on the same frame. |
| **3** | Compare the same layers with and without vertex offsets. Both use the same camera, timing, layer visibility and opacity. |
| **4** | Compare the placed animation on the timeline with your preview at the same animation frame. |
| **Space**, **L** | Play or pause, toggle looping. Motion review is silent. |
| **Left**, **Right**, **Home**, **End** | Step one frame or go to the first or last frame. Drag the ruler to scrub. |
| **K**, **Shift-K** | Inspect the next change in part order, or the frame before the preceding change. With one change, repeat **K** to compare both sides. |
| **Up**, **Down** | Select the previous or next visible parameter when the source list is closed. While inspecting a part, stay within its controls. |
| **W** | Overlay mesh edges on the animation. Focus blur is bypassed on that side so the edges stay visible. |
| **B** | Cycle through dark, light, checkerboard and alpha. Alpha shows coverage from black (transparent) to white (opaque) and temporarily hides the wireframe. Original movies keep their colors. |
| **H** | Highlight the selected part and show how much of it overlaps artwork in front. |
| **Shift-F** | Frame the selected part in both pictures at the current pose. |
| **F**, **Cmd-0** | Frame the visible artwork in both panes, or return to the whole frame. Framing stays fixed during playback, even when the subject moves. |
| **R** | Restore the opening controls for a placed animation or the defaults for a source shot. Hide mesh edges. |
| **Option-click** | Pick a part in the motion picture. Repeat to cycle through overlapping parts. You can also click a layer name to inspect it directly. |
| **Esc** | Clear the picked part and leave the pick tool. With no pick active, close motion review and return to the paused editor. |

The original or rigid picture appears above or to the left of the animation. The timecode shows minutes, seconds and frames in the original recording. The counter starts at one for the first frame of a shot.

If the comparison movie is missing or cannot be aligned, **Original / Motion** keeps the animation visible and explains the problem. Restore the matching MP4 in its original location, then click the refresh icon or press **2** to retry. Playback, layer controls and the other comparisons remain available. A leading empty edit in the MP4 is skipped. Missing frames, internal gaps and a different image size or frame rate prevent an aligned comparison.

In the Agent API, `mesh.reference_error` describes a recoverable original-movie problem. `mesh.error` reports a failure to display the animation itself. After fixing the movie, send `{"op":"mesh","action":"mode","mode":"source"}` and wait for the rendered state. A placement's `has_reference` flag describes its link to the study, independently of whether the movie can be decoded.

Pinch or scroll over either picture to zoom in on a detail. Drag the enlarged picture to pan. Both pictures stay aligned. Press **Cmd-0** or choose Fit to reset the motion view. The Program and Source views keep their own framing. Click either picture to play or pause.

Choose the pick tool beside **Layers** for repeated clicks. The editable picture is on the right or below when comparing. The reference picture, black bars and transparent margins are excluded. While playing, a pick pauses on the displayed frame. At high zoom, dragging still pans the picture.

A ring marks the sampled point. The part's row scrolls into view, its pose appears in the inspector and the sliders show the parameters that affect it. Both the sliders and the curves show the parameters of the picked part. Press **Esc** to return to the complete set.

For a rigid sprite, the curves show the pose channels that change over the shot, below any light and focus controls. The left value follows the current frame. The right range covers the whole shot. Horizontal and vertical travel share the same pixel scale. Rotation, scale and opacity use their own ranges. Click to cue a frame. Pose curves have no strength control. A stationary part with no linked controls shows a constant pose message. The footer shows the part name and overlap position. Use the next arrow to look underneath it. The part stays selected as you step through the shot. The ring and overlap order belong to a single pose and clear when the frame or controls change. Picking alone leaves visibility, solo and all parameter values intact.

A part can change brightness while staying opaque. For a lit part, the inspector shows the current RGB multipliers. Lower the light strength to zero to see the original ink with that light removed. A focus curve applies to the assembled shot. Its slider shows blur in scene pixels. The wire view temporarily bypasses the blur to show edges clearly. Both controls use the same strength sliders, reset behavior and placement history as the deformation controls.

Press **H** on a selection to locate it in the assembled picture. Teal marks the exposed portion. Amber hatching marks where artwork in front overlaps it. The percentages use the coverage of the posed part inside the frame, weighted by the alpha of each layer before focus blur. A translucent part in front contributes partial overlap. A screen-blended light can overlap a part while still letting color through. The original, rigid and timeline comparisons keep their normal colors.

The highlight follows selection and playback. Alpha and wire views temporarily suspend it. Clear the selection or reset the preview to remove it. Inspecting and highlighting a part never changes the saved controls, history or export.

To check a cutout, isolate its layer, pause where the detail is visible, then press **F**. Step through the motion against light and dark backgrounds to find halos. Use alpha to look for holes or stray opaque pixels. The viewer renders directly from artwork up to about two megapixels or the comparison size, whichever is larger. A small reference movie can stay small. Monitor backgrounds and framing never enter a placement or an export.

Thin edges can cover part of a pixel as they move. On supported Metal devices, the viewer and export renderer use four coverage samples per pixel. The picker uses the same coverage when reading each part before focus blur. Fully covered texture detail keeps its usual sampling scale.

The agent can request the same view. Wait for the frame after changing a layer or seeking. `mesh.state` reports `backdrop` (`dark`, `light`, `checkerboard` or `alpha`), `artwork_size` in pixels and `artwork_bounds` as normalized left, top, right and bottom edges. Bounds are null while the selection is unavailable or empty. Framing needs a visible selection and magnifies it up to 8×.

```jsonl
{"op":"mesh","action":"backdrop","value":"checkerboard"}
{"op":"wait","rendered":true}
{"op":"mesh","action":"frame_artwork"}
{"op":"mesh","action":"backdrop","value":"alpha"}
{"op":"mesh","action":"fit"}
```

Click a parameter name to find its curve, or click a curve name to find its slider. Click a point on the graph to cue that frame. Drag the slider from 0% to 200% to scale the entire curve. Double-click to return to 100%. The signed number beside the gain shows the resulting value at the playhead.

Colored ticks mark layers driven by the selected parameter. The filter next to **Layers** lists just those layers. Filtering leaves the picture, the pinned animation and the export alone. Click a layer name to inspect its controls and click again to clear the selection. This keeps the other layers visible. Use the **S** icon or **Shift-click** the eye to isolate the layer. Repeat the gesture to restore the stack. The close button beside **Solo** also restores the stack when the filter hides the isolated row. A plain click on the eye changes preview visibility and exits isolation. A paused frame with no visible artwork is marked in the picture. Step through adjacent frames to check where the subject enters or leaves.

Each shot keeps its playhead, gains, isolation, visibility, selected parameter and filter while switching sources. Closing discards unplaced preview changes. The source files stay unchanged. The Agent API's `mesh` action `state` includes `selected_parameter`, `linked_layers_only` and the `parameter_ids` of each layer. The `parameter` action reveals the changed control and its curve. On a rigid part, `selected_parameter` is null. The `pose_curves` array gives the axis, minimum and maximum in input pixels for `x` and `y`, degrees for `rotation`, a factor for `scale` and a fraction for `opacity`. An empty array indicates a constant pose. Without a rigid selection, `pose_curves` is null.

## Use an animation in an edit

Open the receiving sequence and seek to the insertion point before opening the animation source. The header shows the destination and its time. Choose **+** to place the animated result with the current gains, visibility and solo selection. This adds a track, returns to Program and selects the new layer. The range ends at the earlier of the last animation boundary and the end of V1. Undo removes the insertion. Wireframes, comparison modes and the study playhead belong to the preview.

An agent can use [scene.pin](scene.md#pin-a-source) with `motion_id` and `use_preview`, close the preview and insert the returned source in a single scene batch. Each placement owns its own settings. The sequence stores the rig and artwork for playback, without the comparison movie.

## Inspect a placed animation

Select an animation in **Layers** and click the mesh beside its input clock. The header names the receiving sequence, placement and time. Inspection opens the frozen artwork, deformation controls, layer visibility and solo selection at the exact frame sampled by the edit. With a matching study you can compare against its original movie. Without that movie you can still compare the embedded rigid and animated pictures.

Scrubbing stays inside the animation. **Esc** discards temporary changes and returns to the same position in the edit. The check button applies the adjusted controls to this placement in one undo step. It preserves the source artwork, timing, transform and other uses of the animation. A concurrent change to the placed source prevents an outdated preview from replacing it.

In **Program**, **Option-click** a detail to pick its layer. Repeat to reach a layer underneath. The pick badge identifies the input type. For a mesh, press **Option-Y** or choose the highlighted mesh button in Layers or the shot's input list to open the animation with the picked part selected. Small details open enlarged with some surrounding artwork. Further picks keep the zoom and pan. Use **Cmd-0** to see the entire frame, **Shift-F** or the frame button beside the part name to examine its posed grid and **F** to see all visible artwork. A new frame, layer selection or edit clears the sampled point. **Esc** clears the part before returning to the cut.

Check `capabilities.mesh_inspect_program_point`. Supply `program_point` to inspect a detail without relying on an earlier mouse click. Both coordinates are normalized from the top left of the full Program picture. Use `scene.sample` on a paused frame with texture coverage to identify the placement.

```jsonl
{"op":"scene","action":"sample","point":[0.25,0.75]}
{"op":"mesh","action":"inspect","placement_id":"page-turn","program_point":[0.25,0.75]}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
```

Review maps the point through the camera, placement, crop, fit and mask at the current playhead. A miss on the requested placement leaves Program open. After a hit, `mesh.pick.point` uses the animation picture's coordinates, which can differ from the Program coordinates. The animation may have no solid part at a soft edge. Inspecting without `program_point` always opens the full placement with no part selected.

For example, park on an animation with placement ID `page-turn` and adjust its `curl` parameter.

```jsonl
{"op":"mesh","action":"inspect","placement_id":"page-turn"}
{"op":"mesh","action":"parameter","id":"curl","strength":0.8}
{"op":"mesh","action":"apply","placement_id":"page-turn"}
```

To keep a moving detail in view, select its part and press **T** or click the crosshair next to the part name. Both pictures follow the displayed animation frame. Following keeps an existing zoom or enlarges the part from Fit. Magnification stays steady unless the part grows too large to fit. The picture holds its last position while the part is absent and follows it again when it returns. Press **T** again to keep the current framing. Panning, changing zoom, framing once, fitting or switching parts also releases the lock. This only moves the review view. It leaves the scene camera, edit and export unchanged.

Send `{"op":"mesh","action":"follow_part","enabled":true}` to follow a visible part. During playback, `following_part` identifies an active lock and `follow_visible` distinguishes a visible part from a held frame. Send `enabled: false` to release it.

Send `{"op":"mesh","action":"frame_part"}` on a paused, enabled selection to frame its deformed grid. `selected_part.bounds` gives the normalized left, top, right and bottom of this grid clipped to the picture, including transparent padding. It is null when the part cannot be framed. Use `mesh.fit` for the entire frame.

Use `mesh.close` to return without applying. The `placement` object in `mesh.state` records the parent sequence, track, time and whether controls changed. Agents can also use `scene.apply` with an explicit `target_sequence` while a person inspects an animation. Use the revision guards when modifying a shared cut.

### Find the frame in the cut

The button before the scrubber returns to the animation frame under the original playhead. The time next to the frame count shows the closest matching frame on the sequence output grid. Use the button beside that time to close a clean preview and jump there. **Option-click** the check button to apply edits and jump in one step. Pause and let the frame render first.

Read `placement.entry_frame` and `placement.frame_ms` in `mesh.state`. For loops, holds and reverse playback the nearest match to the original playhead wins. A frame outside the placement or skipped by retiming shows **Skipped** with `frame_ms: null`. A failed jump leaves the preview open and the cut unchanged.

For an unedited preview, use

```json
{"op":"mesh","action":"locate","placement_id":"page-turn"}
```

To apply the changed controls and go to the displayed frame, use

```json
{"op":"mesh","action":"apply","placement_id":"page-turn","locate":true}
```

### Concurrent changes

While inspecting a placement, press **4** to see **Timeline / Preview**. Both pictures render the same artwork and frame. The timeline side follows changes to the placed animation. The preview keeps your controls. Both are shown before the parent transform and color adjustments.

If someone edits the same placement, review the update strip. Scroll to see additional controls. Choose **Timeline** or **Preview** for each control that changed differently on both sides. Refresh combines the choices with independent changes in the temporary preview. The check button then applies that preview as one undoable edit. Reset uses the latest controls after a refresh.

Read `placement.sync` in `mesh.state`. For `changed` or `conflict`, send the returned token as `if_sync` with `mesh.rebase`. Include exactly the keys marked `conflict:true` in `choices`. Omit choices when there are no conflicts. A stale token rejects the request without updating either side. A removed placement, a different track or incompatible artwork reports `unavailable` and prevents applying old controls.

```jsonl
{"op":"mesh","action":"mode","mode":"timeline"}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"rebase","placement_id":"page-turn","if_sync":"<token>","choices":{"strength:curl":"preview"}}
```

## Local API

Use the [agent socket](agent.md#open-a-private-connection). The examples below use a study with a shot named `page`, a `paper` layer and a `curl` parameter. Send one object per request.

```jsonl
{"op":"mesh","action":"open"}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"shot","id":"page"}
{"op":"mesh","action":"mode","mode":"rigid"}
{"op":"mesh","action":"seek","frame":12}
{"op":"mesh","action":"parameter","id":"curl","strength":1.4}
{"op":"mesh","action":"wire","enabled":true}
{"op":"wait","rendered":true}
{"op":"mesh","action":"layer","id":"paper","visible":false}
{"op":"mesh","action":"solo","id":"paper"}
{"op":"mesh","action":"solo","id":null}
{"op":"mesh","action":"reset"}
{"op":"mesh","action":"mode","mode":"source"}
{"op":"mesh","action":"loop","enabled":true}
{"op":"mesh","action":"play"}
{"op":"mesh","action":"pause"}
{"op":"mesh","action":"close"}
```

Check `state.mesh.attached` and `state.mesh.open` for availability. When open, `mesh.state` returns shot IDs, layers, grid sizes and parameters in `data`. The modes are `animated`, `source`, `rigid` and, for compatible placements, `timeline`. `shot_index` and frame indices start at zero. `shot_count` gives the total. Use `shot` for the stable ID. The shown position during playback follows the displayed frame. Pause and wait for `pending` to clear before reading a still. Check `error` after the wait. Preview controls appear under the `view` watch topic. Return to the editor to navigate the underlying viewer.

### Locate a part

```jsonl
{"op":"mesh","action":"pick","point":[0.5,0.5]}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"select_part","id":"paper"}
{"op":"mesh","action":"highlight_part","enabled":true}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"select_part","id":null}
{"op":"mesh","action":"pick_mode","enabled":true}
{"op":"mesh","action":"pick_mode","enabled":false}
```

`highlight_part` reports whether highlighting is enabled. Read `part_highlight` for the displayed `frame`, `layer_id`, alpha-weighted `area_px`, `exposed_px` and `overlap` from 0 to 1. A part with zero coverage has a null overlap. The whole report is null when the highlight is off, suspended or awaiting new pixels.

Use normalized coordinates from the top left of the full motion picture. Wait for the requested pose to render before picking. Each click samples the same textured triangles as the motion preview, including layer opacity and visibility, before focus blur, overlay lines and monitor backgrounds. The picker prefers parts at or above 8 of 255 alpha. If every part at the point falls below that threshold, it keeps contributions with nonzero alpha. An amber ring, an alpha readout and `pick.faint` identify these low-opacity hits. Fully transparent pixels remain misses. `pick.hits` in the detailed response lists the parts front to back, including those underneath another sprite. `pick.rank` starts at one. A miss has zero hits and a null layer ID.

`state.mesh.selected_part` reports the part ID, label, optional grid, linked parameter IDs and the current pose. The pose includes the PNG dimensions, sprite position, angle in degrees, scale and opacity before the scene camera and mesh offsets. Select a known ID directly to inspect an occluded part. Use a null ID to clear selection, or disable the tool to clear selection and restore normal playback clicks.

### Find a clear frame

Select a part and press **V** or use the magnifier next to its name. Motion pauses and measures the exposed area across the shot. The playhead moves to the frame with the most exposed artwork. Ties prefer the nearest frame, then the earlier one. On a placement, only motion frames that land on an output frame in this edit qualify. The measurements describe the artwork within this animation before the placement's camera and other tracks.

The graph shares a time axis with the scrubber and pose curves. Green shows the visible area. Amber shows how much other parts cover. Gray columns mark motion frames unused by this placement. The white tick marks the peak. The red tick and area readout follow the current frame. The label counts from 1 like the transport. Click any column to inspect it or click the label to return to the peak. Press **H** to see the same measurement on the image.

If the part has no exposed pixels, Motion stays on the current frame and distinguishes a covered part, an empty matte, and artwork that appears only outside the edit. Hidden parts remain hidden. To inspect one, show it or use solo first. Changing controls or parts clears the measurement. Scrubbing or playing cancels an unfinished scan. The close button dismisses the graph without clearing the selection.

```jsonl
{"op":"mesh","action":"select_part","id":"paper"}
{"op":"mesh","action":"find_part"}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"clear_exposure"}
```

`part_exposure` includes the layer ID, status, measured frame count, zero-based `best_frame` and `best_exposed_px`. Status is `measuring`, `visible`, `outside_cut`, `covered` or `empty`. The detailed response includes `samples` with the matte area, exposed area and `in_edit` flag for each measured frame. A standalone study has no placement, so `in_edit` is null. Values are alpha-weighted pixels at preview resolution before focus blur. These commands leave the pin and revision unchanged.

## Package format

The manifest uses JSON with `schema_version` set to 1. Scene files support versions 1–4. Paths are relative to the containing JSON. References and scenes must stay under the resolved manifest directory. Artwork must stay under its scene directory. IDs use 1 to 80 ASCII letters, digits, hyphens or underscores.

A minimal manifest for a two-frame study looks like this.

```json
{
  "schema_version": 1,
  "shots": [{
    "id": "page",
    "label": "Page turn",
    "scene": "page/scene.json",
    "reference": "page.mp4",
    "reference_size": [160, 90],
    "parameters": [{"id": "curl", "label": "Curl", "samples": [0, 1]}],
    "meshes": [{
      "layer": "paper",
      "grid": [1, 1],
      "targets": [{"parameter": "curl", "offsets": [[0, 0], [0, 0], [0, 0], [-8, -4]]}]
    }]
  }]
}
```

The corresponding `page/scene.json` describes the artwork and the motion shared by both layer views.

```json
{
  "schema_version": 1,
  "id": "page",
  "frames": 2,
  "start_frame": 150,
  "rate": 25,
  "size": [160, 90],
  "order": "back_to_front",
  "layers": [{
    "id": "paper",
    "label": "Sheet",
    "file": "paper.png",
    "bounds": {"width": 72, "height": 50},
    "anchor": [0, 0],
    "keys": [
      {"frame": 0, "x": 22, "y": 18, "degrees": 0, "scale": 1, "opacity": 1},
      {"frame": 1, "x": 24, "y": 19, "degrees": 5, "scale": 1, "opacity": 1}
    ]
  }]
}
```

- Supply an upright, constant-rate MP4 trimmed to exactly the shot and a PNG per layer. The original timecode adds `start_frame` to the local frame. The reference size determines the Metal preview resolution and must match the scene aspect ratio.
- Each parameter has one signed sample in the range −1 to 1 per frame. Independent layers have one ordered key per frame. Coordinates start at the top left. The anchor is in sprite pixels. A key places that anchor in scene pixels after applying scale and clockwise rotation. Set `screen` to true on a layer for screen blending.
- A grid of `[columns, rows]` has `(columns + 1) × (rows + 1)` vertices in row-major order. Every target supplies that many pixel offsets. For each vertex the renderer adds the offsets multiplied by the sample and strength, then applies the layer transform. An independent layer without a mesh follows its keys alone.
- Optional scene `focus` has `sigma` in scene pixels, `hold_through` and either `clear_by` or `soft_by`. The first holds a blur before clearing it. The second starts sharp.
- A study can hold up to 512 shots. The manifest can use up to 32 MiB with at most 8 MiB per entry. Each scene JSON can use up to 6 MiB with at most 96 MiB across the study. Browsing checks all scenes. Pinning or looking up a placed animation checks the list of IDs and reads only the selected scene, so a missing file in another scene does not block it.
- Each shot can have up to 600 frames at 1–120 fps, 96 layers, 16 parameters and grids up to 32 × 32 cells. The current shot may use up to 48 × 2²⁰ artwork pixels, 4 × 2²⁰ pixels per reference frame and 64 × 2²⁰ reference pixels in total. Only the active shot holds decoded media.

Use `cargo test --features visual-tests --test agent_live mesh_review -- --ignored --test-threads=1` on macOS to exercise the native controls, render comparisons and verify that the test window stays hidden.

### Move a part behind another part

Give the scene `schema_version` 3 or later. The layer's existing per-frame keys accept a signed 16-bit integer `z_index`. Smaller values draw first. Each missing value defaults to zero, including after a key with a different value. Ties follow the file order of the independent layers. This controls overlap inside one animation. The camera and the placement's XYZ coordinates still apply to the assembled picture.

For example, put a sleeve behind a hand on the second frame by changing the sleeve's keys while the hand stays at zero.

```json
[
  {"frame":0,"x":80,"y":45,"degrees":0,"scale":1,"opacity":1,"z_index":1},
  {"frame":1,"x":84,"y":45,"degrees":0,"scale":1,"opacity":1,"z_index":-1}
]
```

The Layers list keeps each control in place. When the stack differs from its stable group order, a badge shows each part's current position, counting from 1 at the back. Gold ticks above the ruler mark frames where the order changes. Click the stack button to reach a change or Shift-click to see the frame before it. Navigation wraps. Hiding, isolating and following a part keep its identity across the change.

Check `capabilities.mesh_scene_versions` before authoring a scene. Open it in Motion or inspect a pinned placement. Use the same controls from the agent.

```jsonl
{"op":"mesh","action":"order_change"}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"order_change","previous":true}
```

The detailed response includes all part IDs in `draw_order` from back to front, zero-based `order_changes` frames, and the current `layers[].z_index`. The `layers` array stays in file order. The selected part reports its one-based `draw_rank` and its authored `pose.z_index`. Visibility and solo affect drawing and picking without renumbering the parts. The order travels with the pinned source through edits, history and export.

### Paint on a moving surface

A stamp, shadow or highlight can move with a sheet of paper. In a version 4 scene, add a layer to `layers` with a `surface` pointing to the sheet. The sheet can appear anywhere in the file. Leave the manifest at version 1. Supply the stamp PNG at its own resolution. The following two-frame example uses five columns and four rows of a larger grid.

```json
{
  "id": "stamp", "label": "Seal", "file": "seal.png",
  "bounds": {"width": 250, "height": 200},
  "surface": {"layer": "paper", "cells": [2, 1, 5, 4], "opacity": [0.35, 1]}
}
```

- `cells` gives zero-based left and top cell indices, then column and row counts. Omit it to cover the entire layer. A rigid layer has a single cell. The child texture stretches edge to edge over this rectangle.
- Only independent layers may serve as surfaces. An attachment omits `anchor`, `keys` and its own mesh. It shares the supporting vertices, pose and depth, including in rigid comparison. Its `opacity` multiplies the support's keyed opacity. Supply one value for the whole shot or one per frame in the range 0–1. The default is 1.
- Each surface draws as a group. First comes the supporting layer, then all its attachments in their own file order. A change in depth moves this entire group. Each part keeps its own texture alpha, lighting and blend mode. The support's PNG alpha does not clip the paint. Include cutouts in the paint itself.
- Select an indented layer in Motion. Click its surface name to inspect the supporting layer. Click the attachment count to return to the first mark, then the arrow to cycle through the others. Selection and highlighting leave visibility, solo and the edit unchanged. Toggle visibility or solo individually to see a mark without the paper.
- The agent can load this study and use `scene.pin` as usual. Both `selected_part` and each item in the detailed `layers` array report `attachments` in drawing order. An attached part's `surface` includes the parent ID in `layer`, the parent label and grid, and the resolved cell rectangle. Its `pose` reports its own image size and combined opacity with the parent's transform. Use `bounds` on the selected part for its posed footprint. Pinning stores one set of motion keys and deformation targets per independent layer.

```jsonl
{"op":"mesh","action":"select_part","id":"stamp"}
{"op":"mesh","action":"highlight_part","enabled":true}
{"op":"wait","rendered":true}
{"op":"mesh","action":"state"}
{"op":"mesh","action":"select_part","id":"paper"}
```

### Key light and focus independently

The study manifest stays at version 1. Set `schema_version` to 2 or later **in the scene file** when using parameter-driven light or focus. Check `mesh_scene_versions` in the agent capabilities before writing. Older viewers reject a version 2 scene. Existing scenes retain their original format, focus ramps and asset identity.

For a three-frame shot, the following two parameters can drive a warm light on a page and a change of focus. Put them in the study entry's `parameters` list. Include the usual `meshes` list. It can be empty for rigid parts in version 2.

```json
[
  {"id":"lamp","label":"Window light","samples":[1,0,-0.5]},
  {"id":"rack","label":"Focus","samples":[0.8,0,0.35]}
]
```

Add the following fields to the scene and its page layer. Keep the normal artwork, geometry and key fields.

```json
{
  "focus":{"parameter":"rack","sigma":4},
  "layers":[
    {"lighting":[{"parameter":"lamp","rgb":[0.5,0.3,0.1]}]}
  ]
}
```

Each layer starts with unit RGB gain. Each light adds its three coefficients multiplied by the current sample and parameter strength. A coefficient can range from −8 to 8. Each light can appear once per layer. The renderer limits the combined gain to 0–8 and multiplies the sprite's RGB channels before compositing. Alpha and hit coverage are unchanged. Other layers can use different coefficients for the same parameter.

A focus curve takes nonnegative samples and a maximum `sigma` in scene pixels. The renderer multiplies the sample, strength and sigma, limits the result to 32 scene pixels, then scales it to output resolution. Use either a parameter or a timed ramp for focus. Do not mix both in a single definition.

Read `focus_parameter`, `focus_sigma`, `layers[].light_parameters` and `layers[].rgb_gain` with `mesh.state`. A selected part reports its own `rgb_gain` and includes the shot focus control in `parameter_ids`. For a placed animation, adjust the controls in the open inspection and apply them to that placement.

```jsonl
{"op":"mesh","action":"inspect","placement_id":"page-turn"}
{"op":"mesh","action":"parameter","id":"lamp","strength":0.6}
{"op":"mesh","action":"parameter","id":"rack","strength":1.25}
{"op":"mesh","action":"apply","placement_id":"page-turn"}
```
