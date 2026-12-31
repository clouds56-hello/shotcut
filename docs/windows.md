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

When reviewing a dependency change, [check the SFTP sources](#inspect-the-sftp-build)
before compiling the editor.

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

## Connect a network folder

In the library, open **Media files**, **Source folders**, then **Network
folder…**. Enter a folder address. Check the destination and account scope
before pressing **Enter** or **Check folder**. The editor checks the originals
in the background. Confirm the location, select files and import. Use the
network icon beside a folder to check a replacement. On reconnect, press
**Enter** to retry the selected address or type a new one. Confirm again
after changing service credentials to refresh the session. Entering a
saved service address in **Network folder…** also checks the account and
offers to reconnect the existing folder. Press **Esc** to cancel a check
without changing the mapping.

| Source | Address example | Account |
| --- | --- | --- |
| SMB through Windows | `smb://studio/recordings/Camera%20A` or `\\studio\recordings\Camera A` | Windows sign-in or a mapped drive |
| Separate signed SMB session | `smb-rs://studio/recordings/Camera%20A` | A generic credential for `Clip Review V2/smb-rs://studio/recordings` |
| WebDAV over HTTPS | `webdavs://storage.example.com/dav/rushes` | Anonymous or `Clip Review V2/webdavs://storage.example.com` |
| S3 | `s3://example-bucket/rushes` | Anonymous or `Clip Review V2/s3://example-bucket` |
| S3-compatible storage over HTTPS | `s3+https://storage.example.com/example-bucket/rushes` | Anonymous or `Clip Review V2/s3+https://storage.example.com/example-bucket` |
| SFTP | `sftp://storage.example.com:2222/rushes` | `Clip Review V2/sftp://storage.example.com:2222` and a trusted SSH host key |

The Windows folder picker also accepts a UNC location or mapped drive. To
pick individual files in one directory use the file button. A named share
may be the folder. Select a subfolder for a drive or administrative drive share.
Use UTF-8 percent escapes in addresses. Omit user info, queries and fragments.
A custom port is part of the account scope. Windows SMB uses the system port.

For a private service, open **Credential Manager**, **Windows Credentials**,
**Add a generic credential**. Use the copy button beside the service name
and paste the result into the address field. Use the service username
and password. Direct SMB uses NTLM with signing required. For Kerberos
or managed domain sign-in use Windows SMB. S3 uses the access key
ID and secret access key. The default S3 region is `us-east-1`. The editor
does not load credentials from AWS profiles or instance metadata. Verify
an SFTP host key independently before adding it to OpenSSH's `known_hosts`.
The [SSH client](storage-ecosystem.md#ssh-transport-for-sftp) runs in the
editor. SFTP needs no separate SSH installation or NASM on the build host.
An unknown, changed or revoked key stops the login before password
authentication. For a custom port, verify the entry for `[host]:port`.
SFTP paths start at the server root. The account needs enough directory
access to check each path component for links. Use a read-only account
restricted on the server to the intended originals.

For a supervised process the host can inject `CLIP_REVIEW_STORAGE_AUTH`
as a JSON object. Keys are the credential scopes in the table with the
`Clip Review V2/` prefix removed. Values contain `username` and `password`,
with optional `region` and `session_token` for S3. A matching entry overrides
Credential Manager for that process. Keep the object out of shell history,
project files, logs and agent requests. Plain `webdav://` supports anonymous
read access. Authenticated HTTP and `s3+http://` are restricted to loopback.

Use a service with stable revisions and HTTP byte ranges where applicable.
An unavailable or changed original can stop delivery even when a local
preview exists. Only an explicit preview preparation writes a local video
cache. Imported originals, including audio, remain at their original locations.
Remote file sizes in the browser come from the latest listing when
available. An import checks the selected members again. Cancelling a check
abandons a pending service listing. Verification jobs also check
for cancellation while awaiting remote reads. A call into the native
Windows filesystem may still have to return before cancellation.

An SFTP server can expose only the size and a coarse modification time.
With such a server a same-size rewrite inside one timestamp interval can
be invisible to a warm reader. Use a full identity check for critical
handoffs and keep recordings immutable while editing. SMB directory
checks can be slower in very large, flat folders. Select the smallest
useful source directory.

### Grant access through the direct agent

Only the host can grant a new directory. For a script, pass `--source-folder`
to a direct agent call. It accepts the addresses above. Use the same working
file for the check and the connection. These commands use the generated
example and an illustrative share.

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
cargo test --locked --release -p review-render --test transfer -- --ignored --nocapture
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

### Inspect the SFTP build

The [source check](../tools/check-sftp/src/main.rs) runs separately from
the editor and SSH client. For a fresh cache, first run
`cargo fetch --locked --target x86_64-pc-windows-msvc`. With the sources
already cached, these checks run offline.

```powershell
cargo tree --locked --offline -p review-storage -e normal,build --prefix none | Select-String '^(nordisk-russh|russh |russh-util |ssh-cipher |aes-gcm |aws-lc-|ring )'
cargo run --locked --offline --release -p check-sftp
git diff 51681b9 -- vendor/russh
```

Expect `russh 0.65.4+rustcrypto` in [vendor/russh](../vendor/russh),
`russh-util 0.52.0`, `ssh-cipher 0.3.0` and `aes-gcm 0.11.1`.
The diff shows the local changes against the original source import.
The check walks normal and build dependencies from OpenDAL SFTP in the
Windows workspace, including shared features enabled by other members.
It rejects the former Nordisk packages, AWS-LC, ring, common native build
helpers and custom build scripts in those four required packages. It also
checks the local package path, registry origins, source links, common
binary extensions and file signatures. Review any failure before updating.

The check detects specific changes to the build inputs. It cannot detect
arbitrary code hidden in source, prove how a file was produced or assess
the safety of an upstream release. Inspect lockfile and source changes
as described in the [SSH comparison](storage-ecosystem.md#ssh-transport-for-sftp).

### Check the independent services

The regular tests use private WebDAV and S3-compatible HTTP fixtures and
generated data, without any cloud account. For the optional authenticated
tests expose a disposable local directory through an existing signed SMB
or SFTP server bound to IPv4 loopback. Prefer a read-only test account.
The tests generate their files on the local side of the grant and remove
their own subdirectories. They need no project, recording or user share.

- `CLIP_REVIEW_TEST_SOURCE` points to that writable local directory.
- `CLIP_REVIEW_TEST_SHARE` points to its service equivalent, for example
  `smb-rs://127.0.0.1:1445/review/takes` or `sftp://127.0.0.1:2222/takes`.
- Supply a disposable credential for the matching authority as described
  above. For SFTP use an isolated home with the fixture's known host key.
  Keep the normal host key checks enabled.

```powershell
cargo test --locked --release -p review-storage --test protocol -- seek_concurrently --ignored
cargo test --locked --release -p review-storage --test throughput -- --ignored --nocapture
cargo test --locked --release -p review-agent --test folders -- authenticated_service --ignored
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- enter_and_reopen_an_authenticated_service_folder --ignored
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- measure_sustained_playback_from_account_service --ignored --nocapture
```

For the local and Windows SMB comparisons, set `CLIP_REVIEW_WINDOWS_IO`
to `compio` in the test process to try overlapped offset reads. The default
uses ordinary file handles on media workers. The independent services use
their own asynchronous transports. Clear the override between comparisons.

The sustained test reports submitted preview samples, cut intervals and
the time spent copying decoded pixels. On Windows systems with at least
eight available logical processors, a mapped transfer of at least 16 MiB
can use three helpers in addition to the render worker. Smaller transfers
and unaligned rows take the ordinary path. Check the number of split
copies before comparing transfer times. The [loopback measurements](plan.md#reading-originals-through-services)
include both reader and upload costs.

### Measure playback with delayed lookups

To compare queued lookups with the same service latency, run
the private WebDAV measurement twice. The fixture keeps a generated video
in memory and adds a delay to metadata and range responses. The switch is
available only in a test viewer. Check the request count as well as the
remaining wait and the number of submitted pictures.

```powershell
$measure = 'measure_sustained_playback_from_delayed_webdav'
try {
    $env:CLIP_REVIEW_TEST_SERIAL_LOOKUPS = '1'
    cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- $measure --ignored --nocapture
} finally {
    Remove-Item Env:CLIP_REVIEW_TEST_SERIAL_LOOKUPS -ErrorAction SilentlyContinue
}
cargo test --locked --release -p clip-review-v2 --features visual-tests --test native -- $measure --ignored --nocapture
```

The [Rust storage report](storage-ecosystem.md) compares async readers, SMB
clients and storage providers. It also describes how to repeat the comparison
on an independent file server.
