# Rendering pictures

The editor evaluates the requested sequence or shot at an exact source time. The render crate compiles the resulting picture on demand. It has no file format or window dependency. The caller resolves a media ID and timestamp into a GPU input. A missing input is an error.

## Composition

The root uses the input's center as the origin and fits it to the shot canvas. X points right, Y down and Z toward the camera. A layer transform places its center and two local axes in its parent. A nested scene inherits that transform. A virtual clip of a shot retains its own camera and image processing. It becomes a plane in the parent. Positive camera roll rotates the world counterclockwise. With perspective, scale changes by the ratio of camera distance to remaining distance. Planes at or behind the eye are clipped.

Equal-depth layers retain their authored order. Each active flat input contributes a projected quad. The graph culls planes outside the gate and shares repeated samples and filmed pictures within a frame. The graph records each producer's last consumer so intermediate textures can be reused in submission order. Retained pictures hold their own leases. The pool currently budgets 512 MiB of half-float color targets per renderer. Source textures, presentation surfaces, driver allocations and explicit captures have separate lifetimes.

## Color and output

Straight RGBA inputs use sRGB transfer. Linear-space taps are premultiplied before interpolation to keep invisible colors out of transparent edges. A composite uses linear premultiplied RGBA16F. Exposure multiplies linear intensity by two raised to the requested stops. Saturation interpolates from luminance. Contrast scales about linear 18 percent gray. Each effect consumes the preceding composite. An explicit capture unpremultiplies to straight sRGB with an 8-bit alpha channel and copies aligned rows into tightly packed bytes.

Run `cargo test -p review-render --test pixels` with access to Metal. These tests execute actual GPU passes, check color and alpha against known values, reverse effect order, use different camera projections, verify visibility and reuse, and keep two comparison outputs alive together. They require no foreground window.
