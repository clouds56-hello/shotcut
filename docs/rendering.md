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

A validated project holds an exact schedule and an index by placement. Neither is serialized. Lookup uses the latest start at or before the requested time. During an overlap, each shot has an independent local time, camera and post-processing stack. Each picture is fitted to the sequence aspect before mixing. The [transition pass](../crates/render/src/transition.wgsl) combines all four linear premultiplied channels. A moving wipe carries its entire soft edge across the frame. At progress zero the incoming picture can skip decoding and drawing. A plain cut needs no second texture or blend pass.

The [GPU tests](../crates/render/tests/pixels.rs) check the four wipe directions, feathering, exposure, transparency and dissimilar gates. The [delivery test](../crates/media/tests/delivery.rs) checks both sides of joins after H.264 decoding and compares stereo samples with a continuous mix. Audio stays on sequence time through every overlap.

## Color and output

Straight RGBA inputs use sRGB transfer. Linear-space taps are premultiplied before interpolation to keep invisible colors out of transparent edges. A composite uses linear premultiplied RGBA16F. Exposure multiplies linear intensity by two raised to the requested stops. Saturation interpolates from luminance. Contrast scales about linear 18 percent gray. Each effect consumes the preceding composite. An explicit capture unpremultiplies to straight sRGB with an 8-bit alpha channel and copies aligned rows into tightly packed bytes.

Run `cargo test -p review-render --test pixels` with access to Metal. These tests execute actual GPU passes, check color and alpha against known values, reverse effect order, use different camera projections, verify visibility and reuse, and keep two comparison outputs alive together. They require no foreground window.

## macOS media path

AVFoundation reads video in presentation order. Each decoder retains a current sample and up to one future sample. It seeks via mapped presentation timestamps, falling back to earlier preroll when necessary. A worker keeps at most four active video cursors across all recordings. It chooses the nearest cursor that can keep advancing. This lets two different trims of one recording play together, including when both sides refer to the same asset ID. The least recently used cursor is recycled at the limit. It shares BGRA input surfaces with the renderer through the same Metal device. The texture retains the Core Video buffer for its GPU lifetime. PNG and JPEG stills are uploaded once per cached file identity. Other media formats depend on installed system support.

The native monitor path writes both planes of a full-range 4:2:0 Core Video surface. Its conversion matches GPUI's current shader. The encoder uses a separate BGRA target, explicit BT.709 output tags and H.264 compression. Both consume the same linear composition on the GPU. A render worker waits for GPU completion before a different queue can consume the surface. No CPU round trip is required between those passes. This is an SDR path. HDR, wide gamut conversion, additional view transforms and asynchronous handoff need separate validation.

An explicit audio placement can use an audio file, a clip, or a video with an audio track. The mixer works in stereo at 48 kHz, maps sample boundaries to exact times and decodes bounded windows. It applies linear gain and clamps the final mix. An MP4 with sound uses AAC. The exporter advances the earlier timestamp when both streams accept data and continues the other stream when the muxer applies backpressure. Each input finishes independently. A video shot alone is silent unless its sound is placed on the sequence.

Tests generate temporary media with FFmpeg and use FFprobe to check encoded tags. They decode a 4K recording forward and backward, inspect both Core Video output formats, require hardware H.264 encoding for a short two-shot cut and compare its decoded output with reference pixels. They also verify sound through a cut, silent margins, preservation of an existing output and cleanup after a missing input. Run them on a Mac with Metal and the hardware encoder available.

## First motion channels

A shot camera and a scene layer each accept an optional `motion` value. Use `{"kind":"asset","id":"drift"}` to reference an animation object or `{"kind":"inline","animation": ...}` to embed the same duration and channels. Create or replace these through a normal editing batch. Object inspection returns authored values. Picture inspection returns the evaluated camera and transforms.

A channel names one property and a strictly increasing list of keys. Each key includes a local time, value and optional outgoing easing of `linear`, `smooth` or `hold`. Values outside the keyed interval hold the nearest key. An animated channel supplies an absolute property value. Use X and Y on either target, zoom and roll on cameras, and Z, width, height, rotation, opacity and deformation on layers. Invalid targets and multiple drivers for the same property are rejected.

For deformation, a layer can carry a regular mesh with 2 to 64 columns and rows. Each vertex has a local displacement expressed as fractions of width and height. The GPU interpolates texture coordinates over the displaced triangles. The deformation channel scales the offsets from zero to full strength. A nested scene must first become a filmed picture before its composite can be deformed. More advanced rig bindings, constraints and IK remain separate stages.

## Observation

The scene observer projects the same evaluated layers through an independent orthographic view. Its yaw and pitch are measured in degrees. The projection returns normalized outlines for visible inputs and the taking camera's gate. For a perspective shot, rays connect each gate corner to the evaluated eye. For an orthographic shot, a finite segment of the parallel rays indicates the direction. The rear rectangle is a drawing aid. It does not set a camera distance.

The outer shot's image effects are omitted from the observer. A nested filmed shot still contributes its finished picture. Guides are drawn by the viewer and never enter the film. Inspecting a raw source or a timed selection also leaves the document unchanged.
