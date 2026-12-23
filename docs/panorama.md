# Reframe a dual-fisheye recording

Import a supported DJI OSV as one source. A trim keeps both lenses, the original audio and the recording clock. A shot aims a perspective camera within that source. Using the filmed result of the shot as a new input gives a flat picture.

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

Omitting the projection in a temporary view inherits the resolved panorama lens. To make a repeatable edit, create a shot with a panorama camera or change one with `set_camera` and `set_motion`. Positive yaw looks right. Positive pitch looks up. Zoom multiplies focal length. Angles are in degrees. A continuous turn through the rear can use 170 to 190 degrees. The camera stays at the center of the sphere.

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
