# Rendering pictures

The editor evaluates the requested sequence or shot at an exact source time. The render crate compiles the resulting picture on demand. It has no file format or window dependency. The caller resolves a media ID and timestamp into a GPU input. A missing input is an error.

## Composition

The root uses the input's center as the origin and fits it to the shot canvas. X points right, Y down and Z toward the camera. A layer transform places its center and two local axes in its parent. A nested scene inherits that transform. A virtual clip of a shot retains its own camera and image processing. It becomes a plane in the parent. Positive camera roll rotates the world counterclockwise. With perspective, scale changes by the ratio of camera distance to remaining distance. Planes at or behind the eye are clipped.

Equal-depth layers retain their authored order. Each active flat input contributes a projected quad. The graph culls planes outside the gate and shares repeated samples and filmed pictures within a frame. The graph records each producer's last consumer so intermediate textures can be reused in submission order. Retained pictures hold their own leases. The pool currently budgets 512 MiB of half-float color targets per renderer. Source textures, presentation surfaces, driver allocations and explicit captures have separate lifetimes.

## Type and screen-space processing

Editable titles are independent visual inputs. Core Text shapes each line on the rendering worker. Specify the installed PostScript face name. A missing base face reports its name. Individual glyphs can use system fallback. Fonts are external to the project, so matching faces matter for replay on another machine. The title canvas bounds the whole text block. Explicit lines share a scale that only shrinks type, with a margin for hinted stems. Alignment uses ink bounds. The renderer applies a single straight sRGB tint to the coverage mask. Color emoji and rich text runs are outside this format.

A title texture is reusable across placements. The still budget includes title textures, with a separate limit of 128 cached layouts. Reuse compares the complete text and style. A pinned revision and a working edit can therefore have independent textures under the same object ID.

The [graph](../crates/render/src/graph.rs) first projects the shot through its camera. Screen layers then use the center of that shot's gate as their origin. A separate ordered stack runs in the sequence canvas after the shot aspect fit and any transition. Adjacent overlays can share a render pass. Hiding a layer in the viewer only changes the evaluated preview.

Gaussian blur filters premultiplied linear channels along the two axes. The radius follows the authored sigma in canvas pixels at either preview or export scale. Neighboring taps share bilinear samples. Wide blurs use successively smaller targets to keep the kernel bounded, then return to the requested size. The [pixel tests](../crates/render/tests/pixels.rs) compare alpha with a discrete Gaussian, check downsampled constant images and move an overlay across a blur.

## Shot transitions

A validated project holds an exact schedule and an index by placement. Neither is serialized. Lookup uses the latest start at or before the requested time. During an overlap, each shot has an independent local time, camera and post-processing stack. Each picture is fitted to the sequence aspect before mixing. The [transition pass](../crates/render/src/transition.wgsl) combines premultiplied channels. Dissolves use linear light by default. A display dissolve converts each straight RGB value to sRGB, premultiplies, interpolates all four channels and converts back to linear light with the resulting coverage. Transparent inputs contribute no color. A moving wipe carries its entire soft edge across the frame. At progress zero the incoming picture can skip decoding and drawing. A plain cut needs no second texture or blend pass.

The [GPU tests](../crates/render/tests/pixels.rs) check the four wipe directions, feathering, exposure, transparency and dissimilar gates. The [delivery test](../crates/media/tests/delivery.rs) checks both sides of joins after H.264 decoding and compares stereo samples with a continuous mix. Audio stays on sequence time through every overlap.

## Input time and exact sample selection

The [timing model](../crates/core/src/retime.rs) maps output time to relative input time before applying a trim. Straight intervals use exact rational products with cancellation. A cubic Hermite interval meets its two beats and endpoint speeds. The quadratic derivative is checked at its endpoints and interior minimum to prevent reversal. The native graph draws this derivative as a quadratic Bézier. Inverse lookups search the same monotone function, returning the first occurrence of a held input. Nested filmed clips, scene layers, texture maps and screen overlays follow the same evaluation path.

Authored times retain exact rational arithmetic. Nonlinear interpolation uses 3,528,000,000 ticks per second and remains inside its half-open interval. When an evaluated sum or difference of unrelated source clocks cannot fit a reduced fraction, the sample rounds down and an inverse boundary rounds up on that grid. A decoder seek hint with a denominator beyond Core Media's signed timescale rounds toward the preceding sample. Presentation still compares the unmodified request to the actual recording timestamps. File writing requires a representable output clock.

[The example movie test](../crates/demo/tests/tempo.rs) compares input clocks and lens focus, checks that one pane stays fixed while the others move, and independently decodes frames around the beats and transitions. [The decoder test](../crates/media/tests/video.rs) starts cold immediately before and after a cut with subnanosecond requests.

### Numbered images

A PNG pass is one timed picture source. An asset clock advances by its own rational frame duration. First map the shot or layer time through any trim, speed curve and hold. Choose the frame whose half-open interval contains the result. A frame step from a partial exposure reaches the next real boundary. The same rule drives source inspection, the native monitor and movie export. Transparent pixels use the same path as still artwork. A missing, changed or unreadable member fails the requested sample.

The [reader](../crates/media/src/sources/reads.rs) can decode different cold members of a composed picture in parallel. At most three extra read slots are available with a 32 MiB allowance per slot. Larger work runs on the requesting worker. Repeated references to the same sample can share work. A superseded request is checked before upload. The [texture cache](../crates/media/src/sources/images.rs) accounts for stills and numbered images together under a 512 MiB budget. Moving members also have a 12-picture, 80 MiB rolling allowance. One oversized current member may remain. These are cache limits. A GPU command in flight can still retain its inputs.

## Spherical inputs

A [panorama](panorama.md) uses one source time. Read the two square HEVC images at matching presentation timestamps. Use the selected timestamp to locate the attitude in the constant-rate metadata track. The movie index checks sample sizes, chunk runs, 32-bit or 64-bit offsets, payload bounds and clock agreement before reading metadata. The renderer retains both textures for repeated views. File handles, camera telemetry and texture resources stay outside the project.

Build the perspective gate on the CPU. Apply roll, pitch and yaw, then transform into the camera body with the recorded attitude. Body mode keeps the physical axes. Locked mode uses the initial bearing. Level mode follows the heading, which becomes ambiguous as the optical axis approaches vertical. Use a symmetric window of source attitudes to spread only the excess bearing change around a pole. Physical turns about gravity pass through directly. The window depends on source time and cadence, so a direct seek agrees with linear playback.

The GPU projects each gate ray through the factory rotation, radial distortion and tangential correction of the appropriate eye. Air mode feathers the shared band. Water mode first inverts the measured angular map. Expressing angles in quarter turns, the fitted direction is `t (a + b t² + c t⁴)`. The two-point model has `c = 0`. An optional outer measurement sets the fifth-order term. Check the derivative over the entire supported interval, including its interior extremum. Test both the angular limit and the bilinear footprint against the physical sensor before sampling. If neither eye covers a direction, return opaque black. The same perspective image then enters the ordinary grading, effects and delivery passes.

## Color and output

Straight RGBA inputs use sRGB transfer. Linear-space taps are premultiplied before interpolation to keep invisible colors out of transparent edges. A composite returns linear premultiplied RGBA16F. Flat layers default to linear blending. With `blend_space: "srgb"`, the renderer converts the backdrop and each incoming layer to straight sRGB and premultiplies again before applying source-over or screen. Consecutive draws in the same space share a target. The graph returns the result to linear at the next boundary. It preserves coverage and zero-alpha black. The transfer happens after sampling. Exposure multiplies linear intensity by two raised to the requested stops. Saturation interpolates from luminance. Contrast scales about linear 18 percent gray. Each effect consumes the preceding composite. An explicit capture unpremultiplies to straight sRGB with an 8-bit alpha channel and copies aligned rows into tightly packed bytes.

Run `cargo test -p review-render --test pixels` with access to Metal. These tests execute actual GPU passes, check color and alpha against known values, reverse effect order, use different camera projections, verify visibility and reuse, and keep two comparison outputs alive together. They require no foreground window.

The evaluator samples scalar post controls and individual grade properties before building the graph. Repeated filmed clips retain their local animation. A blur is measured in the owning canvas's pixels. The GPU sees only numeric controls. When importing display-space gains, a multiplier of two in encoded sRGB corresponds to 2.2 stops in a display grade.

### Named grades and 3D tables

Each grade acts on the preceding two-dimensional image. Resolve each shot's passes before a transition, then evaluate the sequence passes once. A title is graded only by later passes in that chain. A filmed shot in an overlay or a texture keeps its own post list. The [GPU implementation](../crates/render/src/color.wgsl) works on straight linear RGB and restores the original alpha and premultiplication.

| Field | Default | Range and meaning |
| --- | --- | --- |
| `space` | `linear` | Use `display` for SDR code values |
| `sharpen` | 0 | 0–1 coverage-weighted local detail |
| `glow` | 0 | 0–1 highlight diffusion |
| `exposure` | 0 | −16 to 16 stops |
| `temperature`, `tint` | 0 | −1 to 1 on the cool to warm and green to magenta axes |
| `shadows`, `highlights` | 0 | −1 to 1 luma-weighted offsets |
| `slope`, `offset`, `power` | RGB triples of ones, zeros, ones | Per-channel multiplier 0–8, addition −2 to 2 and signed power 0.1–4 |
| `contrast`, `pivot` | 1 and 0.18 | Multiplier 0–8 around a gray value 0–1 in the working space |
| `saturation` | 1 | 0–8 relative to Rec. 709 luminance |
| `lut` | absent | `source` names an imported table. `space` defaults to `srgb` and also accepts `linear`. `amount` blends the lookup from 0 to 1, default 1 |
| `vignette` | 0 | 0–1 radial attenuation in the owner's frame |
| `grain` | 0 | 0–1 monochrome display-space grain, seeded by the local clock |
| `amount` | 1 | 0–1 linear blend of the complete grade against its input |

Controls run in table order. For a signed power, raise the magnitude and restore the sign. The lookup converts to its input transfer, maps the declared domain onto texel centers and clamps coordinates to the lattice. Sample trilinearly in a 3D half-float texture with red varying fastest. Convert the result back to linear before blending. The renderer skips neutral passes. Output can exceed the unit range up to the limits of the intermediate half-float format.

The display controls adapt the balance, tonal weights and halo response of the V1 compositor to a V2 post pass. In `display` mode the pass encodes straight color using the sRGB curve, uses a 2.2 gamma approximation for exposure stops, then decodes to linear before table evaluation and the final mix. The linear default keeps direct exposure scaling. Balance changes the relative channel gains. Luma ramps weight light below 0.65 and above 0.35 in the selected space. Glow gathers premultiplied samples at three radii relative to picture height, excludes hidden color and preserves center alpha. The same pass runs in a nested picture, preview, still and movie.

Check warm and cool patches, tint, dark and bright patches, transparent edges, a blended lookup with a different space and partially bypassed corrections. A neutral pass leaves out-of-range values intact. Compare an active pass against its bypassed picture and verify the working token stays fixed.

Import `.cube` files using the usual media workflow. The [reader](../crates/media/src/cube.rs) accepts one `LUT_3D_SIZE` from 2 through 65, comments, an optional title, optional `DOMAIN_MIN` and `DOMAIN_MAX` triples or one `LUT_3D_INPUT_RANGE` pair. Each axis defaults to 0–1. All axes must have positive extent. Reject 1D shapers, extra rows, non-finite values, files over 32 MiB and lines over 64 KiB. A table has a portable locator, domain and full digest. It can feed a grade. A visual layer, clip or sound cannot use the table directly.

### Color scopes

The [compute pass](../crates/render/src/scopes.wgsl) reads the current scene-linear, premultiplied picture over black before encoding or clipping. Each pixel contributes once to the four distributions, including transparent black. Track fully transparent pixels separately. Count values strictly below zero or above one per channel, then count affected pixels once per limit. A saturated white at exactly one has no high excursion.

Clamp to the display interval, apply the sRGB transfer and bin each channel and its weighted luma (0.2126, 0.7152, 0.0722) at the nearest 8-bit code. Counts are for the rendered RGB picture before codec losses and chroma subsampling. Use the same vertical scale for both monitor plots. Each 64 × 64 tile accumulates into local memory. A reusable 4,132-byte buffer carries the reduced counts back to the CPU. Preview queues this before presentation and collects it after the display submission. No scope readback runs while scopes are hidden. Warning stripes only affect the preview surface.

## Windows media path

The [Windows reader](../crates/media/src/windows/reader.cpp) supplies a seekable
Windows file handle to FFmpeg. It rejects nested opens by demuxers. Presentation
time selects the sample across holds and seeks. The decoder skips converting
preroll and missed playback slots and keeps a bounded history of adjacent times.
Eligible 8-bit, progressive,
SDR H.264 and HEVC inputs with a declared 601 or 709 matrix use luma and chroma
planes. Untagged, alpha and unsupported inputs use the RGB path. Large frames
use the whole-frame converter with four slice workers. Reuse one aligned upload
buffer per device once a GPU transfer completes. Each resulting texture has
independent storage, including when retained for a neighboring frame. The same wgpu
post passes produce stills, playback and the picture for export.

The GPUI monitor receives BGRA from a reusable transfer target per pane. After
a hidden layout, request a native paint so the D3D11 renderer retires queued
atlas uploads even while the window stays invisible and inactive. The
[D3D11 atlas](../vendor/gpui_renderer_d3d11/README.md) reuses a released
texture and view only for another dedicated BGRA image of the same dimensions.
The renderer accounts for idle resources separately from compositor allocations.
Windows uses DirectWrite for text and XAudio2 for local playback. A hidden
viewer uses the in-memory sink. The MP4 writer requests the hardware H.264 encoder
when selected and supports software x264. AAC audio uses the common 48 kHz mix.
See [Windows setup and verification](windows.md).

## macOS media path

AVFoundation reads video in presentation order. Each decoder retains a current sample and up to one future sample. It seeks via mapped presentation timestamps, falling back to earlier preroll when necessary. A worker keeps at most four active video cursors across all recordings. It chooses the nearest cursor that can keep advancing. This lets two different trims of one recording play together, including when both sides refer to the same asset ID. The least recently used cursor is recycled at the limit. The renderer shares decoder surfaces through the same Metal device. Each texture retains its Core Video buffer through GPU completion. PNG and JPEG stills are uploaded once per cached file identity. Other media formats depend on installed system support.

For supported H.264 and HEVC recordings the [native reader](../crates/media/src/reader.rs) requests a bi-planar 8-bit 4:2:0 sample. The [Metal bridge](../crates/media/src/surface.rs) imports Y and CbCr as R8 and RG8 without copying the frame into a full-resolution RGB surface. Track selection requires a single, opaque SDR description with a recognized matrix and codec configuration. Alpha, unknown matrices, higher bit depths and unsupported descriptions keep the system BGRA conversion. A decoder or texture import failure retries the selected timestamp once as BGRA.

The [shared sampler](../crates/render/src/sample.wgsl) reads both video and full range, using the decoded buffer's range, the track's BT.601 or BT.709 matrix and the existing SDR display transfer. Chroma reconstruction follows the system's RGB output as measured with a single impulse on each axis. Convert four neighboring luma positions into linear RGB before bilinear interpolation. Spatial textures use the same sampling code as flat artwork. Rotation remains in the input transform. [Input checks](../crates/media/src/reader/tests.rs) compare decoded colors, alpha, chroma phase, scene textures and exact presentation times across a rotated variable-rate hold.

The native monitor path writes both planes of a full-range 4:2:0 Core Video surface. Its conversion matches GPUI's current shader. The encoder uses a separate BGRA target, explicit BT.709 output tags and H.264 compression. Both consume the same linear composition on the GPU. A render worker waits for GPU completion before a different queue can consume the surface. No CPU round trip is required between those passes. This is an SDR path. HDR, wide gamut conversion, additional view transforms and asynchronous handoff need separate validation.

Each monitor pane has a [Core Video pool](../crates/media/src/surface.rs) at its current size. One completed picture can stay on screen while the renderer fills another. The two-surface allocation limit applies to each pool. Playback can retain more complete pictures under its normal lookahead budget. If the window, Metal or the playback queue still owns both surfaces, the worker obtains a separate buffer immediately. Resizing retires the old pool. Leaving comparison retires the second pool. Thumbnails and encoded movies use separate storage.

An explicit audio placement can use an audio file, a clip, or a video with an audio track. The mixer works in stereo at 48 kHz, maps sample boundaries to exact times and decodes bounded windows. Gain multiplies a placement or recording envelope. Stereo balance attenuates one channel. Only the final sum is clamped. An MP4 with sound uses AAC. The exporter advances the earlier timestamp when both streams accept data and continues the other stream when the muxer applies backpressure. Each input finishes independently. A video shot alone is silent unless its sound is placed on the sequence.

The [sample mixer](../crates/media/src/mix.rs) uses half-open integer ranges. The first output sample on or after a key has the new value on a hold. A fractional placement start contributes the remaining fraction to the original time before choosing the input sample. Volume interpolation uses the absolute sample position throughout. The [interval index](../crates/core/src/sound/index.rs) skips inactive cues and restores authored order even with long beds across many short cues.

Each mixer opens recordings on demand with up to four decoder handles and 24 one-second stereo PCM windows. Windows are aligned to the recording clock with up to 250 ms of preroll, independent of transport jumps and clip boundaries. Multiple trims of one asset share those windows. A silent fader or an entirely zero curve can skip decoding. The [levels report](../crates/media/src/mix/report.rs), waveform analysis, preview and delivery use the same pre-clamp and output samples. The preview meter uses only samples behind the playback cursor. The [audio checks](../crates/media/tests/delivery/mix.rs) compare fractional edits against evaluated times and decode the exported AAC independently.

Tests generate temporary media with FFmpeg and use FFprobe to check encoded tags. They decode a 4K recording forward and backward, inspect both Core Video output formats, require hardware H.264 encoding for a short two-shot cut and compare its decoded output with reference pixels. They also verify sound through a cut, silent margins, preservation of an existing output and cleanup after a missing input. Run them on a Mac with Metal and the hardware encoder available.

## Motion and constraints

A shot camera and a scene layer each accept an optional `motion` value. Use `{"kind":"asset","id":"drift"}` to reference an animation object or `{"kind":"inline","animation": ...}` to embed the same duration and channels. Create or replace these through a normal editing batch. Object inspection returns authored values. Picture inspection returns the evaluated camera and transforms.

A channel names one property and a strictly increasing list of keys. Each key includes a local time, value and optional outgoing easing of `linear`, `smooth`, `monotone` or `hold`. Monotone motion uses the harmonic mean of consecutive rates along the same direction and flattens at reversals and endpoints. This adapts the V1 camera interpolation to scalar V2 channels with exact rational key times. For a flat orthographic input the optional `keep_covered` camera policy fits the rotated gate after interpolation, then limits center movement to the available image. Values outside the keyed interval hold the nearest key. A direct channel supplies an absolute property value. Use X and Y on either target, zoom and roll on cameras, and Z, width, height, rotation, opacity and deformation on layers. Invalid targets and multiple drivers for the same property are rejected.

For deformation, a layer can carry a regular mesh with 2 to 64 columns and rows. Each vertex has a local displacement expressed as fractions of width and height. The GPU interpolates texture coordinates over the displaced triangles. The deformation channel scales the offsets from zero to full strength. A nested scene must first become a filmed picture before its composite can be deformed. An attachment uses the undeformed rectangle by default. For a surface anchor, locate the UV inside the original grid, split the cell along the upper right to lower left diagonal and interpolate the three posed vertices with the same barycentric weights as the image shader. Apply the complete world transform to this point before calculating the camera or dependent constraint. Sampling a folded or hidden part still returns the material point. A lit panel can carry the same grid as an unlit drawing. Other geometry keeps its own topology.

### Scene time and roles

A scene may have a `rig`. Its bindings each have a local ID, a scene span, an animation offset, an asset or inline animation, and a map from role to layer ID. Name the role in each channel's `target`. Named and direct channels live in separate animations. One named channel may control the hand's X offset while another controls the body's X offset.

At each scene sample, evaluate layer-local motion and apply active bindings. A binding uses the time `offset + scene time - span start`. Beyond the last key the value holds. The binding releases its properties at the exclusive end of the span. Relative bindings add X, Y, Z and rotation to the authored transform and multiply the layer's dimensions and opacity. Deformation always uses the supplied amount. Absolute bindings replace values. Distinct properties can come from different cues. Two bindings may drive the same property in adjacent spans.

### Local coordinates and connections

Anchors and pivots use normalized coordinates on the layer, with the origin at top left and a default of `[0.5, 0.5]`. The scene origin is at center. Positive Y points down, positive Z approaches the lens and positive angles turn clockwise. Lengths are scene units before projection.

- A parent moves the child's pivot to the target point plus the child's XY offset in the parent's axes. Its rotation adds to the local rotation. The child's dimensions stay independent. Its Z is an offset from the parent.
- A follow constraint keeps the local offsets and angle aligned to the scene axes. The selected anchor on the parent still moves with the parent.
- Look-at points the child's positive X axis at an anchor from its pivot, with an optional offset in degrees. Coincident points retain the starting rotation. The same layer can have one attachment and one aim.
- Two-bone IK fixes the first segment at the root anchor and reaches toward the goal in the XY plane. Each width is a segment length. Bend can be `clockwise` or `counterclockwise`. The reachable distance is between the absolute length difference and the sum. A goal outside those limits produces an `unreachable` link from the clamped tip to the requested goal. Both segments inherit root depth plus their own Z offsets. Keep these offsets equal for an unbroken joint under perspective.

Validation compiles the constraint order independently of draw order. Direct motion samples the first or last local transform outside a layer's span. A disabled or invisible controller can still drive a visible layer. Painter order remains stable at equal Z. Evaluation shares the pose across simultaneous camera and scene samples of the same ID and time. Plain scenes need no compiled rig.

### Preview visibility

The [hierarchy](../crates/core/src/rig/parts.rs) orders positional attachments in contiguous subtrees. The [monitor mask](../crates/app/src/model/visibility.rs) resolves stable owner and layer IDs against each graph. It combines enclosing groups with individual eye settings, then filters the solved layers and their guide links. Targets outside the group keep their influence on constraints and camera positions. The remaining layers keep their compositing order. Overlay solos affect only the named post stack. Canvas and Scene bypass the outer shot's post stack, including those overlays. A filmed input inside the scene keeps its own finishing.

[Frame traversal](../crates/core/src/evaluate.rs) visits only the shots with a nonzero transition weight. The same selection drives source enumeration, grade reporting and preview overrides. Each submitted picture carries its own [solo reading](agent.md#check-a-group-in-the-monitor-and-on-the-timeline). For an active or empty solo, the display pass backs transparency with checks unless the exposure warnings are in use. Scopes sample the picture before the display pass. Delivery has no monitor mask.

### Framing a target

Tracking belongs to one shot. Use a layer in the shot's immediate scene and an optional `screen` coordinate measured from the top left of the output. Project the selected point with the evaluated roll, zoom, gate fit and layer depth. Solve for the camera center that places the point at the requested coordinate. Authored or animated camera X and Y are additional scene-space offsets. The resolved picture includes the world target and actual camera. A point at or behind the perspective lens reports a sampling error. Film the scene first to carry this framing into a different composition.

### Depth of field

In Scene2D, a nested scene contributes its actual composed Z positions. The renderer sorts those planes far to near with a stable tie break. A filmed clip has already resolved its own lens and contributes a single plane. A post overlay bypasses the taking lens. The external observer shows the sharp layers and the intersection of the focal plane with the camera beam.

For perspective distance `D`, a plane at `z` has axial distance `D - z`. Let `F` be focus distance, `A` the entrance pupil diameter in scene units and `k` the fitted gate scale including zoom. The [radius in shot pixels](../crates/core/src/optics.rs) is `0.5 × A × k × D × abs(1/(D - z) - 1/F)`, capped at 256 pixels. Locked focus uses the final pose of its target after constraints. Aperture and focal distance can vary over time independently of framing.

[The planar pass](../crates/render/src/graph/optics.rs) composites each coplanar group into a transparent, padded target and applies a separable Gaussian with the same variance as a uniform disc. Filtering uses linear premultiplied color and an overscan margin for artwork beyond the gate. Preview scales the footprint with the output. Wide filters operate on successively smaller images. The final composite crops and upsamples together. Completed groups collapse into the preceding composite to bound memory. A missing lens, a closed pupil or an entirely sharp scene costs no extra render pass.

This is a thin-lens approximation for layered artwork. It does not simulate individual rays, polygonal bokeh, lens aberrations or objects revealed behind solid surfaces. The [pixel checks](../crates/render/tests/pixels/optics.rs) exercise the sharp plane, translucent edges, overscan, nested ordering, 64 separate depths and unchanged guide-free observer pixels.

## Spatial surfaces

Only a spatial stage creates the [solid pipelines and attachments](../crates/render/src/spatial/mod.rs). The [graph](../crates/render/src/graph/spatial.rs) composes the parent transform, the instance axes and the local pivot. Model coordinates are centered at zero for the built-in shapes. A stage instance scales X and Y from its frame size and uses a separate depth multiplier. Normal vectors use the inverse transpose. A light with its own stage travels with that stage. Point light radius follows the geometric mean scale. A stage with `use_parent` shares the outer lights when placed and uses its own lights when opened directly.

The [model bounds](../crates/core/src/spatial/bounds.rs) are cached on project validation. A model used in fifty places still needs one vertex upload while cached. The geometry cache budgets 64 MiB for reusable buffers. A changing grid supplies sampled vertices instead. The projection of a solid keeps W until clipping, which preserves perspective-correct UVs. This takes the idea of homogeneous placement from V1's `scene/evaluate.rs`. The [tilted card check](../crates/render/tests/pixels/spatial.rs) measures UVs against the ray intersection and moves part of the card behind the eye.

A perspective view uses reversed depth with a near distance of 0.00001 times the camera distance and no finite far plane. Orthographic depth fits the scene. Opaque samples populate a 32-bit depth buffer. Diffuse and unlit materials are available. The renderer does not cast shadows.

[Surface ordering](../crates/render/src/spatial/peel.rs) checks the depth extents and shape of each possible translucent contributor. When a single ordered traversal suffices, the renderer draws the opaque and partial regions of each surface in succession. Holes leave depth and color alone. A sufficient bound on the slopes of a grid's displacements keeps a smooth stretch on the single-sheet path. A possible fold takes the conservative path.

Where order can reverse within the image, the renderer peels the nearest visible hits independently at every coverage sample. It preserves surface order at equal depth. Each pass reads the previous depth and priority, accumulates a premultiplied linear color behind the earlier contributions, and alternates the two depth buffers. An opaque hit blocks all the contributions behind it. Up to six front hits are resolved individually. The remaining background still contributes color and alpha, with an approximate order for deeper translucent intersections. The renderer can stop peeling earlier when only a single partial contribution can remain.

Peeling uses 32 bytes per coverage sample for temporary attachments. Above a 128 MiB budget the renderer divides the gate into horizontal strips. The camera projection stays continuous and the last strip can be short. Resolution into the final image follows local blending, including along a cutout edge. Each lens sample uses the same rule. [Pixel checks](../crates/render/tests/pixels/spatial.rs) cover reversed drawing order, texture holes, two-sided shells, deformation, coincident opaque surfaces, a long translucent stack and odd-height output. The [delivery check](../crates/media/tests/delivery/space.rs) reads the two sides of the intersection back from a movie.

A pinhole shot uses four coverage samples when its color and depth attachments fit in 128 MiB, otherwise one. A nonzero spatial aperture integrates sixteen fixed pupil positions into linear premultiplied color. Each position reuses the depth and color scratch surfaces, displaces the eye and preserves the plane in focus. Edges at very large blur radii can reveal the sample pattern. Immediate overlays follow the integration. The [crossing](../crates/demo/tests/spatial.rs) checks focus and framing at every frame and independently decodes the movie around both cuts.

## Observation

The scene observer projects the same evaluated layers through an independent orthographic view. Its yaw and pitch are measured in degrees. The projection returns normalized outlines for visible inputs and the taking camera's gate. For a perspective shot, rays connect each gate corner to the evaluated eye. For an orthographic shot, a finite segment of the parallel rays indicates the direction. The rear rectangle is a drawing aid. It does not set a camera distance.

The outer shot's image effects are omitted from the observer. A nested filmed shot still contributes its finished picture. Guides are drawn by the viewer and never enter the film. Inspecting a raw source or a timed selection also leaves the document unchanged.
