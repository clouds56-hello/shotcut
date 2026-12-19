# Saved edits and A/B comparison

Send one JSON object per request with `"op": "edit"`. Version numbers come from `list` and can have gaps. Foreground actions other than `export` return the edit state. Writes accept an optional [`if_timeline` check](agent.md#synchronization). Unknown fields are rejected.

## Named sequences

In a [project](agent.md#work-in-one-project), use `{"op":"project","action":"open","sequence_id":"short"}` to resume the open draft of `short` or load its latest saved cut. Add `"base":true` to inspect its original shot list. In a [sequence workspace](sequence-files.md), each save assigns a version number in that sequence's document. Legacy projects save numbered edits under the shared clip folder. See [background editing](agent.md#edit-while-the-reviewer-browses) to keep editing while the reviewer switches tabs. The original shot list and rendered media stay intact. To revisit a specific save, return to the library and open the numbered version.

An optional `mix` is a rendered soundtrack timed to the original shot list. The original cut plays it solo at 100%. When a trim, move or removal changes that timing, the viewer switches to source audio and the optional `music` track at 70%. Saved versions remember their own audio settings. Wait for music to load before saving.

Use [scene.apply](scene.md) for multi-track picture edits. The timeline response includes scene counts, and each project clip lists `layer_uses` separately from its V1 `project_uses`.

## Start a sequence

Start in Clips to open saved edits or picks. Use `compare_timeline` directly from an open project sequence.

| Request | Result |
| --- | --- |
| `{"op":"edit","action":"list"}` | Read the versions known to the viewer and the current state. |
| `{"op":"edit","action":"picks"}` | Open all picks from this folder in source order, paused on the first shot. Filters do not limit the picks. |
| `{"op":"edit","action":"open","version":4}` | Open version 4 paused. Legacy versions may supply a saved position. |
| `{"op":"edit","action":"compare","a":1,"b":4}` | Open two distinct saved versions side by side. Start paused at zero in time matching mode with B active. |
| `{"op":"edit","action":"compare_timeline","reference":1}` | Compare a save of this sequence (A) with the current timeline (B) at its playhead. Omit both reference fields for automatic selection. |
| `{"op":"edit","action":"compare_timeline","reference_sequence":"original"}` | Open the original sequence at the working playhead. Add `reference_revision` to pin a specific revision. |
| `{"op":"edit","action":"compare_timeline","reference_revision":7}` | Compare r7 of the open sequence (A) with the timeline on screen (B). |

`open`, `compare` and `compare_timeline` run asynchronously. A document save completes in its SQLite transaction. Legacy saves run in the background. Poll `list` until `pending` is false, then check `error`, `mode` and `current_version`. A pending save is already in progress. Sending another save after it completes creates another version. To cancel a comparison while it loads, send `{"op":"edit","action":"cancel_compare"}`.

An example response after comparison finishes follows.

```json
{
  "mode": "compare",
  "sequence_id": "short",
  "versions": [1, 4],
  "selected_version": 4,
  "current_version": 4,
  "comparison": {"a": 1, "b": 4, "side": "b", "matching": "time", "layout": "split"},
  "pending": false,
  "exit_pending": false,
  "error": null,
  "order_changed": false,
  "cut_adjusted": false,
  "can_apply_cut": false,
  "can_trim": false,
  "can_undo": false,
  "can_redo": false,
  "can_export": true,
  "can_save": false
}
```

`mode` is `review`, `sequence` or `compare`. The selected version is the saved edit picker value. The current version follows the active side and is null in review, on an unsaved snapshot or when starting from the original shot list. A replacement draft can have a base version before you save it. Check `order_changed` and `cut_adjusted` for pending shot changes. In a named sequence, `music_changed` also tracks unsaved soundtrack changes. Switching tabs retains these changes in memory. `draft_sequences` lists the IDs of all unsaved project tabs. The comparison object is null outside A/B. Media, cut frames and music may still be loading after the edit operation finishes. Check `can_save` or `can_export` before those actions.

## Compare at the playhead

Read `state.edit.timeline_reference` for the proposed save number and `state.edit.timeline_reference_revision` for its revision. If both are null, no automatic comparison is available. An unsaved change uses its base save if available. Before the first save, A defaults to the direct parent revision. A saved version uses the preceding saved ancestor, falling back to an earlier or later save in the same sequence.

Check `capabilities.comparison_references` for supported fields. `reference` takes a project-wide save number and cannot be combined with the other fields. `reference_revision` alone takes a positive revision number in the open sequence document. Pick a different revision from the one on screen. To compare two older edits, preview the desired B with `history.preview`, then pass A as `reference_revision`. Use `edit.return` to return to the preview and `history.resume` for the working cut.

```jsonl
{"op":"edit","action":"compare_timeline"}
{"op":"wait","rendered":true}
{"op":"effects","action":"inspect"}
{"op":"edit","action":"return"}
```

To check a recut against another timeline, pass its ID in `reference_sequence`. A uses that sequence's current head, including unsaved revisions. Add `reference_revision` to select an older revision on A. The pair starts in `time` at B's playhead. In the viewer, Option-click the reference tab, click its compare icon in the timeline menu or highlight it there and press Option-Return. A plain click opens the tab at its own bookmark. Escape returns from comparison to the original playhead and selection without changing the reference tab's bookmark. Read `state.version_view.a.sequence_id` and `b.sequence_id` along with the revision numbers. A stays on the selected revision through background edits and session resume. Open a new comparison to pick up a newer A. The change list is available only for two revisions of the same sequence.

B opens paused in Program. Within the same sequence the viewer tries `source` matching first and starts in `time` when no unique source frame matches. Both pictures are snapshots. The operation creates no new save. In `state.edit.comparison`, `timeline` identifies the working tab by `sequence_id`, `base_version` and `revision`. The latter two may be null. The `a` and `b` fields are null for sides without a save number. When selecting A by revision, read `reference_revision`. A historical B sets `timeline.preview` to true. Read the two sets of [frame values](effects.md#inspect-a-camera) in `effects.inspect`.

To change the underlying cut while the reviewer compares, send a supported edit with `target_sequence`. Notes and frame renders on either side use the revision on screen. A comparison of two historical revisions stays valid as the working cut advances. When `state.edit.comparison_outdated` is true, the working timeline has advanced. Use `return` to see it at its own playhead. Until then `edit_active` can transfer B's matched position back to the working timeline, including when A is active. It fails if the frame has no match or the working edit changed.

## Return to the parked cut

To leave a timeline comparison or revision preview, read `state.view.return_target`. It describes the next destination by sequence ID, name, revision, exact saved version if any, draft status, parked `tape_ms` and monitor. A comparison launched from an earlier revision returns to that preview first (`kind:"preview"`). Its next return goes to the latest working tab (`kind:"working"`), including any edits made in the background. A null target means there is no parked cut to return to from this view.

When `capabilities.if_return_target` is true, send the target's `request` object as received. The viewer checks the originating comparison or preview and the destination before using `edit.return` or `history.resume`. Read state again after every step, including a failed guard. A bare `edit.return` can leave a sequence for Clips. An unguarded `history.resume` can address another tab and leaves an already active working cut and its undo stack intact.

The back arrow in the comparison bar or next to the revision preview returns to the parked playhead. Escape dismisses temporary views first, then returns one level. Press E in a timeline comparison to transfer the matched B frame instead.

`state.view.media_pool_origin` follows the active picture for Program, In Cut, Layers and Edit Index. It gives the sequence, revision, exact saved version, comparison `side` (`"a"`, `"b"` or null) and whether a revision is being previewed outside comparison. A frozen B can differ from the working head. Library-wide Clips and Files have no timeline origin.

## Switch versions

```json
{"op":"edit","action":"switch","side":"a","matching":"source","layout":"split"}
```

- Supply any combination of `side`, `matching`, `layout` and optional `wipe` controls. For example, `{"op":"edit","action":"switch","layout":"single"}` enlarges the active picture.
- `split` places A on the left and B on the right. `single` shows only the active version. `wipe` displays the two images through a shared divider. Read `capabilities.comparison_layouts` for supported values.
- The active side (`a` or `b`) owns the transport, audio, notes and timeline. Switching while paused keeps the viewer paused. During playback it keeps the current rate until the active edit ends.
- `time` follows elapsed timeline time from the beginning of each edit. A shorter edit holds its final picture.
- `source` matches the clip and source frame. Within a sequence, a shared `shot_id` identifies the exact placement across reorders. Without a shared ID, the target must contain exactly one placement of that frame. If a requested side switch has no match, the entire request fails. A matching-only change can show a missing frame and keep the current side.

During comparison, `state.version_view.a` and `state.version_view.b` report `revision`, `version`, `tape_ms`, `source_ms`, `shot_id`, `view`, `status`, `held`, `visible` and `ready`. The positions, shot ID and view are null for `missing`, `trimmed` or `ambiguous`. A resolved frame has status `matched` or `end`. In time mode, once the shorter timeline runs out, its last picture stays visible with `status: "end"` and `held: true`. A held frame can be ready, but it no longer represents the same instant. The viewer omits the difference readout and reports `state.view.frame_difference` as null until the clocks overlap again. Click the last shared frame button beside Time to return to the last picture both edits have in common. For the same action in code, pass `state.version_view.last_common_ms` as the `tape_ms` of a seek. This value is null in source mode or if there is no overlap. A hidden pane still reports the mapped time. Wait for both visible panes to be ready before reading a matched pair. Outside comparison `state.version_view` is null.

The pane clocks show output time in Time mode and recording time in Source mode. The timeline rows always show output time. When using source matching, Source and Framing follow the input on screen. For example, an incoming shot locked before the midpoint of a dissolve matches that same shot in a version with a hard cut. If the other picture needs a different input lock to display it, that pane reports its own `view`. Activating the pane retains that view. Program composites both versions normally and reports the dominant shot on each side.

Comparison is read-only. For two saved versions opened from Clips, send `{"op":"edit","action":"edit_active"}` to continue editing the active side at its current position.

### Locate changes in a comparison

Use `{"op":"edit","action":"changes"}` after the pair opens. This read compares the two snapshots from the same named sequence. A background edit to the parked timeline leaves the answer tied to those snapshots. The query rejects unrelated sequences. Equal edits return an empty list.

- `comparison_id` identifies this pair. Keep the ID with the result and use it to guard each jump.
- `summary`, `changes` and `groups` follow the structure of `history.diff`. A group's `lines` range indexes `changes` with an exclusive end. `before_ms` is a representative A time and `after_ms` is a representative B time. A null time means there is no jump on that side.
- `a` and `b` report the revision, version, tape position and `at_playhead` group indices. Both shots of a transition can be present. Track membership includes hidden or covered layers. A [scene key change](sequence-files.md#compare-stored-edits) appears at its exact jump time. Multiple keys and a structural change can share a placement ID. Use the group index to choose one. A missing picture has null `at_playhead`. An empty array means no changed item spans that position.
- `previous` and `next` each contain `index`, `side` and `tape_ms`, or null at the limit. These step through distinct output times, preferring B and using A for removals. The full list retains every group at a shared time.

Pass a zero-based group index and a side that has a time. A jump pauses in Program on that side. This works even when the current frame has no source match.

```jsonl
{"op":"edit","action":"locate_change","comparison_id":"PAIR_ID","index":0,"side":"a"}
{"op":"wait","rendered":true}
```

Add `"same_time":true` to compare the same elapsed time on both cuts. It switches a single view to split and keeps a wipe in place. If the other timeline has ended at that time, the request fails without changing the viewer. An ordinary jump keeps the matching mode and layout. A stale comparison ID or unavailable side also leaves the viewer unchanged.

### Compare across a divider

Choose the same source frame and put version A on the left. Then swap the images without changing the active mix.

```jsonl
{"op":"edit","action":"switch","matching":"source","layout":"wipe","wipe":{"axis":"vertical","position":0.4,"reversed":false}}
{"op":"edit","action":"switch","wipe":{"reversed":true}}
{"op":"edit","action":"switch","layout":"split"}
```

The first wipe defaults to a vertical divider at 0.5. `vertical` measures from the left and `horizontal` from the top. Positions range from 0 to 1 across the visible picture, excluding black bars. They round to four decimal places. With `reversed:false`, A is on the left or top. Read `capabilities.comparison_wipe_axes` for supported directions.

Supplying any wipe field activates the wipe and preserves the other divider settings. Combining `wipe` with an explicit `single` or `split` fails without changing the view. Switching between split and wipe, moving the divider and reversing sides reuse the current frames and keep a playing loop running.

`state.edit.comparison` reports the requested layout and includes `wipe` when selected. The `edit` watch topic follows these controls. Read `state.version_view.layout` for the displayed layout and `state.version_view.dragging` for an active drag. If source matching fails, the viewer temporarily shows both panes with a reason in the unmatched pane. The same fallback shows both clocks when one side is held at the end. The wipe resumes at the requested position when the pictures match again.

### Resume a comparison

Check `capabilities.resume_comparison`. After a settled wait, `{"op":"session"}` returns `workspace.page` set to `comparison`. The `workspace.comparison` object carries the settings from `state.edit.comparison`, including an active wipe, the active side's output `tape_ms`, the `monitor` mode and an opaque `edits_key` for the pair. The parked clip and working sequences retain [independent playheads and monitor modes](agent.md#resume-a-workspace). For a comparison opened on a historical preview, `preview_bookmark` preserves the preview's separate position and monitor when you return. An open comparison list retains its `change_list` row and pixel offset. Temporary marks and playback loops end with the session.

When launched with `--resume`, the viewer opens the saved side paused at that time, even if the other side trimmed away the matching frame. Check `state.edit.mode` and `state.version_view` after loading. If either version is missing or the pair no longer matches its key, check `state.edit.error` on the originating page. A timeline updated during comparison resumes on its latest working edit.

## Change a draft

Read `state.edit` after `wait` to see which actions are available.

| Field | Action |
| --- | --- |
| `can_trim` | Send a [batch of source trims](agent.md#trim-an-active-sequence) with `{"op":"trim","shots":[{"shot_id":"opening","end_ms":2500}]}`. |
| `can_apply_cut` | Send `{"op":"cut","action":"apply"}` or press Enter in Compare to keep the adjusted frames in the draft. |
| `can_undo`, `can_redo` | Send `{"op":"undo"}` or `{"op":"redo"}` to revisit a sequence change. |

Each trim batch or applied cut takes one history step. Applying a cut keeps Compare open with the adjusted edges as the new starting point. These operations leave saved versions untouched. Saving while a proposal is active adopts it as one undoable change and writes the resulting sequence to a new version. Undo after saving changes the open draft only.

## Save, export or leave

| Request | Result |
| --- | --- |
| `{"op":"edit","action":"save"}` | Save a new local version, including proposed cut frames and music settings. Existing versions stay intact. |
| `{"op":"edit","action":"export"}` | Return the active sequence as a JSON object without writing to the clipboard or saving a version. Works in A/B. |
| `{"op":"edit","action":"keep_editing"}` | Dismiss the reviewer's exit prompt when `exit_pending` is true. Shots, history and versions stay unchanged. |
| `{"op":"edit","action":"return"}` | Leave A/B for the originating timeline or Clips. Outside A/B, restore the previous review paused. Unsaved shot changes, adjusted cuts and edits to a named sequence’s music block this request. |
| `{"op":"edit","action":"discard"}` | Outside A/B, explicitly abandon the active preview and its unsaved changes. Saved versions and source files remain intact. |

The JSON export has the same public fields as **Copy edit**. It includes `schema_version`, `base_version`, `total_duration_ms`, ordered `shots`, an optional `music` cue and the [effects recipe](effects.md) when present. The timeline spans include holds, speed changes and overlaps. Named sequences include `sequence_id`. Each shot includes the clip's `segment_id`, the source filename and both source and timeline ranges in milliseconds. Explicit `shot_id` values are preserved. Ranges include their start and exclude their end. Proposed cut adjustments are included. Folder paths, private metadata and the playback cursor stay local.
