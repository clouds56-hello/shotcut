# Windows image reuse

This directory contains the Apache-2.0 `gpui_renderer_d3d11` crate from GPUI
0.3.0, [upstream revision 531fd5d](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_renderer_d3d11).
The SHA-256 of the published crate is
`45d177a9bb51b2ce8ec40209b89bee463d9571e4cb6844546ee8455512e07447`.
See [LICENSE-APACHE](LICENSE-APACHE).

The root manifest selects this local package. Its normalized manifest disables
publication. The only modified renderer source is [directx_atlas.rs](src/directx_atlas.rs).
Large BGRA images get a dedicated texture on Windows. The atlas owns its immediate
context and knows when the final key releases a texture. Reuse that allocation
and view for a later complete image of the same size. Earlier draws are ordered
before the replacement upload. Keep up to four idle images totaling at most
64 MiB per device and drop them all on device loss. Leave small atlas tiles,
glyphs, shaders, GPUI layout and visible frame identity unchanged.

Run `cargo test --locked --release -p gpui_renderer_d3d11 --lib` on Windows.
Use the [native checks](../../docs/windows.md#repeat-the-checks) for pixel
readback and sustained playback. When upgrading GPUI, compare those workflows
with the unmodified release and remove this patch if it already recycles
the dedicated resources or exposes a suitable texture submission API.
