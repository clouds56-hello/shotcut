# Local editing API

The running viewer owns playback and the active timeline. An agent can build a draft, inspect its cut frames, adjust the music and save versions without sending keyboard events. A reviewer can play the draft or leave a frame note in that same window. The next state or notes query observes those changes.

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

Use one request at a time. These examples show individual payloads.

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
{"op":"edit","action":"save"}
{"op":"wait"}
```

Shot and marker numbers start at one. A move targets the final slot. Removing the last remaining shot is refused. Undo and redo apply to the active shot history in previews and to flag history in source review. The timeline query returns the retained intervals and their tape positions. During cut comparison the timeline stays on the baseline until save. The cut reference and edit export include the proposed trims. Saving creates a new version. See [saved edits and A/B](agent-edits.md) and [music and hit alignment](agent-music.md).

## Synchronization

A successful command returns `ok`, `data` and `state`. A rejection returns `ok: false` and `error`. Transport errors can omit state. The interface distinguishes accepting a command from finishing its work.

- `state.revision` counts accepted agent writes in this window. `state.rendered_revision` records the latest such revision handled by the GPUI view after its required work finished. Neither number is a saved edit version. Reviewer actions change state directly. Query `state`, `timeline` and `notes.list` when coordinating with a person.
- `{"op":"wait"}` waits for loading, seeks, comparison frames and pending writes. While the window is visible, it also waits for the updated view. A hidden window or sleeping display can suspend drawing. In that case, editing continues and the next draw uses the latest state.
- `{"op":"wait","rendered":true}` requires a view update even if obscured. `rendered:false` waits only for the model. A wait times out after three seconds. Retry the read if necessary. Check state before repeating a write, especially a save.
- `settled` means background work for the model is complete. Check `media`, `load_failed`, `flag_error`, `edit.error`, `notes.error`, `music.failed` and each cut pane's `failed` value. Playback, thumbnail generation and screen presentation are independent of this barrier.
- Source JSON changed by another process requires `{"op":"reload"}` in source review. The viewer tries to keep the current segment and time. Direct agent commands require no reload. Finish dragging or writing a note before handing control to the agent.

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
- **Transport** supports `play`, `pause`, `mute`, `step_back`, `step_forward`, `previous`, `next`, `forward` and `reverse`. Repeating a shuttle direction increases speed. Master mute applies to source and music.
- **Marks** supports `in`, `out`, `set`, `clear`, `marker`, `previous`, `next`, `play` and `loop`. The out mark includes the displayed frame. Use **reference** for the resulting interval and selected marker.
- **View** accepts `source_tape`, `filmstrips`, `media_pool`, `inspector`, `skim` and `cinema` in source review. The `waveforms` switch, `waveform_scale` setting (`normal`, `double`, `quadruple`) and `zoom` action (`in`, `out`, `clip`, `fit`, `center`) also work in previews. Panel preferences are subject to the available window width.
- **Cut** accepts `compare`, `select`, `step`, `reset`, `single`, `original`, `play`, `previous`, `next` and `pair`. Compare defaults to the nearest cut. Select and step take `side` set to `outgoing` or `incoming`. Step requires a boolean `forward`. Use `state.cut` for the active pane and both frame intervals. Pair plays corresponding cuts across A/B versions.

## Review notes

```jsonl
{"op":"notes","action":"add","text":"Hold until the next downbeat."}
{"op":"wait"}
{"op":"notes","action":"list"}
{"op":"notes","action":"jump","id":"NOTE_ID"}
{"op":"notes","action":"update","id":"NOTE_ID","text":"Keep the last two frames."}
{"op":"notes","action":"resolve","id":"NOTE_ID","resolved":true}
{"op":"notes","action":"panel","open":true,"all_versions":true,"resolved":false}
{"op":"notes","action":"export"}
```

Add pauses on the current frame. In cut comparison it captures the selected side. Use the ID from the add response or list. Resolve with `false` to reopen. List includes all local notes and flags whether each frame remains on the active tape. Jump rejects a missing frame. Export shares open notes in the current filter, with original and current placements. The clipboard is untouched.

## Test the native workflow

Run `cargo test` for model and socket tests. Run `cargo test --test agent_live -- --ignored` on macOS to launch a separate viewer with generated silent footage. The test uses FFmpeg with libx264. Set `CLIP_REVIEW_FFMPEG` if it is outside the executable search path.
