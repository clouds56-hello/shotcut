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

The following checks describe the current implementation. Other entries in the delivery sequence are planned work. A completed implementation stage does not close the user-owned product polish goal.

### First working cut

The first workflow runs from an agent edit to a saved working file, a playing native preview and an encoded movie. Use [First Light](../README.md#try-a-cut) as the repeatable fixture. Its three shots include a selection of a compressed recording and two views of the same six-layer space. The score crosses both cuts. The room example above remains a headless test of shared space and independent cameras.

| Area | Exercised | Still to check or implement |
| --- | --- | --- |
| P0 and P1 | [Exact cut evaluation](../crates/core/tests/cut.rs), [publication and rollback](../crates/store/tests/history.rs), [independent agent clients](../crates/agent/tests/transport.rs), [historical playback](../crates/demo/tests/assembly.rs) and [side-by-side working alternatives before and after publication](../crates/app/tests/native/alternatives.rs) | Conflict resolution beyond rejection and branching, comments, explicit dependency pins and long history scaling |
| P2 and P4 | [Native mixed import, matching and relinking](../crates/app/tests/native/media_files.rs), 106 files, 205 saved selections, frame stepping, nested uses across sequences, [source inspection and comparison](../crates/app/tests/native.rs), three views, matched sound and motion, agent edits during playback and reconnection | Name search, batch triage, picking sources outside the active media root and sustained playback on a physical display |
| P3 and P5 | [GPU composition](../crates/render/tests/pixels.rs), shared Scene2D, depth-separated planes, virtual shot clips, camera paths, reusable and inline curves, mesh deformation, ordered exposure, contrast and saturation | Explicit transitions, text and overlay passes, retiming, object constraints, binding and IK |
| P6 | Perspective on flat planes and a separate scene observer are available in Scene2D | Scene3D, lighting, true depth testing, lens focus, depth of field and dedicated 3D asset handling |
| P7 and P8 | [Hardware export](../crates/media/tests/delivery.rs), stereo timing, [4K and variable-rate sampling](../crates/media/tests/video.rs), a rolling preview queue and hidden native captures | Long-cut frame pacing, total GPU memory, HDR and wide gamut, mix automation and export lineage |

Use the [native test workflow](agent.md#test-the-native-workflow) for regression checks. The production smoke test uses a fresh project and working file. Automated checks must keep their windows hidden and inactive.

For a full pass on macOS with Metal, FFmpeg and the hardware H.264 encoder, run the checks from the repository root. The serial test option keeps independently spawned native fixtures from competing with one another.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features -- --test-threads=1 --nocapture
```

### Working files and media recovery

The native History panel lists independent working files for the same project in the current folder. The integration check compares two unpublished cuts with different placement orders, keeps the snapshot on A while both authors edit and checks the pixels again after publication on separate branches. A stale choice cannot replace the selected snapshot.

The media browser scans the selected root, samples possible matches and displays only visible file previews. A generated project exercises a moved image shared by two shots, disconnected music, a different video under the original name, an invalid batch, sample matches changed after preview, explicit relinking, undo, redo and reopening. The earlier revision stays offline until the original is restored. The [native workflow](review.md#bring-in-files-and-recover-missing-originals) describes the controls and failure cases.

### Next review

Use a multi-card recording with repeated file names. Find an asset by name or relative path, identify which shots need it, then decide how to bring in a recording from outside the active root. Never silently copy a large file, widen the permitted media root or replace a same-named original. Verify that playback survives a slow or disconnected drive and that an unrelated edit preserves the selected input and scroll position.

### Extracted from V1

The private socket transport retains ownership and deadline checks. The bounded source sampler can read a seekable file without any project metadata. The inactive window lifecycle and selected icon paths fit the new GPUI controls. The local installer retains the atomic directory exchange. Each is exercised independently of the V1 project format. The graph, clocks, storage, protocol, renderer and review layout belong to V2.

### Worker timings before and after cursor reuse

The [worker measurement](#reproduce-the-worker-measurement) produced the following times in milliseconds on one machine. The first run held one cursor per recording. The second used a shared limit of four active video cursors and selected the nearest one that could advance without a seek.

| Picture | First | Continuous p50 | Continuous p95 | Over budget | Backward cut | Seek p50 | Slowest seek |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Direct, before | 115.02 | 3.53 | 5.89 | 1 of 238 | 37.08 | 99.54 | 134.78 |
| Mesh and two effects, before | 50.45 | 3.25 | 4.87 | 0 of 238 | 33.96 | 104.16 | 407.91 |
| Direct, after | 141.29 | 3.41 | 6.47 | 1 of 238 | 90.95 | 11.08 | 364.05 |
| Mesh and two effects, after | 41.46 | 3.30 | 4.93 | 0 of 238 | 40.12 | 15.34 | 106.74 |

The direct case ran first. Device and codec warmup can affect both cases. Peak resident size was about 348 MiB before and 349 MiB after. This measure cannot isolate GPU allocations. The compositor used one and two intermediate textures respectively. The Metal bridge shares video and preview surfaces. Images still require an initial upload. The worker waits for GPU completion before handing the surface to GPUI. See [media and transfer details](rendering.md#macos-media-path).

Both runs exceeded a single 60 Hz frame budget at the cut. The second run completed 14 of 24 jumps within budget in each case. This short fixture often revisits nearby times. It cannot predict the cost of random access across an entire recording. The direct cut and the slowest direct seek took longer on the second run. Repeat the test before drawing conclusions about cold starts or isolated jumps. Measure the viewer separately with a presentation trace before claiming sustained 60 fps.
