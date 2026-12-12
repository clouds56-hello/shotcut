# Local editing API

The running viewer owns playback and the active timeline. An agent can build a draft, inspect its cut frames, adjust the music and save versions without sending keyboard events. A reviewer can play the draft or leave a frame note in that same window. Use [watch](#watch-the-open-viewer) to follow changes from either side.

## Open a private connection

Build once with `cargo build`. Start the viewer with the clip and media folders you want the agent to use. One socket belongs to one window. The socket is optional and is local to this machine.

```sh
mkdir -p ./local
session=$(mktemp -d ./local/viewer-XXXXXX)
socket="$session/review.sock"
./target/debug/clip-review --clips-dir ./clips --source-dir ./media --agent-socket "$socket" &
```

The socket directory must belong to the current account, have mode 0700 and contain no symlink components. Use a new socket name of at most 103 bytes including its directory. The viewer checks the peer account and creates the socket with mode 0600. Other processes under that account with access to the socket can read the clip data and change the review. The endpoint refuses commands after a switch to another clip folder. Closing the viewer ends the connection. Use a fresh directory after an unclean exit.

After the viewer opens, run these commands in the same shell.

```sh
./target/debug/clip-review agent --socket "$socket" '{"op":"capabilities"}'
./target/debug/clip-review agent --socket "$socket" '{"op":"wait"}'
./target/debug/clip-review agent --socket "$socket" '{"op":"clips","limit":10}'
```

The CLI accepts a JSON object as its final argument or from standard input. For private notes, prefer standard input. Each invocation prints a JSON reply and exits unsuccessfully on an error. A direct Unix stream client sends one compact JSON object followed by a newline, reads one newline-terminated response, then closes. The maximum command size is 1 MiB.

## Make a draft

[The Bun example](../examples/rough-cut.ts) reads the current picks, takes up to two seconds from each of the first three, waits for the preview and prints the exported edit. It leaves the sequence open and unsaved.

```sh
bun examples/rough-cut.ts "$socket"
```

For a custom draft, start in source review and use segment IDs from `clips`. Substitute real IDs and times in the following example.

```sh
./target/debug/clip-review agent --socket "$socket" <<'JSON'
{
  "op": "sequence",
  "shots": [
    {"segment_id": "arrival", "start_ms": 1200, "end_ms": 2700},
    {"segment_id": "wide"},
    {"segment_id": "close", "end_ms": 4200}
  ]
}
JSON
```

The viewer checks the complete list before switching to a paused preview. Every shot needs a distinct segment ID. Times are integer milliseconds in the original file. The start is inclusive and the end is exclusive. An omitted edge uses the clip boundary. A missing ID, repeated ID, reversed range or out-of-bounds trim rejects the whole list. Playback or decoding failures can still occur if media is offline. Check the response state.

Send dependent requests one at a time. These examples show individual payloads.

```jsonl
{"op":"wait"}
{"op":"timeline"}
{"op":"move","segment_id":"close","to_shot":2}
{"op":"remove","segment_id":"wide"}
{"op":"undo"}
{"op":"redo"}
{"op":"cut","action":"compare","incoming_shot":2}
{"op":"wait"}
{"op":"cut","action":"step","side":"incoming","forward":true}
{"op":"wait"}
{"op":"cut_reference"}
{"op":"edit","action":"export"}
{"op":"cut","action":"apply"}
{"op":"wait"}
{"op":"edit","action":"save"}
{"op":"wait"}
```

Shot and marker numbers start at one. A move targets the final slot. The sequence must keep at least one shot. Undo and redo cover moves, removals and trims in previews, and flags in source review.

During cut comparison, `timeline` shows the retained intervals and tape positions. The cut reference and edit export include the proposed adjustments. Send `{"op":"cut","action":"apply"}` to adopt both edges as one undoable change and stay in Compare. This leaves the draft unsaved. Saving directly with an adjusted cut also adds the adjustment to undo history and creates a new version. See [saved edits and A/B](agent-edits.md) and [music and hit alignment](agent-music.md).

## Trim an active sequence

Use `trim` in an editable preview. Check `state.edit.can_trim` first. In A/B, use `edit_active` to continue with one version. If Compare has a pending adjustment, apply, save or reset it first.

Use the same shot fields as `sequence`. Specify at least one edge per shot in absolute source milliseconds. An omitted edge keeps the **current retained bound**. You can extend a shot up to its original clip boundaries. The request can list a subset of shots in any order. The viewer preserves the existing shot order.

The viewer validates the batch before changing any shot. An empty list, unknown or repeated segment ID, missing edges, empty or reversed range, or an edge outside the original clip rejects the entire request.

First read `data.timeline_id` from `timeline` or the response to `sequence`. Replace `CURRENT_ID` in both commands below with that value. Use IDs and times from the active sequence.

```jsonl
{"op":"trim","if_timeline":"CURRENT_ID","dry_run":true,"shots":[{"segment_id":"close","end_ms":4000},{"segment_id":"arrival","start_ms":1400}]}
{"op":"trim","if_timeline":"CURRENT_ID","shots":[{"segment_id":"close","end_ms":4000},{"segment_id":"arrival","start_ms":1400}]}
{"op":"wait"}
```

Inspect the first response before sending the second command. A dry run leaves the timeline, history and revision unchanged. Its `data.timeline_id` describes the proposed result. For the write, use the original ID from `data.prior_timeline_id`.

| Trim response field in `data` | Meaning |
| --- | --- |
| `timeline_id`, `duration_ms`, `shots` | Proposed or applied timeline, in the same format as `timeline`. |
| `prior_timeline_id`, `prior_duration_ms` | Timeline ID and total length before this batch. |
| `changes` | Each change has `segment_id`, one-based `shot`, and `before` and `after` objects containing `start_ms` and `end_ms`. |
| `applied` | Whether the viewer applied the changes. A dry run returns `false`. |

An applied batch counts as one undo or redo step. Later shots shift to close gaps. In single view, if the current source frame remains in the shot, the viewer keeps it selected at its new tape time. Save explicitly with `{"op":"edit","action":"save"}` to create a version.

## Synchronization

A successful command returns `ok`, `data` and `state`. A rejection returns `ok: false` and `error`. Transport errors can omit state. The interface distinguishes accepting a command from finishing its work.

- `timeline` and `sequence` return `data.timeline_id`. Treat it as an opaque SHA-256 fingerprint of the ordered shots, their source identities, original source bounds and retained intervals. Playback, notes and the saved version number leave it unchanged.
- Add an optional top-level `if_timeline` to any write or a `trim` dry run to require a matching timeline ID. A stale ID rejects the command before it changes the viewer. Read `timeline` again and review the changed shots before retrying. The check covers the shot list and timing only.
- `state.revision` counts accepted agent writes in this window. `state.rendered_revision` records the latest such revision handled by the GPUI view after its required work finished. Neither number is a saved edit version. Reviewer actions can change the timeline or notes while both counts stay the same.
- `{"op":"wait"}` waits for loading, seeks, playback handoffs between shots, comparison frames and pending writes. While the window is visible, it also waits for the updated view. A hidden window or sleeping display can suspend drawing. In that case, editing continues and the next draw uses the latest state.
- `{"op":"wait","rendered":true}` requires a view update even if obscured. `rendered:false` waits only for the model. A wait times out after three seconds. Retry the read if necessary. Check state before repeating a write, especially a save.
- `settled` means background work for the model is complete. Check `media`, `load_failed`, `flag_error`, `edit.error`, `notes.error`, `music.failed` and each cut pane's `failed` value. Playback, thumbnail generation and screen presentation are independent of this barrier.
- Source JSON changed by another process requires `{"op":"reload"}` in source review. The viewer tries to keep the current segment and time. Direct agent commands require no reload. Finish dragging or writing a note before handing control to the agent.

## Watch the open viewer

Use `wait` to check when work finishes. Use the read-only `watch` operation to learn what changed, including changes made in the GPUI window. One watch can wait per viewer. Other clients and the reviewer can continue editing while it waits.

The [Bun watcher](../examples/watch.ts) prints one line per changed reply with the topic names and the two revision counts. It leaves note text, IDs and the cursor out of the output.

```sh
bun examples/watch.ts "$socket" 1
bun examples/watch.ts "$socket"
```

The optional positive integer counts changed replies, including the initial snapshot. Use `1` for a quick check. Omit the number to watch until Ctrl-C.

1. Send `{"op":"watch"}`. The reply includes `state`, a `data.cursor` object with one value per topic and a `data.changed` array listing all eight topic names.
2. Pass the entire cursor back as `since`. For an immediate check, send the JavaScript object `{ op: "watch", since: cursor, timeout_ms: 0 }`. Omit `timeout_ms` to wait up to 1500 ms for a change. The maximum is 2500 ms.
3. Keep the latest `data.cursor` for the next request. An empty `data.changed` array means no difference was observed. This is a successful reply and the example skips it.

| Topic | What to check |
| --- | --- |
| `timeline` | Shot order and retained bounds. `data.cursor.timeline` equals `data.timeline_id` from `timeline` for the same snapshot. |
| `notes` | Note contents, resolution and panel state. |
| `edit` | Active sequence, saved versions and editing state. |
| `cut` | Comparison panes and adjustments. |
| `decisions` | Review flags across all clips. |
| `view` | Filters, panels and timeline view. |
| `playback` | Current shot, transport transitions, marks and paused playhead. Normal frame advance during playback is omitted. |
| `music` | Track and mix settings. |

The viewer compares snapshots roughly every 120 ms. Several changes can appear together, and a change reversed between samples can go unseen. There is no event replay. A reply can show work in progress. Use `wait` when you need a settled result, then read the relevant details again.

Before a write, you can pass the reviewed timeline's `cursor.timeline` as `if_timeline`. For a note update or resolution, read `{"op":"notes","action":"list"}` and use the individual note's `note_revision` as `if_note`. The `notes` cursor covers the entire topic.

## Review and transport

Each line is one command. The viewer accepts the same operations from the CLI and a socket client.

```jsonl
{"op":"state"}
{"op":"clips","visible":true,"offset":0,"limit":50}
{"op":"filter","query":"turn","score":4,"usage":"unused","decision":"pick"}
{"op":"filter"}
{"op":"flag","segment_id":"wide","decision":"pick"}
{"op":"picks"}
{"op":"seek","segment_id":"wide","source_ms":3200}
{"op":"seek","tape_ms":900}
{"op":"transport","action":"mute","muted":true}
{"op":"transport","action":"step_forward"}
{"op":"marks","action":"set","start_ms":2000,"end_ms":3400}
{"op":"marks","action":"marker","number":1,"range":true}
{"op":"reference"}
{"op":"view","source_tape":true,"filmstrips":true,"zoom":"clip"}
```

- **Clips** returns 100 records per page by default, with a limit of 500. Use `visible` for the current filtered or preview order. Offset starts at zero. Source descriptions and review text can contain private information.
- **Filter** replaces the previous query. Omit fields to clear them. Usage accepts `all`, `used` and `unused`. Flags accept `pick`, `maybe`, `reject` and `clear`. In filters, `clear` selects unflagged clips. **Picks** exports all ready picks independent of filters.
- **Seek** pauses on a tape time or a source time. A segment alone selects its retained start. A source time alone uses the active segment. A named segment must be visible.
- **Transport** supports `play`, `pause`, `mute`, `step_back`, `step_forward`, `previous`, `next`, `forward` and `reverse`. Repeating a shuttle direction increases speed. Master mute applies to source and music. During a handoff the outgoing player can be paused while `state.handoff_pending` is true. The signed `state.rate` includes queued playback. Repeating `play` preserves its speed and direction. Use `pause` to cancel it.
- **Marks** supports `in`, `out`, `set`, `clear`, `marker`, `previous`, `next`, `play` and `loop`. The out mark includes the displayed frame. Use **reference** for the resulting interval and selected marker.
- **View** accepts `source_tape`, `filmstrips`, `media_pool`, `inspector`, `skim` and `cinema` in source review. The `waveforms` switch, `waveform_scale` setting (`normal`, `double`, `quadruple`) and `zoom` action (`in`, `out`, `clip`, `fit`, `center`) also work in previews. Panel preferences are subject to the available window width.
- **Cut** accepts `compare`, `select`, `step`, `apply`, `reset`, `single`, `original`, `play`, `previous`, `next` and `pair`. Compare defaults to the nearest cut. Select and step take `side` set to `outgoing` or `incoming`. Step requires a boolean `forward`. Use `state.cut` for the active pane and both frame intervals. Pair plays corresponding cuts across A/B versions.

## Review notes

```jsonl
{"op":"notes","action":"add","text":"Hold until the next downbeat."}
{"op":"wait"}
{"op":"notes","action":"list"}
{"op":"notes","action":"jump","id":"NOTE_ID"}
{"op":"notes","action":"update","id":"NOTE_ID","if_note":"REVISION_FROM_LIST","text":"Keep the last two frames."}
{"op":"wait"}
{"op":"notes","action":"resolve","id":"NOTE_ID","if_note":"REVISION_FROM_UPDATE","resolved":true}
{"op":"wait"}
{"op":"notes","action":"panel","open":true,"all_versions":true,"resolved":false}
{"op":"notes","action":"export"}
```

Add pauses on the current frame. In cut comparison it captures the selected side. Use the ID from the add response or list. Resolve with `false` to reopen. List includes all local notes and flags whether each frame remains on the active tape. Jump rejects a missing frame. Export shares open notes in the current filter, with original and current placements. The clipboard is untouched.

When collaborating, pass the note's `note_revision` as `if_note` on update or resolve. The guard is optional for backward compatibility. It checks the saved text, resolution status, ID and original frame, independently of timeline placement. A mismatch rejects the request. Re-read the note and decide whether the change still makes sense.

Add, update and resolve return the proposed `data.note_revision`. Wait for the write to finish and check `state.notes.error` before using that value. Substitute the actual revision strings in the examples above.

## Test the native workflow

Run `cargo test` for model and socket tests. Run `cargo test --test agent_live -- --ignored` on macOS to launch a separate viewer with generated silent footage. The test uses FFmpeg with libx264. Set `CLIP_REVIEW_FFMPEG` if it is outside the executable search path.
