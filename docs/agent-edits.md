# Saved edits and A/B comparison

Send one JSON object per request with `"op": "edit"`. Version numbers come from `list` and can have gaps. Foreground actions other than `export` return the edit state. Writes accept an optional [`if_timeline` check](agent.md#synchronization). Unknown fields are rejected.

## Named sequences

In a [project](agent.md#work-in-one-project), use `{"op":"project","action":"open","sequence_id":"short"}` to resume the open draft of `short` or load its latest saved cut. Add `"base":true` to inspect its original shot list. In a [sequence workspace](sequence-files.md), each save assigns a version number in that sequence's document. Legacy projects save numbered edits under the shared clip folder. See [background editing](agent.md#edit-while-the-reviewer-browses) to keep editing while the reviewer switches tabs. The original shot list and rendered media stay intact. To revisit a specific save, return to the library and open the numbered version.

An optional `mix` is a rendered soundtrack timed to the original shot list. The original cut plays it solo at 100%. When a trim, move or removal changes that timing, the viewer switches to source audio and the optional `music` track at 70%. Saved versions remember their own audio settings. Wait for music to load before saving.

## Start a sequence

Start in review. Choose one of these requests.

| Request | Result |
| --- | --- |
| `{"op":"edit","action":"list"}` | Read the versions known to the viewer and the current state. |
| `{"op":"edit","action":"picks"}` | Open all picks from this folder in source order, paused on the first shot. Filters do not limit the picks. |
| `{"op":"edit","action":"open","version":4}` | Open version 4 paused. Legacy versions may supply a saved position. |
| `{"op":"edit","action":"compare","a":1,"b":4}` | Load two distinct saved versions and their music. Start paused at the beginning of B in source matching mode. |

`open` and `compare` run asynchronously. A document save completes in its SQLite transaction. Legacy saves run in the background. Poll `list` until `pending` is false, then check `error`, `mode` and `current_version`. A pending save is already in progress. Sending another save after it completes creates another version. To cancel a comparison while it loads, send `{"op":"edit","action":"cancel_compare"}`.

An example response after comparison finishes follows.

```json
{
  "mode": "compare",
  "sequence_id": "short",
  "versions": [1, 4],
  "selected_version": 4,
  "current_version": 4,
  "comparison": {"a": 1, "b": 4, "side": "b", "matching": "source"},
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

`mode` is `review`, `sequence` or `compare`. The selected version is the saved edit picker value. The current version follows the active side and is null in review or when starting from the original shot list. A replacement draft can have a base version before you save it. Check `order_changed` and `cut_adjusted` for pending shot changes. In a named sequence, `music_changed` also tracks unsaved soundtrack changes. Switching tabs retains these changes in memory. `draft_sequences` lists the IDs of all unsaved project tabs. The comparison object is null outside A/B. Media, cut frames and music may still be loading after the edit operation finishes. Check `can_save` or `can_export` before those actions.

## Switch versions

```json
{"op":"edit","action":"switch","side":"a","matching":"source"}
```

- Use `a` or `b` for the side. Omit `matching` to keep the current mode. Specifying the current side changes only the matching mode.
- `source` matches the clip and source frame. Within a sequence, a shared `shot_id` identifies the exact placement across reorders. Without a shared ID, the target must contain exactly one placement of that frame. Missing, trimmed or ambiguous frames leave the comparison unchanged.
- `time` follows elapsed timeline time and clamps to the end of a shorter sequence.
- Switching preserves paused playback. During playback it follows the viewer's current transport speed.

Comparison is read-only. Send `{"op":"edit","action":"edit_active"}` to continue editing the active side at its current position.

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
| `{"op":"edit","action":"return"}` | Restore the previous review paused. Unsaved shot changes, adjusted cuts and edits to a named sequence’s music block this request. |
| `{"op":"edit","action":"discard"}` | Explicitly abandon the active preview and its unsaved changes. Saved versions and source files remain intact. |

The JSON export has the same public fields as **Copy edit**. It includes `schema_version`, `base_version`, `total_duration_ms`, ordered `shots`, an optional `music` cue and the [effects recipe](effects.md) when present. The timeline spans include holds, speed changes and overlaps. Named sequences include `sequence_id`. Each shot includes the clip's `segment_id`, the source filename and both source and timeline ranges in milliseconds. Explicit `shot_id` values are preserved. Ranges include their start and exclude their end. Proposed cut adjustments are included. Folder paths, private metadata and the playback cursor stay local.
