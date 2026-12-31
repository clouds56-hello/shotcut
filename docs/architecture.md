# Clip Review architecture

This document records design decisions. The [plan](plan.md) tracks implementation and verification separately.

## Native Windows review

Run the same GPUI editor, agent and working copy on the Windows host. The platform boundary
owns device selection, frame transfer, local codecs, audio output, private control transport
and launch. Use the existing wgpu scene and ordered post passes for both the monitor and
delivery. Retain exact presentation times on seeks, bound decoded frames and reuse readers
on forward playback. Measure the transfer cost and queue behavior on the host. Keep build
products and optional local previews separate from the user's originals.

The window renderer owns its D3D11 textures. Keep large images immutable while
their atlas keys are live. After removing the final key, retire the resource
into a small per-device pool. Match size and format, write every pixel and
issue a new atlas entry before drawing it again. Invalidate the pool on
device loss. Keep the native frame, layout, sampling and readback unchanged.
The V1 compositor reused equal-size Metal surfaces by role. V2 uses the same
size requirement at the final release of a GPUI image key. The small
[D3D11 change](../vendor/gpui_renderer_d3d11/README.md) belongs in the renderer
because the application cannot access that lifetime or the immediate context.
Include the local renderer and its shaders in the Windows install fingerprint.

Windows holds a running executable open. Install an immutable directory per source build
under the user's local application data. Keep the workspace and the private control lease
in the neighboring V2 data directory. Only a verified sibling in that slot can receive
an update. Check ownership, regular files and both executable hashes. This is a local
integrity check for a development install. Test the production binaries with a disposable
example, private endpoint and hidden window before asking the running instance to exit.
Match the saved receipt, working identity, clock and comparison after restart. Release
the updater lock while supervising the new process.

Treat Windows-managed SMB as a folder reached through an authenticated UNC path or mapped
drive. Resolve it through the existing local folder mapping and identity checks. A project
stores only a folder ID and relative member names. Never store credentials, automatically
copy originals, scan unrelated shares or widen the agent's allowed roots. A disconnected
share must leave the cut open for inspection and allow explicit reconnection.
An explicitly chosen named share can itself be the source folder. A local volume
or Windows administrative drive share still requires selecting a subfolder. Show the
share name locally and keep the host address out of the project and agent responses.
The Windows folder panel accepts a network address typed locally. Parse the
same credential-free service URI or UNC address as a host folder argument. Never resolve
keystrokes. Only explicit submission starts the background check. Keep the
address out of the live protocol and saved workspace. Require the existing
folder confirmation before remembering it. A hidden test can check a
loopback directory beneath its private fixture directory or the exact
loopback WebDAV, S3, SFTP or signed SMB fixture granted by its launching process.
Resolve the final Windows file name and identity from the same open handle for
each frame. A share member can be replaced or redirected while a video reader
is warm. Keep checking that the resolved target belongs to the granted directory.
Preparing the first local preview must create private settings even if there
has never been a folder connection on that machine.

Edit grades and filters at a stable shot or sequence pass through the same validated
transaction used by the agent. Keep order, keyed values and other passes intact. Comparing
or bypassing a pass in the monitor remains local. While dragging a color control,
preview the same edit against an isolated project value. Keep the view's actual
project, clip thumbnails and history unchanged. Bind a release to the original
token, owner, pass, clock and placement. Cancel obsolete drags and show the
current committed picture. Save, undo, reload and export must all
resolve the same authored result.

Keep color slider instructions inside the inspector. A parked pointer,
a drag and a cancelled interaction must leave the camera pictures
unobstructed. Preserve the control's name, value and interaction guidance
for assistive technology. Guidance must not shift the rail mid-gesture.

The Color panel edits the named grade at the inspected shot or on the entire sequence.
An individual adjustment addresses the owner, pass and property. A keyed adjustment uses
the owner's local clock. Omitting that time on an animated channel must fail. Adding a
look stores its editable values, including a stable table media ID where applicable.
The effect order includes overlays. A move across a title changes what receives the look.
Grain repeats at the same local time, including after a seek. Spatial effects use the
current output canvas, preserve alpha and leave table inspection charts alone.

The frozen V1 release tree at `bac5d15` supplied the radial falloff, integer noise and
neighborhood sharpen algorithms. Adapt them in WGSL to the V2 premultiplied render graph.
V1's slider measured its rail on press and tracked the pointer through release.
Keep those coordinates for V2's window-wide gesture. The preview worker can skip
intermediate positions, while the editor transaction uses the last coordinate.
The V2 slider sizes its help for either side of the pointer in the narrowest
inspector. V1's general-purpose tooltip did not account for two camera panes.
The old Metal compositor, filter records, media path rules, macOS process launcher and
socket implementation do not cross the platform boundary.
V1 selected individual files with a system picker and used a separate draft
resource store. The SMB field uses V2's local text input, folder grants and
identity checks. It adds no path-based project records.

## Read-only filesystems for originals

The editor must be able to browse a granted folder, import a selection, seek,
play sound and pictures, read tables, prepare an optional preview and deliver
from that same folder even when it has no OS path. A camera folder on WebDAV
or a separately authenticated SMB session must work without mounting
the service. Staging the recording on disk would violate the source contract.

Give each grant a read-only asynchronous interface for listing children,
checking metadata and opening a validated member. An open file owns its
identity, length and positioned reads. Use the same file for inspection,
verification and decoding, or verify a replacement handle before use.
Keep native paths, including Windows-managed SMB, usable. Use OpenDAL for
remote service adapters and the Cargo package `smb-rs` for independent SMB
sessions. Evaluate Compio for Windows offset reads. Keep runtimes and
provider types behind the storage interface.

Keep SFTP on the same asynchronous OpenDAL service with password
authentication and strict OpenSSH host verification before login.
Distinguish host verification from account rejection in both the
agent and the native panel. A saved grant never bypasses verification.
Use RustCrypto for the SSH transport. The SFTP dependency graph must
not require AWS-LC, packaged native objects, a separate assembler or
a system SSH process. TLS provider selection belongs to the HTTP
transports. A change to SSH must leave WebDAV, S3 and SMB independent.
Keep the provider choice visible in the workspace and lockfile.

Base the local SSH package on a published upstream `russh` release
accepted by OpenDAL. Keep a reviewable source diff and use the upstream
`russh-util` package. Limit the patch to selecting and adapting RustCrypto
packet ciphers. Keep negotiation, key exchange, authentication and the
SFTP service upstream. The editor must build from a checkout without
applying a patch at build time or contacting a fork's repository.
Include the local manifest and sources in the Windows build identity.

An address can enter only through a local host action or direct host argument.
Keep endpoints in private folder settings and credentials in host secret
storage or process configuration. Never serialize either into a project,
working copy, socket request, error sent to a client, or recovery record.
The UI and direct agent share folder checking, generation checks and import
transactions. Keep the existing portable folder ID, relative name and content
identity across moves between providers. Reconnection invalidates earlier
work. Apply the same identity checks when the two locations use
different remote protocols. An explicit preview cannot stand in for
missing members at either location. Reject traversal, links outside a
grant, stale reads and replacement objects. Losing a source must not
create it or publish an incomplete export.

Bound read sizes, concurrent calls, waits and in-memory read-ahead. Keep
network waits off the UI and audio device threads. Synchronous decoder
callbacks may wait on a decoder worker. Keep persistent preview storage
explicit. The store, private settings and atomic export publication retain
their local ownership and durability rules.

The `review-storage` crate owns native and service grants. Keep a shared
Tokio executor for decoder workers. Native offset reads can use the standard
file API or the Windows Compio dispatcher. A provider request is limited to
1 MiB. Cap active service operations at 16, directory operations at three
and speculative reads at six. Give a directory request 30 seconds and a
file request 15 seconds, including the time waiting for a slot. Keep at
most four pages of compressed data per open remote recording, reading
ahead by two pages after a sequential access. A decoder owns these pages
until eviction or close. Abandon unused requests on eviction.

Fetch up to four identity windows concurrently and process them in order.
A full verification feeds both digests during one pass over the bytes.
A warm decoder may start decoding while the grant checks the current
name. Discard that picture on a failed check or a revision change and
verify a replacement before presenting it. Each confirmed service login
renews the affected folder's session in private settings, even when the
address is unchanged. Other selections can still refer to their original
grants. Keep absolute host paths and service addresses outside portable
member names.

Choose the shortest distinct suffix for local and service folder names
in the library and media browser. Use at most three decoded directory
components. Never use an authority as an extra parent. Fall back to
the folder ID if the names still collide.

Treat directory lengths as hints for browsing. Import, matching and
delivery still require a fresh lookup and identity checks. Check for
cancellation between verification ranges and between members. Pressing
Escape dismisses a proposal immediately. Drop pending service probes and
listings at the next cancellation check. Also check for cancellation
while waiting for each batch of verification ranges. Keep polling the
same requests during a slow response. Native calls may still have to
return from the operating system. Once a user confirms a mapping, finish
the transaction under the existing project and folder generation checks.

During signed SMB playback, begin each lookup at the share root and
enumerate each component again. Retain up to eight parent directory
handles per connection. Reuse one only when its volume, file ID, length
and timestamps match the fresh entry in its parent. An entry can confirm
the current file with the same evidence. Reopen when an ID is absent or
the entry differs. Never keep directory contents as proof of a live name.

For a slow service, allow one additional name lookup for the next
picture in the current playback queue. Start it only when the current
lookup still blocks the worker four milliseconds after decoding. If the
clock has skipped a picture, only the first remaining request from that
same queue may adopt the check. Match the live grant, member and expected
revision. Accept only work still in progress when that request reaches
the recording. Discard a completed reply and look up the name again.
An empty or replaced queue abandons the check. Abandon it too if either
pane fails or the draw is cancelled. Never carry this optimization
across a pause, a seek, a mapping change or a failed verification.
Keep it out of export and ordinary inspection.

An upcoming placement that depends on service video can start its cut
preparation up to 2.8 seconds ahead. Local playback keeps its 0.9 second
lead. Use the same single worker and the same limits of two readers and
80 MiB of decoded samples. A cancelled plan can abandon verification
between ranges and skip opening or priming superseded inputs.

The Windows decoder hands an immutable sample to the compositor. Each
frame owns its textures. One reusable upload buffer per compositor can
carry either packed BGRA or both planes of an 8-bit NV12 picture. Return
it to the pool only after the device has finished the copy. Preserve the
recording's matrix and range, and only collect detailed transfer times
during a measurement. On a Windows host with at least eight available
logical processors, the render worker can share a large copy with at
most three process-wide helpers. They fill disjoint ranges of the same
mapped allocation. Join them before unmapping or submitting the frame.
Keep small transfers and machines without the pool on the serial path.

The frozen V1 tree at `bac5d15` verified sampled windows on seekable files
and restored embedded copies into a draft folder. Keep V2's existing content
sampling over seekable reads so the same recording matches after a move.
Implement the grant, async readers and decoder bridge in V2. No extracted
copy, V1 draft record or embedded resource store is needed. The V1
browser remapped names in its selections and forms after relinking.
For V2, the same folder ID and member names continue to identify
the originals after a change of server. Only the host mapping changes.

The V1 Metal implementation transfers LUTs to an Apple compositor.
The Windows decoder uploads use V2's wgpu device and staging buffer.

## Picture inputs in shot order

The project browser lists shot definitions, including cameras used to turn a scene into an input. Sequence order lists each placement. Give the Shots collection a direct route to the current sequence. A placement summary describes the whole duration using the same trimmed clocks as local preview preparation. It follows enabled layers, filmed clips, material textures and finishing overlays, including inputs absent at the playhead. Count distinct input objects by type. A still drawing or model can animate. Occlusion, review visibility and transient file availability do not change the authored dependency graph.

Keep this summary derived and bounded. Share it across placements of the same shot in one schedule. Resolve earlier revisions against their own graphs. The existing frame browser and occurrence links serve the narrower questions of which inputs are present at a point and where else a selected input is used.

## The editing loop

A person opens an unfamiliar project, finds a shot, sees what makes its picture and follows a layer back to its source. An agent can change that shot through code while the person continues watching a different part of the cut. Both can inspect previous results, try alternatives and publish a specific change. A plain camera recording should be as easy to cut as a composed scene.

```text
 Native GPUI Review                 Agent process or script
       |     ^                            |     ^
       |  changes                         |  changes
       +-------------- Editor Core -------+     |
                         |  |  +----------------+
                 edits   |  |  evaluation at a time
                         |  |
             project + working file       media + render graph
                                               |          |
                                          preview       export
```

The editor is a Rust library with a headless entry point. It can load, validate, edit, evaluate and save without a window or a graphics device. The two clients share an editing vocabulary. Storage owns durable state, media services resolve sources, and the renderer consumes evaluated values. A change in a view cannot become an edit through serialization.

## Objects and references

IDs survive a rename, reorder, trim or source replacement. Names, file locations, list indices, timecodes and texture handles are unsuitable identifiers. Keep identity separate from content and placement. Resolve references in a selected project state before evaluation. Reject broken, mistyped and cyclic references with a useful path through the affected objects.

| Object | Owns | Example |
| --- | --- | --- |
| Asset | The identity and description of an imported or authored resource | Recording, image, sound, model, animation, scene, LUT or rendered pass |
| Clip | A reusable selection of an input, its source interval and optional metadata | A usable turn, a sound bite, part of an animation or a virtual shot render |
| Scene | An authored space, objects, time, lighting, animation and relationships | A room with shelves and a moving character |
| Shot | A direct visual input or a view of a scene, timing, taking camera and ordered image processing | A wide view of the room or a close-up |
| Sequence | Ordered shot placements, transitions and tracks that span cuts | A film with continuous music and captions |

An asset can exist without a clip. A still can be held for a duration chosen at placement. A clip references its input and can carry a description, timed observations, an image quality rating and a suggested camera path. A suggestion is inert until applied. Cutting one recording into several clips leaves its media intact. A shot using just a recording needs no placeholder scene, base track or black image.

A [dual-fisheye recording](panorama.md) is one panorama asset. Its optical calibration belongs to the recording. A user-supplied underwater fit can refine each eye independently. The media reader supplies the factory intrinsics, paired frames and synchronized attitude. A trim retains the sphere. The shot owns the projection, horizon mode and framing curves. Its filmed result is two-dimensional. Monitor exploration affects only the inspection, including during playback.

[Projection selection](panorama.md#resolve-a-lens-without-a-viewer) belongs to the virtual panorama lens. New cameras resolve omitted correction to Auto. Historical unmarked lenses retain perspective. The evaluated lens supplies one mapping for planning, subject measurement, picking, preview, stills and movies. The renderer inverts it once per output pixel before the two sensor lookups. The tracker and optical-flow analysis use calibrated perspective samples. Zoom planning limits motion in log screen magnification, then solves the corresponding horizontal angle. Preview and planning presets are stateless. Only applying concrete edits changes the shot.

A source can carry [sensor readout times](panorama.md#correct-rolling-shutter) when the recording includes dense orientation samples. The media reader evaluates body attitudes on the recording clock. The renderer transforms the requested ray into each lens at its physical scan row. Keeping this correction in the source sampling step preserves the observer, tracking angles, output gate, sound and edit timing.

A numbered PNG pass is one media asset. It owns a relative first filename, an exact sample period, dimensions and ordered member identities. The actual pictures stay in their source folder. A single still can refer to the same first filename independently. A clip adds an interval. Timing and placement in the scene or shot remain local to that use.

A scene is reusable. Give every object one home in the editor. Assets holds original media, titles, geometry and motion. Clips holds saved spans, including spans taken from a shot. Scenes holds both kinds of stage. Shots holds every camera and finishing setup, regardless of its placement count. These four scopes share search, selection and preview. The sequence tabs above them refer to the same working graph. A tab stores a placement, time and local viewing choices in the workspace. Organize the cut by authored shots, including when visible layers change inside one shot. Derive usage and the list of active inputs from the selected state and time.

### Shot objects and their order

A library shot is a reusable project object. The reader for a sequence projects its compiled cuts into cards, with one occurrence for each placement. Keep only the selected side, local scroll state and visible row range in the browser. Let the compiled placement index resolve links after an agent reorders the sequence. Time alignment exposes independent orders for the two versions.

Each validated schedule owns a [shot overview](../crates/core/src/schedule/overview.rs). Store one camera setup per placement, together with sorted indices into the original order for the matching scene and camera properties. Inspect each distinct direct scene once per sequence. Opening a filter needs no decoding, pose evaluation or rescan of the film. Row lookup is constant time. A placement can locate its filtered row by binary search.

Use the stored placement and the complete owner and layer path to find a useful frame of a still drawing. V1 tracked structural uses and kept monitor switches private. V2 also evaluates the layer, role and expression channels on the actual local clocks, including frozen films and screen overlays. The lookup only samples opacity. It skips vertex solving, video decoding and pixel tests. Limit each route to 1,024 sequence frames and each selected input to 262,144 total path steps. An incomplete scan without a positive reading must remain inconclusive.

A shot can film a 2D composition with different layer depths or an orthographic view of a 3D set. Determine the scene type, layer depths, projection and configured lens independently. A filmed clip keeps its own inner camera. Only the camera and direct input of the outer shot contribute to the outer setup. Stored layer depths describe the authored transforms. A resolved frame has its own posed centers and focus readings.

Choose a picture between the incoming and outgoing transitions. Prefer a frame on the film's grid. Short inserts may require an exact subframe time. Use the same sequence instant for the composed thumbnail and its link. Evaluate the camera and input clock on that placement's shot-local time. Only visible thumbnails enter the existing preview queue.

During a suggested-camera comparison the existing background scan also indexes its ranges by placement. The index records the count and the strongest peak per placement. Lookup is independent of how many intervals overlap the visible rows. A link validates the active sequence and uses the current scan when pressed. Keep the time of this peak separate from both the sample time of the card and the start of the placement.

### Separate camera proposals from shots

A selection can hold a `suggested_camera`. Its keys and optional subject measurements use time since the start of that selection. Their normalized positions refer to the decoded, upright image with the origin at the upper left. A measured subject is independent of the composition. A missing measurement interval must stay empty. The camera may deliberately lead a subject or reveal the edge of the artwork. The projection check reports the four corresponding corners in the input and whether any edge lies outside. The proposal defaults to the source dimensions. A caller can use the actual output dimensions to check a different shape.

The shot and clip never share a mutable camera. Copying a path converts the normalized centers to pixel coordinates and creates direct X, Y, zoom and roll channels on the shot using `input` motion. The ordinary `inline` and `asset` motions use shot-local time. For `input` motion the camera follows the shot's trim and speed map before sampling. Holding the source holds the copied path. Two shots filming a single clip can have different paths. Repeated placements of one shot still share its camera. A source trim is a change to which images are shown. Changing the description, subject measurements or recommendation does not affect the shot. The copy leaves the shot's size, lens, projection and final image passes in place.

The Camera lane samples each distinct shot in local time, including input map boundaries for a copied path. Its vertical value is the effective zoom after gate coverage. Each placement draws its own path on a common scale. The readout evaluates the inspected placement directly at the sequence playhead. It stays independent of perspective depth, observer movement, monitor magnification and camera proposals.

### Spatial composition and filming

A scene contains no taking camera. A shot owns projection, lens, pose, focus and camera motion. Two shots can film one scene independently. Updating the room changes both live references. Changing one lens affects just that shot. Duplicate the scene for a separate performance when appropriate.

- Scene2D covers flat layers, deformed artwork and planes separated in Z, including parallax. Flat scenes can use ordered composition without a 3D depth buffer.
- Scene3D adds meshes, volume, spatial visibility and lighting. Accept rendered Blender assets as ordinary media or passes. A full modeling suite is outside this editor.
- Orthographic and perspective projection are independent of the scene kind. A perspective view of a stack of planes is still a Scene2D.
- Nest a scene as space to keep the parent's camera and spatial relationships. To place an already filmed picture in another composition, expose its shot as a virtual clip. Evaluate it lazily with its own camera, timing and processing. A baked render has provenance back to its source. Cycle detection spans both forms of nesting.

A shot first produces a two-dimensional composite. Process that image in order. Interleave image effects with screen-space artwork or titles so a title placed after a blur stays sharp. A sequence combines shot outputs, transitions and cross-shot overlays. Keep final output effects explicit. Show framing guides, selections, comparison dividers and observer aids only in Review.

A color decision has a stable pass ID within its shot or sequence. Reuse a 3D table by referring to its media ID. The strength and input transfer belong to the pass, so one look can be applied at different levels. The resolved frame reports its contributing passes in order, including local times inside filmed clips. A preview bypass, a table test chart, an A/B pair and exposure warnings have no authored effect. [Color scopes](rendering.md#color-scopes) observe the same rendered surface as the monitor before any warnings are drawn.

### Spatial stage and evaluated geometry

The scene clock drives named lights. A light can illuminate diffuse surfaces, add highlights or do both. Like V1's light parameter, each intensity can change independently of the artwork. V2 samples a scalar in the owning scene before a parent shares that environment with a child. The frame carries numeric light levels so a renderer never has to infer a placement's clock.

Specular highlights are optional on lit material instances. A Blinn–Phong term uses the surface normal, incident light and direction to the viewer in world space. The perspective camera uses its eye position. The orthographic camera and the independent observer each supply a fixed direction. Evaluate highlights in linear light and preserve texture coverage. Unlit pictures bypass lighting. V1 handled highlights as a color correction on the finished picture. This stage needs geometry and viewing direction, so the lighting calculation lives in the V2 spatial pass.

A scene has no taking camera. Both kinds share a stage with a size, duration, timed layers and motion rig. A Scene3D adds lighting and allows solid geometry, depth extents and rotations around the X and Y axes. A Scene2D keeps the cheaper planar path, even with a perspective shot or a depth-of-field pass. References to a Scene2D inside a Scene3D contribute their transformed planes. Spatial nesting preserves the parent's camera. To use the projected result in a flat cut, film the stage, create a clip of that shot and place the clip like any other picture.

Geometry is an independent reusable asset with positions, UV coordinates and triangles, or a built-in solid. A layer places an instance of the asset and supplies material and an optional visual texture. A reference to a rendered file from a 3D package stays an ordinary image or timed video. Reconnecting a folder rebinds the shared input. The editor can move, light and film a mesh. It cannot recover the original geometry or lights from an already rendered picture.

The camera's reference point is in scene units. At zero angles the camera looks down negative Z. Positive X goes right and Y goes down. Yaw and pitch orbit the reference point, roll turns the gate. Each perspective vertex keeps its own homogeneous W through rasterization. Use per-sample depth tests for solid surfaces and preserve coverage for cutouts.

Spatial focus moves the eye around the entrance pupil while keeping the designated plane fixed. Each of the sixteen pupil positions also samples a fixed, distinct location within the output pixel. This preserves coverage for thin geometry at focus, including across transparent layers, without changing the sample pattern on a seek. An external observer uses an independent projection and shows the taking camera, beam, focus and selected subject without changing authored state.

### Identify a drawing in context

One input can supply several parts. A layer in a flat or spatial scene, a shot overlay and a sequence overlay can each have a local display name. Keep its stable ID for binding, mixing, hiding, inspection links and change addresses. This follows the V1 mesh inspector's distinction between a part label and its source file. In V2 the name belongs to the layer in the document. A scene layer rename reconciles independently of its motion, geometry and visibility. A post overlay remains part of its owner's ordered effect list.

### Shared deformations and flat artwork

A scene rig can share a signed morph curve across several pieces of artwork. Each target names a layer and contributes a vertex delta in that layer's own grid. This adapts the shared weights and additive vertex math of the V1 mesh renderer. Curves use the scene clock, ordinary animation keys and normalized coordinates. No frame arrays or external rig manifests are required. The solver evaluates role and layer animation first, adds the weighted deltas to the posed grid, then evaluates attachments, tracking and the lens. A hidden driver continues to participate. This keeps a pin and its artwork on the same triangle.

An indexed solid accepts local XYZ displacements in vertex order. V2 extends the signed weighting of V1's flat meshes to the model's own topology. The solver passes active weights and shared deltas to picture evaluation. Only visible instances with a nonzero contribution need a new vertex buffer. Posed bounds follow the geometry. UVs and indices remain fixed. Smooth normals rotate with the change in area-weighted surface orientation, flat corners use the posed face and a collapsed face contributes no area. Rigid anchors keep their local frame.

A morph can also drive layer opacity. The solver collects the signed changes after layer and role animation, clamps their sum with the base opacity once, and preserves visibility as a separate switch. Alternate drawings can share the same public control and a drawing can also have a grid. One layer counts once in the inspector even when both properties change.

A reusable character or set is a scene with a public subset of its rig. Its definition owns the parts, default animation, constraints and control limits. An enclosing layer may place this scene directly or use a clip of its filmed output. The layer owns any constant or keyed overrides. The outer composition remains responsible for its arrangement, camera and local effects. Repetition of that same outer composition repeats its overrides. To direct two performances independently, place the definition on two distinct layers.

A public morph keeps its ID and name. Exposing one reserves the full displacement range and requires the default curve to fit within it. A layer must name its intended scene as well as the exposed IDs. A replacement that would silently move the overrides to a different definition fails validation. Layer clocks start at the placement in point and run through input holds. The default still uses the scene clock after all trims and retiming. Local values enter the same additive solver before attachments and camera tracking. Only unmodified poses can share the scene and time cache. A controlled pose is solved once for both the picture and its camera.

V1 resolved per-use strengths by parameter ID. V2 keeps the stable addressing and separates shared strength from a placement's signed input. The same scalar and interpolation rules serve post effects and instance curves. Opening the shared definition for inspection preserves the enclosing edit and its time.

Rigid controls shift local positions and Euler angles before attachment. Each part receives its own signed offsets from the same weight. An assembly can rotate a group around a common pivot while its children keep their own animation. Two placements at one frozen source frame can point in opposite directions. The local pose, descendants, tracking target, model isolation and final picture must agree in each placement. V1 displayed saved part motion independently of deformation. V2 adds the control contribution to the evaluated pose and keeps the saved transform intact.

Normal alpha compositing and screen are independent of visibility. The flat renderer preserves paint order at equal depth and uses premultiplied values with source-over coverage for both operators. Screen uses the same color equation as the V1 artwork renderer. A live scene contributes its own planes to the parent. Film it first to blend the entire result as one picture. Spatial materials retain their depth and lighting model.

A flat picture chooses a blend operator and a working space independently. Linear is the default. The optional sRGB path follows the V1 compositor's display-referred paint and light overlays. V2 keeps a linear result between composites and processes adjacent layers together when their spaces agree. Only color changes encoding. Opacity and coverage stay independent of the transfer function.

Erase is the Porter-Duff destination-out operator. It multiplies premultiplied color and alpha by the same remaining coverage. A mask can therefore cut a filmed character to a mirror shape while preserving the background outside that film. At one depth, softening a run of masks uses their combined coverage before erasing the image.

A post control can animate on the shot or sequence that owns its pass. A filmed insert resolves the inner controls at the insert's sampled time and the outer controls at the parent's own time. An ordered pass remains one edit even when several properties move. Preserve its identity, table and stack position while sampling. Inspection, comparison, scopes and delivery all consume the resolved values.

An isolated shot or a clip of a shot can use the same color inspection as a sequence. Follow the filmed input and its nested stack on the source clock. No sequence contribution or placement is implied. Use the same picture for both sides of a pass comparison and bypass only the selected grade on A. The parked sequence keeps its own mode and playhead. A change to another source, an unavailable input or leaving Camera ends the pair.

### Time, animation and sound

Map sequence time to each active shot, shot time to scene time, then placement time to clip and source time. Transitions can sample two shots simultaneously. Use exact time values, half-open ranges and explicit frame rates. Round at frame or audio sample selection. Preserve the actual timestamps of variable-rate media. Seeking, stepping, playback and export must agree at boundaries. A hold and a speed ramp belong to the relevant mapping.

At frame resolution the filmstrip schedules one picture per visible output interval on each contributing shot. As in the V1 recording strip, panning selects whole slots. The visible intersection controls the placement of a picture and its labels without changing the sampling instant or aspect ratio. Derive time and magnification from the exact shot sample on that side of the comparison. The strip and the renderer share the same shot clock. No extra decode is needed to recover these values.

Keep the lens values of a comparison on the same displayed frame as the two monitor surfaces. Read them from the resolved pictures after applying camera alternatives and before pulling back in Canvas. Include only contributing placements. A clip that wraps a filmed shot uses its inner lens. An ordinary asset has no taking camera. Avoid recalculating a retained frame from the latest project or selection.

The Speed lane shares the Camera lane's placement and local clock. A keyed time map contributes one quadratic speed curve per section. Cache the curve once per shot and take the maximum over all sections of the sequence with normal speed as the minimum scale. Retimed placements need separate rows only where their time ranges overlap.

The speed squares and camera diamonds share sequence coordinates, grouping and endpoint resolution. Group adjacent symbols by their displayed positions. Keep the first symbol fixed and order visits by playable time. An end key can resolve to an earlier time than a nearby sub-frame key. Handle that last target separately when finding the next visit. In a sequence present only on A, use the reference for the active overlap, thumbnails, input map and camera. Keep B's placement anchor independent. A signed update can restore this temporary side choice from the local workspace.

Animation uses the same channel model as a reusable asset or an embedded one-off. A binding associates its named targets with compatible properties on different rigs. Transforms, parents, attachments, following, paths, look-at targets and IK participate in dependency evaluation. The shot can constrain its camera to a scene object. The scene does not depend on a particular shot. Detect cycles, missing targets and conflicting drivers. Show authored and evaluated values separately. Defer a separate performance object and a plugin system until real workflows need them.

Audio has its own sample clock, mapping, level envelopes and mix. A music placement can continue across shots and transitions. Picture effects never implicitly retime that music. Keep measuring peaks, waveform analysis, preview and export consistent about sample positions and gain.

A [low cut](../crates/media/src/mix/low_cut.rs) belongs to one sound placement. Subtract a centered triangular average independently on each channel before applying levels. Bound the window to the placement and extend its edge samples at a trim. This preserves timing through seeks and cuts and keeps adjacent takes out of the mix. Read a shared recording once into the decoder pool and filter each use separately. A disabled filter takes the direct path. An inspection of a source always plays the original.

Use a common time base for the MP4 movie and video track that represents the frame grid and the actual end, including a final partial frame. When sound is present, include the sample rate in the movie clock where representable. An audio track has an integral sample count. A media timestamp can require a different scale from a movie edit. If the least common multiple is larger than Core Media permits, keep the exact frame starts on the track and the exact end in the movie edit. Set these clocks before writing and end the session at the same authored duration.

### Preserve the native video sample

A media reader selects frames in presentation order before importing their IOSurfaces. For supported progressive opaque SDR recordings, the device samples the retained luma and chroma textures directly using the declared matrix and range. The same conversion feeds filmed layers and textured geometry. Keep the original presentation timestamp, transform and hold duration on both paths. A failed import retries that time with system RGB conversion and keeps that reader on RGB. Unknown matrices, unsupported profiles, variable color descriptions, interlacing, alpha, HDR and higher bit depths stay on the system path. See [input sampling](rendering.md) for precision checks.

### Keep local preview time out of the edit

For an explicit selection, trace the visible layers through scene, filmed clip, overlay and retime clocks to source windows. An ordinary cut excludes its right endpoint. A terminal hold can include its last instant. Combine touching trims within a selection and reuse covered regions between selections. Keep disjoint intervals separate. Store all owners of a shared movie.

Use the GPU to reduce opaque progressive 8-bit SDR H.264 and HEVC inputs to a long edge of at most 960 pixels. The H.264 storage stream has an independent picture for every original sample, including variable frame rate samples. Its private 30 Hz clock indexes frames by ordinal. A sorted list of original presentation times plus the neighboring samples makes a seek or step return exactly the original position. The camera and composition still execute at review time.

Build movies privately, recheck the recording, working token, folder generation and preview generation, then publish a single index. Store the movie IDs and sampled identities locally. The project carries no proxy paths. Only a viewer engine explicitly supplied with this pool can use it. A changed or missing camera original still fails original validation. A broken local movie falls back to the original. No proxy contains sound.

A source return link can remember a camera comparison that the destination cannot display. Store only its owner, comparison kind and guide setting in the local navigation state. Resolve the parent against the live graph on return, including across a viewer update. A comparison that remains available in the child stays under the reviewer's control. Historical snapshots and their audition settings stay with the revision comparison.

### Identify the transition on each monitor

Keep the resolved blend, eased progress and placement IDs with a completed surface. An isolated shot in Canvas or Scene uses its own resolved sequence time and placement. A source, missing image or failed decode carries no join. The working and reference monitors each own a reading. Share a caption only for matching transitions. A seek can update the inspector and playhead immediately while the previous caption remains with the retained image.

### Read the curves without seeking

The timeline uses the dominant scroll axis and pointer anchoring from V1. The native hit test for pinch follows the scroll region so keyboard focus does not suppress a gesture after a shortcut. Convert window coordinates through the same track origin and width used for key hits. A wheel, pinch or center action sends the existing timeline view command, which updates the visible thumbnails without seeking the monitor. A long layer list keeps vertical scrolling within its own rows.

A pointer over the sequence curves carries only a window coordinate. Use the same timeline geometry and time conversion as a free scrub. Resolve up to two adjacent placements on the timeline being inspected, even while the monitor shows a source. Each placement evaluates the effective camera and input rate at its own local time. A key keeps its exact authored target. Keep these readings out of playback, thumbnail requests, project history and workspace restoration.

### Keep the player clock independent of decoding

A decoder thread mixes the requested range into a bounded queue. The device thread owns the sink, meters samples as they pass and reports the playback cursor. It can answer while a slow source read is still in progress. Each play or seek replaces the receiver. A blocked producer wakes up when the previous receiver goes away. At most one source read can still be in progress on that thread. A late block cannot enter the new stream. The device starts after three blocks or at the end of a shorter selection. While playing it aims to schedule six blocks ahead and can finish scheduling a block already started. The mix queue holds at most thirty blocks. Each block contains up to 4,096 stereo sample frames with the output and unclipped meter values.

If the device runs out of scheduled audio, hold the transport at the first unscheduled sample. Stop the player node, keep the engine and its device, then establish a fresh relative sample clock after refilling. Silence while waiting does not advance the edit. A seek or stop can still discard the entire schedule. Keep the retry count visible to diagnostics even after a successful restart. An invalid or disconnected producer, an unresponsive worker or a device error still produces an explicit warning.

If a view is playing without a sound clock, the requested picture can lag briefly behind elapsed time. If it remains unavailable with at least 150 ms of lag, keep the current video request and suspend progression until the matching pair arrives. Resume from that slot. Keep both the playhead and any waiting state independent of work on other view generations. Never apply this wall clock policy to a running audio device.

A moving picture request covers both monitors as a unit. The worker retains the video readers touched by that request and retires unrelated cursors after completing both panes. While projecting Scene lookahead it also keeps the readers that own samples between the playhead and the last prepared slot. The four-reader limit still applies. While paused, keep up to four readers to handle repeated forward and backward jumps. The picture scheduler targets 400 ms ahead in sequence time. Limit this to 32 future slots and an estimated 48 MiB of NV12 monitor surfaces across both panes. The estimate includes row and height padding. It excludes the visible picture, decoder buffers, driver allocations, thumbnails and render targets.

The Scene monitor can reuse a video input when projecting a different angle. Playback often has a reader several samples ahead of the playhead. Retain up to 32 immutable inputs in a separate 48 MiB window shared by both panes and all layers. Count Core Video storage including padding. Check the file stamp, media description, live reader and the time interval already selected by that decoder. Preserve that reader's forward position and report the timestamp of the reused sample. Proxy selection still verifies the original and maps movie time to the original clock. A reader that has left the pool cannot supply another hit. Changing input folders or the proxy pool clears the window. During Scene playback the latest use of an input is a timeline slot, independent of its media timestamp. A speculative frame in the next shot can release the previous input once the playhead passes that slot. Leaving Scene releases the remaining window on the next monitor draw.

During a continuous scrub, the playhead names the newest requested time. Finish one pending picture pair even when the pointer has moved again. Present the pair with its own times and sample only the newest position next. On release, use the actual release coordinate, supersede any outstanding intermediate time, then resume playback only if the gesture paused it. A change of document, viewed item or projection ends the gesture without redirecting it to the new target. Panning and orbiting follow the same primary button and release rules.

A seek advances the view generation in either direction. V1 compared image keys to decide which surfaces to retain. V2 separates continuing the render queue, jumping to a new time in the same view, and replacing the view. A jump keeps the complete front pair, its guides, mapped times and scope readings until a replacement is ready. The counter below the picture, source details and links to the original and its uses follow this pair. The playhead moves immediately. A held pair from a previous generation cannot start the new playback clock, supply a source neighbor or anchor a comment. Clear it on changes of subject, projection, comparison or authored state and when leaving an error. Check for cancellation around each source read, before scopes, before presentation and between panes. A read already in progress inside the media framework can finish. An abandoned request drops both outputs and skips further preparation. The receiver independently checks the generation, including when a complete pair crossed a newer request in transit.

Submit the monitor request before any new thumbnails for a changed view. A paused render grants the next jump a 125 ms window in which it can interrupt the wait before starting thumbnails or file previews. This interval does not delay monitor frames, active playback or the sound queue. Previously started thumbnail reads may still block a jump.

Before an upcoming cut the render worker can request speculative CPU reads for the next picture. Use the grid time of the first incoming picture, including the extra interval for an exactly aligned transition in Camera. The incoming shot resolves its own input time, speed and clip offset. Avoid unnecessary preroll when the next shot continues an advancing source. A separate worker tries at most two video inputs up to 4K, one after another, with an 80 MiB budget for retained samples. Each result is available immediately. A one-entry channel limits queued plans. No device, texture, UI object or unbounded frame array accompanies the prepared reader.

Prefer an exact input match when moving a prepared reader into the active four-cursor cache. After a skipped cut entry of up to 200 ms, allow an already primed reader to decode forward by up to 125 ms of source time. A reader must already support continuous forward selection to that instant. Always sample the requested time. Reject a rewind or a distant request. Compare the current media description, resolved path and file stamp again. A nonblocking receive, a fresh reply channel per cut and an epoch change on invalidation keep seeks independent of outstanding reads. A disconnected, late or failed preparation falls back to normal source resolution. A read already inside the media framework may still finish on the helper. The receiver is discarded on changes to the view or the local media mapping.

A paused Camera seek can reuse that worker for one visible reference input. Resolve both sides and apply visibility before selecting work. Skip gaps, identical media times, active proxies and inputs a cursor can continue to read. The renderer draws the working side while the helper reads the other sample. If the helper is still busy with an old job when the first draw ends, claim this request locally and leave the queued task inert. Otherwise only the render worker waits for this exact sample, checking for cancellation. The usual file and sample checks apply. Unused offers expire with the pair. Both surfaces still come from the same device and reach the viewer together.

## History and collaboration

| State | Persistence | What changes it |
| --- | --- | --- |
| Project | One project file containing the object graph across sequences, immutable revisions, branch heads and named checkpoints | Explicit history operations, publication, shared comments and export records |
| Working copy | A separate portable file based on an exact project revision, with edits, new resources, authors and a durable undo path | Accepted edit transactions, undo, redo and explicit changes of base |
| Workspace | Local viewer preferences, tabs, playhead, selection, inspection scope, preview visibility and observer pose | Navigation and review |
| Derived data | Disposable thumbnails, proxies, compiled graphs and GPU resources | Demand, invalidation and eviction |

A revision records its publication instant in Unix milliseconds. History keeps publication order even when two revisions share a timestamp or the system clock changes. Revision and export times use the viewer's local time zone. Each event retains its own instant.

A revision fixes the complete dependency state across the project. Live references follow changes within that state. A pin selects an exact earlier dependency. Revisiting a revision cannot pick up today's scene, even if a live branch has moved. Keep external media relocatable. A quick match by length and sampled bytes helps locate large originals. Only full verification establishes an exact content match. Missing media stays identifiable and recoverable. Keep caches and machine paths outside shared identity.

A working file may start at any revision. Alternatives can coexist, travel independently of a viewer and survive restarts. Saving edits is separate from publishing a revision. A successful publication records parent, author and operation, advances a checked branch head and leaves a known working base. Prevent partial publication and lost changes if interrupted. Named checkpoints label particular revisions. Keep object history, diffs, non-destructive restore, comments and export lineage addressable. Previewing a previous state or comparing A/B changes no history. Preserve a divergent working file on conflict so the user can decide to branch or reconcile it.

Clients read a state token and submit a typed batch against it. Validate the resulting graph as a unit. A failed or stale batch leaves no changes. Changes identify the affected objects and new token. A disconnected client can resynchronize from a complete snapshot. The agent can edit without navigating the viewer. Changes update affected pictures, usage and inspectors in place. Preserve the user's active project, shot and time when possible. Never seize focus or switch pages for a background edit. Only editing operations require agent parity.

### Shot discussions

A [review point](../crates/core/src/occurrence/point.rs) binds a sequence instant to one occurrence of a shot. Store the original sequence clock, the placement-local clock, the selected side of a transition and, optionally, a particular layer path and scene instant. Following that point through a change requires the same placement, shot and local time. Keeping a pointer to an array index or absolute position alone would silently move a comment after reordering.

An explicit first post [captures the selected project state](../crates/store/src/discussion.rs). Its overlay uses the same [sparse representation](../crates/store/src/source.rs) as a recorded movie. Posts on the same input share it. The project stores no local viewer state, external media or local file mappings in a discussion. The captured edit includes any unpublished graph changes. Opening this input checks the original bytes, reconstructs the graph and resolves its subject again.

Reading old projects needs no schema update. A first comment creates the discussion tables, saves its input and inserts a subject and first message in one transaction. Each later action checks the thread's own version in a write transaction. A reply cannot be silently appended after another writer resolves the discussion. The project exposes counts and an event cursor separately from the working token. Text, author kind and state changes remain available in reading order with bounded pages.

### Export records

An export pins the project identity, immutable base and selected editing graph before starting the encoder. The record stores a sparse overlay of changed objects or deletions, the original selector, a checksum of the stored base, selector and overlay bytes, and movie metadata. A revision needs an empty overlay. A resolved update uses the nominated head and its combined edits. Reconstruction validates the checksum, graph, sequence name, format, duration and sample counts. Checkout creates an independent working file atomically. If the overlay is nonempty it becomes one undoable step.

Encoding holds no project lock. After the movie is flushed on the destination volume the agent computes its identity and records a pending row in a short transaction. A no-clobber hard link publishes the movie. A second transaction makes the row visible. If a competing writer occupies the path, their output wins and the pending record is discarded. Interruption between the filesystem and database operations can leave a pending entry. Only a matching file can recover that entry through the [agent protocol](agent.md#find-the-edit-behind-a-movie). Hiding incomplete rows also keeps them out of replay. Concurrent completions serialize in the store. A second completion can succeed only for an identical record whose stored inputs still pass verification. A fresh search merges new completed exports with the verified selection, preserving separate matches even when multiple exports have identical bytes. Neither the movie's file name nor the host's folder mappings belong in the project.

### Reconciliation and view consistency

Separate a working alternative from the branch it follows. A plan compares the portable base, the current working snapshot and a nominated published head. Its address includes the branch, head and working token. Read and combine these states without mutating either file. Applying recomputes the plan with both guards checked in one transaction. A successful update advances the working base, keeps unshared changes in the working file and records an undoable step. Publication remains explicit.

Compare domain components at stable object and layer IDs. A shot trim travels with its source. A material can change independently of motion on the same layer. Resolve competing edits to a component by choosing its working or published value. A stale choice, duplicate address or unresolved conflict prevents a write. Components that look independent can combine into a broken graph. Validate the result with normal project validation and explain any blocker. An alternative branch remains available without changing bases.

Keep comparisons tied to the two snapshots actually shown, a useful principle from V1's `drafts/versions/changes.rs`. V2 addresses a change by project object, component and occurrence. Frame comparisons retain exact source time through the composition. A frozen alternative can remain under review while the live working side advances. If either input to an update changes, the preview must show its status and require a fresh plan before applying. The headless and native interfaces use the same comparison, validation and change log.


### Media outside the project folder

Reference external originals in place. The project and each working file keep a portable folder identifier and relative source path. Absolute folder locations belong to the local machine. Keep a separate mapping for each project. Opening history, finding files and changing an existing local mapping do not add a working edit. A new import is one explicit transaction. Selecting a file never copies or moves it. Never guess the source from the file name.

For two cards containing identically named files, filter by card and file, choose an original and inspect its uses. Move one card to another drive. Preview the proposed replacement folder and the results of identity checks. Reconnect that folder once, refresh the current preview and keep all the existing object identities and local times. A missing, mismatched or unreadable source must remain identifiable. Do not silently widen a folder mapping, substitute another recording or lose a working edit after an interrupted import. Standalone clients and the native app need the same local mapping semantics. Paths supplied by a remote socket must never grant access to additional folders.

## Expanded playback

Cinema is a temporary layout on the current native window. It shares the monitor surfaces, presentation clock, audio, active view, pointer handling and source navigation. It suspends timeline and collection thumbnail requests. Already loaded tiles continue to receive dependency invalidation. Recompute the visible set from the restored layout on return. Keep the expansion flag in a controlled application handoff, independent of panel preferences and project history.

## Native review and rendering

One native window connects the library, sequence, shot, stage, inspector and history. Use a single monitor with deliberate comparison modes. Make the three views playable on a common clock.

1. **Camera** shows the finished image.
2. **Canvas** shows the surroundings and the camera frame in a wider view.
3. **Scene** shows the taking camera, objects and relationships from an independent observer.

Scene inspection can temporarily spread the root cards of a 2D scene. The observer reserves every authored position, including slots with no sample at the playhead. Each root carries its direct children. A nested filming remains a single plate. Project outlines, constraints, selected paths, the focused part and the artwork together. The taking camera stays in place. The camera projection, authored depth, motion samples and compositing order remain unchanged. Each side of a comparison uses its own declaration. Real 3D sets keep their spatial arrangement.

Switching views, orbiting, temporarily hiding a layer and soloing are review actions. Persisted visibility requires an explicit edit. Distinguish asset state, animation state and rendered output. Every visual track should show real pictures. An agent can request an evaluated state or intermediate picture to diagnose a result.

Use a demand-driven render graph over wgpu and WGSL. Compile only reachable, visible work. Reuse identical evaluations and pool textures within a memory budget. Keep pass order, projection, color space, alpha handling and timing shared across preview and export. Variations in preview resolution and proxy quality are explicit. Keep device details out of authored files.

On macOS, investigate AVFoundation and VideoToolbox decoding, Core Video or IOSurface-backed Metal textures, wgpu rendering, GPUI presentation and hardware encoding. Isolate platform-specific ownership, synchronization and unsafe code. Test the actual texture formats, device identity and lifetimes before choosing a bridge. A synchronous full-frame CPU readback is acceptable for a still capture or reference test. It needs explicit measurement and justification on a continuous playback path. Audio processing and media codecs remain separate from wgpu.

A [person tracking pass](panorama.md#follow-a-person) also belongs to the source. It stores angular bounds separately from the smooth taking directions. Automatic framing on an analyzed source, a shot's explicit follow choice and a temporary monitor selection all resolve on the recording clock. The renderer retains the pose of each decoded panorama with its output so picking can invert the exact view.

[Composing a panorama](panorama.md#plan-an-editable-panorama-camera) is an authoring calculation on a shot. Keep the recording's observations, the requested positions in the gate and the resulting camera motion separate. As in V1, an intended position can guide a camera without becoming a permanent follow target. V2 inverts the spherical projection with the shot's aspect, roll and field of view. A key can refer to a different observation time to lead or lag an action. An explicit angle or hold needs no person. Only ordinary camera and motion edits enter the project. Retime a shot and plan again when the timing of the action changes.

A free angle in the monitor is local to one placement. An explicit follow can span adjacent shots that sample one recording continuously. Resolve membership from the two recording boundaries at each cut, with the clip offset, shot offset, time map and stitch mode. Do this when the request or edit changes. Each presented surface checks its own placement and shot, independently of playback order. A blend separates the two angles. A new camera in the inspected range releases the override. The saved camera, soundtrack and reference pane stay independent of this choice.

A [panorama comparison](panorama.md#compare-a-temporary-angle-with-the-cut) evaluates both panes from the live edit and shares one playhead and soundtrack. A retains the saved shot, including post processing. Only B uses the inspection. The labels read from the displayed surfaces. Changing or releasing the inspection never writes project data. The original comparison still uses the recording view on A.

[Automatic zoom](panorama.md#keep-a-person-at-a-steady-size) is an optional driver of the panorama camera. The source view uses it during follow. A saved shot chooses it explicitly, independently of other uses of the same recording. Its target is a fraction of picture height measured in the taking gate. The resolved camera carries the actual focal multiplier. Temporary inspection and shot evaluation use the same calculation, including a retimed trim. Using the displayed multiplier as a second input to the calculation would compound magnification. Manual zoom releases this driver and preserves the follow choice. The V1 camera sampled an explicit flat zoom path. V2 uses the spherical observations and taking directions directly.

Lens response belongs to the camera. Keep the slower response as the default for automatic direction, explicit camera requests and stored shots. A fresh monitor pick starts with the faster response unless the shot already follows someone or an inspection is in progress. Both paths use the same observations, height tolerance, optical stops and source clock. A faster path rejects small reversals before easing. A temporary change of response keeps the target and limits, including across a manual hold.

A [panorama person picker](panorama.md#pick-someone-outside-the-current-angle) distinguishes observed tracks in the recording from pointer hits in the current gate. Use the displayed recording time after trims and retiming. An observed direction can lie behind the camera. An interpolated aim supplies no image to select. A card centers on the observed contour, independently of follow smoothing. It shares the bounded V2 thumbnail worker with the timeline. Key by original, exact time, person and stitch mode. Reuse no adjacent clock or alternate pose. Dismiss the menu if the source frame, destination camera or working token changes.

A subject reading in a panorama comparison belongs to the displayed pair. Resolve a single identity at the recording time of the inspection and project its full angular box through each captured lens. Match placement, shot and time before reporting values. Use the fitted picture for height and keep clipped pointer regions separate. An unobserved subject has no measurable height. For [offline measurements](panorama.md#measure-a-move), use the evaluated locked camera and the same projection on the shot's own gate.

The [entrance and exit row](panorama.md#find-an-entrance-or-exit) samples the saved camera on the sequence grid within the selected continuous take. Resolve each sample through its placement, time map and trim. Build runs and crossing times on a cancellable reader of an immutable project. Invalidate them on project, anchor or person changes. Monitor zoom and navigation reuse the result. An event needs two consecutive measured samples. Keep the exact time of the second sample for navigation independently of the pixel used to draw its marker.

The native review distinguishes a panorama's physical streams and clock from its authored optics, row correction and tracked directions. A change in these settings invalidates rendered pictures while keeping the same sound and transport. A manual follow survives added sightings when the source span and all previously visible bounds of the selected person still agree. An unchanged box may become hidden for a bounded crossing if the lock can span it. Erasing an old observation or rebinding that number to different bounds releases the local choice. Authored camera changes take effect immediately.

A panorama pass keeps the recording's heading separate from the optional direction of travel. Only the automatic director uses that estimate to choose a subject. An explicit personal lock resolves at recording time, holding the last known bearing through extended losses and the first bearing before that subject appears. For a short interruption with reliable endpoints, the sampler continues only the camera curve. It exposes no hit region at a missing sample. Automatic selection and a personal lock share the same clock. Only the latter uses the close subject framing and extra damping for overhead turns. The same rule applies to a trimmed input, a retimed shot, monitor inspection, a single rendered frame and delivery.

A subject groups reviewed, disjoint observations on one panorama. Raw sample numbers remain addressable. The recording resolves them to the first member before interpolating angular bounds, camera directions and picks. Linking tracks leaves the saved automatic path in place. When requested, a new automatic pass scores a confirmed group as one skier. It stores the actual visible number at each observation. A temporarily covered subject can remain the preferred choice with no visible leader. Reconnecting tracks is an explicit edit prepared by the agent. Optional gap recovery reads the recording during preparation. Adjacent sightings on both ends can guide a bounded change of search speed through the rear seam. This curve positions the detector and never supplies a missing observation. The recording clock also governs personal locks during an obstruction. The fitter and player can cross a longer gap only with a unique, continuous foreground track and a small bounded turn. A held or interpolated direction cannot create a selectable person. Playback and delivery never run a detector. The V1 camera interpolated guides on a flat picture and had no equivalent subject association.
