# Sequence workspaces

A workspace contains a small JSON manifest named `project.cutproj` and one SQLite `.cut` file for each independently edited sequence. The manifest keeps names, relative file locations, the shared library, source directory, optional export links and project snapshots. Each snapshot maps a sequence ID to a revision number. A snapshot can cover a subset of the current sequences.

Each document includes the shot lists, retained source ranges, camera, timing, transitions, grades, effects, music settings, used clip metadata, source fingerprints, embedded soundtracks and LUTs. It also stores sequence note changes and references to successful renders. Keep these files private. A single document can contain multiple historical mixes and review text. Original video files, rendered movies, source review flags and the unused library stay external. Playback position, pending cut comparisons and session undo stacks belong to the viewer.

[Scene edits](scene.md) live inside the same revisions as the primary cut. A nested sequence stores a snapshot of its picture edit, including the source revision and a content digest. Scene artwork, rig data and RGBA frames are embedded by digest. Clip media stays linked and uses the same verification and relinking rules as the primary edit. A saved parent can reopen without the child document, animation study or original render folder. Keep the linked recordings and install any custom title fonts on the playback machine.

### Photos in a sequence

Adding a photo to Clips or placing it for the first time writes one clip JSON with the original filename and `image_sha256`. Its 60-second source interval allows independent trims on repeated placements. The retained range controls how long the viewer holds each picture. A portable document embeds the original photo and music used by its revisions, including any metadata in the original files. Keep documents private even after removing a shot from the current cut.

Managed inputs live under `.clip-review/inputs/` in the clip folder. ImageIO decodes the oriented picture. FFmpeg makes a reusable 16:9 H.264 hold under `.clip-review/stills-v1/`, fitting the complete image on black up to 3840 × 2160. The renderer samples one frame while continuing to evaluate motion, color and transitions in timeline time. Stills contribute silence to A1. Opening a portable document in a fresh workspace extracts the originals and builds any missing playback copies. Camera originals still need to be linked.

### V1 picture settings

Each shot can store [picture opacity and fades](effects.md#fade-a-v1-shot) in `effects.shots.<shot_id>.video`. A missing field means full opacity with no fades. The writer omits default picture settings, preserving existing history and edit guards. A photo uses the same fields as a video placement.

### Music in a sequence

The effects recipe stores [A1 volume, mute, balance and fades](effects.md#adjust-a1-clip-gain) under each shot ID. A missing `audio` field means 0 dB, unmuted and centered with no fades. Optional `fade_in_ms` and `fade_out_ms` are output durations measured from each end of the shot. Revisions retain those requests across trims and speed changes. The writer omits zero-length fades. Optional `fade_in_midpoint_pct` and `fade_out_midpoint_pct` give the percentage of unfaded amplitude at half duration. The linear default of 50 is omitted on both A1 and A2. The writer omits a centered `balance` even when the shot has a gain or mute override. It omits the entire object at defaults. Existing revisions keep their recipe representation.

The optional `effects.mixer` stores the [A1 track and Main faders](effects.md#balance-tracks-and-read-stereo-peaks) as `a1` and `main`. Each contains `gain_db` and `muted`. Both start at unity and unmuted. The writer omits `mixer` when both are at their defaults. A2 still uses the music settings below. The panel, meter readings, held peaks and viewer mute belong to the window.

Each revision can reference one A2 track. Its settings include a signed source offset, mix and optional `clip` with `in_ms`, `out_ms`, `fade_in_ms`, `fade_out_ms` and any [custom fade midpoints](effects.md#shape-a-fade). Older revisions without a clip use the whole file with no fades. Moving or trimming a track changes its settings and reuses the embedded audio. The viewer derives the [effective A2 region](agent-music.md#trim-and-fade-a2) from the duration of each revision.

Optional `volume_keys` hold the [A2 volume curve](agent-music.md#automate-music-volume) as ordered `source_ms` and `gain_percent` pairs. Source time is relative to the original audio file, so keys beyond a trim survive moves, saves and relinking. A missing or empty array leaves the track fader unchanged. The viewer omits the array for an empty curve.

On reopen the viewer restores embedded audio under `.clip-review/audio/`. When an input in the same workspace has the same filename and verified content hash, selecting it shows the existing A2 placement and lets you move it while keeping the trim and mix. A different recording with the same filename remains a separate input.

## Migration

Build the app with `cargo build`. Run the following commands from the repository root. Use a fresh destination each time.

```sh
./target/debug/clip-review migrate --project ./local/project.json --output ./local/cuts
./target/debug/clip-review verify --project ./local/cuts/project.cutproj
./target/debug/clip-review --project ./local/cuts/project.cutproj
```

The importer validates the source clips, imports numbered saves, resolves the historical parent links, checks the embedded versions against the old shots, effects and soundtracks, and publishes the directory only after verifying the staged files. It keeps the original project, media and JSON saves. Stop editing the legacy project during the final transfer. The two formats then have separate histories.

| Option | Purpose |
| --- | --- |
| `--merge alternate=short` | Import the sequence named `alternate` as a branch of `short`. The main cut stays on `main`. The branch with the newest saved version opens first. |
| `--earlier ./local/backups/previous.json` | Capture an earlier manifest as a project snapshot. Its relative references resolve from the primary manifest directory. Repeat for earlier sets of shot lists. |
| `--draft ./local/draft.json` | Include the `data` object returned by the running viewer's `edit.export`. Each named draft must match its base version and a unique registered score or mix when audio is present. Check that the draft has settled before exporting. |
| `--full` | Record full SHA-256 digests for the imported source files in addition to the quick fingerprints. |

For a clip folder with unnamed saved edits, use `migrate --clips-dir ./local/clips --source-dir ./local/media --output ./local/cuts`. The importer creates one sequence and uses the earliest save as its initial shot list. Legacy imports carry the actor `legacy`. Missing authors, timestamps, intermediate decisions and undo steps cannot be recovered.

## Playback and verification

To play one document after moving it, use `./target/debug/clip-review --sequence ./local/cuts/short.cut --source-dir ./local/media`. The viewer rebuilds its local audio and LUT cache under `.clip-review`. It looks for the original video basename first and checks equal-size candidates in that directory if the name changed. A conflicting file fails validation. Missing sources can stay offline when opening. The verification command requires every referenced file.

If a recording returns or changes name while the viewer is open, run a quick or full check on a sequence that uses it. A successful check reconnects the recording in Files, every clip that shares it, the source viewer, timeline previews and subsequent exports. The active edit, original clip metadata and revision history stay intact. If the check cannot resolve all inputs, it reports the failure and leaves the previous links in place.

The default check hashes the size, offsets and bytes of 16 evenly spaced 128 KiB windows including the first and last blocks. A file up to 2 MiB is read in full. This caps sampled reads at 2 MiB per candidate. The result can miss changes between windows. A matching sample establishes a quick match only.

Opening a project checks independent files in small groups using up to four readers. Sequences that share a recording must agree on its size, quick fingerprint and any available full digests. Reuse requires the same unchanged file. Embedded artwork, stills, music and LUTs always receive a full SHA-256 check. The viewer compares local copies byte for byte, restores missing resources and leaves conflicting files untouched.

For a complete comparison, run `./target/debug/clip-review verify --project ./local/cuts/project.cutproj --full`. This reads every referenced source and compares its SHA-256 against the recorded digest. It requires a full digest for every file. Sources added during normal editing have quick fingerprints. The CLI shares checks across sequences within a single run. Per-sequence `bytes_read` counts only the source bytes read for that sequence during this run.

## Working with history

An applied edit creates an immutable revision on the active branch. Each branch has a head and a checkpoint. A draft is the work since the checkpoint. **Save version** creates a numbered checkpoint. Undo and redo within the session also record the resulting cut. A seek, playback or tab switch does not create a revision.

The History button shows the visible revision and its saved version together when that exact revision owns a save. For example, `r8 · v3` identifies revision 8 as saved version 3. A working revision with edits since the checkpoint has a dot. The timeline title keeps the revision number in view and its tooltip includes the matching save. An output or a note can preview the current head. The branch warning appears only when the displayed preview differs from that head, including when a background edit advances the branch.

**History** opens the branch controls and a horizontal list of revisions. **Inspector → Changes** shows the session's undo steps and the document's scrollable revision list separately. Click an earlier revision to preview it. The head label marks the working revision even during a preview. Clicking the head or the active branch resumes the working cut. Clicking it again leaves the current view intact. **Return to r…** shows the current head number. This button and `history.resume` bring back the working cut, its paused playhead, timeline zoom and undo history. Browsing multiple revisions keeps the same return point, including while another sequence is on screen. **New branch** starts from the selected revision. Editing an older revision automatically forks to protect the existing head. **Restore as draft** copies the selected cut into a new revision of the current branch. **Discard draft** records a return to the checkpoint. Earlier revisions stay available. Each branch retains its own head across restarts.

Revision labels summarize changes from the actual parent, including edits on a branch. Both lists request descriptions for visible rows in the background. Reading them uses the stored edit values and leaves embedded assets and source files alone.

The list icon beside **Revisions** or in the History strip opens details for the selected revision. Each group shows what changed on one shot, placement, track or setting. Choose a time on either side to preview that revision at the affected interval. A missing shot has a time only on the side that contains it. A track or placement preview brings its lane into view. The details temporarily replace the strip to leave more room for the picture. The back arrow returns to the revision list. **Return to head** restores the working playhead, timeline zoom and undo stack.

The history strip shows the result of the last media check beside the quick and full verification icons. Both controls are disabled during verification. In short windows the Changes view uses the Inspector space for revisions. Select **Back to shot** for render controls.

The first annotation event in the sequence document links a [review note](agent.md#review-notes) to the revision and author that created it. Later events supply the current text and resolution. The note stays under **Off cut** when its placement or frame disappears. Use the note's History button to inspect the original revision and return to the working cut without writing a new revision. A legacy note without a known revision stays readable.

A [point note](scene.md#point-notes) adds an immutable attachment in `annotation_points` under the creation event ID. This optional table is created in the transaction that saves the first point. Opening existing documents needs no conversion. The ordinary annotation body remains usable by earlier readers. An unreadable point stays off cut with the text available for review.

Use the sequence ID and revision number for permanent references. The version picker and legacy A/B API share a number space across open documents. If two independently edited files use the same save number, the workspace gives the later save a display number. The history list reports both `version` and `document_version`.

## Agent requests

Send one object at a time on the [local socket](agent.md). Use `sequence_id` for history operations. Requests for another sequence prepare that tab in the background. Use `target_sequence` for timeline operations on the working branch, including during a revision preview. Omit it to inspect or edit the visible cut. Editing an older preview creates a branch. A background write advances the working head and leaves the preview and its comparison links in place. The response state always describes the visible player. Read the addressed sequence through `history.list` or `project.list`. A change to a background draft wakes the `edit` watch topic.

```json
{"op":"history","action":"list","sequence_id":"short"}
{"op":"history","action":"get","sequence_id":"short","revision":2}
{"op":"history","action":"diff","sequence_id":"short","revision":4}
{"op":"history","action":"diff","sequence_id":"short","from_revision":1,"revision":4}
{"op":"history","action":"panel","sequence_id":"short","open":true}
{"op":"history","action":"preview","sequence_id":"short","revision":2}
{"op":"history","action":"resume","sequence_id":"short"}
{"op":"history","action":"branch","sequence_id":"short","revision":2,"name":"alternate"}
{"op":"history","action":"checkout","sequence_id":"short","name":"main"}
{"op":"history","action":"restore","sequence_id":"short","revision":2,"if_revision":4}
{"op":"history","action":"discard","sequence_id":"short"}
{"op":"history","action":"verify","sequence_id":"short","mode":"quick"}
{"op":"project","action":"snapshot","name":"Review"}
{"op":"project","action":"preview_snapshot","name":"Review","sequence_id":"short"}
```

To leave a revision preview, use `{"op":"history","action":"resume","sequence_id":"short"}`. This returns to the working cut and its parked playhead without restoring a revision or adding an edit. Use `{"op":"edit","action":"return"}` to exit a timeline A/B comparison. Outside a comparison, that command leaves the sequence for review. If a comparison started from a historical preview, exit the pair first, then resume the working cut.

Use revision numbers from the relevant `list` response. The optional `if_revision` guard checks the branch head before a write. Combine it with `if_timeline` for timeline mutations. A branch request without a revision uses the preview or the current head. Verification runs in the background. Poll `current.verification` in the history list for completion, counts and any error. A successful check includes `relinked` when a recording changed. A `changed` result means a newer scan, relink or revision superseded the result. Repeat the check for the current edit. Select `mode` of `quick` or `full`.

Read `state.edit.displayed_revision` for the visible sequence or `displayed_revision` on an open `project.list` row for a parked tab. The object gives `revision`, `version` and `edit_starts_branch`. The version is null for an unsaved revision, even when `current_version` identifies an earlier save. The object is null outside a single document view. The branch flag describes an edit directly on that preview. An explicit `target_sequence` continues on the working branch. Use its head for `if_revision`.

### Compare stored edits

`history.diff` is read-only. It compares a revision against its recorded parent or an explicit `from_revision` in the same document. It works while a different sequence is open. The response gives `parent`, `from_revision`, `revision`, `actor`, `operation`, `summary`, `same_edit`, `changes` and `groups`. A root with no requested baseline has a shot count and duration, null `same_edit` and no changes. `same_edit` compares stored decisions, ignoring the resume cursor and save number. It says nothing about rendered pixel equality.

Each group has a `kind` and a half-open `lines` range into `changes`. Shot, placement and track groups include an `id`. Transitions identify both `from` and `to`. Read `before_ms` and `after_ms` on the respective output clocks. These are representative points inside each occurrence, usually near the middle. A track uses its first placement in the cut. A join uses its transition midpoint or cut time. Null means there is no matching interval or the setting applies to the entire cut. Use `history.preview` and `seek` to visit a time. Use `history.resume` to return. When the reviewer opens the details, `state.view.revision_details` reports the pair, selected side, focused group index, indicated track, pending status and errors.

Scene camera, primary pose, placement pose and placement time keys get one group for each changed control time. Changes to several fields at the same key share a group. A placement can have several groups with the same `id`, including one for ordinary properties. Moving a placement alone leaves its local keys intact.

- `key.curve` is `camera`, `pose` or `time`. `key.local_ms` is relative to the placement start for layer keys. Camera and primary keys use the output clock.
- `key.before_key_ms` and `key.after_key_ms` are the exact stored control positions on the two output clocks. Null means that side had no stored key there. For a newly inserted key, compare against the interpolated value on the original curve.
- Camera and pose keys report `key.fields` with `field`, `before` and `after` for each changed value. Field names follow [scene adjustments](scene.md#adjust-a-pose-or-camera). An inserted or removed key can have an empty list if the value at that instant stayed the same. For playback keys read `key.before_source_ms` and `key.after_source_ms`.
- Use group `before_ms` and `after_ms` to inspect the pictures. These point to the matching instant on each side, including an unkeyed side. A key exactly at the out point links to the last visible millisecond. Later controls have no jump time on that side.

A history list includes parent and restore references, author category, operation, version numbers, branches, note events and completed renders. Each completed render has an `output_id` within its sequence. Use [render history](render-engine.md#revisit-an-earlier-render) for paged results, local file checks and input previews. `get` returns an edit in the same portable handoff shape as `edit.export`. The project snapshot operation records the current heads, including drafts. Previewing a snapshot selects one sequence without moving the other heads.
