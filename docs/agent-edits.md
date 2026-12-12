# Saved edits and A/B comparison

Send one JSON object per request with `"op": "edit"`. Version numbers come from `list` and can have gaps. Every action except `export` returns the edit state. Writes accept an optional [`if_timeline` check](agent.md#synchronization). Unknown fields are rejected.

## Start a sequence

Start in review. Choose one of these requests.

| Request | Result |
| --- | --- |
| `{"op":"edit","action":"list"}` | Read the versions known to the viewer and the current state. |
| `{"op":"edit","action":"picks"}` | Open all picks from this folder in source order, paused on the first shot. Filters do not limit the picks. |
| `{"op":"edit","action":"open","version":4}` | Open version 4 paused at its saved playhead or pair of cut frames. |
| `{"op":"edit","action":"compare","a":1,"b":4}` | Load two distinct saved versions and their music. Start paused at the beginning of B in source matching mode. |

`open`, `compare` and `save` run asynchronously. Poll `list` until `pending` is false, then check `error`, `mode` and `current_version`. A pending save is already in progress. Sending another save after it completes creates another version. To cancel a comparison while it loads, send `{"op":"edit","action":"cancel_compare"}`.

An example response after comparison finishes follows.

```json
{
  "mode": "compare",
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

`mode` is `review`, `sequence` or `compare`. The selected version is the saved edit picker value. The current version follows the active side and is null in review and in a new unsaved sequence. The comparison object is null outside A/B. Media, cut frames and music may still be loading after the edit operation finishes. Check `can_save` or `can_export` before those actions.

## Switch versions

```json
{"op":"edit","action":"switch","side":"a","matching":"source"}
```

- Use `a` or `b` for the side. Omit `matching` to keep the current mode. Specifying the current side changes only the matching mode.
- `source` finds the same shot and source time across reorders. A missing shot or trimmed frame returns an error and leaves the comparison unchanged.
- `time` follows elapsed timeline time and clamps to the end of a shorter sequence.
- Switching preserves paused playback. During playback it follows the viewer's current transport speed.

Comparison is read-only. Send `{"op":"edit","action":"edit_active"}` to continue editing the active side at its current position.

## Change a draft

Read `state.edit` after `wait` to see which actions are available.

| Field | Action |
| --- | --- |
| `can_trim` | Send a [batch of source trims](agent.md#trim-an-active-sequence) with `{"op":"trim","shots":[{"segment_id":"arrival","end_ms":2500}]}`. |
| `can_apply_cut` | Send `{"op":"cut","action":"apply"}` or press Enter in Compare to keep the adjusted frames in the draft. |
| `can_undo`, `can_redo` | Send `{"op":"undo"}` or `{"op":"redo"}` to revisit a sequence change. |

Each trim batch or applied cut takes one history step. Applying a cut keeps Compare open with the adjusted edges as the new starting point. These operations leave saved versions untouched. Saving while a proposal is active adopts it as one undoable change and writes the resulting sequence to a new version. Undo after saving changes the open draft only.

## Save, export or leave

| Request | Result |
| --- | --- |
| `{"op":"edit","action":"save"}` | Save a new local version, including proposed cut frames and music settings. Existing versions stay intact. |
| `{"op":"edit","action":"export"}` | Return the active sequence as a JSON object without writing to the clipboard or saving a version. Works in A/B. |
| `{"op":"edit","action":"keep_editing"}` | Dismiss the reviewer's exit prompt when `exit_pending` is true. Shots, history and versions stay unchanged. |
| `{"op":"edit","action":"return"}` | Restore the previous review paused. Unsaved shot changes and adjusted cuts block this request. |
| `{"op":"edit","action":"discard"}` | Explicitly abandon the active preview and its unsaved shot and cut changes. Saved versions and source files remain intact. |

The export has the same public fields as **Copy edit**. It includes `schema_version`, `base_version`, `total_duration_ms`, ordered `shots` and an optional `music` cue. Each shot has a segment ID, a source filename and source and timeline ranges in milliseconds. Ranges include their start and exclude their end. Proposed cut adjustments are included. Folder paths, private metadata and the playback cursor stay local.
