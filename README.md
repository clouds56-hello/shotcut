# Clip Review V2

Clip Review is a native editor for collaborative video work. An agent can assemble a cut, revise a shot and export it through code. A person can inspect the same project in GPUI, follow an edit back to a source and compare alternatives without changing the cut.

Start with the [architecture](docs/architecture.md), [delivery plan and acceptance workflows](docs/plan.md) and [agent and testing guide](docs/agent.md). The plan distinguishes intended behavior from verified features.

## Versions

The local Git tag `v1` preserves the last V1 tree. In clones without that tag,
inspect `0f8504c^`, the parent of the clean V2 tree. The original branch and
installed V1 application remain usable. V2 has its own project format, working
files and installation. No V1 file migration is required.

Keep local projects, test captures and installations out of Git. Use the ignored
`local/` directory on macOS and the [per-user Windows installation](docs/windows.md)
on Windows. Reference external originals in place through
[source folders](docs/agent.md#connect-a-recording-folder). Use synthetic inputs
for automated checks.

## Open the editor

### Windows

From the repository root on the Windows host, use the x64 MSVC Rust toolchain, the
Windows SDK and a shared FFmpeg development installation. Run the following command
in PowerShell to build, check and open Clip Review V2 without taking focus.

```powershell
cargo run --locked --release -p clip-review-v2 --example review-windows -- --wait
```

The [Windows guide](docs/windows.md) covers setup, an isolated production check,
the private agent and disk use. Connect [network folders](docs/windows.md#connect-a-network-folder)
through Windows SMB, an independent signed SMB session, WebDAV, S3 or SFTP.
The [Rust storage report](docs/storage-ecosystem.md) compares backend coverage
and maintenance. The first launch opens an editable color example. Use
**Ctrl+O** to switch working files. In **Color**, add a look to
the shot or the sequence. [Adjust its filters](docs/review.md#edit-color-and-filters)
or apply a table imported from the media browser.

### macOS

The local build targets macOS with Metal, Rust and the Xcode toolchain. After validating a clean commit, run `bash tools/review-macos.sh`. It installs the latest build, verifies it in a hidden session and opens `local/Clip Review V2.app` without requesting focus. An open viewer on the same build keeps its process. On first launch the monitor shows a shot in the editable First Light project. Press Space to play, 1–3 to change views, B to compare and Command-O to open another working file. See [Native review](docs/review.md) for controls and the distinction between observing and editing.

The installer keeps the project in `local/v2/first-light/`. The `.review` file holds published history. The `.changes` file holds work against an exact revision. Closing the window stores navigation in `local/v2/current.workspace`. Updates preserve all three. The executable, agent and app icon are staged and signed together and the bundle is installed atomically. The build uses local ad hoc signing.

Use the top tabs to switch sequences. Open **Assets**, **Clips**, **Scenes** or **Shots** in the library. Click a shot name in the inspector to see its own clock, camera and [uses in the edit](docs/review.md#navigate-the-project). Each tab keeps its place while the agent revises the project.

Use the funnel to [find unused clips](docs/review.md#find-an-input) by image quality, original and camera suggestion. The [agent](docs/agent.md#search-and-rate-selections) supports the same search, including older revisions.

Use the folder-plus button in the library to [import recordings, stills and sound or locate missing originals](docs/review.md#bring-in-files-and-recover-missing-originals). A [numbered PNG render](docs/review.md#add-a-render-from-blender) can enter as one moving asset with its own rate and alpha. In History, [compare two working files](docs/review.md#compare-unpublished-alternatives) in the same folder before publishing either one. In both workflows, A shows the selected alternative while B remains the live edit target.

Inspect the open working state from the repository root with the bundled agent.

```sh
agent="local/Clip Review V2.app/Contents/MacOS/review-agent"
"$agent" --socket local/v2/control/review.sock '{"op":"status"}'
"$agent" --socket local/v2/control/review.sock '{"op":"view"}'
```

## Try a cut

On a Mac with Metal, run the following commands from the repository root. Use an unused directory name each time.

```sh
mkdir -p local
cargo run -p review-demo -- local/first-light
cargo run -p review-agent -- --project local/first-light/first-light.review '{"op":"history"}'
cargo run -p review-agent -- --working local/first-light/take.changes '{"op":"cuts","sequence":"film"}'
cargo run -p clip-review-v2 -- --project local/first-light/first-light.review --working local/first-light/take.changes
```

First Light is an original nine-second example. The opening selects a range of a compressed video. Two shots then film the same layered alpine crossing. Both reference a reusable animation and moving clouds. A stereo score runs across both cuts. Compare the `assembly` and `close-up` checkpoints. The example also produces a PNG poster and H.264/AAC movie alongside the editable project and working copy. In freshly generated examples the movie links back to the final revision through a full-file digest in History. Try finding `first-light.mp4` after changing a shot. The poster and intermediate recordings do not create exports. An update leaves existing sample projects untouched. Only the generator is tracked.

To keep the source of a screening copy, supply the history file with [the export command](docs/agent.md#find-the-edit-behind-a-movie). In [History → Exports](docs/review.md#find-a-movie-in-history), choose a movie by its contents, compare the exact edit with the live window or replay a sequence that has since been removed.

For a [picture-specific review](docs/review.md#comment-on-a-picture), press **C** over a working shot. Compare the saved cut with the current one after an edit. Both the native viewer and the [agent](docs/agent.md#discuss-a-specific-shot) can read, reply to and resolve the same discussion in the project.

## Inspect a layered cut

Generate a new First Light project with a layered edit and a separate focus pass in its history. Open its working file in Clip Review with Command-O.

```sh
cargo run -p review-demo -- --composition local/four-views
```

Look at the title at one second, four moving pictures at three seconds, the wipe at four and the caption over a dissolve at six and a half. Search for `First Light` in Assets and open the main title to find both uses. See [editing the text and pass order](docs/agent.md#place-text-and-ordered-effects) and [following layers in Review](docs/review.md#follow-text-and-screen-overlays).

At seven seconds watch the focus shift from the ridge to the gondola. In History compare `four-views` with `focus`. The Camera view shows the result, Canvas shows the surrounding artwork and Scene shows the focal plane. Select the camera's animation to see its curves. See [focus inspection](docs/review.md#review-a-focus-pull).

## Hold one window while the others play

```sh
cargo run -p review-demo -- --tempo local/tempo
```

Open `take.changes` and pause at three seconds. Compare `focus` to `tempo`. The passengers in the top right hold for a beat as the other three views move. At five seconds the car pauses in the wide shot while its camera keeps moving. Inspect [the local and input clocks](docs/review.md#inspect-a-speed-change) or [change the timing](docs/agent.md#place-an-input-on-a-beat). Edits live in the project and working copy. The example movie is an independent export.

## Hear the lift pass overhead

```sh
cargo run -p review-demo -- --mix local/crossing
```

Open `take.changes` and choose **Audio** on the timeline. Around three seconds, listen to **tower** alone and then in the full mix. The music dips under two pairs of wheel strikes. The same recording returns more quietly after the next cut. [Trace either pass](docs/review.md#listen-to-one-placement) or [adjust a curve](docs/agent.md#adjust-and-measure-the-mix). Compare `tempo` with `mix` on the time ruler to hear the difference at the same picture.

## Match the color across a cut

```sh
cargo run -p review-demo -- --color local/sunrise
```

Open `take.changes`. At three seconds the lower-left window uses the same camera as the upcoming wide shot. Choose **Color** beside the mixer and compare **valley-air**. Follow both uses across the wipe. At five seconds compare **print** and enable the histogram and stripes. The previous `mix` checkpoint has the same timing and sound. [Inspect the table and image](docs/review.md#inspect-color-on-a-moving-picture) or [change a grade by ID](docs/agent.md#grade-a-shot-and-measure-the-output).

## Follow an articulated subject

```sh
cargo run -p review-demo -- --motion local/twin-tracks
```

Open `take.changes` in the new directory. At seven seconds, choose Scene, expand a body part in Layers and press F to follow it. Press G to hide the guides. At six seconds, select the leader's glove. Use the [filter beside its root](docs/review.md#follow-a-scene-across-several-shots) to see the same part through both cameras. Solo the skier to inspect the connected drawings in motion. Inspect either motion cue to compare two performances of the same movement. The `assembly` checkpoint uses a fixed camera and shallower knee bends. The `follow` checkpoint changes both riders and tracks the leader through a shot transition. See [motion editing](docs/agent.md#animate-a-subject-and-track-a-point) and [pose inspection](docs/review.md#inspect-a-moving-subject).

## Inspect a miniature from three cameras

```sh
cargo run --release -p review-demo -- --spatial local/blue-hour
```

Open `take.changes` and seek to four seconds. In History compare `assembly` and `winter`. The second version lights the lodge and focuses on the moving lift. Switch to Scene, expand `lift` and press F. Orbit the selected car, open its source, then follow one of its parts to the underlying model. Escape steps back through the same views. The sequence stays parked. See [spatial editing](docs/agent.md#film-a-spatial-scene), [inspection](docs/review.md#inspect-a-lit-set) and [the rendering path](docs/rendering.md#spatial-surfaces).
