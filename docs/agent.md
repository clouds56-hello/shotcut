# Agent and testing guide

The agent is a client of the headless editor. The native viewer consumes the same state and changes. Protocol examples belong here as their implementations land.

## Test the native workflow

Use a disposable project or an isolated copy, a private socket and a hidden, inactive GPUI window. Run the viewer with `--offscreen` and a dedicated `--agent-socket` once native support is available. Verify both visibility and activation after launch, navigation, focus requests and playback. Read back the real GPUI scene and inspect rendered content, layout and state transitions. Check the project and working file for unintended writes.

Never send test input to the working editor. Avoid foreground windows, browser substitutes and real project writes. Install and resume a validated local build separately from automated tests. Keep the V1 installation intact.
