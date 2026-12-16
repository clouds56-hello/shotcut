# Framing and image processing

Use **Framing** to see the area that will reach the edited picture. The viewer
shows the uncropped source, dims the area outside the camera, and draws a teal
outline with a thirds grid. An amber mark indicates the subject's horizontal
position and vertical extent when the clip supplies a visible guide. A missing
mark means there is no usable guide at this point. The renderer does no subject
detection.

- In the library, **Suggested** identifies a path from clip metadata. Viewing it
  leaves the edit unchanged. **Full frame** means the camera is neutral.
- In a sequence, **Applied** identifies a camera path saved on that shot.
  **Bypassed** shows the neutral camera while retaining the saved keys.
- **Source** shows the original picture at the same playhead time. **Program**
  shows the composed picture. From Program, Source and Framing follow the
  shot selected by the timeline. During an overlap, click **A** to lock the
  outgoing input or **B** to lock the incoming input. Click the same letter
  again to follow the timeline. Press `G` to toggle framing. Hold the `B` key
  or the eye button to see the original of the current shot. Releasing it
  returns to the previous view.
- Open **Camera** in the sequence Inspector to browse the keys at their timeline
  times. The library’s **Details** and the compact **Effects** strip use shot
  output time. The timeline converts both source and shot keys through the
  same playback clock. **Loop join** repeats the region around a cut.

## Camera coordinates

The origin is the top left of the source. X increases to the right and Y
increases downwards. A neutral pose has the following values.

```json
{ "center_x": 0.5, "center_y": 0.5, "zoom": 1.0, "roll_deg": 0.0 }
```

Both center coordinates are fractions of the source dimensions. Zoom ranges
from 1 to 8. At 2× the camera sees half the width and half the height. Positive
roll rotates the displayed image clockwise. The allowed range is −360° to 360°.

For an output point measured from the center of the fitted picture, the
compositor samples the source at

```text
source_x = center_x + (cos(roll) * x + sin(roll) * y / aspect) / zoom
source_y = center_y + (cos(roll) * y - sin(roll) * x * aspect) / zoom
```

The aspect correction preserves distances in pixels. The framing overlay uses
the inverse of that same matrix. Validation checks all four rotated corners on
the 16∶9 edit canvas. Interpolation can push a corner past the source edge even
when both keys fit. At those instants the camera increases zoom as needed for
the angle and constrains the center. Differently shaped sources retain their
aspect ratio with black bars, and the constraints are recomputed at the
decoded source aspect.

## Image controls

A grade holds a `color` object and a `filters` object. Omitted controls default
to zero, except for `lut_strength`, which defaults to one. The same schema
applies to a shot and to the global look.

| Control | Range | Effect |
| --- | --- | --- |
| `exposure` | −4 to 4 stops | Brightens or darkens the image using an approximate 2.2 display gamma |
| `temperature` | −1 to 1 | Moves from cool to warm |
| `tint` | −1 to 1 | Moves from green to magenta |
| `contrast` | −1 to 1 | Changes contrast about a 0.45 pivot |
| `highlights`, `shadows` | −1 to 1 | Adjusts bright and dark regions independently |
| `saturation` | −1 to 1 | Scales chroma from monochrome to twice the source value |
| `sharpen` | 0 to 1 | Adds local edge contrast |
| `glow` | 0 to 1 | Blends light from adjacent bright areas |
| `vignette` | 0 to 1 | Darkens the outer edges of the picture |
| `grain` | 0 to 1 | Adds monochrome noise seeded by output time and pixel |
| `lut` | Filename or null | Selects a local 3D color table |
| `lut_strength` | 0 to 1 | Blends the table result with its input |

The LUT directory accepts regular `.cube` files up to 32 MiB. Supply the
basename only. Each table needs one `LUT_3D_SIZE` from 2 through 65 and exactly
that many cubed RGB rows, with red varying fastest. Optional input domains
use `DOMAIN_MIN` and `DOMAIN_MAX` or `LUT_3D_INPUT_RANGE`. The default domain
is 0–1. Sampling uses trilinear interpolation. Symlinks, invalid ranges,
nonfinite values, 1D tables and extra rows are rejected.

## Picture opacity

A [V1 placement](effects.md#fade-a-v1-shot) can fade to or from black. Its
opacity changes linearly in sequence time. The first frame at or after the
shot start is black for a fade in. The last frame before its exclusive end
is black for a fade out. This also applies when an edit falls between frames
or a fade is shorter than a frame. The inner endpoints stay at the requested
time. A range export samples the original envelope without restarting it.

For a single image, Metal scales the graded result after the sequence look,
so raised shadows and grain cannot lift the black endpoint. During a transition
each shot scales its own graded picture before the blend. The sequence look
runs once over the blend, with fully faded inputs treated as matte. Source
and Framing bypass picture opacity. The output file has an opaque black
background.

## Rendering and checks

Preview and export call the same macOS Metal kernels. Each input is a packed
top-down BGRA8 SDR frame. The compositor applies camera sampling, sharpening,
glow, color, LUT, vignette and grain before blending the two shot layers. The
global look runs once on the result. Intermediate textures are half-float RGBA.
The final frame is opaque BGRA8. Different decode resolutions and encoders can
change fine detail between a preview and an export.

The supported joins are a hard cut, dissolve, fade through black, horizontal
whip with motion blur and a blurred dissolve. Each transition receives its
progress from the [video curve](timing.md#shape-the-video-transition). For a
dissolve this is the incoming weight. Fade through black reaches black at
50% video progress. Whip uses the shaped progress as the input to its own
travel and shutter functions. A linear curve preserves the original motion.
Framing skips image processing and blending so the
overlay remains legible on the original shot.

The build uses the Xcode command line tools for the native bridge. Metal
compiles the embedded shader when a rendering worker starts. A headless test
suite uses synthetic images and requires access to a real Metal device.

```sh
cargo test compositor -- --include-ignored
```
