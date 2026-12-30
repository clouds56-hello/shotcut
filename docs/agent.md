# Agent and testing guide

Build the standalone client with `cargo build -p review-agent`. It accepts a single JSON request as an argument or on standard input, prints one JSON reply and exits nonzero on error. A success contains `ok` and `data`. Failures carry `ok: false` and an `error` with a code and message. File paths are supplied by the caller outside the request.

## Try an independent edit

Use an unused directory and run these commands from the repository root with `jq` installed.

```sh
set -eu
mkdir -p local
demo=$(mktemp -d local/first-edit.XXXXXX)
edit_cut() {
  target/debug/review-agent --project "$demo/cut.review" --working "$demo/take.changes" "$@"
}
base=$(edit_cut '{"op":"init"}' | jq -r .data.branches.main)
token=$(edit_cut "{\"op\":\"checkout\",\"revision\":\"$base\"}" | jq -r .data.token)
edit_cut <<JSON
{
  "op": "apply",
  "token": "$token",
  "edits": [
    {"op":"create","id":"art","name":"Art","object":{"kind":"media","path":"art.png","media":{"kind":"image","size":{"width":640,"height":360}}}},
    {"op":"create","id":"wide","name":"Wide","object":{"kind":"shot","source":"art","size":{"width":640,"height":360},"duration":{"ticks":2,"scale":1}}},
    {"op":"create","id":"film","name":"Film","object":{"kind":"sequence","size":{"width":640,"height":360},"frame_duration":{"ticks":1001,"scale":30000},"shots":[{"id":"opening","shot":"wide"}]}}
  ]
}
JSON
edit_cut '{"op":"frame","sequence":"film","at":{"ticks":1,"scale":2}}'
edit_cut '{"op":"diff"}'
token=$(edit_cut '{"op":"status"}' | jq -r .data.token)
edit_cut "{\"op\":\"publish\",\"token\":\"$token\",\"branch\":\"main\",\"message\":\"Opening shot\"}"
edit_cut '{"op":"history"}'
```

The example exercises an offline image reference. Frame evaluation returns a render plan and source times. Media decoding is a separate operation. Use fractional seconds for all times. Ranges include the in point and exclude the out point. The first sample has time `{"ticks":0,"scale":1}`.

### Distinguish an applied edit from its displayed picture

After a local publication, wait for `view.token` to match the final edit. A connected history includes the displayed working `base` at that point, even if more edits arrived before the window saw the publication. You can request `compare` with that revision. A disconnected history leaves the working file available. Check `history_connected` before requesting a saved revision.

A native `view` can report the new working `token` before the next picture arrives. For a parked frame wait for the expected `token`, `ready: true`, the requested `shown_at` and no reported error. A parked Scene refresh with a visible path prepares the changed path with its picture. Check `motion_trails` separately for the initial calculation, navigation and playback. The two monitors and their optical readings change together.

While a compatible live edit renders, `held_token` is the older working token for the visible picture. It stays the same through successive edits until the new pair arrives. `shown_optics`, `shown_motion_point`, `point_follow` and `point_sampling` describe the displayed image. Use the current working token for writes. A null `held_token` alone does not indicate readiness. Ordinary seeks, resolution changes and switches to unrelated inputs can also be pending.

During a seek, `at` and `placement` describe the requested position. Read `inspected_picture` for the shot resolved by the inspector. Its `at` is the monitor clock, `local` is the shot time including any clip trim, and `placement` identifies the selected use in a sequence. It includes `shot`, a `reference` flag for a reference-only sequence and a `held` flag for a clock that differs from the requested time. A filmed source has a null placement. An input without a shot has a null `inspected_picture`. During the initial load the inspector can use the requested sample. Check `shown_at` and `ready` to confirm presentation.

With placement alignment, `shown_a_at` and `shown_b_at` can differ. The visible pair retains its own selection across a delayed seek out of a transition. For an input from that frame, use the guarded frame operations with the sampled path and time. The general `inspect_input` command still accepts an explicit input and time and parks the requested position for Back.

A camera edit in another placement of the same sequence can retire old preloaded frames without requesting the visible picture. In this case the active shot remains ready and `presented` need not increase. Do not wait for a frame counter change to confirm such an edit.

## Commands

Use `{"op":"operations"}` to discover exact names before sending a request. A direct call works without a project or working file. Send the same request to a running viewer to include its controls. A case-sensitive prefix narrows each group. For example, use `{"op":"operations","prefix":"compare"}` over the viewer socket or `{"op":"operations","prefix":"set_"}` to find edits.

- `agent` lists the top-level project and media requests supported through this connection. A command may still require an open project, a token or host options.
- `viewer` lists native window commands. It is empty in direct calls. The **Shot** and **Time** buttons use `{"op":"compare_by","mode":"placement"}` and `{"op":"compare_by","mode":"timeline"}` respectively.
- `edits` lists the operations accepted inside `apply.edits`. Send a complete transaction with the current working token.

Each group is sorted. Discovery only reads the compiled protocol. Operations that create new files, select local paths or wait for proxy encoding are available directly. Use `start_proxies` on the viewer socket. A malformed command reports `invalid_request`. A failed edit decode can identify the zero-based item and its operation, such as `apply.edits[1].set_lens`. The server never retries the input as another operation. Unknown names do not expand a prefix into a command.

| Operation | Required fields | Result |
| --- | --- | --- |
| `init`, `history` | none | Create a new project or read its branches, checkpoints and revision metadata including `created_ms` (publication time in Unix milliseconds) |
| `checkout` | `revision` | Create a new working file at the exact revision, returning its status |
| `branch`, `checkpoint` | `name`, `revision` | Create a new reference |
| `status`, `state` | none | Read a working token and cursor flags, or include the full project |
| `events` | optional `after` generation | Accepted operations, actors and changed IDs in generation order |
| `find_sources` | Optional `query`, `filter`, `order`, `include_usage`, `offset`, `limit`, `revision` | [Search assets, clips, scenes and shots](#search-and-rate-selections) by text, input, usage, image quality or camera proposal |
| `object`, `uses` | `id` | Read a named object or the IDs that refer to it directly |
| `occurrences` | `id` | All sequence placements, occupied time ranges, layer paths and source offsets for the object |
| `input_timing` | `id`, `at` and optional `layer` | The active input, local and input time, instantaneous speed and hold interval on this owner |
| `camera_keys` | shot `id`, optional `revision` | Shot-local camera times, authored times and grouped properties, including terminal keys |
| `panorama_framing` | shot `id`, `person`, `times`, optional `revision` | [Measure the subject](panorama.md#measure-a-move) in a locked panorama shot at each requested time |
| `panorama_defaults` | optional `preset`, `correction`, `horizontal_fov`, `zoom`, `gate`, `target_height`, `lead_room` | [Calculate one lens without a viewer or project](panorama.md#resolve-a-lens-without-a-viewer) and read both profiles |
| `plan_panorama` | shot `id`, `keys`, optional `revision`, `preset`, `correction`, `horizontal_fov`, `target_height`, `lead_room` | [Prepare editable panorama camera keys](panorama.md#plan-an-editable-panorama-camera) from subject positions, angles and holds |
| `framing_ranges` | `id`, optional `first_frame`, `frames` and `revision` | Find intervals where a recorded guide extends past the authored frame |
| `shot_framing_at` | `id`, `at` and optional `revision` | Compare the authored and suggested lenses on the same retimed shot input |
| `camera_suggestion_at` | `id`, `at`, optional `gate` and `revision` | Sample the proposed composition and any subject measurement in clip time |
| `locate_source` | `id`, `at` | Earliest matching sequence time for each occurrence of a source cue, including nested and frozen inputs |
| `cuts` | `sequence` | Ordered placements with exact intervals |
| `describe_shots` | `sequence`, optional `feature`, `offset`, `limit` | [Read placement counts and camera setups](#find-filmed-stages-and-camera-settings) |
| `picture_inputs` | `id`, optional `revision` | List the distinct picture assets used throughout a shot or clip, including textures and finishing overlays |
| `motion_path` | `scope`, optional `target`, `camera_only`, `at` and `samples` | [Camera and part positions](#inspect-a-camera-and-a-moving-part) for one filmed use or one source |
| `pose` | `scene`, `at` | Read authored, animated and resolved transforms, cue times and constraint lines at this scene time |
| `frame`, `picture` | `sequence` or `shot`, plus `at` | Evaluate a sequence frame or a shot at local time |
| `color_at` | `sequence` or `source`, `at`, optional `revision` | List grade IDs and paths through the evaluated picture, including both sides of active joins |
| `diff` | optional `revision` | Changes from the selected revision or working base to the current state |
| `describe_changes` | `from`, `to`, optional `focus` and `sequence` | Inspect component differences and their shot occurrences |
| `plan_rebase` | `target`, optional `resolutions` and `focus` | Preview an update and report conflicts or validation problems |
| `rebase` | `target`, optional `resolutions` | Apply exactly one reviewed update to the working file |
| `apply` | `token`, `edits` | Apply an ordered batch and return the new status |
| `undo`, `redo` | `token` | Move one batch through persistent local history |
| `restore` | `token`, `revision`, `objects` | Restore specified object IDs as an undoable batch |
| `publish` | `token`, `branch`, `message` | Add a revision, advance the checked branch and reset the working base |

Search terms are case insensitive and Unicode normalized. Each word must occur in the name, ID, relative path, clip description, original source or one matching observation. A scene also includes its layer IDs, cue IDs and roles. Animation matches include channel properties and roles. For example, `{"op":"find_sources","query":"ridge tree line"}` finds the saved selection in First Light. The result includes `from`, `items[].id`, `kind`, `name`, `source`, `path` and `at`. A matching note's `at` is local to the clip. Pass it to the viewer's `inspect_input` or map it to the edit using `occurrences`. No file scan, decode or viewer navigation is involved. An empty query returns the full library in browser order.

Search lists direct name and ID matches before metadata, time notes and scene references. A scene can match the ID or display name of a layer input. All words which require a layer must resolve to one layer. Inspect the optional `matched` field for a light or layer. In Blue hour, `3d gable` returns the mesh and then the lodge. Open the latter at the indicated scene time with `{"op":"select_source","id":"house","layer":"gable","at":{"ticks":0,"scale":1}}`. The layer opens in the inspector while the sequence remains parked.

Add a `revision` UUID to `state`, `object`, `uses`, `occurrences`, `input_timing`, `plan_panorama`, `panorama_framing`, `shot_framing_at`, `framing_ranges`, `locate_source`, `cuts`, `describe_shots`, `pose`, `layer_controls`, `motion_path`, `frame`, `color_at` or `picture` for a read-only historical query. Choose the project with `--project` and the working file with `--working`. Detached editing requires only the working file. Checkout and publication require both. See [file semantics](history.md).

Each `occurrences` row includes an `input_window` on the requested source clock. The window has `start`, `end` and `includes_end`. Ordinary intervals exclude their end. A final hold can include it, and a freeze can reduce the whole use to one instant. Untimed inputs and routes outside the playable input clock have a null window. Disabled routes retain this information. The original `span` stays on the sequence clock.

For `occurrences`, `locate_source` and grade uses, pair `layer_owners[i]` with `layers[i]` from outermost to innermost. Each pair identifies a scene layer or a shot or sequence overlay in the queried version. For example, `"layer_owners":["windows","crossing"],"layers":["ne","cabin"]` means the cabin in the crossing scene, reached through the northeast pane of the windows scene. Local IDs can repeat. A filmed clip can cross into a different scene between two steps. Both lists are empty when no layers are involved.

For still drawings, `occurrences` can include an `opacity` reading. `{"kind":"sample","at":{"ticks":1,"scale":2}}` points to a sequence sample where the product of the authored layer opacities is positive. `{"kind":"zero"}` means a constant zero or a zero on every sequence frame in the route. `{"kind":"unresolved"}` means that the bounded search could not decide, including a span that misses the sequence grid. Ordinary constant positive layers and disabled routes omit the reading. Keep using `enabled` to identify authored visibility. These values do not measure pixel alpha, framing, occlusion or preview switches.

The native source ruler shows clip coverage above the seek rail. Two thin marks below it show enabled use in the selected sequence (upper, green) and in other sequences (lower, gray). The previous and next range controls step between distinct source starts across the project, including overlapping uses. In the inspector, the clock below a placement seeks on the source. The placement itself visits the sequence. These actions leave saved clips, history and the working file untouched.

For an occurrence without `clocks`, the source at sequence time `t` within `span` is `offset + t - span.start`. If `clocks` is present, start with `t`. At each step subtract `start`, sample `time_map` when present and add `offset`. The top-level `offset` already describes the input at the start of that occurrence. Use `locate_source` to take the reverse path. A null `shot` with no `post` indicates a sound placement. Screen overlays have a `post` owner ID. Their layer path includes the overlay ID. An overlay on the sequence has a null shot and its own placement ID. Disabled layers still have an authored occurrence with `enabled: false`. A trim that removes the entire layer's time range removes that occurrence. For an animation, offset refers to the local driver clock, including its held end. Temporary visibility, camera cropping and occlusion have no effect on these intervals.

The [typed edits](../crates/core/src/edit.rs) include `create`, `replace`, `rename`, `remove`, `set_clip_quality`, `set_clip_notes`, `set_suggested_camera`, `apply_suggested_camera`, `set_camera`, `set_lens`, `set_tracking`, `set_panorama_calibration`, `set_panorama_readout`, `set_panorama_tracking`, `set_material`, `set_lighting`, `set_rig`, `set_morph_strength`, `set_morph_control`, `set_layer_control`, `set_layer_name`, `set_blend`, `set_motion`, `set_time_map`, `set_text`, `set_post`, `set_transform`, `set_opacity`, `set_mesh`, `set_visibility`, `set_transition`, `set_audio`, `set_mix`, `set_sound_input` and `reorder`. Replace accepts a complete [object](../crates/core/src/model.rs) of the existing kind. Reorder accepts every placement ID exactly once. Use `set_transform`, `set_visibility`, `set_opacity` or `set_mesh` on a scene layer or a screen overlay. Supply the scene, shot or sequence ID and the local layer ID. Opacity ranges from 0 to 1. The optional animation and bindings can change its value at playback. Send a complete grid as `mesh` or explicitly send `null` to remove it. Remove dependent deformation channels and surface targets in the same transaction. Temporary preview visibility belongs to the viewer alone.

Every successful working edit rotates the working token. Export records change only project history. On `stale_working_copy`, read the current state and reconcile the changes before retrying. On `branch_moved`, the working file is intact. An explicit branch from its base can receive the alternative. After a timeout, read status and events to learn whether the operation took effect.

On macOS, `--socket PATH` addresses a running server instead of local file arguments. Use a private directory with mode 0700, an unused socket name and a path without symbolic links. The server accepts one newline-delimited JSON request per connection, limits it to 16 MiB and checks the peer. Large media and preview frames stay out of JSON.

### Search and rate selections

A source can have clips even when no sequence uses it. The inspector shows the closest trims, their in points, lengths and quality scores. The blue marks above a source scrubber show coverage. Select a row to seek the source. Its arrow opens the clip at the corresponding local time if the playhead is inside, or at the beginning otherwise. Back restores the source position. For an untimed input such as a still, the row opens its clip directly. The filter narrows the library to this source and keeps the other search criteria. The inspector count and scrubber marks include every direct clip regardless of active library filters.

For a shortlist, choose the project state, filter, order and page together. This example asks for the highest rated remaining shots of the ridge with a camera suggestion. A selection used in a different sequence still qualifies.

```json
{"op":"find_sources","query":"ridge","filter":{"scope":"clips","content":"video","min_image_quality":80,"suggested_camera":true,"usage":"unused","sequence":"film"},"order":"quality","limit":20}
```

- The text query and all filters are optional. Omit `scope` to search all four collections. Restrict `filter.scope` to `assets`, `clips`, `scenes` or `shots`. Each row has exactly one `scope`. For a clip, `content` is its input type. Supported values are `video`, `audio`, `image`, `frames`, `title`, `shot`, `animation`, `geometry`, `scene_2d`, `scene_3d` and `lut_3d`. A shot and a clip made from it both have `content` equal to `shot`. Use the scope to distinguish them. `folder` matches a registered folder ID. `source` finds clips and shots with the given direct input. Filter shots by name, input, projection or tracked layer with `query`.
- `scored`, `min_image_quality` and `suggested_camera` select clips only. `scored: false` finds unrated clips. A zero is a score. The inclusive minimum is an integer in 0–100. A camera proposal belongs to the clip even when no shot has copied it.
- `usage` accepts `unused`, `used` or `repeated` (at least two placements). Supply a `sequence` ID to count only within that timeline. To just include counts, pass `"include_usage":true` at the request root. Otherwise the graph walk runs only when needed for filtering, ordering or a sequence restriction. It counts each authored interval like `occurrences`. An edit using two different clips of one recording can have one use of each and two of the recording. A count failure fails the request.
- `order` defaults to `relevance`. `quality`, `duration` and `uses` are descending with unknown values last. `source_time` groups by folder, path and input ID, then increasing source in-point. Ties retain the original result order. Each row includes `duration`, `source_start`, `image_quality`, `suggested_camera` and, when requested, `uses`.
- `total` counts all matches. Pass the returned `next` value as `offset` with the same query until `next` is null. A positive `limit` bounds the response. Omit it for all remaining rows. Check `from` when paging live work or use `revision` for a fixed view.

For example, list every framing of the crossing, including shots that have no placements. Then ask for the time ranges of one result. These requests read the graph without changing the viewer.

```jsonl
{"op":"find_sources","filter":{"scope":"shots","source":"crossing"},"include_usage":true}
{"op":"occurrences","id":"detail"}
```

A rating describes picture quality. Two independent edits in an `apply` transaction can record it and update observations. The following changes leave the camera plan, original and time range intact.

```json
[
  {"op":"set_clip_quality","id":"summit","image_quality":92},
  {"op":"set_clip_notes","id":"summit","description":"Opening wide shot","moments":[{"at":{"ticks":19,"scale":10},"text":"Tree line appears"}]}
]
```

Pass `"image_quality":null` to clear a score. Notes require a description and the complete list of moments, including an empty list when removing them. Every moment is relative to the selection and must precede its end. Changes use the same working token, undo and publication rules as any other edit.

## Compare edits and update a working base

Use `status` to read the current working `token` and `base`. Use `history` to read the full UUID under `branches`. The examples below use placeholders for those UUIDs. Keep them unchanged throughout a review. A new token or published head requires a fresh review.

```json
{"op":"describe_changes","from":{"kind":"base","token":"TOKEN"},"to":{"kind":"working","token":"TOKEN"}}
{"op":"plan_rebase","target":{"token":"TOKEN","branch":"main","head":"HEAD"}}
```

An address names an `object`, an optional local `item` and a `part`. Each item belongs to a single component namespace, so the same ID on a light and a layer is unambiguous. A plan includes the shared base ID, bounded descriptions of each value and the origin of each change. `working`, `published` and `both` apply automatically. `conflict` needs one explicit resolution. A conflict about order chooses which ordering takes precedence and keeps both editors' new items. Removing a member while the other author moves or edits it requires a separate choice. A source and its trim form one component. Ordered post effects and rig constraints are each reviewed as a unit.

For example, if both editors changed the same shot camera, use the address returned for that conflict. Add `focus` to see the affected sequences, placements, active ranges and paths in each state. These links include a shared scene used by several shots. They describe authored use, including hidden layers.

```json
{"op":"plan_rebase","target":{"token":"TOKEN","branch":"main","head":"HEAD"},"focus":{"object":"passing","part":"camera"},"resolutions":[{"at":{"object":"passing","part":"camera"},"take":"working"}]}
{"op":"render_frame","sequence":"film","at":{"ticks":4,"scale":1},"from":{"kind":"rebase","target":{"token":"TOKEN","branch":"main","head":"HEAD"},"resolutions":[{"at":{"object":"passing","part":"camera"},"take":"working"}]}}
{"op":"rebase","target":{"token":"TOKEN","branch":"main","head":"HEAD"},"resolutions":[{"at":{"object":"passing","part":"camera"},"take":"working"}]}
```

The choices are `working` and `published`. Supply the complete set of choices so far at each step. Duplicate or unrelated choices fail. A proposal is ready only when `unresolved` is zero and `problem` is null. Independent changes can produce an invalid graph, for example a new shot pointing to a deleted input. Repair that dependency in a normal edit before replanning or publish the alternative on a separate branch.

Use `--output` and `--media-root` for a rendered preview. `describe_changes`, `render_source`, `render_frame` and `export` accept the same `working`, `base`, `revision`, `rebase` and [saved delivery](#find-the-edit-behind-a-movie) selectors. The base stored with a working token is available without the project file. Previewing and inspecting never write to the working file. A successful `rebase` changes the working base and records one undoable step. Its event lists the IDs whose working content actually changed, so a base-only update may have an empty list. Undo and redo work on the detached file. `publish` remains a separate transaction.

The selected branch must descend from the working base in the same project. `diverged_history` and `already_current` leave the working file alone. `stale_working_copy` and `branch_moved` require a new comparison. Never retry an old set of choices against different inputs without review. See the [two-author example](../crates/agent/tests/collaboration.rs).

### Locate the affected frames

When `describe_changes` or `plan_rebase` includes a `focus`, the returned uses follow the same change as the native history inspector. Shot and sound order changes include the participants of the reorder. A layer order change follows the affected layers through the enclosing shot clocks. Stable placement IDs distinguish repeated copies of the same shot. The head, working file and any combined preview share the set of involved IDs and resolve their spans independently. A changed transition covers the actual overlap. On a side with a hard cut the span starts at the incoming placement and extends for up to one frame.

#### Compare by shot

Pass a `sequence` to `describe_changes` to include `shots`. The sequence must exist on at least one side. Each row has a stable `placement`, its `before` and `after` uses and a list of zero-based `components` indices in the same response's `changes` array. The optional `focus` still selects one component for `uses`. Resolving origins and tracing the shot inputs requires no media decoding.

```json
{"op":"describe_changes","from":{"kind":"base","token":"TOKEN"},"to":{"kind":"working","token":"TOKEN"},"sequence":"film"}
```

A use has its own one-based `number`, `shot`, full placement `span`, ordered half-open `ranges` and a representative sequence time `at`. An absent placement has a null use. A surviving use without an affected interval on this side has empty ranges and a null time. The list follows B's clock when possible and A's for removals. It includes the picture-related components of the shot and its inputs, including title text, hidden layers, transitions and reorder participants. Names, descriptions, moments, quality scores, suggested cameras, audio, sequence-wide settings and unused inputs remain in `changes` with their original indices.

In an ordinary native comparison, wait for `view.changes.pending` to clear. Read `view.changes.shots` for the current sequence, count, error and a compact `target` with a zero-based index, placement, side, number, component count, time and neighboring placement IDs. The target can be null. Its `active` flag identifies a picture already inside the relevant range. The shot list is absent during an update decision.

```json
{"op":"visit_changed_shot","sequence":"film","placement":"passengers"}
```

Pass an optional `side` of `"a"` or `"b"` for a specific clock. A jump to a different position on A aligns the monitors by time. An already active target keeps the alignment. The default prefers a retained frame on B and uses A if the affected ranges only survive there. Inactive tabs and placements outside the current comparison are rejected. Opening a comparison or navigating these shots leaves both documents intact.

To limit the native component list to picture edits in one affected placement, send a filter with its stable placement ID. Clear the filter with a null placement. Both commands require the current sequence. Neither action seeks the viewer.

```json
{"op":"filter_shot_changes","sequence":"film","placement":"passengers"}
{"op":"filter_shot_changes","sequence":"film","placement":null}
```

Read `changes.scope_placement`, `changes.scope_sequence` and `changes.list_count` after `changes.pending` clears. The unfiltered count and component addresses remain available. An explicit `visit_changed_shot` takes an existing filter with it. Seeking alone leaves it pinned. An explicit `inspect_change` address outside the shot expands the scope to reveal the requested component.

### Expand playback in the current window

Send `{"op":"cinema","open":true}` on the native socket. Read `view.cinema` for the expanded state. The visible library and inspector flags become false. The hidden panels keep their choices. Set `open` to false to restore them. Both operations keep the same document, view, clock and any comparison. Finish an active pointer gesture before changing layout. An explicit request to show a panel returns to the editor.

### Inspect an update in the native monitor

The native `review_update` command takes the same `target` as `plan_rebase`. The monitor freezes the exact working snapshot on B, with the published or combined version on A. `resolve_update` takes a conflict `at` and a `take` value. Use null to clear a decision. `show_combined` takes `enabled`. `reload_update` reads the branch and working file again, discarding the previous choices. `compare` with a null `revision` leaves the update. For ordinary comparison with a detached working base use `compare_base`. `inspect_change` takes a change address `at` or null to return to the list.

With multiple sequences in a comparison, History starts with the active sequence and its inputs on either side. This includes discarded shots and shared inputs. The list follows the first relevant placement in the current cut when available, then the earlier cut for removals. Sequence-wide entries follow timed entries. Use `{"op":"change_scope","scope":"project"}` for all changes, including unused objects, or choose `"sequence"` to follow the selected tab. The switch only affects navigation. `view.changes.count` is always the project count. `list_count` reports the current list length and `scope_sequence` is the selected sequence ID or null for the project. Inspecting an address outside the list reveals it in the full comparison. Updates keep every decision visible.

These viewing operations never update the file. A script applies a reviewed proposal with the normal `rebase` operation, supplying its complete target and resolutions. An agent write has agent attribution even if the monitor is displaying the same proposal. Check `view.changes` for the pending state, selected component, number of destinations, readiness, conflicts, staleness and any waiting generation. During a frozen review `view.token` belongs to the displayed working snapshot. Query `status` for the latest writable token.

## Discuss a specific shot

A discussion belongs to the project file. It leaves the working file, undo stack and branch heads untouched. Starting a thread explicitly shares the selected project state inside that file, including any unpublished edits to other sequences. External media and folder mappings stay separate. A client reading the project can replay the edit without the original working file. Opening a thread or inspecting a potential subject is read-only.

Use `review_point` to check the placement before writing. For the First Light example, select the cabin in the close-up. The optional `layer` refers to a layer inside a scene. Use the shot's sequence time. In an overlap specify the incoming or outgoing `placement`. Omitting it uses the incoming shot.

```json
{"op":"review_point","from":{"kind":"working","token":"TOKEN"},"target":{"sequence":"film","at":{"ticks":7,"scale":1},"placement":"passengers","layer":{"scene":"crossing","layer":"cabin"}}}
```

The result includes the shot ID, placement-local time, transition side, scene time and the enclosing layer path. Simultaneous uses of a layer can require an explicit `via` array of outer layer IDs and `post` if under a shot overlay. See `scene_tracks.routes`. Omit `layer` for a shot-wide comment. The time must fall inside both the named shot and the selected layer. A hidden layer can still be discussed.

```json
{"op":"comment","from":{"kind":"working","token":"TOKEN"},"target":{"sequence":"film","placement":"passengers","at":{"ticks":7,"scale":1}},"text":"Can we keep the cabin in view until it passes the tower?"}
{"op":"threads","sequence":"film","resolved":false,"limit":20}
{"op":"thread","id":"THREAD_ID"}
{"op":"reply","id":"THREAD_ID","version":1,"text":"I changed the pan on this shot."}
{"op":"resolve_thread","id":"THREAD_ID","version":2}
{"op":"reopen_thread","id":"THREAD_ID","version":3}
{"op":"locate_thread","id":"THREAD_ID","from":{"kind":"working","token":"NEW_TOKEN"}}
```

Use the version from the latest response. `stale_thread` includes the current version. Reread the discussion before choosing whether to resubmit. Reopen a resolved discussion before replying. Comments and replies accept 1–4096 characters. An agent call records the author as `agent`. The first comment and subsequent messages have distinct versions. Resolution and reopening are recorded too.

`threads` returns the most recently updated subjects first. Omit both filters for the whole project. `counts` always describes the whole project. `thread` returns the most recent messages in reading order. Both accept `limit` from 1 to 100, default 50. Pass `next` as `before` for older results, ending at null. A new reply moves a discussion to the top, so refresh from the first page when `counts.latest` changes.

`locate_thread` follows the same placement and shot-local time through a reorder. It fails if the shot was replaced, the time was trimmed away or the selected layer no longer appears there. Use the original point from `thread.head.point` and the selector `{"kind":"thread","id":"THREAD_ID"}` to render the pinned picture. This selector also works with `describe_changes`, `render_source`, measurements and export. Supply the original inputs and `--output` for rendering. Temporary preview switches and the observer's angle do not affect the output.

Project operations do not redirect the viewer. For an explicit inspection on the private viewer connection, `comments_panel` with `open` shows or hides the panel. `show_thread` with `id` opens one discussion. `visit_point` takes a `point` returned by `review_point` or `thread.head.point` and seeks the matching live placement. `compare_thread` with `id` opens the saved graph in A beside the working copy in B. Leave with `compare` and a null `revision`. The viewer reports the current selection, live point, displayed message versions, reading and saving state, counts and number of timeline markers under `view.discussion`. Unsent text stays private.

## Try a suggested camera on a clip

A clip may carry an optional `suggested_camera`. The following batch attaches an alternative to the opening in First Light. It changes the selection's metadata. All existing shots continue to use their current cameras. Use an explicit `"suggestion":null` to clear it. The note is searchable with `find_sources`. Search for `suggested camera` to find clips that mention or carry a proposal.

```json
{"op":"apply","token":"TOKEN","edits":[
  {"op":"set_suggested_camera","id":"summit","suggestion":{
    "note":"Start at the peak and pull back to the valley.",
    "gate":{"width":1280,"height":720},
    "keys":[
      {"at":{"ticks":0,"scale":1},"center":[0.35,0.35],"zoom":1.7,"roll":-1.6,"easing":"smooth"},
      {"at":{"ticks":5,"scale":2},"center":[0.486,0.478],"zoom":1.08}
    ],
    "guides":[
      {"at":{"ticks":0,"scale":1},"bounds":[0.216,0.079,0.369,0.352]},
      {"at":{"ticks":1,"scale":1},"bounds":null},
      {"at":{"ticks":2,"scale":1},"bounds":[0.195,0.07,0.34,0.31]}
    ]
  }}
]}
```

Times start at the selection's first frame. A final key can sit on the exclusive end. Use strictly increasing times for both arrays. The image runs from `[0,0]` at the upper left to `[1,1]` at the lower right. Zoom is relative to fitting the entire source inside the gate. Roll is in degrees. Outgoing easing defaults to `linear`, with `smooth`, `monotone` and `hold` available. The first and last values hold beyond their keys. An optional subject guide uses left, top, right and bottom. Consecutive measurements interpolate linearly. Each holds up to the next gap or the end of the clip. Before the first measurement and inside a gap the subject is unknown. The camera continues along its own keys.

Use `monotone` across successive motion keys to move through an intermediate value without coming to a stop. The tangent is the harmonic mean of the adjacent rates when both point the same way. It is zero at the ends, a change of direction, a pause or a change of easing. The same rule applies when sampling a framing suggestion, copying it into a retimed shot, drawing an animation or mixing a volume envelope. With two keys the shape equals `smooth`.

Set `camera.keep_covered` to `true` on an orthographic shot of a flat input to keep all four corners of the gate on that input. After sampling the animation the camera increases zoom only as needed for the rolled gate and clamps the center to the remaining travel. This changes the evaluated camera in `picture` and `frame` without rewriting animation keys. The default free camera may show the area outside the source. Scene cameras retain that freedom. Roll rotates the camera axes, so a positive camera roll rotates the picture counterclockwise.

```json
{"op":"camera_suggestion_at","id":"summit","at":{"ticks":3,"scale":4}}
{"op":"render_source","id":"summit","at":{"ticks":3,"scale":4},"from":{"kind":"working","token":"NEW_TOKEN"},"suggested":true,"preview_edge":640}
{"op":"apply","token":"NEW_TOKEN","edits":[{"op":"apply_suggested_camera","id":"opening","clip":"summit"}]}
```

The first request returns the source and local times, original size, gate, camera, four input corners in clockwise gate order, `outside`, `subject` and `projected_subject`. Optionally specify `revision`.

`source_margins_px` measures the gate against the original in source pixels. `guide_margins_px` measures the guide against the gate in output pixels and is null without a measurement. Each reports `left`, `top`, `right` and `bottom` clearances. Negative values extend past that edge. The inspector identifies the largest overrun. Hover over the reading for all four margins. Gates display narrow measurements as dashed spans with end marks. A guide describes the measurement it contains and may only mark a center line.

The second writes one PNG through `--output`. Omit `suggested` for the original or to inspect a visual asset, scene or filmed shot. Use an even `preview_edge` between 2 and 8192 to limit the longer side. Both queries accept a `gate` override for a proposal to preview a different shot size. An unscaled still uses the full frame dimensions. No evaluation enters History.

The last request copies the path to a shot filming the named clip directly. The shot keeps its own gate, base camera, projection, optics and post. Existing framing or camera animation requires `"replace":true`. This replaces the entire motion, including any animated lens channels. Check `object` first. Inspect or edit the copy with `set_motion` using `{"kind":"input","animation":…}`. These keys run on the clip's clock through the shot offset, speed changes and holds. Clearing this motion reveals the base camera. Ordinary `inline` and `asset` camera motions continue to use shot-local time.

In a connected window, inspect the selection and choose a view independently of edits. `compare_framing` opens the original with the gate beside the suggested view. A new read of `view` reports `clip_view`, `suggested_frame` and the source times under `at` and `a_at`. Select `original` or send `{"op":"compare","revision":null}` to leave the pair. These actions do not adopt a path.

```json
{"op":"select_source","id":"summit","at":{"ticks":3,"scale":4}}
{"op":"clip_view","mode":"gate"}
{"op":"compare_framing"}
```

Read a filmed input's camera cues in shot-local time. The result groups simultaneous channels, omits keys outside the trim and maps an input key on a hold to the start of that hold. `authored_at` belongs to the animation and `at` belongs to the shot. Add the placement start from `cuts` for the sequence time. A key on the exclusive end is drawn at the boundary. In the viewer, a click seeks to the last playable frame of that shot.

```json
{"op":"camera_keys","id":"opening"}
```

Send `{"op":"timeline","zoom":4,"start":0.25}` to view the second quarter of the sequence without seeking. `view.zoom` is the timeline scale from 1 to 256. `view.timeline_start` is a fraction of the whole sequence clamped to keep the right edge in range. Both A/B strips use the same viewport in time alignment. This command also works while a library item is open.

The Camera line plots the zoom of each shot. `view.camera_zoom` gives its multiplier at the sequence playhead. At a join it follows `inspect_transition`. The value uses the rendered shot's time mapping, camera animation and coverage correction. Opening a source parks the sequence playhead. In an A-only sequence the reference supplies its own camera. `view.camera_zoom_range` gives the minimum and maximum sampled for the line, including end keys. A missing shot gives a null multiplier. A sequence with no shots has a null range.

Read `view.shown_zoom.a` and `view.shown_zoom.b` for the visible surfaces. Each array holds one factor per contributing camera in compositing order, outgoing first. A zero-weight side contributes no value. An empty array indicates that no filmed picture or framed proposal is visible on that pane. Both arrays stay with the retained surfaces while a new request is pending. Canvas and Scene report the taking lens before the monitor expands the gate or places the observer. The timeline continues to report the requested position through `camera_zoom`.

Use `view.shown_optics.a` and `.b` to read each displayed `camera`, its `shot`, the local picture time `at` and an optional `placement`. These arrays follow the same order and display clock as `shown_zoom`. A repeated shot can contribute two different local samples to the same dissolve. An unframed input has no taking camera. Read the camera's optional `lens` for the resolved aperture and focus distance.

In Scene, `view.shown_layer_depth.a` and `.b` identify the selected root `scene` and `layer` on each picture. `spatial` describes that scene's type. `world_z` measures the posed center before temporary spacing. A perspective camera adds the signed axial `eye_distance`. A center in front of the eye and a configured lens also give `focus_offset` (positive behind the focus plane) in scene units and `blur_radius_px` in shot pixels. The entire side is null when there is no corresponding visible root or the monitor leaves Scene. These readings follow the retained picture during a pending seek.

The layer inspector uses the three transforms from `pose`. Read `authored`, `animated` and `world` for the Base, Motion and Scene columns. Pass the time of the scene sample from the displayed frame inputs, including shot retiming. For a marked point with a visible guide, compare the layer center with `motion_trails.b.point_depth` in Scene and `shown_motion_point.b.depth` in Canvas or Camera. A hidden or unavailable marker has no reading.

Read `view.shown_transition.a` and `.b` alongside those lenses. On each surface a join gives `from` and `to` placement IDs, `blend` and the eased video `progress`. In Canvas and Scene `inspecting` identifies the isolated placement. It is null for the completed mix. The whole entry is null outside a join, on raw inputs and without an image. `view.transition` follows the requested timeline position during a seek.

Camera diamonds use the same cue times as the inspector's previous and next key controls. At a join each camera path keeps its own side of the blend. Close keys share a marker anchored to the first key. Click repeatedly at the same position to cycle through the group. Magnifying the paused timeline reveals individual values for the selected placement where they fit. The inspector arrows can also step through individual keys. Navigating a camera key never changes the project or working token.

### Follow the recording used by the edit

Over the native connection, choose Camera view on a sequence or a single shot. Check `view.can_compare_shot_original` before opening a pair. A sequence needs at least one shot that directly films a video, image sequence or still, optionally through a clip. Close any existing comparison first.

```json
{"op":"compare_shot_original"}
{"op":"guides","visible":true}
{"op":"view"}
{"op":"compare","revision":null}
```

While `reference.kind` is `shot_original`, the left pane uses original media even if the right uses a proxy. B still plays the working edit with its post stack, monitor overrides and sound. The comparison supplies no separate soundtrack. Seeking, playback, changing a guide or inspecting a dissolve are view operations. Editing the live camera or grade updates the pair.

Read `shown_original` for the displayed sample. `shown_a_at` and `shown_b_at` use the common presentation clock. `placement`, `shot` and shot-local `at` identify the contributing picture. `clip` and `clip_at` describe the selection when present. `source` and `source_at` identify the original and the time after retiming and trims. An untimed still has a null source time. `size` and `gate` are the source and output dimensions. `camera` is the evaluated taking camera. `outline.corners` are normalized source coordinates in gate order from top left. Negative `outline.source_margins_px` values indicate overrun. A projection crossing the horizon has no finite outline. A held pair keeps its old reading until both panes advance.

During a transition, use `inspect_transition` with the contributing placement. At zero weight only the other shot supplies an image. Titles, scenes and rendered shots inside clips have no single original. A mixed sequence keeps B playing through those intervals with `shown_original` null. The requested side reports `a_gap` as `no_original`. Use `frame_inputs` to inspect individual layers. Leaving Camera view closes the pair.

### Compare the suggested camera with the shot in the cut

In Camera view, open a shot or a sequence and choose **Suggestion** or **Compare suggestion** in the inspector's Camera section. Each placement uses its own input time, including the trim offset, retiming and holds. The left image previews the suggested lens on the shot's output size. The right keeps the authored camera and its constraints. Both use the same source samples, overlays, grades and transitions. At a dissolve each contributing shot resolves its own lens before compositing. A shot without a direct suggestion keeps its existing camera on both sides. A clip containing a rendered shot is a flat image for this comparison. Its internal camera stays intact.

```json
{"op":"shot_framing_at","id":"opening","at":{"ticks":3,"scale":4}}
{"op":"compare_shot_cameras"}
{"op":"view"}
{"op":"compare","revision":null}
```

The first request is a read-only project query. It accepts a shot and shot-local time, optionally in a saved revision. It returns null for a valid shot without a direct proposal. Otherwise `authored` is the evaluated camera, `suggested` includes the clip clock and original source time, and `authored_guide_margins_px` measures the same guide through the authored lens. The latter is null if no guide is available or it cannot be projected. Both margin readings use the shot's output pixels. The preview uses the raw suggestion. Copying motion onto an existing camera can give a different result if, for example, the shot forces all edges to stay covered.

The other requests use the native connection. The `suggested_shots` count includes repeated placements. When `reference.kind` is `shot_cameras`, the two panes share one timeline and one soundtrack. Wait for `ready`. The `shown_shot_cameras` array describes the actual left image in compositing order. Each entry has a nullable `placement`, a `shot`, local `at` and a `framing` result. A null `framing` identifies a shot using its own lens. The whole array is null when no comparison image is displayed. The comparison follows other eligible shots and sequence tabs. Leaving Camera view or opening an input without a proposal ends it. None of these requests copies or edits a path.

### Find where a recorded guide leaves the frame

Use `framing_ranges` to check a sequence on its output clock or a standalone shot at 30 samples per second. The query uses camera and guide data only. It does not read media. A narrow line may represent a single measurement on a subject. A detail shot can intentionally exclude the guide. Inspect the pictures before deciding whether to reframe.

```jsonl
{"op":"framing_ranges","id":"film","first_frame":0,"frames":300}
{"op":"framing_ranges","id":"opening"}
```

- `first_frame` is zero based and defaults to zero. Request 1 to 4096 frames per page, with a default of 4096. Follow `next_frame` until null. Use the same `revision` for every page when concurrent edits are possible.
- `frames` counts output samples. `pictures` counts contributing shots including both sides of a dissolve with nonzero weight. `measured` counts pictures with a projectable guide. A missing guide ends a run. Check coverage even when there are no ranges.
- Each range belongs to one placement. Its `start`, exclusive `end` and `peak_at` use the requested clock. The peak is the first sample with the largest distance past any edge of the authored frame, measured in shot pixels before compositing. `shot_at` and `clip_at` give both local times at that peak. A standalone shot has a null placement. Ranges are ordered by peak time.
- Page boundaries split continuous runs. Join touching fragments of the same placement, keeping the larger `pixels` reading and its local times. Keep the earlier peak on a tie.

In the native viewer, while comparing a sequence with its suggested cameras, an affected row of `view.shot_order.rows` includes `outside`. Its `count` is the number of intervals on this placement. The `peak` field is the interval with the largest overrun. Ties use the earliest sample. Wait for `view.framing_review.state` to be `ready`. A row without this field may also lack measured guides.

Send `{"op":"visit_framing_peak","sequence":"film","placement":"dawn"}` to pause on the current peak for that placement. The list can be closed. The operation requires an active camera comparison of that sequence, rejects a missing measurement and preserves the correct side of a blend. A standalone shot still uses `step_framing_range`.

In Camera view, choose **Suggestion** or **Compare suggestion**. Amber marks on the Camera track or the open shot's seek bar show those intervals. The two arrows beside **Guide outside** pause playback and visit each peak. At a shared time the inspector can switch sides of a dissolve without moving the playhead. The shot's camera note gives context for the measurement.

```jsonl
{"op":"compare_shot_cameras"}
{"op":"view"}
{"op":"step_framing_range","forward":true}
{"op":"step_framing_range","forward":false}
```

Wait for `view.framing_review.state` to reach `ready` on the intended `id`. The native scan runs independently of image loading and can also report `scanning` or `error`. The summary includes coverage, the number of ranges, the one-based `current` peak if selected and nullable `previous` and `next` targets. Only step when the respective target exists. Wait for `view.ready` and check `shown_shot_cameras` before reading the displayed pair. Leaving the comparison clears this summary. No edit or checkpoint is created.

### Inspect placements in order

Use `cuts` on the headless service for the full order. In the native viewer, open the active sequence's placement list with `{"op":"shot_order","open":true}`. With two timeline strips, an optional `side` selects `a` or `b`. By default the list follows the primary timeline, including A when it is the only remaining film. Opening an unavailable side fails before changing the view.

Read `view.shot_order`. It is null when hidden. The response names the sequence, side, total count, active placement, following state and the current window of rows. Each row has a one-based `number`, `placement`, `shot`, `name`, `start`, `duration`, sample `at`, shot-local `local`, `zoom` and the input clock (`input`, `speed`, `holding` and any active `interval`). Key by placement within the sequence. Row numbers change on reorder. For a working shot send `visit` with its sequence, placement and sample time. For A use `visit_reference` with its sequence and sample time. Use the start time instead to inspect the incoming transition.

Opening the list again centers the active shot and resumes following. `{"op":"shot_order","open":false}` closes the list. Merely opening or closing it keeps the playback clock and both project files unchanged.

### Find filmed stages and camera settings

Use `describe_shots` for the current file or pass a saved `revision`. The query reads the compiled placement order and never opens media. Omit `feature` to include every placement.

```json
{"op":"describe_shots","sequence":"film","feature":"multiple_z","offset":0,"limit":25}
```

Read `count` for the complete sequence, `counts` for all four properties, `total` for the matching placements and `next` for the next zero-based offset or null at the end. A page size must be positive. Each item supplies the original one-based `number`, `placement`, `shot`, `name`, direct `source`, sequence `span` and `setup`. Repeat uses count separately. An item can meet several conditions.

| Feature | Match |
| --- | --- |
| `scene_3d` | The camera films a 3D scene directly. |
| `multiple_z` | The direct 2D or 3D scene has at least two distinct stored layer Z values. |
| `perspective` | The shot uses a perspective projection. |
| `lens` | Focus distance and aperture are configured, even if the aperture is zero. |
| `video` | Uses a video or panorama, including a held frame. |
| `frames` | Uses an image sequence. A placement can also match `video`. |
| `artwork` | Uses only images, models or titles. An empty shot matches none of these three filters. |

Each placement reports `setup.inputs` with distinct object counts for `video`, `frames`, `images`, `models` and `titles`. Use the shot ID from a row to list the assets. Follow a returned ID with `occurrences` to locate its other uses.

```json
{"op":"describe_shots","sequence":"film","feature":"video"}
{"op":"picture_inputs","id":"opening"}
```

The result covers the full selection. It follows trims, held samples, retimed layers and enabled overlays on their own clocks. Disabled layers and portions outside the selection are skipped. Occlusion, opacity, audio and temporary visibility switches have no effect on these counts. The same asset on two layers counts once. A still drawing can have animated poses and camera moves. If a nested selection exceeds the traversal budget, its summary is null, the three input filters omit it and the detailed query reports an error.

The setup has `perspective` and `lens` flags. Its `scene` is null for a direct recording, image or clip. Otherwise it gives `spatial`, the number of root `layers`, the distinct count `z_levels` and the inclusive minimum and maximum `z_range` (null for an empty scene). These include hidden and timed layers before animation or constraints. Use a resolved picture or `view.shown_layer_depth` for an instant in motion.

With shot order open, send `{"op":"filter_shot_order","feature":"lens"}` or pass null to clear the filter. Read `view.shot_order.feature`, `counts`, `matches`, `active_matches` and `rows[].setup`. The active placement still follows the full timeline. It may fall outside the results. While `choosing` is true, the filter options occupy the list and `rows` is empty. Switching between the two orders in a time comparison retains the condition and uses the selected side's own placements.

### Repeat and enlarge one placement

In the native viewer, select a placement or inspect a side of a transition. Send these requests separately.

```json
{"op":"fit_shot"}
{"op":"loop_shot","enabled":true}
{"op":"play"}
```

`fit_shot` changes only the timeline viewport. `loop_shot` keeps the current play or pause state. Both use the active placement of the primary sequence, including a history-only sequence, and require the sequence monitor. Check `view.shot_loop` for its `sequence`, `placement`, `shot` and half-open `span` on the sequence clock. A null value means the current monitor has no shot repeat. The active comparison still follows its alignment. `view.duration` remains the full duration.

Use `{"op":"loop_shot","enabled":false}` to release the override or navigate outside the placement. Use `{"op":"loop","enabled":true}` to switch directly to full playback repeat. `view.looping` reports the effective whole-sequence or source setting. These native view requests leave the working token and project history alone.

### Follow the inputs of the displayed picture

The frame icon in Library replaces the lists with a temporary view of the working picture. These requests use the native connection. Read the actual index and ID before following a row.

```json
{"op":"select_sequence","id":"film"}
{"op":"seek","at":{"ticks":3,"scale":4}}
{"op":"frame_inputs","open":true}
{"op":"view"}
{"op":"inspect_frame_input","row":2,"id":"ridge","at":{"ticks":3,"scale":4}}
{"op":"source_back"}
{"op":"frame_inputs","open":false}
```

The example opens the recording under **Dawn over the ridge** at 0.75 seconds in the First Light sequence. The recording opens at 1.0 seconds because the selection starts a quarter of a second in.

`view.frame_inputs` is null when the list is closed. While it is visible, `at` names the displayed time, `held` signals a different requested time, and `rows` lists the working side's resolved inputs. A picture still loading or missing has no rows. A sound or animation source uses the plot clock. A row has an `id`, its local `at` or null for an untimed object, a `role` and a nullable zero-based `parent` pointing to an earlier row. Roles include the shot or sound placement, layer, overlay, binding, grade table and its pass. A controller's motion can remain in use when its drawing is hidden.

The read-only `outline` describes the list after folding. Each element of `outline.items` has the original `row` index, a `nested` count of descendants for a foldable branch (zero on other rows) and a `folded` flag. It includes rows outside the current scroll area. `outline.selected` is the original row of the inspected layer when it contributes, otherwise null. Always index `rows` for `inspect_frame_input`. A folded branch keeps every input and its original index available to callers.

To inspect the placement of a drawing, find it in `view.frame_inputs.layers`. The list includes folded rows. Each entry has a `row`, an opaque occurrence `path`, the owning `scene` and `layer`, and the enclosing shot `placement` when applicable. A null `open` keeps the current composition. An object with `id` and `at` opens the innermost containing shot or scene. In that case use `source_back` to return to the parked composition.

```ts
const view = await request({ op: "view" })
const frame = view.frame_inputs
const target = frame?.layers.find(item =>
  item.placement === "panes" && item.scene === "windows" && item.layer === "ne"
)
if (target) {
  await request({
    op: "inspect_frame_layer",
    row: target.row,
    path: target.path,
    at: frame.at,
    token: view.token
  })
}
```

The request pauses at the displayed time of the whole frame. Copy the four arguments from one view. A stale row, path, displayed time or working token fails before navigation. The viewer offers no links to the previous document while its picture is still on screen. For a known layer in the current scene independent of the frame list, use `layer_details`.

For a current working comparison, `view.frame_inputs.changes` lists one representative field per changed row in the outline, including rows outside the viewport. Each link has its original `row`, a `level`, the History address `at`, the field `label` and a `components` count. Pass `at` to `inspect_change` to inspect that field. Re-read after a new preview, a fold or a change to the pair. An empty list has no links. A null value means there is no matching comparison yet, as during a refresh or a monitor-only comparison.

An edit to this use (`placement`, `sound`, `layer` or `grade`) takes priority and counts fields on that member. Otherwise `source` indicates a change to the object, `only_in_b` an object absent from A, and `input` a change in one of its dependencies. Those counts belong to the addressed object. These are project changes. A dependency might contribute at another time. A post stack can change as a whole without a separate field on a particular overlay.

The list preserves repeated uses in compositing order, with a separate time for each. A transition includes a shot only while it contributes to the blend. Audio rows describe active placements on the sequence, including silent regions. The displayed sample can still be an earlier one during a seek. The optional `at` on `inspect_frame_input` checks the displayed time of the whole list. The row and ID must agree. Following a row pauses at the displayed time and opens its local sample. These requests do not create edits.

A link opened with `inspect_frame_input` or `inspect_input` can lead to an item where the active camera comparison is unavailable. `source_back` restores the parent's live comparison and guide setting when still applicable. `select_source` with a null ID returns directly to the parked sequence. Pick a different item from the library to start a new path. A revision comparison chosen during inspection takes priority.

### Inspect the same guide through both cameras

In a shot camera comparison press G or toggle the guide icon to see the inspected placement's measured subject in each output. The pair starts with the overlay off. Its setting is independent of the Canvas and Scene controls.

```json
{"op":"guides","visible":true}
{"op":"view"}
{"op":"guides","visible":false}
```

`shown_guide` refers to the visible picture, even while a seek holds an earlier pair. It names the `placement`, `shot` and local `at`. Each of `a` and `b` is null without a projection. Otherwise `corners` are unclamped, normalized points inside the shot gate, with the origin at the top left. `extent` gives the centered gate's width and height as fractions of the complete pane image before monitor zoom. `outside` reports whether any corner extends past the gate. The entire result is null when guides are off or neither projection is available.

`shot_framing_at` reports the same corners as `suggested.projected_subject` and `authored_projected_subject` independently of the monitor. No recorded mark means no line. These measurements describe the saved guide, which can differ from the subject's outline. They leave the exported picture, scopes and thumbnails unchanged.

## Animate a subject and track a point

The [motion project](../README.md#follow-an-articulated-subject) includes a `downhill` scene, a `carve` animation and two cameras. Try these queries in the headless client or an isolated viewer. Each line is a separate request.

```jsonl
{"op":"object","id":"downhill"}
{"op":"object","id":"carve"}
{"op":"pose","scene":"downhill","at":{"ticks":9,"scale":2}}
{"op":"picture","shot":"detail","at":{"ticks":5,"scale":4}}
{"op":"frame","sequence":"film","at":{"ticks":7,"scale":1}}
{"op":"occurrences","id":"carve"}
```

The last three time queries describe the same moment. The close shot starts at 5.75 seconds in the sequence and at 3.25 seconds in the scene. At seven seconds, its own time is 1.25 seconds. The scene is at 4.5 seconds. The two bindings read 4.5 and 5.05 seconds of the animation. Each occurrence reports one `binding` per cue, even if that cue drives several parts. A trimmed filmed insert intersects those ranges again.

Put these edits in `apply.edits` to move the taking camera's target and replace its zoom curve. Both changes affect only `detail`.

```json
[
  {"op":"set_tracking","id":"detail","tracking":{
    "target":{"layer":"lead-helmet","uv":[0.6,0.5]},"screen":[0.49,0.28]
  }},
  {"op":"set_motion","id":"detail","motion":{"kind":"inline","animation":{
    "duration":{"ticks":13,"scale":4},"channels":[
      {"property":"zoom","keys":[
        {"at":{"ticks":0,"scale":1},"value":1.8,"easing":"smooth"},
        {"at":{"ticks":13,"scale":4},"value":2.1}
      ]}
    ]
  }}}
]
```

Send `tracking: null` or `motion: null` to remove the corresponding driver. Include a local `layer` in `set_motion` for a scene layer or a screen overlay. A reusable direct driver has the form `{"kind":"asset","id":"drift"}`. To change a shared movement, fetch its animation object and send a complete `replace` edit. All references update in the same transaction.

Use `set_rig` to replace a scene's complete `rig`. Read the existing bindings, morphs and constraints first. The example below assumes a scene named `platform` with layers named `car`, `pin` and `sign`. It embeds one movement and attaches a level sign and a rotating part. A binding can also use an asset whose channels all have named targets.

```json
{
  "op":"set_rig","id":"platform","rig":{
    "bindings":[{
      "id":"pass","targets":{"vehicle":"car"},"mode":"relative",
      "span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":2,"scale":1}},
      "motion":{"kind":"inline","animation":{
        "duration":{"ticks":2,"scale":1},
        "channels":[{"target":"vehicle","property":"x","keys":[
          {"at":{"ticks":0,"scale":1},"value":0},
          {"at":{"ticks":2,"scale":1},"value":100}
        ]}]
      }}
    }],
    "constraints":[
      {"kind":"parent","layer":"pin","target":{"layer":"car","uv":[0.5,0]},"pivot":[0.5,1]},
      {"kind":"follow","layer":"sign","target":{"layer":"car"}}
    ]
  }
}
```

Other relationships include `{"kind":"look_at","layer":"arrow","target":{"layer":"sign"},"offset":0}` and `{"kind":"two_bone_ik","upper":"arm","lower":"sleeve","root":{"layer":"coat","uv":[0.5,0.24]},"goal":{"layer":"hand"},"bend":"clockwise"}`. See [coordinates and evaluation](rendering.md#motion-and-constraints) for the way these interact. The transaction fails on cycles, overlapping drivers, unused or missing roles, invalid anchors and missing layers. The working token stays valid.

### Combine deformations and blend artwork

A scene rig accepts a `morphs` array. Each control has one signed curve in scene time, an optional name and a strength from zero to two (default one). The keys follow ordinary easing rules and stay in the range from minus one to one. Targets use the exact rows and columns of their layer grids. Each offset is a fraction of the original width and height in row-major vertex order. A control can have multiple targets and several controls can act on the same grid.

For a 3D layer that directly places indexed geometry, use `vertex_targets`. Supply one local XYZ offset per vertex in the asset's order, before layer scale and rotation. Each layer can have several contributions. The absolute rest coordinates plus all peak displacements must fit within 10,000 on every axis, including the full public control range. After replacing a model, update targets for its vertex order in the same batch. This example bends one corner of a triangle.

```json
{
  "id":"bend","control":{"min":-1,"max":1},
  "keys":[{"at":{"ticks":0,"scale":1},"value":0},{"at":{"ticks":1,"scale":1},"value":1}],
  "vertex_targets":{"sail":{"offsets":[[0,0,0],[0,0,0],[0,0,0.25]]}}
}
```

A morph can carry `opacity_targets` alongside shape changes or on their own. Supply a nonzero signed delta from minus one to one per layer. The solver adds the weighted deltas to the animated opacity and clamps once to the unit interval. The layer must still be visible. For a blink, start the open drawing at opacity one and the closed drawing at zero. Include the following entry in the scene rig's `morphs` array.

```json
{
  "id":"blink","name":"Blink","control":{"min":0,"max":1},
  "keys":[{"at":{"ticks":0,"scale":1},"value":0}],
  "opacity_targets":{"open":-1,"closed":1}
}
```

An instance can now use `set_layer_control` to close the eyes at its own time. Keep shared poses in the rig and place the expression curve on the layer.

Use `pose_targets` for the rigid travel of a part or a nested scene. For example, add this control to a 3D rig and use `set_layer_control` on an enclosing layer to turn the whole wheel. An input of `0.25` at strength one adds 45 degrees of yaw. A second placement can turn the same part the other way while holding the same source frame.

```json
{
  "id":"turn","name":"Wheel angle","control":{"min":-1,"max":1},
  "keys":[{"at":{"ticks":0,"scale":1},"value":0}],
  "pose_targets":{"wheel":{"yaw":180}}
}
```

Write offsets as `x`, `y`, `z` in scene units and `rotation`, `yaw`, `pitch` in degrees. Yaw and pitch require a 3D stage. One control can drive several layers and combine motion with deformation or opacity. The solver adds the weighted offsets after local animation and binding, before constraints. Look-at and IK retain exclusive ownership of the axes they solve. The `layer_controls` query includes nonempty `pose_targets` alongside the normalized value and weight. For a single axis the inspector shows the resulting offset in both value columns. Hover for inputs and affected parts.

For a stage with a two-by-two mesh on `cloth`, append this entry to `rig.morphs` and send the complete rig through `set_rig`.

```json
{
  "id":"wind","name":"Wind","strength":1,
  "keys":[{"at":{"ticks":0,"scale":1},"value":-1},{"at":{"ticks":1,"scale":1},"value":1}],
  "targets":{"cloth":{"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[0.1,-0.2]]}}
}
```

To adjust just the strength, include the first edit below in an `apply` batch. Set it to zero to disable that contribution without removing the curve. The second edit screens a flat highlight over the artwork. It also works on a shot or sequence overlay. Use `normal` to restore source-over blending.

```json
[
  {"op":"set_morph_strength","id":"stage","morph":"wind","strength":0.6},
  {"op":"set_blend","id":"stage","layer":"highlight","blend":"screen","blend_space":"srgb"}
]
```

The optional `blend_space` selects `linear` or `srgb` for a flat layer. Use the latter for paint and glows drawn against display colors. New layers default to linear. Omitting this field in `set_blend` preserves the layer's current choice. Use an explicit `"blend_space":"linear"` to reset it. A spatial surface or a live scene cannot choose a non-default blend or space. Film it into a clip first.

Use `"blend":"erase"` with `set_blend` or on a flat layer. The effective alpha of the mask removes the matching fraction of every pixel below it in the current picture. Its color has no effect. To limit the scope, put the mask last inside a filmed group and place that clip over an intact background.

The solver starts with the grid's animated amount and adds each signed contribution. The sum of absolute displacements at peak weights, including the full rest shape, must fit within sixteen layer widths and heights. `pose` reports each morph's sample, strength and effective weight. The layer mesh in the pose already includes those contributions. Use `object` for the original offsets. Scene tracks label the keys with `kind: "morph"` and the control ID. The native motion panel follows the same scene time.

### Direct one use of a shared scene

Select a morph to make it available to layers that place the scene or a clip filmed from it. The scene still owns the name, default curve and strength. In this example the `left` layer in `wall` shows `stage` and lasts at least one second. These edits can be submitted in a single `apply` request.

```json
[
  {"op":"set_morph_control","id":"stage","morph":"wind","range":{"min":-1,"max":1}},
  {"op":"set_layer_control","id":"wall","layer":"left","scene":"stage","control":"wind","value":{
    "keys":[{"at":{"ticks":0,"scale":1},"value":-0.2,"easing":"monotone"},
            {"at":{"ticks":1,"scale":1},"value":0.8}]}}
]
```

A number sets a constant. Pass `"value":null` to follow the scene again. The last reset removes the override container. To make the morph private, use `"range":null` after clearing all its overrides, or in the same transaction. Both fields require explicit values. Limits must be ordered and within −1 to 1. All default and instance keys must fit. The displacement bound includes the extreme public values. Key times are local to the layer before input retiming. A frozen input can still have a moving control.

Read the layer at a time on its owner's clock. The owner may be a scene, a shot overlay or a sequence overlay. Supply a revision UUID to inspect history.

```json
{"op":"layer_controls","id":"wall","layer":"left","at":{"ticks":1,"scale":2}}
```

The result includes `from` and `instance`. The latter contains `scene`, `scene_at`, `local` and an ordered `controls` list, or is null for a non-scene input. Each row gives the ID, name, range, default sample in `authored`, effective `value`, shared `strength` and final `weight`. Only a local override has `custom`. A request outside the active span of a placed scene fails. `pose` on the definition keeps the default motion. Read `picture` or `frame` for the full performance. `scene_tracks` reports override key times on the enclosing layer with source kind `control`.

### Review one performance in the viewer

Open the input using the owner's time, including the start of the layer. Supply the expected source so a retargeted layer cannot open another character by mistake.

```json
{"op":"inspect_performance","owner":"wall","layer":"left","source":"stage","at":{"ticks":1,"scale":2}}
{"op":"use_performance","enabled":false}
{"op":"use_performance","enabled":true}
{"op":"source_back"}
```

These are viewer operations. The layer must have local controls and cover the requested instant. `view.performance` records the link and whether it is enabled. `shown_performance_at` is the displayed layer-local time or null when using shared motion. Source scrubbing honors the input trim and time map. At a held input the original layer instant wins over the first mapped instant. Outside the layer range the shared scene supplies the motion. Each comparison side reads its own curves. A different input or missing control set uses the shared source. Opening a library item directly starts a fresh inspection.

To enter a filmed layer, keep `source` set to the placed clip. Set optional `inside` to its taking shot ID or the ID of the scene that shot films. The viewer converts the clicked time through the trim and the shot's time map. It rejects an unrelated ID. `view.performance.link.opened` gives the inner subject when present. Opening a component from the frame outline or following the inspector link from clip to shot to scene keeps the same occurrence. The explicit shared scene link still shows its own defaults.

### Inspect the inputs of a filmed scene

`scene_tracks` projects the scene into one named sequence. Pass `revision` to inspect an older cut. The result contains one `routes` entry for each appearance, including nested shots. Each scene layer keeps its source, authored visibility and an array of intervals. An empty array is a layer that the current trims do not reach. The zero-based `route` links a part to its placement, span and clock path. Use the interval's `enabled` flag for persistent visibility through that route.

```json
{"op":"scene_tracks","scene":"crossing","sequence":"film"}
```

Read times in the sequence clock. `input_start` is the local time of the source at the first covered instant. Each key is marked `motion`, `role` or `retime`. For a role, follow `binding` and `role` to the reusable animation. A terminal key describes the end of a curve at an exclusive edge. Do not request a visible frame at that edge. The layer's own motion can continue while its input holds. Apply enclosing clocks before the layer's time map. A shot hold freezes both.

Open the corresponding timeline rows in a connected viewer with `{"op":"scene_lanes","scene":"crossing"}` and return to the overview with `{"op":"scene_lanes","scene":null}`. The inspector's timeline button performs the same view action. `view.scene_lanes` gives the pinned scene ID, appearance count, number of layers, number of drawing rows and current visibility. The pinned scene belongs to the working sequence. Audio mixing and independent source viewing temporarily suspend the rows. Replacement of the last appearance or switching to another sequence clears the pin.

To follow a specific appearance, supply the scene in `visit.scene_lanes`. Read the position and placement from a `scene_tracks` route. The request checks that the scene occurs at that instant and at the optional placement before leaving the current source. The optional `layer` identifies the direct input of the outer scene. A filmed insert can open its own timeline rows while that outer layer remains selected.

```json
{"op":"visit","sequence":"film","at":{"ticks":4,"scale":1},"scene_lanes":"crossing"}
{"op":"layer_details","scene":"crossing","layer":"cabin"}
```

During a transition pass the active `placement` to `layer_details` to inspect the layer on that side without seeking. It must be one of the two cameras filming the requested scene. Omit `placement` and pass `layer:null` to close the details. These operations change only the viewer.

### Name a reused drawing

A layer's optional `name` identifies this instance. To give two uses of one image different names, include a separate edit for each layer in the same batch. A blank name is invalid. Send `name: null` to restore automatic display. The owner can be a scene, a shot with an overlay, or a sequence with an overlay.

```json
{"op":"set_layer_name","id":"crossing","layer":"cabin","name":"Near gondola"}
```

`scene_parts`, `scene_tracks` and the native frame input rows include the name when supplied. Search a scene by the name of one of its parts. The result still gives the local ID and time to pass to `select_source`. Keep using IDs in rig bindings, edits and preview visibility. Use `rename` on the source itself only when its name should change everywhere.

### Resolve a scene's parts and animation bindings

For the [two skiers](../README.md#follow-an-articulated-subject), ask for the hierarchy without rendering or loading a media file.

```json
{"op":"scene_parts","scene":"downhill"}
```

The optional `revision` selects a historical state. `from` identifies the returned state. `parts` contains every layer, including disabled controllers. Children immediately follow their parent, with `descendants` counting the full subtree. Siblings follow front-to-back stack order. Use the layer IDs within this scene for commands. The display order and depth can change on the next edit.

`via` is `parent`, `follow`, `ik_root` or `ik_joint`. A root has no parent. `goal` and `look_at` are separate control targets. `bindings` maps each named animation role to the receiving layer, with the offset, scene span and mode. An embedded cue has a null `animation`. Use `pose` at the desired scene time to read evaluated positions and active cues.

The native viewer can open the same hierarchy on an inspected scene. These requests only affect the local workspace.

```json
{"op":"layer_tree","scene":"downhill","enabled":true}
{"op":"layer_branch","scene":"downhill","layer":"lead-skis","open":true}
{"op":"binding_details","scene":"downhill","binding":"lead-turns","open":true}
{"op":"layer_details","scene":"downhill","layer":"lead-glove"}
```

`layer_details` opens the path to the part even through folded branches. Set `layer_tree.enabled` to false to see the entire stack. `view.layer_browser` reports the open branches and bindings, row counts and the selected root. A scene with no groups or bindings has no browser state. A grouped view is also available when several placements of one scene enter at different times.

The grouped list gives priority to inputs in range on the displayed scene clock. `scenes_first` and `controls_first` describe the grouping preference. They do not describe the visibility of a specific layer. Use IDs from `parts` and the evaluated time from `pose` for an exact selection. Inspector thumbnails and instance controls can hold the entry or last in-range sample outside the placement. This is a viewing aid. It does not change the half-open span, the result of `frame_inputs` or the time accepted by `layer_controls`.

### Check a group in the monitor and on the timeline

For the two-skier example, `scene_tracks` is a headless read. Its optional `branch` restricts the returned layers and timing budget to one attached group in the requested project state. The same scene routes remain available. A single layer with no children cannot be a branch. Use `scene_parts` first to find the group or an intermediate part.

```json
{"op":"scene_tracks","sequence":"film","scene":"downhill","branch":"lead-skis"}
```

These native requests control the picture and timeline independently. The first opens both appearances at the join, with the second camera selected. Switch to the outgoing camera with `layer_details`. Pin a smaller group without seeking. The last request keeps the whole skier visible in the scene while showing the glove and pole rows on the timeline.

```json
{"op":"visit","sequence":"film","at":{"ticks":6,"scale":1},"placement":"pursuit","layer":"lead-glove","scene_lanes":"downhill","scene_branch":"lead-skis"}
{"op":"layer_details","scene":"downhill","layer":"lead-glove","placement":"valley"}
{"op":"scene_lanes","scene":"downhill","branch":"lead-glove"}
{"op":"preview_layer","owner":"downhill","layer":"lead-skis","scope":"branch","mode":"solo"}
```

Read `view.scene_lanes.branch` for the current filter. `selection_outside` indicates a selected part in the same scene but outside this group. `selected_row` is the zero-based drawing row for the selected occurrence, or null. `selection_in_view` indicates whether that row is in the visible list. Overlaps can produce multiple rows for the same layer. Omit `branch` to show the whole scene. Closing the rows with `scene:null` keeps the solo.

For `preview_layer`, `scope` defaults to `layer`. Only a scene can have `scope:"branch"`. Use `hidden` or `shown` to change a group eye. `view.hidden` and `view.hidden_branches` preserve the separate switches. `view.solo` is the owner and layer pair, with its scope in `view.solo_scope`. To end the solo without changing the eyes, send `clear_solo` with the same owner, layer and scope.

A scene solo follows each visible occurrence through filmed inputs, shot overlays and sequence overlays. It suppresses unrelated pictures while preserving the contribution of the selected subject during transitions. Soloing an output overlay filters only the overlays of its owner. Exports and the evaluated `frame` response stay unchanged.

Read `view.solo_frame.a` and `.b` for the submitted pictures. Each side evaluates its own hierarchy after solving the rig.

| Value | Meaning |
| --- | --- |
| `applied` | One or more active planes passed the filter. Their pixels may still be occluded or outside the camera. |
| `empty` | The owner is present but no active planes passed. |
| `outside` | The target exists elsewhere in this project state. It contributes to no active stack in this view. |
| `missing` | This side lacks the matching layer or group. Its picture stays available. |
| null | No solo reading for this side, including a pending frame or an archived comparison. |

A solo limits just the named scene or overlay stack. Cameras, other inputs in the composition and edit history remain unchanged. Use `set_visibility` to make an authored change to one layer.

### Follow a moving detail on a deformed layer

An anchor accepts a layer ID, normalized `uv` and an optional `space`. On a rigid target, omitting `space` follows the rectangle defined by its world transform. The optional depth is 0.5 by default. Set `space` to `surface` to follow the same point in the texture as the grid moves. This requires a mesh on the target and a point on the panel, with depth 0.5. Both flat artwork and the panel shape in a 3D scene can carry a grid. Lighting and texture remain properties of the material on the panel.

The same coordinates work for parent, follow, aim, either end of a two-bone chain, camera framing and lens focus. A surface target changes the position of the attachment. A parent still passes on its own orientation. A tracking shot translates parallel to the gate. A focus target changes distance along the optical axis.

These examples refer to the moving clouds on the first sample project. Probe a point without editing, then use it in a shot.

```json
{"op":"anchor_point","scene":"crossing","at":{"ticks":3,"scale":1},"target":{"layer":"clouds","space":"surface","uv":[0.42,0.55]}}
{"op":"apply","token":"$token","edits":[{"op":"set_tracking","id":"wide","tracking":{"target":{"layer":"clouds","space":"surface","uv":[0.42,0.55]},"screen":[0.44,0.35]}}]}
```

`anchor_point` takes scene time and an optional `revision`. Its `world` position includes binding, deformation and the solved parent transform. To relate this sample to the displayed picture, first resolve the shot's trim and time map. Preview visibility and guide switches do not enter this calculation.

### Inspect a camera and a moving part

Choose one placement and supply the sequence time to measure a particular frame. At a transition the incoming and outgoing placements expose independent lenses. A source query uses source time and a 30 Hz inspection grid. Valid sources are a scene, a shot and a clip cut from a shot. The scene needs a target. For a shot, omit `target` to follow its tracking anchor or inspect only an untracked camera. Set `camera_only` to true to measure just the camera even if it tracks a layer. The camera still follows its anchor. The sample retains `tracked`, with no inspected `point`. A camera-only query cannot also specify a target or address a camera-free scene.

```json
{"op":"motion_path","scope":{"kind":"placement","sequence":"film","placement":"pursuit"},"target":{"layer":"lead-glove"},"at":{"ticks":7,"scale":1},"samples":96}
{"op":"motion_path","scope":{"kind":"placement","sequence":"film","placement":"pursuit"},"camera_only":true,"at":{"ticks":7,"scale":1}}
{"op":"motion_path","scope":{"kind":"source","id":"downhill"},"target":{"layer":"lead-coat","uv":[0.53,0.74]}}
```

For a recording inside another shot, add `"inside":{"shot":"close","via":["screen"]}` to the placement scope, substituting the recorded shot ID and its ordered containing layer IDs. Use `"via":[]` for a directly filmed clip. Read the route from `occurrences`. The sample stays in the selected camera's own scene and gate. An outer camera sees the recording as a flat picture.

The result includes `from` and `path`. Supply `revision` to examine an older state. No media or viewer is needed.

- `span` is half open. `step` gives the underlying frame interval. The first instant, last playable grid point and an optional exact `at` are kept. `samples` limits regular samples to 2 through 512, with a default of 144. Large sets can reduce the count. `sparse` flags a reduced grid.
- Each sample has its own `at`, `shot_at` and `timing`. Read `timing.input` for scene or input time. The optional `tracked` coordinate follows the camera's own anchor even if a different part was selected. The optional `point` gives `world`, normalized `gate` coordinates, `active`, layer `local` time and layer `timing`. Speeds include the enclosing edits. A held input can still have a moving camera.
- An inactive layer can still drive a rig. `active` covers authored visibility, span and opacity. It does not test occlusion. `gate` is null without a lens or behind a perspective camera. Values outside the unit square lie outside the frame. A parallel camera has no finite `eye`.
- `path.connect[i].camera`, `.point` and `.focus` say whether to join each respective measurement from sample `i - 1` to sample `i`. They separate visibility gaps, stepped channels and role boundaries even on a sparse path. All three start false. Focus is false without a lens. A distance key can step while the camera and artwork stay still. A bound focal plane can follow a hidden controller. For a continuous comparison of depth and focus require all three links. A sampled path can miss finer motion between evaluations.

In a comparison of a rebuilt stage, the same shot can retain a part by layer ID and input. Each pane measures its own camera and anchor. An `unmatched` pane has no corresponding selected part. For a shot, its `target` and `exact.point` are null. In a camera-free scene it has no path to compute, so `pending` is false, `samples` is zero and `exact` is null. If the entire source is missing, the pane reading is null and `a_gap` is `no_source`. Repeat a camera-only reading with `camera_only` set to true. A hidden counterpart can still have a measured point with `show_part` false. A layer outside its active span has `exact.point.active` false.

To measure a point in the current Scene, the native socket accepts these view operations.

```json
{"op":"motion_point","scene":"crossing","layer":"cabin","uv":[0.27,0.4]}
{"op":"clear_motion_point"}
```

The first selects a picture layer, enables paths and guides and marks a point on its surface. UV is a pair of numbers in the closed interval from zero to one, measured from the upper left before deformation. Choose a panel, a media or title layer or a filmed picture. Open a nested scene to work inside it. The second clears the mark and keeps the current selection. Both leave the project and the working file untouched.

Read `view.motion_trails.point` for the saved input ID and UV, or null for automatic placement. Each path reports `marked` when using the chosen coordinates. A different input cannot inherit the point. A layer with a mesh uses surface space. A flat layer uses rigid space. Repeat a measurement through `motion_path` with that pane's own `scope`, `target`, `at` and revision. The camera still follows its authored target. A marker on video measures a fixed position on the image even if its content changes.

For an active point with the layer shown, `point_depth` describes its world Z and the available optical distances and radius, using the same units as `view.shown_layer_depth`. The latter always reports the layer center. An inactive, hidden or unmatched point has null `point_depth`. An orbit and temporary spacing affect only the displayed projections.

For a mark visible inside both taking frames of the same shot and scope, `view.motion_trails.offset.normalized` gives `[B.x - A.x, B.y - A.y]` in frame fractions. X increases to the right and Y increases down. The optional `size` and `pixels` give the common shot size and displacement in pixels. Both are null when the two shot sizes differ. The whole offset is null for automatic subjects, gaps, hidden or inactive parts, points outside the frame, unrelated placements and camera-free scenes. These coordinates describe the posed layer, without a new occlusion test at each instant.

After marking a surface, switch views to inspect its projection. Camera starts with this guide off. Its setting is local to the selected point. The optional `camera` flag on `view.motion_trails.point` is true when enabled. Camera comparisons with their own original or suggested framing guides remain independent.

```json
{"op":"mode","mode":"camera"}
{"op":"guides","visible":true}
{"op":"mode","mode":"canvas"}
```

In Camera and Canvas, read `view.shown_motion_point.a` and `.b`. The readings follow the displayed pictures, independently of the transport. A reading includes the exact scope, time, shot time, scene, layer, input, material UV, world position, optical depth and shot gate coordinates. The `image` pair is normalized from the top left of the complete preview image, including aspect fit and Canvas expansion, before monitor magnification. The `weight` from zero to one describes this shot's contribution at the marked pixel through a transition. It does not measure texture alpha or occlusion by other layers. A camera-free Canvas has a position but no shot, gate or optical depth.

A hidden guide, a missing surface, a masked layer, a noncontributing placement or a point outside the displayed image returns null. The full path and comparison offset remain in Scene. Switching the crosshair on or off reuses the displayed image. Clearing it restores the initial Camera preference for the next point.

To inspect sharpness at the same piece of artwork in two versions, use `follow_point` in Camera or Canvas after marking a detail in Scene. The previous manual zoom is retained separately. Start with the current scale or double when fitted. The optional scale while enabled can be `actual`, `double` or `quad`.

```json
{"op":"follow_point","enabled":true,"scale":"double"}
{"op":"guides","visible":false}
{"op":"view"}
{"op":"follow_point","enabled":false}
```

While following, `view.point_follow` reports `scale` and the independent centers `a` and `b` in normalized image coordinates. A null center means that side has no projected point and displays the whole image when available. The object is null when following is inactive. Each center follows its displayed frame even when guides are hidden. `monitor_zoom` retains the manual setting. An explicit `monitor_zoom` request takes over and ends following in this view. The mark remembers its scale when returning from Scene or a nested input. Camera settings, the measured offset and the export are independent of this display choice.

The native socket also accepts `{"op":"motion_trails","enabled":true}` in [Scene](review.md#inspect-a-moving-subject). In `view.motion_trails`, A and B report their own scope, sample count and `exact` reading for the current picture. While a new path is pending, avoid using a previous placement's values. `show_part` includes the reviewer's temporary visibility choice. This display state is independent of an edit or export.

## Focus the taking camera

A lens belongs to a perspective shot. Use `set_lens` to change its entrance pupil diameter and focal plane while preserving the existing pan, projection, zoom and roll. Both inputs use scene units. The distance starts at the eye and increases away from the camera. Aperture zero disables softening. A shot with no lens keeps its original sharp rendering.

To inspect a lens in the native timeline, send `{"op":"lens_curves","open":true}` when `view.lens_curves.available` is true. Check `open`, `pending` and `error`. The response reports `current.focus_distance` and `current.aperture` at the sequence playhead, including the chosen side of an overlap. The value of `current` is null while folded or over a shot with no lens.

`focus_keys` and `aperture_keys` count authored cues in each placement. A bound target contributes no focus keys. The sampled `focus_range` and `aperture_range` describe the lens alone. A visible mark can extend the shared display range. For a precise value at another time, request a frame and read `picture.camera.lens`. Close the rows with `{"op":"lens_curves","open":false}`. Opening and closing them leaves the camera settings and playback clock alone.

With the working shot on screen, use `motion_point` in Scene to inspect a specific detail. Open the lens curves and enable guides. `view.marked_focus` reports only the working placement (B), even with a comparison open. It uses the active sequence clock. A source preview, absent lens, hidden guides or part, changed input or unresolved path has no measurement. Scene needs trails. Camera needs its own guide switch. The overlay also works in Canvas.

- `depth_range` bounds the positive axial distances of active samples in the gate. `display_range` spans both this range and the authored focus curve. Occlusion by other artwork is unknown. The current reading requires the exact displayed frame at the playhead. A retained older frame cannot supply it. `focus_offset` is the point's distance minus the focus distance in scene units. Positive values lie behind the focal plane. `blur_radius_px` uses the shot gate.
- Each cue supplies `start`, `end`, a sampled `at` and `focus_offset`. A continuous run on the plane contributes one `on_plane` entry. A `bracket` describes a change of sign in adjacent connected samples. Its target is the sample closer to the plane. A shot without either can offer one `nearest` sample. Samples with zero aperture produce no cues. `sparse` indicates a reduced sampling grid. Brief changes between samples can be missed.
- Send `{"op":"step_focus","forward":true}` to cycle forward, or use false to go back. Send `{"op":"visit_focus","at":TIME}` with a cue time for a specific sample. These actions pause and seek while keeping the inspected placement at a join. They leave the camera, project and working file alone.

Try this edit on the wide shot of the [layered cut](../README.md#inspect-a-layered-cut). It keeps the chosen layer in focus as either the layer or the camera moves. Framing may follow a different layer. Both resolve the same scene pose at the trimmed input time.

```json
{"op":"set_lens","id":"wide","lens":{"aperture":250,"focus_distance":3600},"target":{"layer":"cabin"}}
```

For a keyframed pull, use a shot's `focus_distance` channel. Aperture also accepts keys. Both run on the shot clock. These two edits replace the entire driver on `detail` while keeping the original pan. Send them in a single `apply` request.

```json
[
  {"op":"set_lens","id":"detail","lens":{"aperture":650,"focus_distance":3700}},
  {"op":"set_motion","id":"detail","motion":{"kind":"inline","animation":{
    "duration":{"ticks":3,"scale":1},
    "channels":[
      {"property":"x","keys":[{"at":{"ticks":0,"scale":1},"value":68},{"at":{"ticks":3,"scale":1},"value":372}]},
      {"property":"y","keys":[{"at":{"ticks":0,"scale":1},"value":-42},{"at":{"ticks":3,"scale":1},"value":-6}]},
      {"property":"focus_distance","keys":[
        {"at":{"ticks":1,"scale":1},"value":3700,"easing":"smooth"},
        {"at":{"ticks":2,"scale":1},"value":3600}
      ]},
      {"property":"aperture","keys":[{"at":{"ticks":1,"scale":1},"value":650},{"at":{"ticks":2,"scale":1},"value":400}]}
    ]
  }}}
]
```

Read `picture.camera.lens` in the `frame` response for the evaluated values. During a transition the outgoing side has its own `transition.picture.camera.lens`. Omit `target` to remove a focus lock. The target replaces the stored focus distance while active. Combining it with a distance curve is an error. To remove a lens, set `lens` to null and remove its distance and aperture channels in the same transaction. The whole-camera operation `set_camera` also replaces the lens. It preserves the separate target, so clear a lock explicitly when changing to orthographic projection.

## Film a spatial scene

Start with [Blue hour](../README.md#inspect-a-miniature-from-three-cameras). Inspect `station`, `car` and `passing` with `object`. The three shots use the same station. Its layer `lift` places the car and animates its X position. The car uses the outer lights while attached. Read `pose` on `station` and then `car` at four seconds. Read `frame` on `film` at the same time to see the final camera, focused target and transforms. Geometry in a frame carries an `asset` ID. Fetch its points separately with `object`. Search distinguishes `geometry`, `scene_2d` and `scene_3d`.

To change the cabin paint, illuminate the station and roll the second shot, submit the following `edits` in one `apply` with the current token. The camera's animated channels and tracking still override the corresponding base settings. Compare with the `winter` checkpoint, then undo the single operation.

```json
[
  {"op":"set_material","id":"car","layer":"shell","material":{"albedo":[0.01,0.34,0.63],"faces":"front"}},
  {"op":"set_lighting","id":"station","lighting":{"ambient":[0.13,0.17,0.3],"lights":[{"id":"moon","color":[0.56,0.79,1],"intensity":0.9,"source":{"kind":"directional","toward":[-0.35,-1,0.25]}},{"id":"porch","color":[1,0.5,0.08],"intensity":2,"source":{"kind":"point","position":[10,32,98],"radius":65}}]}},
  {"op":"set_camera","id":"passing","camera":{"projection":{"kind":"perspective","distance":1350},"roll":-4,"lens":{"focus_distance":1100,"aperture":20}}}
]
```

Inspect one placed model with `--output` pointing to a PNG. Supply its containing scene, the layer ID and the time in that scene. For example, inspect the lift's shell before the outer shot applies the lens.

```json
{"op":"render_source","id":"car","layer":"shell","at":{"ticks":1,"scale":1},"from":{"kind":"working","token":"WORK_TOKEN"},"preview_edge":640}
```

An isolated model uses a fitted orthographic view at 1280 × 720 before the optional preview scale. Its local lights, solved pose, deformation, timed texture and opacity still apply. It can be outside the shot or disabled. The time must be within the placement and the layer must contain geometry. Omit `suggested` and `gate`. Requesting the geometry asset by itself still shows the neutral model. Missing files on other layers do not prevent inspection.

- `geometry` accepts the shapes `panel`, `box`, `sphere`, `cylinder` and `indexed`. Built-ins span one unit about the origin. An indexed shape uses `vertices` with `position`, optional `normal` and `uv`, plus zero-based `triangles`. Use X right, Y down, +Z toward a front-facing camera. Keep winding consistent with the front normal. A vertex without a normal uses its face normal. The limits are 150,000 vertices and 200,000 triangles per mesh. For large edits pass one compact request on standard input and stay within the request size limit.
- A `scene_3d` uses the same size, duration, layers and optional rig as a `scene_2d`. Geometry instances use `width`, `height` and `depth` to scale the asset axes. Set `pitch`, `yaw` and `rotation` in degrees. For nested scenes X and Y scale from the child frame and `depth` multiplies local Z. A nested scene shares the taking camera. Use a clip of a shot to preserve the child's own filmed perspective.
- `set_material` replaces one instance's material. A null value removes the override. `albedo` is linear RGB in [0, 1]. Optional `texture` is a visual media, clip or title ID sampled with the layer's offset. `unlit` bypasses light. Set `faces` to `front`, `back` or `both`. The inward-facing sky uses `back`. The trail sign maps the title `letters` to the panel `ink`.
- Add `"specular":{"color":[0.8,0.65,0.46],"exponent":96}` to a material for a direct-light highlight. The color is linear RGB in [0, 1]. The exponent runs from 1 to 2048. Higher values narrow the highlight. Texture alpha still controls coverage. Omit `specular` for diffuse shading. The `unlit` switch bypasses both terms and keeps the settings for later use.
- `set_lighting` replaces a scene's ambient fill and up to eight named lamps. Define a directional light with `toward`, or a point light with `position` and the half-intensity `radius`. A stage with `use_parent` enabled inherits the outer lighting when placed and uses its own when opened or filmed directly.
- Each lamp's `intensity` accepts a constant or a key curve on the scene clock. Values range from 0 to 64, default 1. Set `contribution` to `both` (default), `diffuse` or `specular`. A specular-only light requires a glossy material to be visible. Read the authored curves with `object` and sampled levels with `frame`.
- On a spatial shot, set the camera's pivot with `x`, `y`, `z`. Positive pitch raises the eye. `depth` on a tracking or focus anchor is a fraction along the model's local Z, with 0.5 at the pivot plane. Use `focus_target` or `set_lens.target` to track optical distance independently of screen position.

Import a rendered Blender picture as image media, including any straight alpha. Place it as a card or use it as a texture. Import a supported movie as timed media. Keep a sequence of rendered images as separate stills unless it has already been encoded to a movie. To display editable triangles, create a separate indexed object. A rendered file has no editable vertices. The app does not load a Blender project.

## Place text and ordered effects

Supply these edits in one `apply` command on First Light. The title stays in the output canvas as the camera moves. Each transformation uses the authored canvas dimensions in pixels. The title is reusable and its wording and font are searchable with `find_sources`.

```json
[
  {
    "op": "create", "id": "route", "name": "Route",
    "object": {
      "kind": "title", "text": "West Ridge", "font_size": 84,
      "size": {"width": 720, "height": 128},
      "font": "HelveticaNeue-Bold", "align": "center", "tracking": 2,
      "line_height": 1.2, "color": [1, 0.975, 0.91, 1]
    }
  },
  {
    "op": "set_post", "id": "opening",
    "post": [
      {"kind": "blur", "sigma": 9},
      {"kind": "exposure", "stops": -1.15},
      {
        "kind": "overlay",
        "layer": {
          "id": "label", "source": "route",
          "span": {"start": {"ticks": 0, "scale": 1}, "duration": {"ticks": 2, "scale": 1}},
          "transform": {"width": 720, "height": 128}
        }
      }
    ]
  }
]
```

Use `{"op":"set_text","id":"route","text":"Last descent"}` inside the next edit batch. This preserves the type style, timing and all references. Use `replace` to change the complete title including its style. The minimum title fields are text, canvas size and font size. The defaults are HelveticaNeue-Bold, centered white type with 1.2 line height and zero additional tracking. The color is straight sRGB with alpha. Use line breaks for multiple lines. The [type renderer](rendering.md#type-and-screen-space-processing) fits the block to the canvas.

`set_post` replaces a complete ordered list. Target a shot for local time and a single camera's output, or a sequence for processing the combined image, including joins. The list accepts exposure in stops, saturation and contrast as multipliers, Gaussian blur with a sigma of 0 to 256 canvas pixels, named color grades and timed overlays. Zero blur costs no pass. An overlay accepts a visual input or filmed clip and the [layer](../crates/core/src/model.rs) fields. It can use opacity, rotation, deformation and movement. Film a scene before putting it in this list. Its screen position has no Z component.

`picture.post` contains the resolved effects of that shot. `frame.post` holds the sequence effects. Only active overlays with positive opacity are evaluated. Read `object` for the authored list, including inactive layers and keyframes. In the [four-view example](../README.md#inspect-a-layered-cut), change `heading` to update the opening and the sign in one quadrant. Change `stamp` to update only the time label after the join.

### Animate a pass on its own clock

In a simple pass, `sigma`, `stops` and `amount` accept a constant or an object with `keys`. A named grade can include one curve per scalar property. The supported properties are `amount`, `exposure`, `temperature`, `tint`, `shadows`, `highlights`, `glow`, `sharpen`, `vignette`, `grain`, `contrast`, `pivot` and `saturation`. An `amount` curve mixes the entire grade from 0 to 1 on its local clock. The separate `lut.amount` controls the table inside that grade and stays constant. To hold a constant instead, remove that property from `curves` and supply the desired base value.

For a shot lasting at least one second, these edits soften the opening and bring the light up before the rest of the stack.

```json
[
  {"op":"insert_post","id":"wide","index":0,"effect":{"kind":"blur","sigma":{"keys":[
    {"at":{"ticks":0,"scale":1},"value":6,"easing":"smooth"},
    {"at":{"ticks":1,"scale":1},"value":0}
  ]}}},
  {"op":"insert_post","id":"wide","index":1,"effect":{"kind":"grade","id":"rise","grade":{"curves":[
    {"property":"amount","keys":[
      {"at":{"ticks":0,"scale":1},"value":0},
      {"at":{"ticks":1,"scale":2},"value":1,"easing":"hold"}
    ]},
    {"property":"exposure","keys":[
      {"at":{"ticks":0,"scale":1},"value":-1},
      {"at":{"ticks":1,"scale":1},"value":0}
    ]}
  ]}}}
]
```

Each nonempty list uses strictly increasing times through the owner's duration and the same value limits as the constant. A key controls the following interval with `linear`, `hold`, `smooth` or `monotone` easing. End values hold outside the keyed range. The start of a shot is time zero even when another shot uses it through a filmed clip. The parent stack keeps its own clock. Compare `object` with `frame` to inspect authored keys and evaluated controls at a particular moment.

## Grade a shot and measure the output

Use `set_grade_value` inside a token-checked `apply` to change one property on an
existing named pass. The other controls, table and keys survive. Omit `at` for a static
property. For animation, supply a time on the owner's clock from `color_at`. The editor
inserts a key in time order or changes the value at an existing key while keeping its
easing. An out-of-range value, unknown ID or missing time on a curve rejects the batch.
For example, these edits add a vignette to the shared wide shot in the color example and
fade in grain on the finishing pass.

```json
[
  {"op":"set_grade_value","id":"wide","pass":"valley-air","property":"vignette","value":0.35},
  {"op":"set_grade_value","id":"film","pass":"print","property":"grain","value":0,"at":{"ticks":0,"scale":1}},
  {"op":"set_grade_value","id":"film","pass":"print","property":"grain","value":0.18,"at":{"ticks":4,"scale":1}}
]
```

Inspect the current controls through `view.grade_page`, `view.expanded_grade` and
`view.grade_uses`. While a slider is held, `view.color_adjustment` gives its
control name and proposed value. The monitor shows the proposal, while `color_at`,
measurements and exports continue to use the saved graph. A release saves one
transaction. A measurement with `without` bypasses even an animated mix on
that one read. Use `compare_grade` to make the same comparison in the live monitor.

A named `grade` goes into a shot or sequence post list. On the [color example](../README.md#match-the-color-across-a-cut), read `object` for `film` to see the finishing pass and both caption layers. Try the following edits in one `apply` batch. The second adjustment runs after the plate and before the lettering.

```json
[
  {
    "op": "set_grade", "id": "wide", "pass": "valley-air",
    "grade": {
      "exposure": -0.25, "slope": [0.91, 1, 1.04], "saturation": 0.92,
      "lut": {"source": "sunrise", "space": "srgb", "amount": 0.4}
    }
  },
  {
    "op": "insert_post", "id": "film", "index": 2,
    "effect": {
      "kind": "grade", "id": "trim",
      "grade": {"amount": 0.8, "contrast": 1.05, "pivot": 0.21}
    }
  }
]
```

Send this edit in an `apply` batch to use a display-referred pass for SDR adjustments in code values. In this example a little warmth and a shadow lift leave texture in the highlights. The camera, source trim and all other passes keep their current values.

```json
{"op":"set_grade","id":"wide","pass":"light","grade":{"space":"display","exposure":0.2,"temperature":0.12,"tint":-0.02,"shadows":0.09,"highlights":-0.11,"contrast":1.03,"pivot":0.45,"glow":0.018}}
```

`set_grade` replaces one complete grade by ID. Omitted fields receive [neutral defaults](rendering.md#named-grades-and-3d-tables). Read the current object and retain settings you intend to keep. A grade ID must be unique alongside the owner's other grade, overlay and placement IDs. An amount of zero keeps the reference and avoids sampling the file. Use `insert_post`, `move_post` with `from` and `to`, or `remove_post` with `index` for any type of effect. Indices are zero-based in the authored list including inactive layers. The destination of a move is its final position. After the example, `{"op":"move_post","id":"film","from":2,"to":3}` puts the trim after both title layers.

Pass exactly one of `sequence` and `source` to `color_at`. The result contains `from`, the requested ID under its original field, `at` and `grades`. A source read starts at that item's local time. A filmed clip includes its trim and any nested passes, with a null placement. For example, inspect the wide shot half a second into its clip in the color example.

```json
{"op":"color_at","source":"wide-view","at":{"ticks":1,"scale":2}}
```

The same Color button and `compare_grade` request work on a selected shot, filmed clip or sequence. They enter Camera on the current input. The parked sequence keeps its view. Changing inputs or switching out of Camera ends the temporary pair. For a selected input, choose a pass belonging to that shot or one of its nested pictures.

Each occurrence includes the owner, pass, local time, placement, layer path, optional table ID, effective `amount` and neutral flag. The viewer reports zero when a pass is bypassed. A zero sample skips the table read and preserves its reference. A filmed clip can use a grade twice at different times. Resolve each ID against its owner's `post` list. The trace follows the render graph, including branches that may be occluded by other pixels. It excludes zero-weight incoming shots. Use `occurrences` on the table to see its authored intervals in every sequence, including disabled uses. The `grade` field names the pass and `post` identifies the owner. The static table has input time zero.

```json
{
  "op": "measure_color", "sequence": "film", "at": {"ticks": 5, "scale": 1},
  "from": {"kind": "working", "token": "WORKING_TOKEN"},
  "without": {"owner": "film", "pass": "print"},
  "preview_edge": 800
}
```

Use a current token or any [pinned render origin](#render-a-saved-state). Supply the media root. Omit `without` for the full output. The optional `preview_edge` is an even integer from 2 through 8192. Omit it to measure at delivery resolution. Read `view.preview_edge` for the active [monitor setting](#monitor-resolution). It defaults to 800 for a pair or 1280 for one monitor. This measures the authored frame with the optional single bypass. It ignores viewer-only visibility changes.

The response includes `base`, `from`, `grades` and a `report` with the measured size, sample count, transparent count, `below` and `above`, plus four 256-bin arrays under `histogram`. Each limit has `pixels` and `rgb` counts. [Measurement details](rendering.md#color-scopes) explain the transfer and alpha handling.

Use the private viewer socket for `color_panel` with `open` and an optional `focus` containing `owner` and `pass`. Use `preview_grade` with `owner`, `pass` and `enabled` for temporary bypass and `compare_grade` with `owner` and `pass` for a live A/B pair. Clear the pair with `{"op":"compare","revision":null}`. In Color, `color_scopes` and `color_warnings` each take `enabled`. Use `preview_table` with `id` and `space` to inspect a table. The viewer reports the displayed `grade_uses`, active panel, `table_space`, `bypassed_grades` and compact scope counts. No edit token is involved.

## Place an input on a beat

Use `apply` with a current token. The following edit works on the `windows` scene of the composition example. It speeds up the top right view, rests on the passengers, then rejoins the original input at the final beat. The layer retains its position, animation and duration.

```json
{"op":"set_time_map","id":"windows","layer":"ne","time_map":[
  {"at":{"ticks":0,"scale":1},"input":{"ticks":0,"scale":1},"speed":1.7},
  {"at":{"ticks":1,"scale":1},"input":{"ticks":89,"scale":50},"speed":0},
  {"at":{"ticks":13,"scale":8},"input":{"ticks":89,"scale":50},"speed":0},
  {"at":{"ticks":5,"scale":2},"input":{"ticks":5,"scale":2},"speed":1}
]}
```

The orange lane reports `view.timeline_speed` and `view.timeline_holding` at the sequence playhead. A hold has zero speed. A single zero tangent need not be a hold. `speed_scale_max` is the upper rate on both rows including the normal speed reference, or null if no shot has a time map. These fields follow the inspected side of a transition or the reference in a removed sequence. `input_timing` switches to the inspected source when you open a shot or filmed clip.

To visit a shot rate key directly, add its local time to the placement start. For an exclusive end, use the last sequence sample strictly before that end. Send `visit` with the sequence, placement and time for a working cut. When visiting a removed sequence with `visit_reference`, use `inspect_transition` to choose among the two reference placements at that time. Read `transition.inspecting` to identify which shot supplies the zoom and speed. In Camera mode the monitor continues to show the composition. Moving to Canvas or Scene reveals the individual shot.

Omit `layer` to target a shot. Include its local ID to target a scene layer or an overlay on a shot or sequence. Pass `"time_map":[]` to clear the mapping. Changes on the same shot or scene layer can be reviewed independently from its motion. Screen overlays participate in the ordered post stack.

- `at` measures time since the start of the shot or layer. `input` measures time from its existing source offset. Both start at zero. Set the last `at` to the authored duration. Output time strictly increases. Input time may advance or stand still.
- Omit `speed` on both ends for a constant rate between the beats. A supplied speed gives the instantaneous rate in input seconds per output second. The adjacent intervals share that tangent. Omitted sides use their own average rate. A hold needs zero or absent tangents at its ends. Backward motion, a curve which reverses between beats and a hold on the exclusive source end are rejected atomically.
- Camera keys, rig drivers attached to the owner, screen processing and audio keep their existing clocks. A shot changes the time at which it samples its input and any tracking target inside that input. A layer changes the time at which its content or texture is sampled. An animated camera inside a filmed clip remains part of that clip.

```json
{"op":"input_timing","id":"windows","layer":"ne","at":{"ticks":5,"scale":4}}
{"op":"locate_source","id":"near-view","at":{"ticks":89,"scale":50}}
{"op":"frame","sequence":"film","at":{"ticks":3,"scale":1}}
```

The first request uses the owner clock, including any delay before the layer starts. It returns `null` for a layer outside its interval. The input includes its offset. `interval` is on the local clock and combines consecutive holds of the same frame. A vanishing tangent at an isolated beat can have a speed of zero without holding a frame. The second request returns each placement that reaches the cue and its first matching time. A clip cue uses the clip clock, a recording cue uses the original clock. `frame` reports the evaluated shot, layers, input timestamps and mix at the chosen sequence time.

## Edit a join

In a new working copy of First Light, submit the following array as the `edits` of a single `apply` request with its current token. The placements keep their original shot durations. Two overlaps reduce the sequence from nine seconds to seven and a half. The score keeps its original start and source offset. Its new end is explicit.

```json
[
  {
    "op": "set_transition", "id": "film", "placement": "valley",
    "transition": {"from": "dawn", "duration": {"ticks": 1, "scale": 1}, "easing": "smooth"}
  },
  {
    "op": "set_transition", "id": "film", "placement": "passengers",
    "transition": {
      "from": "valley", "duration": {"ticks": 1, "scale": 2},
      "blend": {"kind": "wipe", "direction": "right", "feather": 0.055}
    }
  },
  {
    "op": "set_audio", "id": "film",
    "audio": [
      {
        "id": "music", "source": "bells", "gain": 0.87,
        "span": {"start": {"ticks": 0, "scale": 1}, "duration": {"ticks": 15, "scale": 2}}
      }
    ]
  }
]
```

- Both endpoints are placement IDs. The incoming placement owns the join. Pass `"transition": null` to remove it. A reorder that separates the pair must also remove or retarget its join in the same batch.
- The default blend `{"kind":"dissolve"}` mixes linear light. Use `{"kind":"display_dissolve"}` for a midpoint halfway between display values. Both respect alpha and leave audio timing and levels unchanged. A wipe travels left, right, up or down. Feather ranges from zero for a hard edge to one for the full dimension along that axis. Easing can be `linear` (default), `smooth` or its two-endpoint equivalent `monotone`.
- Overlaps are positive, shorter than each neighbor and cannot intersect each other. A sequence's duration is the sum of the shots minus the overlaps. No hidden handles are added. `set_audio` supplies the entire list of sound placements. Sound exceeding the new end fails the transaction.
- `cuts` gives the full overlapping spans. During a join, `frame.picture` belongs to the incoming placement. `frame.transition` contains the outgoing placement, its picture, the blend, duration and eased progress. Each picture's `at` is local to its own shot. The final boundary is exclusive. At sequence time 2 in this example, the two shots are at 2 and 0.5 seconds and progress is 0.5.

## Adjust and measure the mix

Use the [crossing example](../README.md#hear-the-lift-pass-overhead). One sequence can mix a soundtrack, overlapping ambience and repeated cues cut from a single recording. Send the edits in one `apply` request with the current working token.

```json
{
  "op":"apply",
  "token":"WORKING_TOKEN",
  "edits":[
    {
      "op":"set_mix","id":"film","placement":"music",
      "gain":0.8,"balance":0,
      "envelope":{"clock":"placement","keys":[
        {"at":{"ticks":17,"scale":10},"value":1,"easing":"smooth"},
        {"at":{"ticks":5,"scale":2},"value":0.25,"easing":"hold"},
        {"at":{"ticks":7,"scale":2},"value":0.25,"easing":"smooth"},
        {"at":{"ticks":9,"scale":2},"value":1},
        {"at":{"ticks":9,"scale":1},"value":0}
      ]}
    },
    {"op":"set_mix","id":"film","placement":"tower","low_cut_hz":120},
    {"op":"set_sound_input","id":"film","placement":"tower","offset":{"ticks":3,"scale":10}}
  ]
}
```

- `set_mix` accepts any combination of `gain`, `balance`, `low_cut_hz` and `envelope`. A new envelope replaces that entire curve. `{"keys":[]}` restores a flat multiplier of one. Linear gains range from zero to 64. Balance ranges from −1 for left only to +1 for right only. Zero passes both channels at their set levels.
- Set `low_cut_hz` to a whole number from 20 to 500 for the nominal −3 dB frequency. This reduces low-frequency rumble on this placement before gain and volume keys. Send zero to disable it. New placements start with it disabled. Leaving the field out of a `set_mix` edit preserves its current value. The original recording and other uses of it stay unchanged.
- `set_sound_input` changes any of `source`, `offset` or `span` on the placement. The span is in sequence time. Offset is relative to the referenced input, including when that input is a clip. Send coordinated timing and curve changes together.
- The default `placement` clock starts at zero on the first sample of the placement. The `recording` clock includes the clip's in point and the placement offset. Recording keys outside the trim still influence the curve and reappear if the trim is extended. Keys must be strictly increasing within their clock. Each key chooses the interpolation to its successor, `linear` by default, `smooth`, `monotone` or `hold`. Values extend unchanged beyond the outer keys. A key at the exclusive end can set the target of a fade.
- Fader, balance, low cut, envelope and source timing are independently reviewable in History. Two competing curves on one placement require a decision. A trim and a fade can combine only if the resulting keys and source range remain valid.

Read the authored mix through the same commands in the standalone agent or over a private connection.

```json
{"op":"sound_regions","sequence":"film"}
{"op":"audio","sequence":"film","at":{"ticks":3,"scale":1}}
{"op":"measure_audio","sequence":"film","from":{"kind":"working","token":"WORKING_TOKEN"},"span":{"start":{"ticks":2,"scale":1},"duration":{"ticks":2,"scale":1}}}
```

The first two requests accept an optional `revision`. Regions identify the original recording and first source time. `audio` returns the active placements in mix order, each local and original time, combined gain and final channel multipliers. Both include `low_cut_hz` when the low cut is enabled. Neither request opens media. `measure_audio` reads PCM from the same pinned origins as export. Omit `span` for the entire sequence. Its report contains the half-open sample range at 48 kHz, per-placement levels during each intersection, the sum before clipping and the output. Each level has a frame count and left/right arrays for linear peak, RMS and the number of samples above full scale. This measures the mix before AAC encoding. Listening controls never change these results.

## Reframe a panorama

[Inspect, animate and export a dual-fisheye recording](panorama.md) using the normal media, clip and shot operations. `set_panorama_calibration` belongs to the recording and its trims. A live `look_around` request changes only the monitor. The same `projection.correction` applies in a manual camera, a follow, a standalone PNG or the saved shot. Omission selects Auto. Use `set_panorama_correction` inside `apply` to switch one shot while preserving its motion. Read both angles through `panorama_angles` on the displayed lens or in the result of `render_source`.

Use [`set_panorama_readout`](panorama.md#correct-rolling-shutter) on a recording with measured scan timing. Inspect `media.readout` on that source or `content.readout` on the evaluated panorama. Passing `readout: null` restores the single attitude per frame. This edit preserves existing tracking, angular motion and underwater settings.

## Sources and delivery

Pass `--media-root DIR` to select the primary folder. A native session already has its own root. Leave `folder` out for the primary root. Refer to other folders by their portable IDs. Paths are always relative to the selected folder. Audio, video, stills and numbered PNGs can share one import across multiple folders.

| Operation | Required fields | Behavior |
| --- | --- | --- |
| `folders` | none | List folder IDs, configured flags, original counts, working token and local generation. Accepts an optional `reference` |
| `check_folder` | `token`, `folder` | Check the host directory against the working file and an optional `reference`. Report `verified`, `full`, `problems` by source ID and local generation |
| `connect_folder` | `token`, `folder`, `generation` | Check again before recording the location on this machine. Repeat the same `reference` if used |
| `disconnect_folder` | `token`, `folder`, `generation` | Forget the local mapping while retaining all saved references |
| `scan_media` | optional `folder` | List candidate paths under one folder, skipping hidden entries and symbolic links |
| `media_report` | optional `revision`, `folder` | Check all saved sources and discover candidates and new files under one folder |
| `inspect_media` | `path` | Probe a source, optionally in `folder`, and calculate its identity without adding it |
| `import` | `token`, `items` | Each item has `id`, `name`, `path` and optional `folder` and [`frames`](#import-a-numbered-png-render). The batch is one undoable edit |
| `frame_member` | `id`, `at` | Resolve an asset or clip to a numbered image, optionally at `revision` |
| `verify_media` | `id` | Check a saved source or an alternative `path`. Optionally select a historical `revision` |
| `relink` | `token`, `id`, `path` | Verify a candidate before changing the locator. References retain their identities |
| `measure_color` | `from`, `sequence`, `at` | [Measure a frame](#grade-a-shot-and-measure-the-output) with optional `without` and `preview_edge` |
| `render_source` | `from`, `id`, `at`, optional `layer`, `suggested`, `panorama`, `free_look`, `gate` and `preview_edge` | Render an input, isolated model or [proposed camera](#try-a-suggested-camera-on-a-clip) to one PNG |
| `render_frame` | `from`, `sequence`, `at` | Render one PNG at a sequence time |
| `export` | `from`, `sequence` | Encode H.264 and optional AAC. Set `hardware` to require hardware encoding. See [recording options](#find-the-edit-behind-a-movie) |
| `deliveries` | optional `sequence`, `pending` | List recorded exports newest first or inspect only interrupted ones |
| `delivery` | `id` | Return the immutable `delivery` metadata, its `from` selector and reconstructed `project` |
| `match_movie` | none | Check the selected `--movie` against both completed and pending exports |
| `recover_movie` | `id` | Recheck the selected movie and complete one matching pending entry |
| `checkout_delivery` | `id` | Create a new `--working` file from a saved export |

Inspection, import, verification and single-file relinking accept `full: true` to calculate or compare the complete digest. Recordings default to a sample of up to 2 MiB, which can miss changes. A bounded 3D color table always uses a full digest. Full verification requires a previously saved full digest. A manually authored offline reference can omit its identity. Use `inspect_media` and an explicit `replace` to assign a verified source.

`media_report` returns the selected `from` state and a read-only `report`. Each `sources[id]` gives the saved path, identity and current state (`missing`, `different`, `unreadable`, `unverified`, `sample` or `full`). For a missing or changed file, look up `candidates` by its saved `sample_sha256`. For a 3D color table, use `sha256:` followed by its saved full digest instead. Check `occurrences` and the list of alternatives before choosing one. A match never changes a project by itself. Pass the returned working token when importing or relinking. Unclaimed files are listed in `available`. File names alone do not guarantee that the decoder can read them.

### Follow a long import in a running viewer

The `review-agent --socket` command waits for `import` through short requests and returns the usual result. A custom socket client can send `start_import` with the same fields as `import` and an optional unique `job` UUID. Keep the returned `job` to check progress even after switching working files.

```json
{"op":"import_status","job":"<job-id>"}
{"op":"cancel_import","job":"<job-id>"}
```

The report gives the original `token`, `actor`, `items`, files `checked`, file `total` and `phase`. During `checking` a stop request returns `accepted: true` and the latest report in `import`. Wait for `stopping` to reach `cancelled`. Once `writing` begins a stop is too late. A successful `completed` report has the new working status in `result`. A `failed` report includes the transaction `error`. A batch can write at most one edit.

Each working file can have one active import. This viewer keeps the last 32 finished reports in memory. If the CLI returns `import_status_unknown`, check the supplied job ID in the same viewer before retrying. If it has closed, inspect the working file and its token first.

### Import a numbered PNG render

Open `media_report` first. Each entry in `report.frame_runs` has `path`, `last` and `count` for a contiguous group in `available`. Discovery uses names. The import checks each file. You can choose a shorter interval by changing the first path and count. Omit `frames` to add a single image.

```json
{"op":"import","token":"<working-token>","items":[{"id":"snow","name":"Blowing snow","path":"art/snow_1001.png","frames":{"count":72,"frame_duration":{"ticks":1,"scale":24}}}]}
{"op":"find_sources","query":"#1013","filter":{"content":"frames"}}
{"op":"frame_member","id":"snow","at":{"ticks":1,"scale":2}}
```

The asset lasts three seconds. At half a second the last query returns `{"index":12,"number":1013,"path":"art/snow_1013.png","at":{"ticks":1,"scale":2}}`. Supply an asset ID or clip ID and its local time, optionally with `revision`. The result gives the original frame's start on the asset clock. The exclusive end falls outside the selection. A filename or `#1013` in search can return both the asset and a clip. Use the row's `at` to open the match at its local time. The row's `frame` identifies the actual file. A clip can begin partway through that file's exposure.

The counter is the final decimal field before `.png`. Numbering can begin at zero. Preserve the spelling of the suffix and the initial minimum digit width. All files must resolve inside the selected folder, decode as single PNG pictures and have identical dimensions. The frame duration is an exact positive interval, for example `{"ticks":1001,"scale":30000}`. The asset carries a full digest for each member. Duration and order include repeated frames.

The reader checks all items, then checks the resolved path and filesystem metadata of each input before requesting one transaction. Errors leave the batch unapplied. This last check avoids a second read of a large original. Changes after the check remain possible. Use `verify_media` with `full: true` to check all render members again. In `media_report` a damaged range identifies its first `failed_member`. Look under `candidates` with `sha256:` and the saved range digest. Each suggested path names the first file of a complete matching range. Pass this path to `relink`. The same artwork can move to a different starting number.

### Connect a recording folder

On Windows a direct `--source-folder` accepts a local directory, mapped drive,
UNC path, `smb://` address, independent `smb-rs://` session or OpenDAL address
for WebDAV, S3 or SFTP. Use `--media-root` for the primary directory.
A network mapping has `network: true` in the folder summary. A private
viewer socket can use folder IDs already granted on that computer. It
cannot add a grant by sending a path or address. See [network addresses
and credentials](windows.md#connect-a-network-folder). A direct `--media-root`
can select a service just for that invocation. Keep saved service mappings
in the private folder store. A confirmed `connect_folder` to an existing
service address renews the session. Read the returned `generation` before
the next import or relink. Checking a candidate leaves the generation and
working token unchanged.

On macOS, mount a service folder before using recordings with the native media reader. The default mapping lives under the user's Application Support directory in `Clip Review V2/Folders`, keyed by project ID. Set `--locations DIR` on the native process and the direct agent to use the same private host directory. It must belong to the current user with mode 0700. Choose a directory outside any shared project. The viewer in offscreen mode defaults to a private directory next to its socket.

For a new card, choose an unused ID. To move a card, use its existing ID and point `--source-folder` at the replacement directory. Confirm that its relative paths still agree with the project. The following example assumes a working file and a local directory containing originals.

```sh
work=local/first-light/take.changes
card=local/recordings
agent=target/debug/review-agent
token=$("$agent" --working "$work" '{"op":"status"}' | jq -er .data.token)
result=$("$agent" --working "$work" --source-folder "$card" <<JSON
{"op":"check_folder","token":"$token","folder":"camera-a"}
JSON
)
printf '%s\n' "$result" | jq .data
```

Review the counts and any problems before proceeding.

```sh
generation=$(printf '%s\n' "$result" | jq -er .data.generation)
"$agent" --working "$work" --source-folder "$card" <<JSON
{"op":"connect_folder","token":"$token","folder":"camera-a","generation":"$generation"}
JSON
"$agent" --working "$work" --media-root local/first-light '{"op":"scan_media","folder":"camera-a"}'
```

The two path flags are host configuration and never accepted over a socket. Only a direct process can grant access to another directory. A directory check covers the working state by default. It checks the full digest when one was saved. With `allow_missing: true` at least one file must match and every other problem must be a missing file. Different, unreadable and unverified files always block replacement. A new folder may have zero references. A configured folder can still be offline. Inspect `report.folder_problem` if discovery fails.

With a comparison open, supply the same saved input to all three requests. For example, use `"reference":{"kind":"revision","revision":"REVISION_UUID"}` with `folders`, `check_folder` and `connect_folder` and provide the corresponding `--project`. The selector accepts a revision, a checked working snapshot, its base, a thread, a delivery or a rebase preview. An input from a different project is rejected. The native confirmation uses its active comparison automatically. Provisional file matches and grade or framing previews do not extend the check.

- In `folders`, `files` counts distinct working originals. `reference_only` counts additional originals needed for the comparison. A disconnected folder used only by the reference remains visible.
- In `check_folder`, the top-level counts and problems describe the working state. When needed, the nested `reference_only` object has the same three fields. A file shared by both versions with the same path, identity and digest policy is read once, even if its object ID changed. Two recordings with different identities at the same path must pass independently. The partial-match rule applies to both sets together.
- `current_location` means the host chose the existing directory. `assigned_to` identifies a different folder already using this directory. This blocks connection even if every file matches. Re-read both selectors and the generation after a change. No check grants permission to skip verification at confirmation.

Use the returned generation as `folder_generation` with `import` and `relink` for external selections. An outdated selection fails even when the working token still matches. Either operation checks again at the time of the write. To verify the saved locator, omit `path` and `folder`. For a candidate, supply its `path` and optional target `folder`. A single-file relink always checks the full digest when saved. A folder move leaves portable locators unchanged and takes effect for every working file and revision on this computer.

### Make a local video proxy

Use `plan_proxies` with a fresh working token and a nonempty `ids` list of clip and shot IDs. Read `tasks` for the recording ID, source time window, selections using each piece and `reuse`. Read `skipped` for incompatible recordings. A source file, a placement ID and an entire sequence are invalid selections. This query creates no movies.

`prepare_proxies` accepts the same arguments in a direct call and waits for the job. The response includes its plan and the updated local summary. For example, try the recording and shot in the First Light example.

```sh
sample=local/first-light
agent=target/debug/review-agent
work=$sample/take.changes
token=$("$agent" --working "$work" '{"op":"status"}' | jq -er .data.token)
for op in plan_proxies prepare_proxies
do
  "$agent" --working "$work" --media-root "$sample" <<JSON
{"op":"$op","token":"$token","ids":["summit","opening"]}
JSON
done
```

Call `{"op":"proxies"}` with the working file to read the independent cache generation and total bytes. Each piece includes the media ID, selected owners, time range, frame count, bytes and a basic availability check. Actual playback also verifies the recording and movie against their saved samples. Clear one or more owners with `clear_proxies`. This works while media is disconnected and after old selections disappear from the current working file. Removing the last owner deletes its movie. The response includes the refreshed listing, `removed_bytes` for the file sizes actually removed and `shared_kept` for the number of affected files still used by other selections.

```sh
generation=$("$agent" --working "$work" '{"op":"proxies"}' | jq -er .data.generation)
"$agent" --working "$work" <<JSON
{"op":"clear_proxies","generation":"$generation","ids":["summit","opening"]}
JSON
```

The app uses a separate local preview directory per project on this computer. A custom `--locations` stores the local previews under that private directory as well. A changed project token, folder mapping or cache generation during generation requires a fresh request. No preview action changes project history. The viewer can use a prepared interval anywhere it finds the same original ID, verified recording and time. Audio, direct frame renders, meter readings requested through the editing API and movie exports always use originals.

The `selections` map in `proxies` groups the indexed pieces by the clip or shot that requested them, including IDs no longer in this edit. Each entry reports `pieces`, `missing`, `exclusive_bytes` and `shared_bytes`. Clearing one selection releases only its exclusive bytes. A shared file appears in several entries, so use the top-level `bytes` to get the unique total. Add `interrupted_bytes` to `bytes` to obtain the storage overview total. Active jobs and unrelated files are excluded. Use the generation returned with that listing when removing one or more IDs. No navigation or source scan is needed.

A preparation uses a private work directory with a list of the files the worker expects to create. While the worker holds its lock, no cleanup request can claim that work. If the process exits unexpectedly, `proxies.interrupted` can list the job ID, remaining movie count and reclaimable bytes. Request `reclaim_proxies` with `generation` and `jobs` for those job IDs. Use `discard_interrupted_proxies` to start the same cleanup in the viewer. Inspect `view.proxy` for its progress.

The cleanup rechecks the current index under the publication lock. A movie still in the index survives. Finished movies outside it must match their saved file identity. Unknown files, links, busy directories and unrecognized receipts are not cleanup candidates. A damaged index inhibits cleanup until its contents can be verified. No operation accepts a cache path as a deletion request.

### Control local previews during review

A socket request starts a background job so that encoding can outlive a command timeout.

| Request | Effect |
| --- | --- |
| `{"op":"start_proxies","token":"…","ids":["opening","summit"]}` | Prepare explicit selections. Read `proxy.job` from the returned view. |
| `{"op":"cancel_proxies","job":"…"}` | Interrupt this job between samples. A stale job ID cannot cancel a later job. |
| `{"op":"use_proxies","enabled":false}` | Bypass the prepared pictures in this viewer. Use `true` to resume automatic selection. |
| `{"op":"remove_proxies","generation":"…","ids":["opening"]}` | Release the selected owners on a background worker. |
| `{"op":"view"}` | Read `proxy.phase`, `proxy.busy`, `proxy.progress`, `proxy.error`, current generation, piece count and bytes. |

Use `plan_proxies` for a read-only check or `proxies` to list owners and pieces. The direct blocking `prepare_proxies` command is unavailable over the socket. A direct client can use the same folder settings while the viewer is open. The monitor watches the local index independently of working file events.

Read `a_inputs` and `b_inputs` for each visible image. Each reports `originals`, `proxies` and `fallbacks` as video input counts. A fallback is already included in `originals`. An absent pane has no counts. Compare the cache generation and wait for `ready` after a change. Full recording inspection and the archived side of delivery comparison always use the recording.

### Render a saved state

For delivery specify a new file via `--output FILE` on the standalone process. Socket clients cannot supply arbitrary destinations. Pin a working token or a saved revision. The result identifies the input, its base, the sequence and frame or movie details. The output is never placed in the JSON reply. For example, after generating [First Light](../README.md#try-a-cut) run the following.

```sh
sample=local/first-light
token=$(target/debug/review-agent --working "$sample/take.changes" '{"op":"status"}' | jq -r .data.token)
target/debug/review-agent --working "$sample/take.changes" --media-root "$sample" --output "$sample/valley.png" <<JSON
{"op":"render_frame","sequence":"film","from":{"kind":"working","token":"$token"},"at":{"ticks":4,"scale":1}}
JSON
```

Use `{"kind":"revision","revision":"…"}` for `from` and supply `--project` to render a saved revision. A delivery keeps its initial state even if another process edits the working file during rendering.

## Find the edit behind a movie

The direct agent can record a movie's inputs in the attached `.review` file. This adds an export to History without advancing a branch or checkpoint. Supplying `--project` enables recording by default. Set `"record":false` for an untracked review render. A working-only export defaults to untracked. Explicit `"record":true` requires a matching writable project. A still, color reading, mix report or preview creates no entry.

The export request pins the working token before encoding. If somebody changes the edit in the meantime, a stale request fails before it starts or the encoder finishes the exact state it already captured. Run this in a fresh [First Light](../README.md#try-a-cut) directory with `jq` on the path. The output and the new working file must be unused names.

```sh
set -e
sample=local/first-light
agent=target/debug/review-agent
history_file="$sample/first-light.review"
work="$sample/take.changes"
token=$("$agent" --working "$work" '{"op":"status"}' | jq -er .data.token)
record=$("$agent" --project "$history_file" --working "$work" --media-root "$sample" \
  --output "$sample/screening.mp4" <<JSON
{"op":"export","from":{"kind":"working","token":"$token"},"sequence":"film","full":true}
JSON
)
expected=$(printf '%s\n' "$record" | jq -er .data.delivery.id)
```

An export returns `output`, `identity` and `delivery`. The last value is null for an untracked movie. A record includes the immutable base, origin kind, number of changed objects, frame size, rational duration and frame interval, counts of encoded frames and stereo sample frames, hardware requirement, creation time, input checksum and the movie's identity. `hardware_required` describes the requested encoder constraint. `full` concerns the finished movie. Checking all original recordings is a separate operation.

Rename the MP4, identify it, render an exact input frame and create a separate editable file. New samples record `first-light.mp4` from the published revision. An unchanged working export could produce the same bytes. Retain the ID returned above and require a full match for that specific export. For an unknown movie, inspect every match before choosing its ID. Results group completed exports before interrupted publications. Each group lists full matches before sampled ones, newest first within a verification level.

```sh
test ! -e "$sample/renamed.mp4"
mv -n "$sample/screening.mp4" "$sample/renamed.mp4"
test ! -e "$sample/screening.mp4"
id=$("$agent" --project "$history_file" --movie "$sample/renamed.mp4" '{"op":"match_movie"}' |
  jq -er --arg expected "$expected" '.data.matches[] |
    select(.complete and .match == "full" and .delivery.id == $expected) | .delivery.id')
"$agent" --project "$history_file" --media-root "$sample" --output "$sample/replay.png" <<JSON
{"op":"render_frame","sequence":"film","from":{"kind":"delivery","id":"$id"},"at":{"ticks":4,"scale":1}}
JSON
"$agent" --project "$history_file" --working "$sample/reopened.changes" <<JSON
{"op":"checkout_delivery","id":"$id"}
JSON
```

`--movie` and `--output` are mutually exclusive and direct-only. Matching ignores titles, extensions and filenames. The quick check reads up to 2 MiB plus metadata. A sample match can miss changes. Full verification reads the complete movie once when the sample agrees with a record containing a full digest. Re-encoding can change the bytes even for the same input graph.

Use `{"kind":"delivery","id":"…"}` for `from` in `render_source`, `render_frame`, `measure_color`, `measure_audio` and `export`, or for either side of `describe_changes`. The project and its current local media mapping are sufficient for replay. A recorded working state survives deletion of the original working file. A recorded update preserves the resolved result even when the branch or working token advances. A new checkout starts at the recorded base with one undoable step if there were changes. It does not overwrite another working file.

After an interrupted publication, `{"op":"deliveries","pending":true}` lists unfinished records. Match the existing file with `--movie`. If a matching entry has `complete: false`, `{"op":"recover_movie","id":"…"}` with the same file and project rechecks its bytes and finishes that record. A missing or changed movie leaves the pending entry untouched. If two writers already selected the same pending row, they may both finish after rechecking it. History records it once. A fresh recovery command still requires a pending row. A `delivery_pending` reply means that the movie was published but the last project transaction failed. Keep the file and inspect the returned ID before retrying. [Review can do the same check](review.md#find-a-movie-in-history).

## Monitor resolution

On the private viewer socket, choose a long-edge limit for the next preview frames. This preference belongs to the local workspace. The command does not require an edit token.

```json
{"op":"preview_quality","quality":"full_hd"}
```

| `quality` | Single limit | Paired limit per side |
| --- | ---: | ---: |
| `compact` | 640 | 640 |
| `standard` | 1280 | 800 |
| `full_hd` | 1920 | 1920 |
| `uhd` | 3840 | 3840 |

Read `preview_quality` and `preview_edge` for the requested setting, `monitor_size` for B and `reference_size` for A on `view`. Each size is the current rendered width and height in pixels, or null if there is no image on that side. A previous picture can remain visible while work is pending. When paused, wait for `ready` before measuring the replacement. A moving monitor can be sampled with a [trace](#measure-native-playback). Changes retire older requests and preserve the playback clock. `quality_menu` reports the native popup.

To inspect a region of a rendered picture, send `{"op":"monitor_zoom","scale":"double","center":[0.35,0.5]}`. The valid scales are `fit`, `actual`, `double` and `quad`. The optional center is normalized from the top left of the picture. Each pane clamps the view independently. `view.monitor_zoom` tracks the requested center and scale. `display_scale` is the backing pixel density of the window. At `actual` each preview pixel occupies one backing pixel. Zoom applies after rendering and measurement. The command leaves the current preview surface and transport in place.

For a marked point in Camera or Canvas, `view.point_sampling.a` and `.b` report how much of its optical blur the preview can represent. Each sample comes from the displayed picture, even with the crosshair hidden or a replacement pending. An unavailable point or an unfilmed Canvas has no sample.

- `shot_size` is the authored gate. `pixel_scale` gives preview pixels per shot pixel in X and Y after aspect fit, integer rounding and any Canvas expansion.
- `shot_radius_px` is the optical blur radius at the point in shot pixels. `preview_radius_px` gives its projected X and Y radii before monitor magnification. Both are null without a lens reading. A zero is a valid radius.
- These are geometric estimates. Texture resolution, proxies, later filters and the display scale can all affect perceived detail. The native menu uses the less detailed axis. Changing display magnification alone leaves both readings unchanged.

## Measure native playback

Use a private window and socket as described [below](#test-the-native-workflow). Start from a settled picture. Send each JSON object separately to the viewer. Let the clock advance between `play` and `pause`. For a complete run turn looping off, then inspect `view` periodically until playback stops and the final picture is ready.

```json
{"op":"loop","enabled":false}
{"op":"start_trace","capacity":16384}
{"op":"play"}
{"op":"view"}
{"op":"pause"}
{"op":"finish_trace"}
```

The recorder is off by default. An active `view.trace` includes the retained paint count, capacity and number discarded. Capacity defaults to 8,192 and accepts 1 through 16,384. Starting a second trace preserves the first and reports an error. Finishing returns `duration_us`, `capacity`, `discarded` and the retained `paints` in order. A separate array of `renders` has its own ring of the same capacity and `discarded_renders` count. Each request has a number from 1 through `issued` within this trace. The scheduler may replace queued requests before they start. It stops recording without changing playback or the edit.

- `loading_paints.primary` and `loading_paints.reference` count GPUI draws of the loading caption on each monitor. They stay cumulative even if older rows are evicted. The counters exclude unavailable media, empty cuts, comparison gaps and thumbnails.
- Each row represents a picture submitted to a GPUI monitor. `at_us` measures time from the start of the trace. Ignore thumbnails and empty monitors, which produce no rows. Split by `reference` to distinguish A from B. Group continuous playback by `playing`, `clock` and `epoch` to separate transport restarts and invalidated requests. `audio` indicates the use of the audio clock. `audio_queued` counts stereo sample frames already scheduled at the device, excluding additional blocks on the decoder thread. `audio_buffering` marks a stopped device clock waiting for resupply. `audio_rebuffers` counts these gaps in the current playback run. The count is also available in `view` until another play or seek begins a new run. During `preparing_playback` the audio sink can fill while it waits for the first picture pair and the next scheduled slot. After 100 ms `video_buffering` marks this startup wait. A 500 ms bound releases the clocks even if the next frame is unavailable. After startup, `video_buffering` indicates a late picture holding a silent clock. `video_rebuffers` counts only these later waits. All three fields appear in `view`. Compare `view.at` with `shown_at` to see the difference between the target and the visible slot. `shown_a_at` and `shown_b_at` give the actual times printed over each picture after alignment. A pane with no displayed picture has no picture time. Keep seeks and loop boundaries out of the count of skipped frames.
- `target` is the playhead. `visible` is the shared timeline time of the image, including on A when comparing by placement. `slot` and `target_slot` are zero-based indices at `step`. The same `accepted` value may be painted more than once. Count distinct slots per side to measure coverage. Compare consecutive `at_us` values at changes of slot to measure holds. A held source can occupy several timeline slots.
- `prefetched` indicates a frame taken from the ready queue. `scheduled` includes the rolling window and `buffered` counts future results. `timing` is absent on pictures requested before instrumentation began. It reports microseconds waiting for the worker, rendering the request and waiting after completion until this submission, including planned lookahead. Both panes share one request. Do not add the times twice.
- `size` gives the rendered monitor dimensions. `refresh` records microseconds between the last two viewer ticks, time past the latest requested wakeup, the duration of the latest tick and the interval from that tick's end to the monitor submission. Within that interval, `surface_us` measures the GPUI image call, including a Windows texture upload on a cache miss. A tick can occur without a paint. Optional `memory` samples at most four times per second report process resident, physical footprint and compressed bytes together. These quantities overlap.
- `dispatch` covers all viewer ticks since the last submission on this side, including ticks that did not paint. The first interval starts with the trace. `ticks` and `pulses` count window updates and accepted sound notifications. `turn_wakes` counts ticks triggered by completed Scene turns. `scrub_wakes` counts ticks triggered by a timeline or source drag completing a picture. `seek_wakes` counts ticks from a paused step, jump or exact release frame. One notification can cover multiple results. A scheduled tick can also collect a finished picture. `interval_us`, `late_us` and `tick_us` are maximum values for the interval. `pulse_gap_us` measures the largest gap between reported sound positions. `delivery_us` measures the longest time from measuring a position to handling it, and `pulse_age_us` measures the greatest age of a reading when computing a target. `projected_samples` is the maximum short advance through scheduled sound while waiting for the next notification. It is zero before the clock moves, while refilling or without audio. When looking at a long interval between two distinct pictures, include all repeated paints of the earlier picture.

- `renders` records monitor requests received back from the worker, even if the view has moved on. Match `timing.request` in each paint with `request` in this array. A render with no matching paint may have missed the playhead or still be waiting in the future queue. Compare `queued_us`, `started_us`, `finished_us` and `received_us` relative to trace start. When the immediately preceding task occupied this worker during the wait, `behind.kind` identifies `picture`, `thumbnail`, `strip` or `file`. Its `us` counts only the overlap with this request, excluding earlier tasks and idle time. No file name is recorded. `obsolete` indicates a different view generation at receipt. `cancelled` means the worker observed a newer request and stopped early. The measured costs include any completed work on that pair, even if one pane had already rendered. Neither pane is shown. `failed` indicates a pane returned an error. Records from a previous trace cannot enter a new one.
- `timing.presentation` and its copy on the render report how many monitor `surfaces` were produced. `pooled_surfaces` counts successful requests through the two-slot pool for each pane, including first allocations. The remaining pictures use independent storage. `acquire_us` measures the time spent obtaining storage. It is included in `submit_us`, which ends when the worker submits the conversion. `wait_us` is worker time after submission. It includes waiting for earlier work in the same queue. On Windows it also covers mapping the readback buffer and copying its rows for GPUI. These are wall times. No timestamp queries are enabled.
- `timing.inputs.reader` breaks down the video time between finding, checking and opening a cursor (`cursor_us`), starting a reader (`seek_us`), requesting samples (`read_us`) and preparing their textures (`import_us`). The counters include `seeks`, `decoded` samples and `fallbacks` from two-plane input. A held sample can require no additional decode.
- `timing.inputs.service_checks` counts warm video lookups that can overlap decoding. `service_wait_us` measures the part still blocking the worker after decoding. It belongs to `video_us` and excludes time hidden by other work. `scheduled_checks` counts early requests for the next queued picture. `overlapped_checks` counts requests adopted while still in flight. These counters can land on different frames. A finished reply, a changed grant or a different source requires a new lookup.
- On Windows, `timing.inputs.reader.upload` counts frames copied through a mapped buffer (`staged`), how many of those reused an allocation (`reused`) or split the copy into disjoint spans (`parallel`), and frames sent directly to the texture queue (`direct`). Compare `allocate_us`, `copy_us` and `submit_us` within `import_us`. Submission includes scheduling the next mapping. A direct write includes the queue call in `copy_us`. Device completion can still contribute to the later presentation wait.
- The optional `timing.inputs.preparation` reports background reads. During playback these are upcoming cuts. A paused two-pane seek can report one independent reference sample. Compare `offered` and `adopted` to count reader reuse. Within that count, `advanced` measures prepared readers continued forward after a missed entry. Each still selects the requested source sample. `elapsed_us` measures background preparation. `ready_us` measures the delay between the last completion and handoff. `video_bytes` counts the retained samples at handoff. The background interval can overlap the main draw. Adding those times would overcount work. An adopted reader can appear again in the active sample count.
- With exactly one successful video input, `timing.inputs.video_sample` reports `requested` and `selected` on the original recording clock. A held picture can have an earlier presentation timestamp. A verified local preview uses the corresponding original timestamp. The field is absent for multiple video inputs, including two separate monitors.
- During a Scene turn, `timing.inputs.reused_inputs` counts video inputs drawn again from the observer's window of decoded samples. A repeated input on the other side of a comparison counts too. `projection_bytes` reports bytes retained there, up to 48 MiB across both panes. These inputs can share storage with `video_bytes`. A cache hit uses the same media time with newly evaluated geometry and guides.
- `timing.inputs` covers synchronous source preparation within that request. Video time includes file and decoder work. Compare `planar_inputs` with `video_inputs` to see how many video samples reached the GPU in two planes. `cold_cursors` counts requests without a nearby advancing cursor. `opened` counts new readers. Of those, `shared_tracks` reused an already checked asset and video track on the same worker. Each reader keeps its own position, decoded buffers and cancellation. `video_bytes` counts the decoded samples retained by these cursors, excluding the decoder's private buffers. `image_bytes` estimates cached images, tables and titles.
- On macOS, `metal_bytes` estimates device allocations for this process. On Windows, `gpu_bytes` counts live compositor allocations when the wgpu backend reports them. This excludes the separate GPUI device and unused heap space. Both measures can overlap resident memory.

The trace records submissions to the window. Compositor delays, physical display refresh and work still in flight at trace end need separate measurements. A completed worker request or a lookahead hit alone cannot establish smooth playback.

## Test the native workflow

The [Windows checks](windows.md#repeat-the-checks) use the same hidden viewer, GPUI
readback and disposable projects. The private endpoint path selects a user-only local
named pipe. Use `--socket` with the logical path and wait for `view` to answer.

Use a disposable project or an isolated copy, a private socket and a hidden, inactive GPUI window. Run the viewer with `--offscreen` and a dedicated `--agent-socket` in a build with the `visual-tests` feature. Verify both visibility and activation after launch, navigation, focus requests and playback. Read back the real GPUI scene and inspect rendered content, layout and state transitions. Check the project and working file for unintended writes.

Run `cargo test -p clip-review-v2 --features visual-tests --test native -- --nocapture` to generate a disposable project and launch wide and narrow windows. The test prints the relative folder for GPUI scene captures. All captures and source media remain untracked.

While paused, background callbacks still need a layout pass. The hidden viewer observes changes to the Review entity and combines outstanding notifications with its next draw. A test can wait for a visible control without forcing a capture or sending unrelated input. Keep the viewer idle after the control appears and verify that repeated status reads do not run a draw loop.

For a hidden test, pass a key from `view.inspector_rows.links` as `from` in `pointer_test`. The viewer looks up its center after the latest layout pass and dispatches a pointer event through GPUI. This keeps a seek that reorders the rows from redirecting a click. Missing or clipped centers fail. An explicit `[x,y]` still addresses that position for gestures and hit testing.

The native socket also accepts the [viewing request types](../crates/app/src/control.rs). Query `{"op":"view"}` to inspect the current placement, working token, preview readiness and actual window activation and visibility. Set `mode` to `camera`, `canvas` or `scene`. Use `select_source` with an ID or null, `select_shot` with a placement ID, or `seek` with a time. A direct selection starts a fresh path at zero or the optional `at`. `inspect_input` follows an input `id` at local `at`. Read `source_path` in the view and call `source_back` to return one level. The `visit` request can include a direct scene `layer` to reveal at the chosen placement. Use `visit` with `sequence` and `at` for a deliberate jump to a mapped occurrence. Include an active shot `placement` to follow its side of a join. Neither operation edits the cut. `preview_layer` takes an `owner` ID for a scene, shot or sequence, a `layer` ID and a `mode` of `hidden`, `shown`, `solo` or `clear_solo`. See [group inspection](#check-a-group-in-the-monitor-and-on-the-timeline) for the optional scope and per-picture readings. Only the explicit authored edit `set_visibility` affects the project. `window_frame` and `quit_test` are hidden-test operations excluded from the normal build.

The one-based numbers in `view.revision_numbers` follow History order, including named checkpoints. `reference` identifies a revision or a recorded base selected on A. `working_base` identifies the base of the current working file. Read `dirty` to distinguish later edits on that base. Each number can be null when unavailable. A monitor comparison, delivery or another working file has its own identity in `view.reference`. Neither the number of panes nor the length of the history identifies the selected pair.

With a source open, `view.source_context` relates its displayed `at` to the parked `sequence`. `matches` counts enabled shot routes on this sequence at that sample, including repeated layers. A still with zero opacity throughout a route remains in the list and is excluded from automatic matches. `first_match` is the zero-based index into `occurrences` for this working input. The project list also includes other sequences, sound and sequence overlays. Routes use authored visibility and the input window's end rule. A missing route, an ambiguous choice or a failed inverse mapping leaves `target` null. The whole context is null while holding a picture from a prior working token, in a reference-only sequence or if the list failed to load.

`project_uses` counts all authored routes. `project_shots` counts distinct sequence and shot placement pairs. A repeated shot has a distinct placement each time. `matching_shots` counts placements with at least one matching route. The inspector groups repeated layers by placement and preserves the original occurrence indices. Expand a shot to visit its individual layers. The timeline opens the matching uses for this frame, and the inspector filter restores the whole project list. Neither action edits the project.

Each route outside `matches` contributes once to `excluded`, in this priority order. `other_sequences` covers different timelines. `outside_shots` covers sequence overlays and sound. `disabled` covers disabled paths. `zero_opacity` covers paths known to be transparent throughout their use. `outside_sample` covers the remaining paths without a matching input time. Their sum plus `matches` equals `project_uses`. These counts describe authored routes, independent of preview visibility and any occlusion in the final frame.

For a single match, send the target's `sequence`, `placement`, `at` and any `layer` or `grade` to `visit`. The target also identifies `shot` and its one-based `number`. Its `timing` is `here` for the parked instant, `match` for a clock mapping, `middle` for a still with no varying opacity, or `active` for a frame with positive layer opacity. An unresolved opacity search keeps the row inspectable without choosing a frame automatically. Read a fresh context after a seek or edit. A normal `select_source` with `id:null` returns to the parked sequence without mapping time.

In a loaded comparison, `source_context.change` is `only_in_b`, `changed`, `input_changed` or `unchanged`. `difference` gives an example from the object itself or one of its nearest changed inputs. Pass `difference.at` directly to `inspect_change` to focus that address. Its `components` count is for this owner alone. `target.changes` counts picture components across the entire placement on either side. Both refer to the displayed pair of projects. They cannot establish pixel equality. A null comparison value means unavailable or pending. Monitor-only comparisons provide no version changes.

The `sequences` array in `view` lists working sequence IDs in tab order. `library_counts` gives the number of matches for `assets`, `clips`, `scenes` and `shots`, with `null` for pending or unavailable counts. `library_totals` gives the corresponding project totals before search or filtering. `library_offset` is the current collection’s vertical offset in logical pixels. `scope` switches collections without opening an input. `select_sequence` brings the working tab back at its remembered placement and local time. Use `visit` to go to an explicit location. Following an input with `inspect_input` preserves a path back through `source_back`. A direct `select_source` begins a new path. None of these requests edits the project.

```jsonl
{"op":"scope","scope":"scenes"}
{"op":"select_source","id":"crossing"}
{"op":"scope","scope":"shots"}
{"op":"select_sequence","id":"film"}
```

For a filmed clip, a shot or a bare scene, `view.mode` follows the current input. `view.sequence_mode` is the parked timeline view. `view.view_modes` lists the available viewpoints. Plots such as sound and motion have an empty list and a null `view.mode`. Bare scenes allow `canvas` and `scene`. A shot or clip of a shot also has `camera`. Each input has its own observer. Use `select_source` with an optional `layer` belonging to the exposed scene. Follow an inner scene explicitly to inspect a nested filming.

In the four-way example, send these operations individually.

```json
{"op":"select_source","id":"near-view","at":{"ticks":1,"scale":2},"layer":"cabin"}
{"op":"mode","mode":"scene"}
{"op":"motion_trails","enabled":true}
{"op":"view"}
```

Wait for the frame. `shown_filming.b` identifies `detail` at 0.75 seconds. `input_timing.input` is 4.25 seconds inside the scene. `shown_filming.a` uses the other clip's own in point, or is null when A has no underlying filming to inspect. Use `motion_path` with the source scope and clip-local time for the same reading independently of playback. A `clip_view` or `compare_framing` request returns to shot output to preview a suggestion. All of these actions leave the working token intact.

After a `seek`, `step` or `select_shot`, `view.at` names the requested position. Inside the same view, the previous picture can remain visible with `ready: false`. The green counter below the monitor follows `shown_at`. The timeline playhead and source scrubber follow `at`. Comparison captions use `shown_a_at` and `shown_b_at`. In an original comparison the left caption shows the recording clock, `shown_original.source_at`, instead. Wait for `ready` and check the pane for a gap or error before inspecting the new picture. For a variable-rate recording, `sample_at` is the beginning of the selected sample and can precede `shown_at`. It is unavailable during a jump. Repeated steps can accumulate in `pending_steps` while the reader finds their actual neighboring times.

In Scene or a spatial source, `orbit` accepts `yaw` from −180 to 180, `pitch` from −90 to 90 and `zoom` from 0.1 to 8. `view.observer` gives the requested angle. `view.shown_observer` gives the angle of the displayed Scene picture, or null when there is none. A moving observer can have `shown_at == at` and still be waiting for a new angle. Wait for `ready` and check the displayed angle when inspecting a specific projection. A Scene paint in `finish_trace` includes the displayed `observer` and the `requested_observer` at that paint. An unfilmed asset reports `observer.include_camera` as false. Use `{"op":"preview_light","scene":"station","light":"moon","enabled":false}` to inspect the fill without the moon. `view.disabled_lights` lists the overrides. `reset_preview` restores the preview and current observer without writing an edit.

To inspect coincident layers, switch to Scene, press **X** or click the stack icon and scroll over the icon to adjust the gap. The monitor's **Gap** is temporary. **Zoom** changes the observer framing. The Inspector still reports authored Z. The same controls work in a playing A/B comparison.

```json
{"op":"mode","mode":"scene"}
{"op":"spread_layers","amount":1}
{"op":"orbit","yaw":-58,"pitch":13,"zoom":1.2}
{"op":"view"}
{"op":"spread_layers","amount":0}
```

`amount` ranges from 0 (closed) through 1 (the toggle default) to 2. Check `ready` and read `shown_observer.spread` for the displayed setting, `observer.spread` for the requested setting and `shown_stack_slots.a` or `.b` for the flat root layer count of each displayed Scene. Counts include hidden and currently inactive layers. A count of zero or one leaves that side at its actual positions. A 3D room always keeps its geometry. Open a filmed layer's own source in Scene to inspect its internal stack. Switching to Camera or Canvas shows the authored view. Press **X** again or use `reset_preview` to clear spacing. No project operation is involved.

In Scene, a click selects the visible root layer and opens its inspector. `view.layer_pick_pending` stays true while a background task reads the layer ID at the clicked pixel. Read `view.expanded_layer` for the resulting pair of scene and layer IDs. A miss leaves the selection alone. An agent with the IDs can use `layer_details` directly. The click follows the same review action, including during playback and comparisons.

In a join, `view.transition` includes `from`, `to`, both shot IDs, `outgoing_at`, `incoming_at`, `inspecting`, progress and the blend. Use `{"op":"inspect_transition","placement":"dawn"}` to inspect one of the two placements. With both inspector rows visible and paused, `samples_ready` reports whether both exact thumbnails have arrived. The active sequence placement and playhead stay unchanged. This selection has no editing effect.

For a sequence comparison, use `{"op":"compare_by","mode":"placement"}` for the same placement at the working shot's local time, or `{"op":"compare_by","mode":"timeline"}` to play both edits at one sequence time. When comparing a saved revision, base or working copy, two nonempty cuts with no shared placement IDs initially align by time. If any placement survives, the initial alignment follows placements. An explicit choice stays in effect across tabs until the comparison closes. Live changes never switch alignment. Timeline alignment uses the longer duration. A or B can reach its end independently. The view reports `alignment`, `a_at`, `a_local`, `a_shot`, `a_placement`, `a_duration`, `b_duration`, `a_gap`, `b_gap` and `reference_strip`. A gap of `no_sequence`, `no_placement`, `short_placement` or `end` has no media error. The working clock is `sequence_at`. The selected difference has an independent position. While its placements are available, `changes.at_playhead` contains booleans `a` and `b`. Each is true when the aligned playhead falls inside at least one affected range for that version. Hidden placements can be in range. The field is null if there are no ranges to compare or an input has the monitor. The normal `placement` and `shot` are null after B ends.

With a source open, comparison uses its own clock and keeps the sequence parked. In a saved edit that lacks the selected source, `a_gap` is `no_source`. A shorter reference reports `end` at and beyond its duration. The other side remains playable. These are ordinary differences between versions. A file or decode failure on an existing sample still reports an error. When both versions have a compatible direct input at the displayed sample, `shown_compare_input` gives its `id` and local `at`, including the selected shot's retiming or the clip's in point. It is null when there is no link. Use `inspect_input` with this pair to follow **Compare input**, then `source_back` to return. This navigation leaves both versions and the working file unchanged.

When only B has the selected input and the parked shot now films it, `shown_shot_return` describes a verified way back to a common shot. Follow it with `{"op":"source_back"}`. The destination `id` and `at` use the previous source or sequence clock. A sequence also supplies the exact `placement`. The common `shot` has separate `a_source`, `b_source`, `a_shot_at` and `b_shot_at` values. A filmed clip can have different trim offsets on the two sides. The link is null for unrelated parents, unsupported or expired shots, missing placements and inputs with a direct comparison. A source seek keeps the parent time parked. Recheck the current view after an edit.

Use `{"op":"visit_reference","sequence":"film","at":{"ticks":4,"scale":1}}` to see a removed placement on A. This selects timeline alignment and the reference mix when available. An entire deleted sequence can play independently on A. In that case `reference_only` is true and the previous working sequence is parked until the comparison closes. Use `changes.reference_destinations` to count uses specific to the reference. When `reference_only` is true, `select_shot` resolves its placement on A. Otherwise it uses the working sequence. A valid selection leaves any open source and lands at the placement start. An unknown ID keeps the source and both clocks intact.

While comparing two audio sources or two sequences on the same timeline, use `{"op":"audition","side":"a"}` for the saved version or `{"op":"audition","side":"b"}` for the working version. The `view` response includes `audition`, `source_waveform`, `reference_waveform` and a separate `comparison_error`. A null side means that switching audio is unavailable. `compare` accepts a revision ID or null. Selection, comparison and audition are local to this viewer.

Use `{"op":"refresh_alternatives"}` to list sibling working files of the same project. Wait until `view.alternatives_pending` is false. Pass the chosen `alternatives[].status.token` to `compare_working` as `token`. The viewer loads a snapshot for A and leaves B as the active edit target. The socket accepts no file path for this operation. A changed or missing file reports `alternatives_error` and leaves any prior comparison intact. Check the tagged `reference` for the selected working snapshot or revision. Refreshing the list never updates the selected snapshot. End either comparison with `{"op":"compare","revision":null}`.

`{"op":"folder_panel","open":true}` opens source folders. `browse_folder` with `folder` set to a known ID or null selects a directory. `view.folder_panel` reports IDs and any pending check without exposing local paths. `view.offline_folder.a` and `view.offline_folder.b` identify the external folder behind a missing image or waveform on each monitor, or return null. `view.media_files.folder` identifies the directory used for new files and candidate searches. These actions leave the working token alone.

`{"op":"mixer_panel","open":true,"placement":"tower"}` selects a sound on the audible side. Omit the placement to keep the current selection. `{"op":"solo_sound","placement":"tower"}` isolates it. Send a null placement to return to the mix. Closing the mixer, inspecting a source or switching sides clears the filter. `view.mixer` includes the selection, audible side, solo, lane and placement counts, analyzed peaks and the last 80 ms of channel levels before and after clamping during playback. While open, `active` identifies the sounds at the cursor. These are transient view operations.

`{"op":"media_panel","open":true}` opens or refreshes the native media browser. Wait for `view.media_files.progress` to become null and check `media_files.error`. After a successful scan, `view.media_files.totals` gives the unfiltered `issues`, `available` and `linked` counts. The same fields directly under `media_files` follow the search. During an initial scan or after invalidation, `totals` is null. Select a missing source, then use `preview_match` with its `id` and one of the suggested relative paths as `path`. The viewer adds a temporary A pane with that locator. Use `visit` to inspect it at a placement. This request cannot commit a change. Use the checked `relink` or `import` request for actual edits. When recreating a native relink, set `full` if the source has a saved full digest. The socket always records the caller as an agent.

Never send test input to the working editor. Avoid foreground windows, browser substitutes and real project writes. Install and resume a validated local build separately from automated tests. Keep the V1 installation intact.

## Run the latest reviewer

After validating a clean local commit, run `bash tools/review-macos.sh`. It checks the signed app and build ID, installs the requested commit if necessary and verifies the running process through the private socket. A matching process remains in place. If the viewer is closed, the command starts the signed executable directly with `--no-activate`. On macOS a newly ad hoc signed app launched from Finder can prompt again for access to Documents. The local command keeps the same launch context as the terminal. It does not modify macOS privacy settings. Keep `tools/install-macos.sh` for installation alone.

While an edit to the source code is in progress, the same launcher can reopen the signed application for the current commit. It checks the installed build in isolation with `bash tools/check-install.sh --committed` and verifies ownership of the workspace socket. It leaves uncommitted files untouched. A new installation or replacement of a running version still requires a clean checkout.

When the host ends child processes on command exit, run `bash tools/review-macos.sh --wait` in a long-lived session. After the verification message the update lock is free and the session waits for its new viewer to close. A second invocation on the same revision returns immediately. Confirm its running build from a separate command. Allow the original session to end naturally on a later handoff.

The launcher checks who owns the installed control directory independently of a window's response time. The local command `review-agent --check-control DIR` reports `data.available` for a private installation directory. It never removes a socket. A true result is only a snapshot. The installed app claims the directory again at startup and checks the identity of any abandoned socket before reclaiming it. If another viewer owns the directory, the launcher tries up to three status reads before and after the isolated installation check. An unavailable or unidentified owner stops the update. Retry the launcher once the viewer responds.

During an update the launcher runs the isolated installation check before transferring the session. The regular installed viewer reports `view.update_supported` and a random `view.update_instance` for this process. A `handoff_update` request to that viewer must name its process ID, build, current token and the different signed replacement already installed in the same location. The launcher obtains these values itself. Custom sockets, hidden windows, the fallback example and one-off working files cannot participate. Never send a handoff request as a way to quit or test a working viewer.

A socket worker verifies the installed signature and build away from the window thread. The window rechecks the session and working token before committing to the update. The outgoing process waits for active edits and jobs. It stages local navigation and comparison references, reopens the proposed workspace and checks the selection before replacing the last usable workspace. It saves the acknowledgement with the verified local workspace in one atomic write. The agent finishes the reply before normal exit. The launcher checks the acknowledgement against the previous process, instance, build, project, working copy and token. If the final reply times out or the connection drops, it waits for the previous process to exit before looking for that same acknowledgement in `resume.handoff`. A missing or mismatched receipt or an explicit rejection cannot authorize a restart. This recovery never sends a second close request. It keeps the update lock and the last acknowledged view while the process exits. It reports slow shutdown after twelve seconds and stops waiting after ninety seconds. If this happens, retry after the process exits. Playback resumes paused. Clients reconnect at the same socket name after a brief interruption. The launcher checks the new process, build, document identity, edit token, both clocks and view. It compares the entire reference with the one saved at handoff, including the alignment of an open sequence. It prints revision numbers when both are available. A dirty working base can have further edits. A changed comparison, pending work or an uncertain identity can delay the switch. There is no forced exit.

### Open a prepared project in the running window

An explicit `open_working` request changes the active session of a viewer launched from a local workspace. Only send one when the user wants to switch projects. A normal edit, import or refresh never changes projects. Obtain the current `token` from `view` and the destination `target` from a direct `status` on the prepared working file.

```json
{"op":"open_working","token":"CURRENT_TOKEN","target":"DESTINATION_TOKEN","folder":"first-light","project":"first-light","working":"take"}
```

Each name is an ID. The viewer resolves these names to `first-light/first-light.review` and `first-light/take.changes` beside the workspace. Both must be regular files in one real child directory. Media uses that directory and the project's local folder mappings. No path, directory mapping or focus request is accepted. Use the native picker to open a file elsewhere.

An accepted request returns `opening: true`. Read `view` until `opening` clears, then check the destination token, project ID, working ID, `ready` and `error`. The old project stays open when validation fails. Playback, an unfinished comment or an active viewer operation can block a switch. Previously accepted headless operations retain their original session. Read the new token before editing in the new session.

## Verify the local installation

Run `bash tools/check-install.sh` after installation. It requires `jq` and uses the signed release binaries with a private copy of the generated First Light example sealed into the application. Reopening works even after clearing the build directory. The editable example beside the application is separate. This check binds a separate private socket, confirms the build ID and process ID, verifies the initial shot and the full movie match against its published base, requests focus in hidden mode, plays across a cut, compares a separate working snapshot, checks the native source list against the agent's media report and compares the digests of the input files. The check ends only its own process. No test features are included in the installed release.

The installer reuses the atomic macOS directory exchange from V1. The V2 bundle identity, executable names and workspace are independent. During a production update, preserve the active project's working file and private socket, and resume the matching generation with `--no-activate`. Keep the installed app beside its local data directory.

The installed app owns one reserved socket, `review.sock`, in its private control directory. Restarting after an abnormal exit must reclaim an abandoned listener without disturbing a live process or unrelated file. A competing launch, a non-socket, an owner or permission mismatch, or an ambiguous connection error must leave the existing path alone. Caller-supplied sockets always require an unused name.

To [compare an inspection with the current edit](panorama.md#compare-a-temporary-angle-with-the-cut), wait for `view.can_compare_panorama` after a live `look_around` and send `{"op":"compare_panorama"}`. A follows the current edit while B follows the inspected camera. Read `panorama_inspecting` to check whether the displayed angle is temporary. An inspection in the separate `compare_shot_original` mode still uses the original source on A.

During a personal panorama comparison in a sequence, read [`view.panorama_crossings`](panorama.md#find-an-entrance-or-exit) for the nearest entrances and exits in A. Each neighbor supplies a sequence time suitable for `seek`. Inspect the displayed pair with `view.panorama_framing` after the seek.

For [person tracking](panorama.md#follow-a-person), call `analyze_panorama` directly with a source `id`, optional `span` and optional `revision`. Use `reuse_people: true` to estimate travel and rebuild automatic framing over the current observations without changing their local numbers, precision, easing or individual camera directions. The complete previous interval is required. Its result is a `set_panorama_tracking` edit ready for a normal transaction. A camera can then use `follow` in a locked panorama projection. Read `view.panorama_targets` at the displayed `source` and `source_at`. The `people` array gives hit regions in the picture. [`subjects`](panorama.md#pick-someone-outside-the-current-angle) gives every observed `id` in the recording at that instant and its `framing` in the current angle. Use the number in `look_around` even when the subject is outside the shot. Check the source again after a cut. New passes use monotone camera easing. For a different interpolation, set `easing` on the complete `tracking` object in `set_panorama_tracking`. Omission is linear. The choice affects both automatic and individual framing.

For [adaptive framing](panorama.md#keep-a-person-at-a-steady-size), add `"auto_zoom":{}` to a panorama projection with `follow` in `look_around`, `render_source` or `set_camera`. Optional fields include `target_height` as a fraction of the frame, `min_fov` and `max_fov` as horizontal angles and `response` for the lens speed. Use `"auto_zoom":{"response":"quick"}` for a close pass. An omitted response selects `"smooth"` and remains omitted on readback. A saved shot must release its fixed zoom and zoom keys in the same transaction. Read the effective multiplier in `picture.camera.zoom` or `view.shown_panorama.camera.zoom`. Omitting the option in an explicit projection keeps manual zoom available.

Use the direct [`reconnect_panorama` request](panorama.md#reconnect-a-known-person) after confirming that disjoint tracks show one person. Pass `id`, chronological `people`, optional `revision` and optional `recover`. The default links the numbers without reading media. Recovery also searches narrow views in the original to fill reliable observations. With adjacent observations on both tracks, the search can follow a turn that speeds up or slows down. The result is a proposed `set_panorama_tracking` edit. The monitor accepts any linked number and reports the first as the selected subject. During an interruption, read `view.panorama_targets.bridging_gap` for a bounded camera move or `holding` for a fixed bearing. A continuous foreground obstruction can extend the move through four missing observations. Neither state adds a hit region for the missing subject. A temporary `look_around` never creates a link.
