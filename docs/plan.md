# V2 delivery plan

## Outcome

An agent can edit a project through code. A person can see the results in the native editor, understand the source and motion of any shot, try an alternative and return to earlier work. Either can work without interrupting the other. The first implementation must exercise genuine editing, persistence and evaluation together.

## First end-to-end workflow

Use generated, redistributable inputs. Build the example through the public editing interface. Repeat the integration checks with disposable projects that reference real media locally.

1. Start an empty project and open an independent working file at its first revision. Add a recording and a selection from it, artwork for a room, and sound.
2. Create three shots. Play the recording directly, then film the same room twice with different framing. Place music across the cuts. Resolve the active shot, visible inputs and source times at both sides of each cut.
3. Move a shelf. Both views change. Adjust one camera. Only its shot changes. Reorder the shots and retain their identities. Save, close, reopen, undo and redo. Invalid references and concurrent stale edits leave the previous result intact.
4. Publish and label a revision. Start two separate working files from it. Compare their results and inspect the earlier revision. Publish one alternative. Preserve the other on a stale branch and allow an explicit new branch.
5. Render a representative frame and inspect the output. Compare the same sample in preview and export. Change the viewer's angle, hide a layer in preview and inspect another shot while the agent edits. Verify that observation produces no edit and that an incoming change never switches the user's page.

Failure includes having to create a fake base video, deriving a shot ID from a time index, binding the camera to the room, losing work on a failed transaction, a stale picture, an unexplained mismatch between outputs, a review action writing a working file or a foreground test window. A script that only prints an intended scene cannot validate rendering.

## Delivery sequence

Each row requires implementation, integration, a review of the actual result, and a polish pass. Rows can overlap where a technical risk needs to be tested early. The acceptance workflows define progress.

| Stage | Deliverable | Review gate |
| --- | --- | --- |
| P0 | Fresh Rust workspace, stable IDs, exact time, reference checks, revision and working-file format. Start a wgpu experiment alongside the model. | Inspect a three-shot evaluation, save and reopen it, test broken dependencies, then compare actual rendered pixels. Record which GPU transfers still need work. |
| P1 | Headless transactions, agent commands, events, undo, redo, branches, checkpoints, history and conflicts | Two clients edit independently and on a shared file. Reject stale writes. Recover after restart and verify historical replay and object restore. |
| P2 | Unified asset and clip browser, source inspection, ingest and matching, audio and video playback | Import mixed inputs through one entry, scan a folder, locate missing originals, inspect timed notes and find every use of a clip. |
| P3 | Scene2D, shot cameras, nested composition, transitions, ordered image passes and audio through output | Render a four-way split, foreground over background, a nested filmed clip and a sharp title after a blur. Compare sample positions and pixels across cuts. |
| P4 | Native GPUI sequence and shot review, three playing views, inspector, history comparison and live updates | Trace an unfamiliar cut to a source, compare two revisions, switch views during playback and orbit during agent changes without an edit or stolen focus. |
| P5 | Animated properties, reusable and embedded animation, binding, constraints and deformable rigs | Apply one motion to different compatible subjects, inspect evaluated channels and diagnose invalid targets or cycles. |
| P6 | Scene3D, perspective, optics, lighting and rendered 3D assets | Verify occlusion, parallax, depth of field and camera constraints. Flat scenes should avoid paying for unused 3D passes. |
| P7 | Extended post-processing, color, sound mixing and delivery | Verify alpha, color, overlay order, transitions, retiming, audio sync and export lineage on long sequences. |
| P8 | Performance and product review | Review realistic projects with many short cuts and layered animation. Profile seek latency, frame pacing, cache size, peak memory and recovery from offline inputs. Repeat affected workflows after fixes. |

## Early renderer experiment

Run a synthetic reference test through the same GPU passes as preview. Then decode a 4K recording, animate a translucent mesh and apply multiple passes. Present in a hidden GPUI window and encode output. Measure dropped frames, time to first picture after seeking, GPU and CPU copies, memory and color or alpha differences. Stress a cut while playback is busy. Aim for real-time 1080p60 on simple material and responsive reduced-resolution playback on heavy scenes. Treat these as targets until measured. If the native surface bridge is too costly, isolate a Metal-specific path without changing the editing model.

### Reproduce the worker measurement

Run `cargo run --release --locked -p review-media --example profile` on macOS with Metal and FFmpeg. A temporary four-second 4K60 H.264 recording drives two 1920 × 1080 comparisons. One uses a direct shot. The other adds a moving transparent mesh and two ordered image effects. Both cut backward halfway through the same recording. Each run reports setup, first picture, 238 continuous frames, the cut and 24 non-sequential seeks. The frame budget is 1/60 second.

Timing includes evaluation, file access, native decoding, GPU composition and delivery of a completed Core Video surface. No window, display refresh, audio, capture readback or encoder is included. A frame over budget is a slow request. Whether it leads to a visible drop depends on the player's queue and clock. Keep the chosen frame exact for off-grid requests and long variable-rate holds when optimizing seeks.

## Reuse decisions

The frozen Git tag is the source for selective extraction. The [reuse policy](../AGENTS.md) applies before importing anything.

- Evaluate the socket boundary, file locking, quick and full media verification, date parsing, LUT reader, standalone glyphs and offscreen harness as independent components.
- Reconsider sample timing, waveforms, mesh deformation, picking, orbit framing, blending and color math after the new interfaces and their tests exist.
- Design the object graph, project history, working files, agent operations, render scheduling and information architecture from the agreed workflows. Avoid carrying over a mandatory primary track, a sequence-local camera, a UI-owned edit model or a synchronous readback for every pass.

## Verification record

Use the repository's tests, reproducible commands and actual native captures to distinguish working features from plans. Report outstanding gaps explicitly. A completed implementation stage does not close the user-owned product polish goal.
