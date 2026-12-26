# Reframe a dual-fisheye recording

Import a supported DJI OSV as one source. A trim keeps both lenses, the original audio and the recording clock. A shot aims a virtual camera within that source. Using the filmed result of the shot as a new input gives a flat picture.

## Inspect the sphere

1. Open a recording or trim in Camera view. Fit the picture with **Z** if inspecting individual pixels. Drag to turn and scroll to change the horizontal field of view. Try the same gestures during playback.
2. **Front** and **Rear** point along the two mounting axes. **Seam** looks across the boundary. Press it again to see the other side. Each preset follows the physical mount, including roll.
3. Cycle the horizon control. **Level** keeps gravity vertical and follows the camera heading. **Lock** keeps the initial heading of the whole recording, including when a trim starts later. **Body** follows the mount.
4. **Water** switches between air and underwater optics at the current angle. Check both boundaries and the source fit in Inspector. An unmeasured source uses a provisional symmetric fit in Water mode.
5. Double-click the picture or use Reset to return to the taking camera. During a comparison a free look affects B. A stays at its own angle. The inspector on a shot shows the authored camera, while the strip below the picture reports the inspected direction.

These controls leave the working file, source and export untouched. The live agent can inspect `view.shown_panorama` and `view.panorama_override`, or send either of these requests over the private connection.

```json
{"op":"look_around","camera":{"yaw":90,"pitch":12,"projection":{"kind":"panorama","horizon":"body","stitch":"water","horizontal_fov":100}}}
{"op":"look_around","camera":null}
```

### Inspect a wide angle

New panorama lenses use `correction: "auto"` in previews, stills, follow cameras, planned moves and finished shots. The effective horizontal angle after zoom selects the map at every frame. Up to 80° it stays linear. From 80° to 135° a smoothstep increases Panini compression. Beyond 135° the compression stays at 0.74. The same effective angle gives the same mapping across the edit and the viewer.

The center direction and horizontal coverage stay fixed. People near the sides look less stretched. You see less above and below the center, and some lines across the picture can curve. At 136° in a 16:9 gate the vertical field changes from about 109° to 78°. Hover over the FOV reading to check both angles. Water mode still leaves uncovered directions black.

Click a person to follow them or double-click to restore the saved camera. In a comparison the temporary choice affects B. A and the exported movie keep the saved shot's projection. A historical shot saved before this option continues to render in perspective until explicitly edited.

Read `panorama_angles` on a displayed lens in `view.shown_optics.a` or `view.shown_optics.b`. It reports `horizontal_fov` and `vertical_fov` in degrees through the fitted center lines and the current `panini` coefficient. Zero means perspective. To match a free angle in a PNG, use the same camera, instant and gate. The optional `free_look: true` guard rejects missing cameras and follow requests. The lens itself determines the projection.

```json
{"op":"render_source","id":"sphere","from":{"kind":"working","token":"TOKEN"},"at":{"ticks":3,"scale":1},"panorama":{"yaw":30,"pitch":-10,"projection":{"kind":"panorama","horizontal_fov":136,"horizon":"locked"}},"free_look":true,"gate":{"width":1280,"height":720}}
```

### Resolve a lens without a viewer

A direct `panorama_defaults` request works without a project, media, socket or saved preferences. The `preview` and `edit` profiles are independent. `presets` gives named starting points. `resolved` contains this request's profile, camera, output gate, effective angles and algorithm. Nothing is written. Omitting the correction in the next request starts from Auto again.

```json
{"op":"panorama_defaults","horizontal_fov":136}
{"op":"panorama_defaults","horizontal_fov":136,"zoom":4,"gate":{"width":1080,"height":1920}}
{"op":"panorama_defaults","horizontal_fov":136,"correction":"perspective"}
{"op":"panorama_defaults","horizontal_fov":136,"correction":{"panini":0.45}}
```

| `correction` | Behavior |
| --- | --- |
| omitted or `"auto"` | Smooth transition based on effective horizontal FOV |
| `"perspective"` | Keep straight lines at every zoom |
| `"panini"` | Fixed strength 0.74 even at narrow angles |
| `{"panini":0.45}` | Fixed distance between 0 and 1 inclusive |

At 136° and 1×, Auto gives 0.74. At 4× the lens is inside the linear range. Fixed values are stored numerically. Use the field directly on `plan_panorama` or inside `camera.projection` for a camera request. To change just the projection on an existing shot, send the following edit in `apply`. It preserves the angle, speed map, zoom keys, stabilization, stitching and subject selection.

```json
{"op":"apply","token":"TOKEN","edits":[{"op":"set_panorama_correction","id":"turn","correction":"auto"}]}
```

A new camera can also specify the algorithm alongside its base field of view.

```json
{"op":"apply","token":"TOKEN","edits":[{"op":"set_camera","id":"turn","camera":{"projection":{"kind":"panorama","horizon":"locked","horizontal_fov":118,"correction":{"panini":0.52}}}}]}
```

## Compare a temporary angle with the cut

Pick a person or drag the picture, then click the split-screen icon next to Reset below the picture. If the shot looks away, pause and use the [people button](#pick-someone-outside-the-current-angle) to find a skier elsewhere in the recording. A shows the current edit and B shows the temporary angle on the same frame. In a sequence the labels read **Cut** and **Preview** with the tracked number, **Preview · Auto** or **Free look**. In a standalone shot or recording A shows the shot or source camera. Play or seek while comparing. A keeps the saved move even when the person goes out of frame. The timeline and shot inspector continue to describe the edit.

Click the icon again to keep inspecting in one pane. Double-click the picture on B or press Reset to leave the inspection and see the saved camera in one pane. The Inspector's **Compare original** uses the source camera on A. Finish an existing comparison before starting another.

With a person selected on B, both captions measure that same person. The percentage beside the person icon estimates the full tracked box's height in the picture. The camera icon reads lens zoom. Display magnification and bars around a fitted picture do not affect the percentage. These are framing estimates. A box may include space around a skier or pass behind someone else.

| Caption | Reading |
| --- | --- |
| 23% | The whole box is in frame and occupies about 23% of the picture height |
| Edge | Part of the box crosses the picture boundary |
| Out | The tracked person is outside this angle |
| Gap | The preview is bridging a short interval between sightings |
| Lost | There is no reliable observation of this person and a personal lock holds its last direction |
| N/A | This instant is outside the analyzed recording interval |

The labels describe the displayed pair, including when a seek is still pending. In `view.panorama_framing`, read `source`, `source_at`, `person` and the two measurements `a` and `b`. Without a selected subject on a matching inspection pair this field is null. A free look, reset or another comparison clears the reading. The [same measurement](#measure-a-move) is available for an authored shot without opening a viewer.

Over the live connection, start with a temporary angle and wait for `view.can_compare_panorama`. Then send `compare_panorama`. The reference kind is `panorama_preview`. Read the displayed lenses in `panorama_reference` on A and `shown_panorama` on B. The A array can contain both contributors to a transition. Outside the inspected take, `panorama_inspecting` is false and B uses the same camera as A. Sending `compare` with a null revision keeps the angle. Sending `look_around` with a null camera also clears this comparison. Neither action writes a change.

```json
{"op":"look_around","camera":{"projection":{"kind":"panorama","horizon":"locked","follow":{"person":3},"auto_zoom":{}}}}
{"op":"compare_panorama"}
{"op":"view"}
{"op":"compare","revision":null}
{"op":"look_around","camera":null}
```

## Find an entrance or exit

In a sequence, pick one person and split the monitor. The **A #** row under the shots follows that person in the saved cut, even when B keeps them centered. Blue means the complete tracked box is inside. Amber means it crosses an edge. Gray marks time fully outside. Hover over a short interval for the first and last output frame.

Click a dot or the arrows beside the number. An exit lands on the first fully outside frame. An entrance lands on the first frame with any part of the box back inside. Step back once to check the separation. The arrows visit each event even where a zoomed-out ruler can show just one dot. The monitor stops on the target and the shot stays unchanged.

The row covers the uninterrupted take around the pick. A blend, a missing observation or an interval without analysis cannot establish a crossing. A shot with a body-relative or level horizon displays N/A because measuring that angle requires recording attitude at render time. Auto, free look, individual sources and ordinary playback have no row.

On the live connection, wait for `view.panorama_crossings.state` to become `ready` for the selected `person`. Read `count`, `previous` and `next`. Send a neighbor's exact sequence `at` to `seek`. Its `entering` flag distinguishes an entrance from an exit. The `framing` field describes the output grid at the requested playhead (`in`, `edge`, `out`, `gap`, `lost`, `untracked`, `unknown` or null outside the measured take). While seeking, use `panorama_framing` for the pictures actually on screen. The scan is a view operation and creates no marks or edits.

## Author a turn

Use the ordinary [source operations](agent.md#sources-and-delivery). On macOS 14 or later, `inspect_media` recognizes a pair of square HEVC tracks with matching timing, calibration and a constant-rate DJI attitude track. Unsupported layouts fail explicitly. The decoder reads both tracks from the OSV, including a disabled second eye. It never substitutes a cover picture or a camera sidecar. Keep the recording available during review and export. Flat proxy generation does not handle this source.

The following requests use a fictional recording in the primary media folder. Read the fresh working token after each change.

```json
{"op":"import","token":"TOKEN","items":[{"id":"sphere","name":"Descent","path":"descent.OSV"}]}
```

To inspect a direction without a shot, supply a new PNG destination with `--output`. Times in this example assume at least eight seconds of material.

```json
{"op":"render_source","id":"sphere","from":{"kind":"working","token":"TOKEN"},"at":{"ticks":3,"scale":1},"panorama":{"yaw":-60,"pitch":-8},"gate":{"width":1280,"height":720},"preview_edge":640}
```

A temporary angle without an explicit projection inherits the base FOV, horizon and stitch settings, releases follow and selects Auto correction. To make a repeatable edit, create a shot with a panorama camera or change one with `set_camera` and `set_motion`. Positive yaw looks right. Positive pitch looks up. Zoom multiplies focal length. Angles are in degrees. A continuous turn through the rear can use 170 to 190 degrees. The camera stays at the center of the sphere.

```json
{
  "op":"apply","token":"TOKEN","edits":[
    {"op":"create","id":"pass","name":"Passing","object":{
      "kind":"clip","source":"sphere",
      "span":{"start":{"ticks":2,"scale":1},"duration":{"ticks":6,"scale":1}}
    }},
    {"op":"create","id":"turn","name":"Look back","object":{
      "kind":"shot","source":"pass","size":{"width":1920,"height":1080},
      "duration":{"ticks":6,"scale":1},
      "camera":{"pitch":-10,"projection":{"kind":"panorama","horizontal_fov":92,"horizon":"locked","stitch":"air"}},
      "motion":{"kind":"inline","animation":{"duration":{"ticks":6,"scale":1},"channels":[
        {"property":"yaw","keys":[
          {"at":{"ticks":1,"scale":1},"value":0,"easing":"monotone"},
          {"at":{"ticks":5,"scale":1},"value":180}
        ]}
      ]}}
    }},
    {"op":"create","id":"cut","name":"Descent","object":{
      "kind":"sequence","frame_duration":{"ticks":1,"scale":30},
      "size":{"width":1920,"height":1080},"shots":[{"id":"first","shot":"turn"}],
      "audio":[{"id":"wind","source":"pass","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":6,"scale":1}}}]
    }}
  ]
}
```

Give the direct agent a new MP4 output and the same working file and folder connections. Supply `--project` to [record the delivery](agent.md#find-the-edit-behind-a-movie).

```json
{"op":"export","from":{"kind":"working","token":"TOKEN"},"sequence":"cut"}
```

## Plan an editable panorama camera

Use `plan_panorama` on a shot of a panorama or its trim. This read works offline and on the live connection, including an optional revision UUID. It converts a few framing choices into ordinary camera and motion edits. There is no need to open the media or follow the person during playback.

With no preset, planning uses `ski_cinematic`. Following a tracked source uses `ski_follow`. Both aim for 22.5% height with a base 96° lens. The edited move can leave up to 13% extra width in the direction of travel. The preview keeps a centered aim. `wide_landscape` starts angle keys at 125° and suggests 14% height for a person.

Pass `preset`, `correction`, `horizontal_fov`, `lead_room` (0–0.35) or `target_height` (0.05–0.9) on the request to override only that plan. The plan's `horizontal_fov` supplies the fallback for angle keys. A person's explicit `anchor`, `horizontal_fov` or `target_height` wins at that key. The response includes the effective `profile` and `keys[].panorama_angles`. The edits carry ordinary camera fields and keyframes. Replay needs no preset or viewer state.

```json
{"op":"plan_panorama","id":"pass-by","keys":[{"at":{"ticks":0,"scale":1},"aim":{"kind":"person","person":3}},{"at":{"ticks":1,"scale":1},"aim":{"kind":"person","person":3,"anchor":[0.35,0.5],"horizontal_fov":136}}]}
```

Suppose the four-second shot below has a person numbered 3 in the recording's analysis. Start with room on their left. Anticipate the turn by 200 ms, let them go through the left edge, and then look down the run.

```json
{
  "op":"plan_panorama","id":"pass-by",
  "keys":[
    {"at":{"ticks":0,"scale":1},"aim":{"kind":"person","person":3,"anchor":[0.68,0.45],"target_height":0.28}},
    {"at":{"ticks":1,"scale":1},"aim":{"kind":"person","person":3,"sample_at":{"ticks":6,"scale":5},"anchor":[0.48,0.47],"horizontal_fov":62}},
    {"at":{"ticks":5,"scale":2},"aim":{"kind":"hold"}},
    {"at":{"ticks":4,"scale":1},"aim":{"kind":"angle","yaw":90,"pitch":-6,"horizontal_fov":84}}
  ]
}
```

Times are relative to the shot. Each key needs a strictly later `at` than its predecessor. The first and last poses extend to the shot boundaries. A key may sit on the end boundary. Observations must be inside the shot, so a terminal person key needs an earlier `sample_at`. The planner resolves both times through the speed map, shot offset and clip trim.

- **Person** uses the center bearing of the measured box, independent of the smoothed preview direction. The two normalized `anchor` coordinates start at the top left and pin a precise position. Without an anchor the planner measures lateral movement within 300 ms on either side in shot time. Stillness and missing observations reduce the lead. With neither size field it fits the preset height within the usual zoom stops. For an exact request choose either a horizontal field of view in degrees from 1 to 170 or a `target_height` above zero and at most one. Height is the projected vertical span of the angular box divided by the taking height. Wide views can give two solutions near a corner. The planner looks for the narrower one first. Clipping the box at the frame edge would change the reading, so the returned bounds can extend outside the frame.
- Set `sample_at` later than the key to anticipate motion, earlier to lag. The desired placement applies to the sampled bearing. The person in the current picture can be elsewhere. A missing or hidden person returns an error. Use an angle or hold during a loss.
- **Angle** sets a locked `yaw`, `pitch` from −90 to 90 and `horizontal_fov`. Both angle and person allow `roll` in degrees, defaulting to zero. Yaw and roll take the shorter route through a wrap. Add intermediate keys for a longer turn.
- **Hold** repeats the entire preceding angle and lens at this time. A key's optional `easing` controls the interval that follows. The default is `monotone`. The separate `"easing":"hold"` keeps the outgoing value until an abrupt change at the next key.

Inspect `data.keys`, including `source_at`, the calculated angles and the optional `subject`. Its `observed_at` is on the recording clock. Connected tracks resolve to their first number. The positions describe the measured box at that time. They cannot account for occlusion by another person or artwork. The lens stays independent of later tracking edits.

Check `releases_follow` and `replaces_motion`. Applying the proposal replaces the shot's framing with a locked lens, keeps the stitch mode and base field of view, and detaches any previous camera animation. A shared animation remains available to other shots. A fixed angle needs no motion. Copy the returned `edits` array into one `apply` request using the working token from before planning. An unchanged plan has an empty array. For a historical query, review differences against the live shot and plan again on the intended working copy before applying. Inspect `camera_keys` and `frame` or [compare the new angle with a temporary lock](#compare-a-temporary-angle-with-the-cut).

## Measure a move

After applying the proposal, use `panorama_framing` to check the actual composition between keys. For instance, inspect the subject just before, at and after an anticipated turn.

```json
{"op":"panorama_framing","id":"pass-by","person":3,"times":[{"ticks":9,"scale":10},{"ticks":1,"scale":1},{"ticks":6,"scale":5}]}
```

This read takes a shot ID, a person number from its recording and 1 to 4096 times within the half-open shot. It works on a working copy or an optional `revision`. The result includes the original `source`, the linked `person` number and `samples` in request order. Each sample gives the local `at`, original `source_at` after retiming and `framing` at the displayed instant, even if a planning key used a different `sample_at`. Only a locked horizon provides an absolute direction without opening media. For body and level angles use the displayed pair in Review.

An `inside` reading has `height` as a fraction and `bounds` in left, top, right, bottom order, normalized to the picture. A `clipped` reading keeps the unclamped bounds when finite. The other states are `outside`, `gap`, `lost` and `untracked`. Only `inside` reports a height. Use these readings to find moments worth reviewing. A deliberate exit can be part of the shot.

## Follow a person

A tracking pass is optional and belongs to one original. Analyze the untrimmed source with the direct agent. This runs locally on the media host and can take longer than playback. It leaves the project and the open viewer untouched. The full recording is the default. Supply an optional `span` in recording time for a shorter pass.

```json
{"op":"analyze_panorama","id":"sphere"}
```

The response's `data` is one `set_panorama_tracking` edit. Put that object in `apply.edits` with the working token from before analysis. Pass large requests on standard input. Review the source before adding a shot. Reanalysis replaces the pass, including its range and local person numbers. Check any explicit person choices before applying a replacement. Use `tracking: null` to remove a pass after releasing dependent shots.

- Within an analyzed range the original and its trims use automatic framing. **Auto · Travel** follows a person ahead along the measured direction of travel. **Travel** looks down the run when there is no credible subject ahead. With insufficient motion the camera uses its smoothed mount heading. Existing shots keep their authored framing. A saved shot must opt into follow.
- In Camera view, pause and move the pointer over the fitted picture. Brackets indicate selectable people. The active one is green. Click another person to switch while paused or playing. Scroll to zoom while following. Drag to take over manually.
- A click locks that person even when they move behind the mount. During a long loss, **Lost · Hold** keeps the last observed bearing. Move back to the tracked interval to reacquire them. Before their first observation the camera uses that first bearing. **Following #7** identifies a personal lock. The number stays the same through any tracks explicitly connected for that subject. The inspector shows the saved **Shot follow** setting. Only the monitor reflects a temporary selection.
- In a sequence, **Cut** identifies the saved angle of a manually composed shot. Picking a person from that angle starts a temporary follow with auto zoom. A manual monitor zoom or an authored follow with its own lens keeps its setting. The temporary follow stays on consecutive shots from the same recording when the input times meet exactly, including through trims and speed changes. A gap, replay, blend, different recording or change between air and water keeps its own camera. A free angle only applies to the placement where it was chosen.
- The person button returns from a lock or a free look to automatic framing. Press it again to hold the current angle. Double-click to restore the saved camera and zoom. The inspection changes only B and never writes an edit.
- `view.panorama_targets` describes the displayed image, with original time, leader, selected number and visible hit regions. `bridging_gap` means the camera is moving between sightings without a selectable box. `holding` is true when the camera has no reliable path and keeps the last bearing. `travel_yaw` is the estimated travel direction in locked degrees, or null when unavailable. `center` and `half_size` are fractions of the complete surface, measured from the upper left. `shown_panorama` carries the resolved yaw, pitch and lens.

When a temporary follow spans several placements, `view.panorama_override.through` maps each covered placement ID to its shot ID. The override's own placement identifies the anchor. Read `shown_panorama.placement` for the displayed shot. Reset the inspection at any point in the take to see its authored angle at the same time.

For live inspection send a `look_around` camera with a panorama projection and locked horizon. Use `"follow":"ahead"` for automatic selection or `"follow":{"person":3}` for a number from the current tracking pass. A manual yaw and pitch without follow take over the view.

To keep the move in a shot and its exports, use the same projection with `set_camera`. Follow owns yaw and pitch. Remove those animation channels in the same transaction. Roll can still be animated. Zoom keys remain available with manual zoom. This example replaces the whole motion of a shot whose only animation was a turn.

```json
{"op":"apply","token":"TOKEN","edits":[
  {"op":"set_motion","id":"turn","motion":null},
  {"op":"set_camera","id":"turn","camera":{"projection":{"kind":"panorama","horizon":"locked","horizontal_fov":78,"follow":"ahead"}}}
]}
```

The analyzer projects overlapping perspective views, detects full bodies with Vision, and links them using direction, velocity, scale and short-lived garment color. Distant or obscured people may have no selectable region. A short interruption can carry the camera between known sightings of one subject. A brief gap allows at most two missed samples and endpoints no more than 0.65 seconds apart, with a small turn in both measured and damped directions.

A personal lock can also pass behind a foreground skier for three or four missing samples. The endpoints must be within 1.05 seconds. Exactly one larger track must cover the interpolated position at every missing observation. The same track must cover the entire crossing. Both the measured and fitted turns must stay within 12 degrees and 15 degrees per second. Otherwise the lock holds. Automatic selection keeps its shorter retention window. The camera can cross the rear seam without exposing a pick region at a missing sample. A long interruption never transfers the lock to an unrelated track. Outside the pass automatic framing returns to a level view.

For an air recording, the analyzer compares pairs of downward views in a fixed world orientation. It looks for agreement between patches across the ground and filters the resulting bearings across time. The automatic camera prefers sustained subjects close to that bearing. It checks about a second ahead when enough of the run is visible. A brief crossing or a slight decrease in a distant skier's apparent height should not cause an immediate switch. This estimates who stays ahead. It cannot measure a person's absolute ground speed. A ski pole can rotate independently of the run. A stationary camera, blank snow, independently moving surfaces or unreliable texture can make direction ambiguous. Underwater calibration disables ground measurements. When the heading comes from the mount, the last reliable sighting of the skier ahead also helps retain the subject through a pole turn.

To update only automatic framing using an existing analysis, keep the original interval and grid. This preserves person numbers, the chosen easing, precision of the observations and individual lock directions. The automatic camera considers confirmed links across a change of local number. A nearer detection can hide a predicted pick region during a crossing. The returned edit still requires a transaction.

```json
{"op":"analyze_panorama","id":"sphere","reuse_people":true}
```

### Pick someone outside the current angle

Pause in Camera view and click the two-person icon next to the follow button. Each card shows a different track in the full 360° recording at the same source time. The number is local to the recording. A distant subject can look soft when enlarged. Use the pictures to check a track before trusting its number across a crossing.

- **In view**, **Edge** and **Out** describe the current camera, or B in a comparison. A person who has left the shot can still be observed on the other side of the sphere.
- Click a card to follow that person without moving the playhead. Open the split comparison to see the saved angle alongside the lock. Click another card to switch on B. Double-click the preview to return to the edit.
- Scroll to see more cards. Press Esc or click outside to dismiss the picker. It closes when the displayed frame or document changes. During playback you can still click someone in the picture.
- A gap, lost track or time outside the analysis supplies no card for that person. The camera can keep an existing lock during the interruption.

In `view.panorama_targets`, `source` and `source_at` identify the displayed recording and instant. Use `subjects` for all current observations across the sphere, including those outside the picture. Each element has an `id` and [`framing`](#measure-a-move). The `people` list contains only pointer regions on the displayed image. Pass the selected number to `look_around` with `"follow":{"person":3}` and `"auto_zoom":{"response":"quick"}` for a fresh personal inspection. The picker and its pictures stay out of the project and exports.

### Reconnect a known person

Check both sides of an interruption visually before linking tracks. Use the recording's local numbers in time order. A number can also refer to an already linked group. Distinct groups must have nonoverlapping visible intervals. Use a direct request, then inspect and apply its returned `set_panorama_tracking` edit with the same working token.

```json
{"op":"reconnect_panorama","id":"sphere","people":[7,19,32],"recover":true}
```

Without `recover`, the link can be prepared offline. A short gap can use the two confirmed endpoints. Longer or uncertain gaps hold the last known angle until the next confirmed track. With `recover: true`, Review checks the original around short gaps in a narrow view. When both tracks have nearby sightings, the search follows the change in turning speed. Otherwise it searches at a constant angular rate. Only a detection in the recording can add a selectable region. It needs a reliable match at each endpoint and enough consistent local detections. It rejects close ties and candidates already covered by another visible track. A blank interval or a large change in direction can still leave a gap. Review the crossings before publishing. A visual match cannot prove identity.

The pass stores each connection in `tracking.subjects` as a list of local track numbers. The first number identifies the person in sampled views. Older cuts can still refer to any member. Measured gap samples have their own track numbers. They do not replace existing observations or redirect the automatic shot. Keep the earlier revision for comparison or undo. A later `reuse_people` analysis retains the connections. A fresh person analysis assigns new numbers.

Saved samples contain source times, local numbers, angular bounds and damped camera directions. Colors and source pixels stay out of the pass. Seeking, trimming, retiming and export sample those directions on the same recording clock. They do not run the detector again.

New passes and recovered connections aim higher on a nearby subject to leave room for the head. They damp azimuth more strongly near the poles, where a small movement can spin the picture. When two nearby sightings belong to a single short turn, recovery smooths the motion across both ends without adding a target in the middle. The fitted directions leave the original zoom, roll and bounds in place.

New passes set `tracking.easing` to `monotone`. The virtual lens changes speed continuously between observations, including across the rear meridian. The pick regions still follow the observed bounds. The field uses the same outgoing curves as animation keys. A pass without the field keeps linear interpolation.

Changing sensor timing or the camera path on the same recording updates the picture without restarting sound. Adding sightings can extend a temporary selection. All earlier source times and bounds must still match. A box hidden during a short crossing can keep its previous coordinates while the camera bridges the gap. Editing the authored camera, removing the pass or assigning a different set of bounds to the selected number releases the corresponding override.

## Keep a person at a steady size

An analyzed original and its trims use auto zoom while following. In the monitor the vertical arrows in a frame sit next to the person button. The multiplier is the current focal length relative to the base lens. A lit button means the lens can move. Click it to hold the displayed zoom. Click again to resume with the same target height, limits and response, including a temporary choice from the agent. On a free look the same button starts automatic framing. Scroll over the picture to take control of zoom while keeping the selected person. Dragging releases both controls. Double-click to restore the source or taking camera. These actions affect only the working view in a comparison.

When you first pick someone in an original, a trim or a manually composed shot, **Quick** follows sustained changes of distance during a close pass. It can move the lens faster, so the background changes size faster too. **Smooth** favors a slower move. The automatic view along the run starts in Smooth. Picking a person keeps an existing monitor lens or a shot's saved follow settings.

**Option-click** the lit auto zoom button to switch between Quick and Smooth in the monitor. Look for the name beside the multiplier in a wide window or hover over the button in a narrow one. The choice applies to the inspection across consecutive angles. The Inspector still shows the saved lens.

During a manual hold, `view.panorama_override.held_auto_zoom` reports the settings to resume within this inspection. A wheel gesture starts at the displayed zoom even beyond the normal wheel range. Resetting the view discards the temporary choice. The saved camera is unchanged.

Use the same option in a live inspection, a single frame or an authored camera. This live request follows a selected person.

```json
{"op":"look_around","camera":{"projection":{"kind":"panorama","horizon":"locked","follow":{"person":3},"auto_zoom":{"target_height":0.225,"min_fov":35,"max_fov":148}}}}
```

A saved shot opts in explicitly. This example replaces a zoom-only animation with adaptive framing. Keep any desired roll channels when editing a shot with other motion.

```json
{"op":"apply","token":"TOKEN","edits":[
  {"op":"set_motion","id":"turn","motion":null},
  {"op":"set_camera","id":"turn","camera":{"projection":{"kind":"panorama","horizon":"locked","follow":"ahead","auto_zoom":{}}}}
]}
```

- `auto_zoom: {"response":"quick"}` selects Quick in a preview or an authored shot. The omitted response and `"smooth"` both select Smooth. A camera with Smooth omits the response field on readback.
- `auto_zoom: {}` uses the defaults shown above. Omit it or send `null` for fixed or animated manual zoom. A saved automatic camera requires follow, a unit base multiplier and no zoom channel. Its horizontal field of view still defines 1×. Roll can be animated.
- The default aims for 22.5% of the picture height. It allows small changes around 20–25% so a turn or a crouch need not move the lens. The 35° horizontal stop leaves room to see the route on a distant approach.
- `target_height` is a fraction of the taking frame, from 0.05 to 0.9. A smaller target leaves more room for the run. Both limits are horizontal fields of view in degrees from 1 to 170. The minimum bounds how far the camera can push in. The maximum bounds how far it can pull back. Keep the minimum at or below the maximum.
- Read the actual zoom in `shown_panorama.camera.zoom` or the evaluated `picture.camera.zoom`. The Camera row draws the saved move even without authored keys. The Inspector retains the saved shot settings while the monitor shows a temporary inspection. A preview reduction or letterbox keeps the taking aspect ratio.
- Framing uses the visible person's projected bounds and the damped camera direction. Lead changes share one path. When the current subject is coming closer, the lens can wait before pushing in on a distant successor. A locked subject uses only its own observations, including reviewed links. A long personal loss holds the zoom. A brief gap between leaders holds similar framing. Across a longer empty run the lens opens up and prepares for the next person before they appear.
- A time median suppresses short size changes. A tolerance band holds the lens during small fluctuations. Planning on both sides of a turn limits the change of visible scale at the center and allows an early pullback near the frame edges. Quick also suppresses small reversals within the size tolerance. A soft change of speed matters more than an exact percentage. Very distant people can remain small. Close or partly detected bodies can still extend beyond the gate. Enlarging a small detection cannot supply missing detail.

## Correct rolling shutter

Horizon control sets the virtual camera's orientation. Person tracking chooses where to aim it. If the background still wobbles during a fast turn, check the sensor scan. A single body orientation for an entire frame cannot represent motion between the top and bottom of a sensor.

For a recording with high-rate attitude packets, measure the first and last row times in milliseconds. Use the first motion timestamp of the recording plus each frame's presentation time as the origin. The example values below are illustrative. Fit against several rapid turns with textured, distant backgrounds. Check other turns before publishing. A different capture mode can have different timing.

```json
{"op":"apply","token":"$token","edits":[
  {"op":"set_panorama_readout","id":"sphere","readout":{"first_row_ms":1,"last_row_ms":15}}
]}
```

Use the original media ID. Both times must lie within one video frame. A decreasing pair represents reverse scan. Review shows **Row correction** on the source and in the panorama shot inspector. The same times apply to the entire recording and its trims. Both lenses use their own sensor coordinates. Source inspection, tracking analysis, sequence playback and export all use the same correction. The correction leaves the field of view, saved tracking path and audio timing intact.

The reader samples nine orientations across the scan using the measured packet cadence. The GPU interpolates by physical sensor row, then refines the row using the corrected ray. Missing high-rate data, a broken clock or a scan outside available samples causes an explicit rendering error. Send `"readout":null` to return to the original single pose per frame. Earlier revisions and uncalibrated recordings keep that behavior. Correcting the scan cannot remove motion blur, recover occluded pixels or cancel translation past nearby objects.

## Set a recording-specific underwater fit

Use `set_panorama_calibration` inside `apply`. This targets the original media ID. Each eye has its own coefficients, constant over the recording. Trims share them. For a recording that surfaces, choose Water and Air on separate shots when necessary. A frame split by a waterline can require spatial correction outside this model. Raw views and implicit panorama cameras select Water when the source has a fit. An explicit `stitch` on a shot takes precedence. Set `water` to `null` to clear the fit.

All numbers below are synthetic. Measure the recording before choosing them. A different housing, lens or medium may change the projection.

```json
{
  "op":"apply","token":"TOKEN","edits":[
    {"op":"set_panorama_calibration","id":"sphere","water":{
      "front":{"center_scale":0.8,"edge_degrees":72,"rim":{"sensor_degrees":105,"water_degrees":84}},
      "rear":{"center_scale":0.8,"edge_degrees":72},
      "margin_degrees":1
    }}
  ]
}
```

- `center_scale` is the ratio of water angle to factory angle close to the optical axis.
- `edge_degrees` is the measured direction in water at a factory angle of 90 degrees.
- An optional `rim` supplies one measured ray beyond that circle. It can recover more pixels along a diagonal than along the sides of a square sensor. Omit it when the outer mapping is unknown.
- `margin_degrees` reduces both angular limits to exclude soft outer regions. It leaves the map inside the limits unchanged.

Review renders uncovered directions as opaque black before shot processing. The nominal minimum gap assumes opposite axes. The physical lens rotations, square sensor and perspective of the viewing camera determine its shape. A black region can include excluded or uncalibrated pixels. Its width alone cannot prove that every ray was absent. A single radial fit cannot correct close-range parallax, blur, a moving waterline or independent movement between comparison frames. Inspect more than one direction and time before using an edge in a finished shot.
