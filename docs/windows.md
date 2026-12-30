# Clip Review V2 on Windows

## Build and open

Use an x86-64 Windows host with the stable MSVC Rust toolchain, Visual Studio C++
build tools and the Windows SDK. The GPU needs D3D11 for the native window and a
wgpu backend for the compositor. On a hybrid laptop the compositor prefers the
integrated GPU to avoid transferring every frame across a low-power PCIe link.
Set the process environment variable `WGPU_POWER_PREF` to `high` to try the discrete
adapter with the same workload, or `none` for the backend default. This does not
change the system power plan. The profile reports the adapter class and backend.
The Apple Vision people detector is unavailable on Windows. Existing authored
tracks and camera moves can still be inspected.

Use a shared FFmpeg SDK. Put its `bin` on the Windows user PATH so the editor
can find the same DLLs when opened from Start. The build looks for the parent
of `bin/ffmpeg.exe` with `include/libavformat/avformat.h`. Set `FFMPEG_DIR`
to that parent to select an SDK explicitly. It needs avformat, avcodec, avutil,
swscale and swresample headers and shared libraries. A UCRT64 SDK with only GNU
import libraries works with the MSVC tools. The build generates import records
from the local DLLs. Software export uses libx264 and AAC. Tests also use the
FFmpeg and FFprobe executables.

Run from the repository root in Windows PowerShell. An optional `CARGO_TARGET_DIR`
on a local drive keeps intermediate files together. Use one release profile to
avoid duplicating debug and optimized dependencies.

```powershell
cargo run --release --locked -p clip-review-v2 --example review-windows -- --check
cargo run --release --locked -p clip-review-v2 --example review-windows -- --wait
```

The first line only checks a production build with a fresh generated color cut,
a hidden window, an in-memory audio sink and a private endpoint. The second line
includes that check, installs the app for this user and starts it without requesting
focus. Omit `--wait` to return when the viewer is ready. A second launch of the
same installed build preserves the current process. The Start menu entry is
**Clip Review V2**.

The installation lives under `%LOCALAPPDATA%\Clip Review V2`. Each `builds`
subdirectory contains the viewer, its agent and their integrity manifest. The
launcher verifies ownership, hashes and build identity. It checks the outgoing
session and its saved receipt before reopening a replacement build. The Windows
development package has no publisher signature. The private lease prevents a
second working viewer. A busy window can refuse an update without losing its work.

The `v2` directory holds your workspace and the editable First Light example.
`Folders` holds private source mappings. Optional preview copies are local and
can be removed from the preview controls. The installed viewer does not need the
Cargo output directory to play a cut. Keep working files, project histories,
source mappings and original media when cleaning build output.

## Review a cut

The first launch opens First Light at five seconds. Press **Space** to play,
**1**, **2** or **3** for view modes, **B** for comparison, **Ctrl+O** to switch
working files and **Ctrl+F** to search. **Ctrl+Tab** cycles sequences.
Use [Color](review.md#edit-color-and-filters) to add a shot or sequence look,
compare the result and adjust one setting at a time.

The usual `review-agent --socket` syntax selects a local named pipe on Windows.
The path identifies the endpoint. There is no socket file to test for existence.
Run the following in PowerShell to verify the installed viewer while it is open.

```powershell
$root = Join-Path $env:LOCALAPPDATA 'Clip Review V2'
$exe = Get-Process -Name clip-review-v2 | Where-Object {
    $_.Path -like "$root\builds\*\clip-review-v2.exe"
} | Select-Object -ExpandProperty Path -First 1
$agent = Join-Path (Split-Path -Parent $exe) 'review-agent.exe'
$socket = Join-Path $root 'v2\control\review.sock'
$view = ('{"op":"view"}' | & $agent --socket $socket | ConvertFrom-Json).data
$view | Select-Object build,process_id,visible,ready,at,shown_at
```

## Connect an SMB source

Sign in to the share through Windows. In the library, open **Media files**,
**Source folders**, then **SMB folder…**. Enter `smb://studio/recordings/Camera%20A`
or `\\studio\recordings\Camera A`. Check the server and share shown above the
address. Select **Check folder** or press **Enter** to contact it. Confirm the
location, select files and import. Use the server icon beside a network folder
to check a new address if it moves. **Esc** cancels without changing a mapping.

The Windows folder picker accepts a UNC location or mapped drive. To pick
individual files in one folder use the file button. A named share may be the
folder. Choose a subfolder for a drive or an administrative drive share.

Only the host can grant a new directory. For a script, pass `--source-folder` to a
direct agent call. It accepts UNC and `smb://studio/recordings/Camera%20A`.
Use UTF-8 percent escapes in URLs. Credentials, ports, queries, fragments and path
traversal are rejected. Use the original working file for both the check and the
connection. These commands use the generated example and an illustrative folder.

```powershell
$working = Join-Path $root 'v2\first-light\take.changes'
$source = 'smb://studio/recordings/Camera%20A'
$status = ('{"op":"status"}' | & $agent --working $working | ConvertFrom-Json).data
$check = @{ op = 'check_folder'; token = $status.token; folder = 'camera-a' }
$result = $check | ConvertTo-Json -Compress |
    & $agent --working $working --source-folder $source | ConvertFrom-Json
if (-not $result.ok) { throw $result.error.message }
$result.data
```

Review the matches before connecting. Reuse the same ID for a moved folder.

```powershell
$check.op = 'connect_folder'
$check.generation = $result.data.generation
$check | ConvertTo-Json -Compress | & $agent --working $working --source-folder $source
```

The cut stores the folder ID and relative file names. It reads originals in place.
A missing resource can be located from the affected monitor. Check the candidate
folder before reconnecting. If another file has the same name but a different
identity, select the matching original. Reconnecting leaves the working token intact.
A missing LUT can also be bypassed temporarily in the inspector.

For slow connections, [prepare a local preview](review.md#prepare-a-local-preview-of-a-slow-clip-or-shot)
of a selected clip or shot. Ordinary import, playback and export leave the preview
store empty until you request one. The menu reports space used and lets you remove
individual selections. A verified move can reuse an existing interval. Keep the
share connected for original checks, sound and delivery.

## Repeat the checks

Use the [native workflow](agent.md#test-the-native-workflow) with `--release` on
the Windows host. Run the performance checks alone, with no simultaneous build.
All fixtures below are generated locally.

```powershell
cargo test --locked --release --workspace -- --test-threads=1
cargo test --locked --release -p gpui_renderer_d3d11 --lib
cargo test --locked --release -p clip-review-v2 --example review-windows
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- --test-threads=1
cargo run --locked --release -p review-media --example profile
cargo run --locked --release -p review-media --example profile -- --tagged
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- measure_sustained_playback_across_fifteen_cuts --ignored --nocapture
```

The optional SMB checks require a writable **local** test directory on a drive
with an existing authenticated loopback share. Set `CLIP_REVIEW_SMB_FIXTURES` to
that directory. Each test creates its own subdirectory and reads only that fixture
over SMB. The tests never configure shares or store credentials.

```powershell
cargo test --locked --release -p review-agent --test folders -- smb:: --ignored
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- folders::smb:: --ignored --test-threads=1
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- measure_sustained_playback_from_smb --ignored --nocapture
```

The [Rust storage report](storage-ecosystem.md) compares async readers, SMB
clients and storage providers. It also describes how to repeat the comparison
on an independent file server.
