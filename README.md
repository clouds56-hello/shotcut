# Clip Review

Clip Review lets an editing agent assemble a rough cut while a reviewer watches the same timeline in a native macOS window. The viewer uses [Zed GPUI](https://github.com/zed-industries/gpui) with AVFoundation and a Metal compositor.

Every sequence has a [16:9 scene](docs/scene.md). The primary edit supplies timing and audio. Add independently timed clips, pinned sequences, animated artwork, transparent image sequences, lights and titles. Use the layers button to see how these inputs combine in Program.

Use [Motion review](docs/mesh.md) to inspect animated layers next to the original recording or the same composition without mesh deformation. Open a study with `--mesh` or press **Shift-Y** in a project with an attached study.

## Control the viewer from code

The [local JSON API](docs/agent.md) accepts complete shot lists, transport and cut commands, review notes, music settings and version operations. Commands change the running viewer directly. The agent can read the same playhead, decisions and annotations as the reviewer. Start with the [Bun example](examples/rough-cut.ts) to assemble a draft from three picks. Use [watch](docs/agent.md#watch-the-open-viewer) to follow changes in the open window, including feedback from the reviewer. See [saved edits](docs/agent-edits.md) and [music](docs/agent-music.md) for detailed commands.

An agent can [preview a batch of trims](docs/agent.md#trim-an-active-sequence) with `dry_run`, then apply the batch as one undoable change. Passing the current `timeline_id` as `if_timeline` protects a write if someone has changed the shot order or timing in the meantime.

For [automated checks](docs/agent.md#test-the-native-workflow), run the viewer with `--offscreen` and a private `--agent-socket` on a disposable project. Tests can inspect the native scene without taking focus or opening a second window on the desktop.

## Open a project

Use a [sequence workspace](docs/sequence-files.md) to keep each timeline, its drafts, branches, saved versions, notes and audio in one local `.cut` file. A small `.cutproj` joins those files to a shared library. To migrate an existing project, choose a new output directory.

```sh
cargo run -- migrate --project ./local/project.json --output ./local/cuts
cargo run -- --project ./local/cuts/project.cutproj
```

Open **History** beside the sequence tabs to preview an earlier cut, return to the current draft, start a branch or restore an edit. The [history API](docs/sequence-files.md#agent-requests) supports the same operations on a background sequence.

### Browse files and clips

**Files** lists the recordings in the media folder, including movies without any clip metadata. **Clips** lists the saved source ranges with their ratings, flags and notes. Both views share the same player with the sequence tabs. When the clip folder is empty, opening a media folder starts in Files.

- When macOS cannot play a transparent movie, opening it can take a moment. **Proxy** marks a local viewing copy with a checkerboard behind the artwork. Files, Clips and the source monitor share it. You can still mark ranges on the original recording clock. Program and exports read the original transparent pixels.
- In **Files**, choose **Has clips** to see recordings with saved ranges, **No clips** to find untouched recordings or **Marked** to revisit your In and Out points. Use **⌘F** to search filenames and **⌘R** to rescan the media folder.
- Choose **Has clips** and **Unused** together to find recordings you have already reviewed but have yet to use in any working timeline. Click the active usage filter again to clear it. The crossed-out filter icon clears the filename search and both filters. Filtering leaves the loaded frame and marks in place.
- Click a column heading in list view to sort recordings. Click again to reverse the order. The sort icon offers the same choices in both layouts, even when the pane is too narrow for every column. Choose **Created UTC** for the timestamp embedded in each recording or **Filename time** for the literal date and time in camera filenames. The latter is useful when cameras store different UTC offsets. Compare both values in the File Inspector. Files without a usable value appear last.
- Changing the sort shows the first results and leaves the current file, playhead and marks alone. Click the locator beside the file number under the viewer to return to the loaded recording. If filters hide that file, the locator clears them. The list, grid, previous and next controls and File Tape all follow the chosen order.
- In **Files**, press **T** or click the tape icon in the top toolbar to browse the filtered recordings as one **File Tape**. Try **No clips** to review untouched footage. The upper strip covers whole recordings, including in **Marked**. The lower strip, Inspector and In and Out points stay with the loaded file. Move over the upper strip while paused to skim, then click to open that frame.
- To find a short file on a long tape, click the small filmstrip beside its filename in the list or grid. This frames that file on the upper strip without changing the loaded recording. Pinch or **⌥** scroll there to zoom and drag the overview handle to pan. Click the upper scale to frame the loaded file or the fit icon to see the full tape.
- Play or shuttle across file boundaries. Arrow keys step across the cut. **Home** and **End** go to the tape edges. A filter change keeps the paused frame. If it falls outside the results, play starts from the first playable file and reverse starts from the last. Unreadable files are counted as skipped. Press **T** again for single-file playback.
- Click the filmstrip with the clip count beside the file search to review the matching recordings as one **Source Tape**. The same control in **File Inspector** opens just the current recording's saved clips and keeps the current frame if a clip contains it. Press **Space** to play across the clips.
- The **Clips** header shows the recordings and clip count for this review. Search, quality, usage and flags narrow that group. Clear the filters to see the whole group again. Click **×** in the header to restore the previous Clips filters, selection and playhead. Flags you set during the review stay with the clips.
- The blue number on a recording counts shots across all working timelines. The blue line at the top of a thumbnail shows the parts those shots keep. Overlapping shots each count once. A clip thumbnail shows uses of that clip alone. In a standalone folder, the icon without a number indicates a saved `used_in` label.
- Switch between the list and thumbnail grid with **V**. In **All** and **No clips**, move across a thumbnail to skim the entire recording. When paused, the viewer shows the sampled image and source time. Moving away restores the loaded frame. During playback, only the thumbnail changes. Press **S** to toggle skimming in both Files and Clips.
- To see a face or action more clearly, drag the thumbnail slider right or click **+**. To compare more takes, drag left or click **−**. Double-click the slider to restore automatic sizing. Files and the sequence Media Pool keep their own grid settings for the window. Zooming keeps the selected tile in view if it was visible, or follows the first visible tile after you scroll away.
- With skimming enabled, click a loaded thumbnail to open that moment. Click the filename to start at the beginning of the recording or the marked range in **Marked**. Teal bars under the filmstrip show the saved clip ranges. Click or drag to seek anywhere in the recording. The **File Inspector** follows the playhead. Click the arrow beside a clip to frame it and seek to its start in the full file. Click the clip itself to open it in **Clips**, keeping the current frame if it falls inside its range.
- To find an action in a full recording, choose **Markers** in **File Inspector**. Click a description or press **Shift-Up** or **Shift-Down** to step through annotations in recording order. The player pauses at the original time and preserves your In and Out. The brackets beside a ranged marker set both marks and jump to its start. Navigation stays in this file, even in File Tape.
- Use **Find markers** to search the action text or clip ID. Press **Enter** for the first match or **Esc** to clear the field. The arrows step through matches while the list is visible. Hide the Inspector to step through all markers. The query follows you to the next recording. The file list and its search stay independent.
- On short screens, hover over the file size in the Inspector to see the full filename and available recording dates.
- Amber bookmarks on the recording ruler show those same actions. A line indicates a range. Click to pause, Shift-click to open the matching row, or click a bookmark with a plus repeatedly to cycle through its group. Zoom in to separate nearby moments. The bookmark button beside the zoom controls hides the ruler markers independently of the notes on the picture.
- Press **I** and **O** in Files or Clips to select a range. Drag either teal handle on the filmstrip to adjust one end and preview the frame that stays in the selection. **Esc** during a drag restores both the range and the previous playhead. The waveform below the handles stays available for scrubbing.
- **Shift-I** and **Shift-O** jump to the first and last included frames. Press **/** to play the range, **⌘L** to loop, **⌘C** to copy its reference and **⌥X** to clear it. Files remembers a separate temporary range for each recording in the window. The saved clips and their ratings stay unchanged.
- In **Files** and **Clips**, press **Enter** or click the time above the picture to pause and jump to a recording timestamp. Paste `02:02.307` or type `202307`. Digits fill from the right in milliseconds. Use `+500` for half a second later or `-1.5` for a second and a half earlier. The viewer shows the destination before you press Enter. Red indicates an invalid time and shows the available range. Press Esc to cancel. With the field focused, use ⌘C to copy the time or ⌘V to replace it.
- In **Files**, choose **Marked** to revisit those selections. Each thumbnail shows the middle of the range. Skim it to review just that portion, then open it to access the full recording. The teal badge shows the selection length. The Duration column or dark thumbnail clock shows the file length. Closing the window clears these marks.
- In **Files**, press **W** to see the green audio waveform below the filmstrip. Use **Shift-W** to cycle its height. The waveform and video share the ruler, so a click or drag on either one seeks to the same source position. Zoom in to inspect the leading edge of a sound.
- In Files, **Z** frames a marked range with a little footage on each side. With no marks it frames the matched shot at the playhead, the highlighted saved clip or one second in that order. When clips overlap, **Z** follows the highlighted clip. Click the match label to frame the original match. Use **+** and **−** to change the scale, **⌥Z** for one second and **Shift-Z** to fit the entire file. Press it again to return to the previous zoom. The upper File Tape has its own fit and return button. The lower strip always spans the whole recording. Drag there to travel farther without leaving the close view.
- Pinch or hold **⌥** and scroll over the recording ruler, filmstrip or waveform to zoom around the pointer. Scroll on a magnified strip to look earlier or later while keeping the paused picture. If the playhead moves off the strip, click its arrow beside the zoom controls to bring it back into view.
- In **Clips** or a sequence, press **⌥F** or click the page with the play symbol. Files shows the same frame in the recording, with a little room before and after the matched range. A blue bracket below the filmstrip follows the working shot as it changes. An amber bracket identifies a saved clip or a preview.
- Click the match timecodes to see that range again. Press **Shift-X** or click the brackets beside the timecodes to copy it to source In and Out. The close icon in this group dismisses the match and keeps the marks.
- Reopening **Files** from its tab resumes the previous recording, zoom and playhead. Return to **Clips** to resume the clip selection or click a sequence tab to resume that edit.

### Add photos and music

Open **Images & Audio** with the picture and note icon beside **Clips**. The list includes photos and sound files at the top level of the source folder. Refresh to pick up new files or use the import arrow to select files from other folders. The viewer keeps local copies under the clip folder. Originals stay in place.

On an open timeline, the list takes the place of the Media Pool. The picture or waveform appears on the left and the current edit stays on the right. Drag the timeline to choose a different shot while keeping the same source. Press **Q** or click a viewer to choose which side gets the keyboard. The highlighted header shows the active side. Enlarge the preview with the corner icon. **Esc** closes the browser and restores the video source and its marks. From Files and Clips the browser opens at full size.

- Use **⌘F** for a separate search by filename, media type or origin. Try `audio wav` or `image imported`. Press Enter to finish typing, then use the up and down arrows to preview matching files.
- Click the filmstrip with a plus sign below a photo to add it to **Clips**. Once added, the button changes to a locator. Click it to show the exact clip, even if another picture has the same filename. You can do this before opening a sequence. Refreshing or importing other files keeps the current preview and audio position if the selected file is unchanged.
- Select a photo and set the hold with **−** and **+** in half-second steps. The default is three seconds. Insert it before or after the selected shot. The dock stays open for another placement. New placements use the filename and a number. The **In cut** tab shows the hold for that placement. **Clips** shows the original as a still. Right-click a photo on V1 to find the matching clip, even when two files share a name.
- With the audio viewer active, use Space to listen. Click or drag the waveform to pause and seek. Left and right move by 100 ms. Hold Shift for 10 ms steps.
- To put a beat on a cut, pause on the beat, then click the cut on the timeline. The alignment button shows the resulting A2 start. Click it to place the music. A negative time skips the beginning of the song. The note with a plus sign starts the song at zero instead. Adding a new track or replacing it with a different file starts at 25% volume. Adjust the mix on the timeline.
- Select the audio file already on A2 to see the source interval used in the edit. A teal bar marks that interval, with a small triangle for the timeline playhead. The red line is the independent audition position. To use **Move A2**, put the audition cursor inside the retained selection. The button aligns the two positions and keeps the mix, trim and fades. The reset arrow in this viewer places the retained start at zero.
- On the timeline, drag the purple **A2** name strip to move music. Grab a gold triangle to bring that hit to a cut. The waveform below is still a seek control. Drag the lower grips to trim either end. Drag the small teal squares to [fade the music](#check-cuts-against-music). Open the curve icon beside the hit controls to edit the music level over time.
- Use the export arrow under **Render** in the Inspector to write the whole cut as a 16:9 MP4 with sound. The default output is 1920 × 1080 at 30 fps. See [rendering](docs/render-engine.md#render-a-range-or-the-full-sequence) for output location, software requirements and resolution options.

The [media commands](docs/agent.md#photos-and-audio) support these actions from code. Photos require FFmpeg with libx264. Supported inputs include JPEG, PNG, WebP, HEIC, HEIF, TIFF, BMP, WAV, MP3, M4A, AAC, AIFF, CAF and FLAC, subject to the installed macOS decoders. Choose up to 100 files per import, each up to 512 MiB.

### Save a clip from Files

1. Mark the action with **I** and **O** and press **⌥B** or click the filmstrip with a plus. **New Clip** opens in the Inspector. Click either thumbnail to inspect the first or last included frame. The panel keeps the range you started with, even if you switch tabs or change the marks.
2. Describe the action, choose an image quality score from 1 to 5 and explain the rating. Press **⌘Enter** to save or **Esc** to cancel. Each save adds one JSON file to the clip folder and updates **Clips** immediately. The movie and sequence stay unchanged.
3. Mark the next action to save another clip from the same recording. If the marks already match a saved clip, **⌥B** opens it in **Clips**. To refine a saved range, press **X** on a highlighted clip in Files or click the brackets beside any row. Adjust either edge and save a new clip. Both versions remain available.

The [files API](docs/agent.md#browse-source-files) can [save a clip in the background](docs/agent.md#save-a-source-range) while you watch a sequence.

### Review a sequence

In a project with multiple timelines, click the list icon beside **Clips** to see each timeline's name, shot count, last playhead and duration. A check marks the current timeline. Use the arrows or Home and End to browse, Enter to switch and Escape to cancel. Browsing the list leaves playback alone.

Press **Control-Tab** or **Control-Shift-Tab** to cycle forward or back in project order. From Files or Clips these shortcuts open the first or last timeline. The tab bar scrolls to show the timeline you open. You can still scroll it by hand during playback.

In **Files**, open the **Shots** tab in the File Inspector to see every use of the recording across the working timelines. Teal bars below the filmstrip show the saved ranges. Blue lines on the filmstrip show what survived the trims. Click either colored count to open its list.

- Click a blue shot count on a recording thumbnail to open **Shots**. On the loaded recording this keeps the playhead and zoom. A different recording opens on its earliest used source frame.
- In **Shots**, click the page with a play symbol on the left of a row to inspect the retained section in the original recording. This seeks to the start of the shot and frames it with room on both sides. Your manual In and Out points stay in place. Click the shot name to go to the timeline.
- Press **Shift-F** in Files to open the one shot that uses the current frame. If several shots use it, the Inspector highlights them all. If the recording has shots elsewhere, the list lets you choose one.
- Click a shot to return to the same frame in the working cut. If the frame falls outside that shot, the viewer goes to its first frame. The list follows background edits while you stay in Files.

Each named sequence has its own ordered shots, playhead and saved versions. Press **Shift-F** to match the current shot to its frame in **Clips**. Blue lines above the source filmstrip show which intervals appear in working sequences. The teal In/Out range stays independent. Use the arrow beside a placement in the Inspector to return to that frame in the cut, or to the shot start when the frame falls outside the trim. **Show export** reveals the existing render in Finder. The live timeline reads source files and applies the saved shot effects. To reproduce a previously rendered crop or grade, import the corresponding edit decisions.

### Review a timeline range

Press **I** where the action starts and **O** on the last frame you want to see. The amber range can span several shots. The ruler dims the footage outside it and the overview keeps the whole range visible when you zoom in.

- Press **X** to mark the V1 block under the playhead. A fixed transition uses the cyan cut line as the boundary. A plain overlap uses its midpoint.
- Drag either amber handle to adjust the range. Escape cancels the drag. Shift-click an In or Out button to jump there, or Option-click it to clear that edge.
- Click the amber duration or press **Z** to zoom to the range. **Shift-Z** returns to the full timeline.
- Press **/** to watch once and stop on the last included picture. **⌘L** starts or stops a loop. **Option-/** previews the area around the playhead without changing the marks.
- Press **Option-X** to clear both marks. A single mark extends to the opposite end of the timeline unless a [preview mark](#preview-a-three-point-edit) supplies the other edge.

Every open timeline has its own temporary marks. The two A/B versions keep independent ranges. Source marks stay separate. Setting a range leaves edits, saved versions and exports unchanged.

### Legacy projects

Run `cargo run -- --project ./local/project.json` on macOS. The manifest owns the source and clip directories. Relative paths resolve from the manifest directory. For example, place this manifest in `local/project.json` with one shot list in `local/sequences/short.json`.

```json
{
  "schema_version": 1,
  "name": "Weekend",
  "clips_dir": "clips",
  "source_dir": "media",
  "default_sequence_id": "short",
  "sequences": [
    {
      "sequence_id": "short",
      "name": "Short cut",
      "file": "sequences/short.json",
      "music": "audio/score.wav",
      "mix": "audio/mix.wav",
      "export": "exports/short.mp4"
    }
  ]
}
```

A shot's `clip_id` refers to the `segment_id` in an existing clip JSON. Give every occurrence a stable `shot_id` unique within its sequence. Both times are measured from the beginning of the original recording. The end is exclusive. This shot list uses two different moments from the same clip.

```json
{
  "schema_version": 1,
  "shots": [
    { "shot_id": "arrival", "clip_id": "wide", "start_ms": 1200, "end_ms": 2700 },
    { "shot_id": "return", "clip_id": "wide", "start_ms": 3500, "end_ms": 4800 }
  ]
}
```

Omit `default_sequence_id` to start in the library. The optional `mix` is the finished soundtrack for the original shot list. When a trim, reordered shot, speed curve or overlap breaks that alignment, the viewer returns to camera audio and optional `music`. The optional `export` stays outside the library. **Save version** records an edit without overwriting the shot list or export. Selecting a sequence resumes its open draft or loads its latest saved version. The [project API](docs/agent.md#work-in-one-project) also lets an agent open the original, replace a sequence, reload definitions and focus the existing window.

You can browse **Files** or **Clips**, choose **Match source** or watch another sequence while an agent edits. A dot beside a sequence marks unsaved changes. Switching tabs pauses that sequence and keeps its playhead, shot history, effects, music and pending cut adjustments in memory. Reopen the tab to see the latest changes. Save the drafts you want to keep before reloading or closing the project. Switching tabs never creates a saved version.

Each timeline remembers **Program**, **Source** or **Framing** and the selected transition input. In the timeline menu, an eye marks Source and a crop icon marks Framing. Hover over a tab to check its timecode and monitor mode. Holding **B** to peek at the original leaves the saved mode alone.

Agents can [edit a named sequence in the background](docs/agent.md#edit-while-the-reviewer-browses) without moving the viewer. The same player shows the changes when the reviewer returns.

Keep local projects, including clip JSON, manifests, shot lists and media, under the ignored `local/` directory.

## Run locally

Install Rust and Xcode with the Metal toolchain. Make `ffmpeg` and `ffprobe` available on the viewer process’s `PATH` for framing, processed playback and rendering. Start the app with Cargo.

```sh
cargo run -- --clips-dir ./clips --source-dir ./media
```

Both directory flags are optional. The clip directory defaults to `./clips`. Choose the source folder in the app if you omit `--source-dir`.

On macOS, run `./tools/install-macos.sh` to build the optimized release binary and install `local/Clip Review.app`. This copy survives Cargo cache cleanup and stays independent of test builds. The installer leaves a running session alone. It also creates a compatibility link under `target/debug` if that path is free. Use the stable path for new launchers.

The installer signs the assembled app locally and verifies it before and after publishing. Signing changes the embedded executable. To identify the input build, compare the recorded SHA-256 with Cargo's release binary immediately after installing.

```sh
codesign --verify --strict "local/Clip Review.app"
plutil -extract ClipReviewBuildSHA256 raw -o - "local/Clip Review.app/Contents/Info.plist"
shasum -a 256 target/release/clip-review
```

To reopen a project without taking keyboard focus, run the installed executable with its original launch options.

```sh
"./local/Clip Review.app/Contents/MacOS/clip-review" --project ./local/review/project.cutproj --resume --no-activate
```

Pass `--no-activate` to reopen a visible editor without requesting keyboard focus or activating the app. This is useful when refreshing the working build. Automated tests use `--offscreen` and a private agent socket to keep their windows hidden.

Pass `--music ./music.wav` to open Source Tape with a local reference track. You can also select a track in the app.

Pass `--resume` to reopen the last active tab or saved A/B comparison, paused. Files remembers its recording, Clips remembers its selection, position and monitor mode, and each sequence remembers its own output time and monitor mode. The last view takes precedence over `default_sequence_id` for the same project. Changing the manifest path or opening a legacy session uses the project default. If a saved recording or sequence disappears, the viewer falls back to Clips.

Clip Review stores this context in `.clip-review/session.json` in the launch clip folder. It also remembers window bounds, panel visibility and widths, the Files and timeline Inspector tabs, grid preferences, selected and reference versions, and the tape, filmstrip, waveform and track display settings. Reopening a timeline always uses its current working head. A history preview keeps the working edit's playhead, and Play Around keeps its return frame. The side-by-side source viewer keeps its recording, position, marks, visibility, keyboard target and mute setting. Search, filters, other temporary marks and zoom reset on launch.

Changing clip folders resets the search and filters. The window remembers each folder's layout and playhead until it closes. To save another folder's session across launches, start with that folder as `--clips-dir` and pass `--resume`.

## Inspect a sequence

Open a sequence to see the Media Pool, the timeline viewer, the Inspector and the timeline. The version beside the panel controls belongs to the open sequence. An asterisk marks unsaved changes. Switch Media Pool tabs without moving the playhead. These click actions apply with the source viewer closed.

| Tab | One item represents | Open an item |
| --- | --- | --- |
| **Program** (screen with a play symbol) | One composited picture per shot. A layer search follows the matching frame. | Seek to the pictured time in Program. Shift-click a single layer match to inspect it. Option-click to load the corresponding V1 frame in Source. |
| **In cut** or **V1** | The original input for a placement in timeline order. Repeated uses appear separately. | Seek to that shot. |
| **Layers** | One placement above V1, including hidden inputs. | Inspect the layer. Option-click to seek to its poster when available. |
| **Clips** | A saved range within a recording. Each clip appears once. | Review the saved range on the Clips page. |
| **Files** | A complete recording, including files with no saved clips. | Review the whole file on the Files page. The current recording opens at the matching frame. |

Use **Program** to find a shot by its finished appearance, especially when V1 is a background plate. The thumbnails include camera moves, color, speed changes, transitions and upper layers. Temporary visibility and solo switches stay in the viewer. Search by shot, source, sample time or a layer's name and ID.

For a short title, try a track and a number together, such as **V3 12**. A track badge identifies the matching input on each thumbnail. Search covers the whole interval where each shot leads the edit. It keeps the midpoint when it matches and otherwise shows a frame inside the match. In an open Layers inspector a click follows a single matching input. Shift-click opens the inspector as well. During A/B the pool follows the selected picture and its revision.

Hover a narrow V1 cell to compare its source and the edited picture side by side when the shot has visual changes.

Click a recording's **clip count** in the grid or list to see just those clips in source order. The sequence stays open. Search within that recording or click the × beside its name to remove the filter. **Match source** takes the current frame back to **Clips**.

Click **SRC** above the viewer (**Timeline source** in dual mode) or press **Option-Shift-F** to find the current clip among other clips from its recording. Shift-click that readout to locate the whole recording in the Media Pool. During a dissolve, Shift-click **A** or **B** to find either source without changing the blend. The button beside the filename switches between the recording and its clips. The back arrow restores the previous search, list and scroll position, even after several finds.

Right-click any shot on **V1** to find its clip or recording while the playhead stays put. The menu identifies the shot and source clip. Use the arrow keys and Enter to choose, or press Escape to dismiss. The first click outside the menu closes it without acting on the controls underneath.

Move across a source thumbnail in the Media Pool to preview the original picture. **Files** spans the recording, **Clips** spans the saved range and **In cut** follows the shot's speed curve and holds. During a dissolve you see the chosen input. The top clock shows source time. **In cut** also shows sequence time below the picture.

Move away or press **Escape** to see the edit again. The playhead, Inspector and marks stay in place. During playback only the thumbnail changes. **Shift-click** the picture to open that position in Files or Clips, or seek to that instant in the shot. Press **S** or use the skim button beside search to turn previews on or off.

### Source and timeline viewers

Press **D** on a timeline to see the original on the left and your cut on the right. The first time, Source opens at the matching frame or the current thumbnail preview. **Shift-D** matches the frame under the timeline playhead again, including the selected input of a dissolve.

- **Option-click** a Media Pool thumbnail to load that instant in Source. With both viewers open, a regular click in **Clips** or **Files** also loads the source. **In cut** still seeks the timeline. Skimming changes only the left picture while both viewers are paused.
- Press **Q** or click a viewer title to choose which side gets the keyboard. The highlighted title and underline identify the active side. Wider panes also show a keyboard icon. Clicking a playback control or dragging a ruler selects that side. Clicking the timeline selects the right viewer.
- Click **Fit** or the current magnification in either title bar to open that viewer’s tools. You can zoom in on a detail in Source while leaving the whole edit visible in Timeline. **Q** moves the tools to the other picture. **Command-0** fits the active picture. [Check the framing](#check-the-framing) for guide and marker shortcuts.
- Pause Source to see where that frame appears in the open edit. Blue bars under Source show the parts of the recording used in the cut. Teal ticks under Timeline locate the paused frame. Click the match icon in the Source header or press **Option-D** to jump there. If several shots use the frame, choose by shot name and time with the arrow keys and **Enter**. **Esc** cancels. The icon dims when there is no match.
- To reuse the cut's exact source range, click the range icon beside the transport in Source or press **Shift-X** with Source active. If the frame appears more than once, choose the range you want. This sets Source In and Out within the loaded clip and leaves both pictures in place. Press **/** to watch the selection.
- Click either clock or press **Enter** in the active viewer. In **Source**, type `-500` to go back half a second in the recording. In **Timeline**, type `+1` to advance one output frame. Check the destination on that picture, then press **Enter** to jump or **Esc** to cancel. Clicking the other clock cancels the unfinished entry. **Timeline source** above the pair shows the original timestamp used by the cut.
- The middle three buttons under either viewer play backward, stop and play forward. The lit arrow shows the direction. Click that arrow again for 2× or 4×. The outer buttons in Source go to the start and end of the loaded clip or recording. In Timeline they pause at the previous and next V1 edit. Narrow viewers keep the frame steps on the keyboard.
- Drag the ridged **Jog** control to the left of the playback buttons for fine adjustments. Each four points of horizontal movement advances or backs up one frame. The overlay shows the offset and destination. Return to the starting position or press **Esc** to restore the exact time where you pressed. Release to stay paused on the new picture. A timeline uses output frames, even across a cut. Source uses the recording's sample times.
- Drag a solid grip on the small ruler under either picture to move In or Out. Source follows the recording's frames. Timeline follows the output grid and the magnet. Hold Option for an unsnapped timeline adjustment. Both mini rulers keep their full scale when you zoom the timeline. Click a grip to inspect its picture. Escape restores the marks and playhead from before the drag.
- The two buttons after the Source transport play the marked range once or loop it. Click the highlighted loop button again to stop. On narrow displays, the In and Out buttons sit at opposite ends of the Source ruler.
- **Space**, **J/K/L**, **Left/Right**, **Home/End** and the mark shortcuts follow the active viewer. Use **I** and **O** to select the action, **/** to play it once and **Command-L** to loop. The other playhead and marks stay in place. When both pictures play, you hear the timeline. Source respects master mute and has its own mute button.
- In Source, **X** selects the whole loaded clip or recording. **Shift-I** and **Shift-O** jump to the first and last selected frames. Use **Option-I**, **Option-O** or **Option-X** to clear either or both marks. Click the copy icon in the Source header or press **Command-C** to copy the [source times for the agent](docs/agent.md#use-the-source-viewer-alongside-the-timeline). Loading a different source clears the range.
- Press **D** to hide Source and keep the frame, marks and keyboard target for next time. **Shift-Q** compares both frames at the nearest cut. **Shift-V** compares versions. Returning from either comparison restores Source paused.

### Read and match viewer durations

Both viewer headers show duration in milliseconds alongside the display of the current position. On narrow panes the duration sits below the position. A stopwatch gives the full length of the loaded item or timeline. Brackets indicate the marked range, blue in Source and amber in Timeline. A single mark extends to the opposite boundary unless a [three-point preview](#preview-a-three-point-edit) supplies the missing edge.

When both viewers have explicit In and Out points, pause to compare their lengths. If the durations differ, each picture shows the difference. For example, **−0.732 s** marks the shorter range and **+0.732 s** the longer one. Use the bracket on the left of either value to move that viewer’s In, or the one on the right to move its Out. Hover to check the proposed times. A dim bracket means there is insufficient room on that side.

Only the chosen mark moves. The other three marks, both playheads, playback speed and edit stay unchanged. Toggle the four-corner icon beside the Timeline speaker to hide these controls. [Agent duration commands](docs/agent.md#compare-and-match-viewer-durations) expose the same values and operations.

### Preview a three-point edit

Mark a two-second section on the timeline. Press **Q** to switch to Source and set **I** on the first frame you want. A hollow Out handle shows where the two seconds would end. You can also start with an Out point, or mark both ends in Source and just one on the timeline.

- Click the hollow handle or press **Shift-I** or **Shift-O** to inspect the first or last included frame. **/** plays the preview. Loop, timeline zoom and copying the source range also use the highlighted interval.
- Drag the hollow handle to move the matching edge in the other viewer. Both durations update as you drag. Release to apply or press **Esc** to cancel. Hold **Option** to bypass timeline snapping.
- While paused, click the checkmark to set the missing point. If the interval runs past the media boundary, the viewer shows the missing time. Click the fit icon to shorten the other selection, then check the result before setting the fourth point.
- The four-corner icon beside the Timeline speaker toggles preview marks. When hidden, a single mark extends to the media boundary for playback and copying. The jump shortcuts can still find the implied point.

These controls change the selection only. They leave the edit and its history intact.

### Follow a shot outside the camera

Use the three controls at the upper left of the sequence viewer. Play, pause and seek work in all three views.

- **Camera** shows the finished frame.
- **Canvas** shows the area around the teal frame. A single cropped recording shows the source beyond the crop, including the roll angle. In a spatial scene you can see surfaces extending beyond the picture. Drag to pan.
- **Scene** shows the camera, its field of view and the layers it sees. Drag to orbit, Shift-drag to pan and scroll or pinch to zoom. The layers button separates screen graphics for inspection. World layers keep their actual depth. Option-click to select a layer, then repeat to cycle through overlapping bounds.

Drag the Camera inset to move it or click it to return to the finished frame. Use ⇧G for observer tools, shot framing guides and viewing angles, ⌥G for guides and ⌘0 to reset your position. These are local preferences for the sequence. They leave drafts, revisions and exports unchanged.

The controls at the left of the timeline switch between **Tracks**, **Shots** and **Shot detail**. Scroll through the shot cards, click to jump or double-click to see one shot's source, layers, keys and audio on a local ruler. Playback continues into the next shot. Click the loop icon beside the shot number to replay just that shot. Use the input count to open its source list alongside the picture. A layer spanning more than one shot retains its timing. The [agent controls](docs/agent.md#inspect-the-sequence-from-outside-the-camera) follow the same sequence clock.

### Inspect the timeline

- Switch between thumbnails and list view in **Media Pool**. Press ⌘F to search for a shot ID, filename or clip metadata. Escape clears the pool search. Filtering leaves the edit, playhead and clip filters intact.
- The third Media Pool icon opens the **Edit Index**. Each placement and each transition has a numbered row. The curve symbol marks a speed change or hold. Search by shot, file or transition name, or choose **Transitions** to isolate overlaps. Click a row to see the shot on its own or pause midway through the transition. Widen the panel for record out, duration and source times. Hover for the full timing.
- Choose **Reused** in the Edit Index to spot the same footage in different shots. Thin bars along the top of **V1** mark only the overlapping part of the original recording. Match the color and range number (R1, R2, …) across rows. Click a row to pause at that use. To compare the same moment in another shot, click the match button beside **Reused** in the column header. It cycles through the shots that contain the current source time. The overlapping frames icon beside **V1** opens this list without moving the playhead. Toggle the bars in **Timeline View Options**. Still images and separate recordings are excluded.
- Choose **Markers** in the Edit Index to find a clip's time points in the cut. Search the description, shot, clip ID or filename. Each use of the same moment gets its own row. Trimming hides unused points and shortens ranges to the retained footage. Click a row to pause on its frame, even on the less visible side of a dissolve. Use the marker arrows or ⇧↑ and ⇧↓ to visit matches in timeline order. With the marker list hidden, those shortcuts visit all clip markers in the sequence.
- Press **↑** or **↓** to pause on the previous or next V1 boundary. From inside a shot, ↑ returns to its start. Press it again to cross to the preceding shot. The beginning and end of the timeline count as boundaries. For an aligned transition, the playhead lands on the original edit even if the other shot still dominates the picture. A plain overlap uses its midpoint.
- When paused exactly at a cut, teal brackets mark the two sides on V1 if there is room. The cut preview button shows the outgoing and incoming shot numbers. Click it or press **C** to play across the cut. The small arrows beside that button preview neighboring cuts with **Shift-Left** and **Shift-Right**.
- The timeline clock displays the output frame in HH:MM:SS:FF at 30 fps. Click it and type 123 to jump to 00:00:01:23 with Enter. Use +1 or -1 to move one output frame. Escape cancels entry. **SRC** or **Timeline source** shows the original frame's timestamp in milliseconds. Hover over it for the full recording name and shot settings. The teal crop icon shows camera zoom, and the blue speedometer shows the retimed rate or **Freeze**. Click a value to inspect Camera or Speed without moving the playhead. Source hides camera zoom. Narrow viewers keep the clock visible and prioritize zoom in Framing and speed in Program.
- Click a section name in **Inspector** to see its parameters. Scroll the key list to browse times and values without moving the picture. Click a row to pause on that key. An amber diamond marks the exact key at the playhead. Between keys, teal highlights the most recent one. If a dissolve would show the other shot’s settings, the viewer locks onto the input that owns the key. Click **Program** to return to the blend. The diamond arrows jump to the preceding or following key in that section. In short windows the keys appear above the values. Scroll outside the key list to see Changes and Render.
- A teal dot means the adjustment is active at this frame. Blue means configured but neutral here. An empty circle means no adjustment. Click an adjustment's dot to bypass it, then click the amber dot to restore it. A transition indicator reports the overlap and has no bypass switch.
- **Changes** separates this session's undo steps from the sequence's stored revisions. Click a revision to preview it. **Return to head** resumes the working cut at its previous playhead and zoom. Editing an older revision starts a branch. You and the agent share one undo history for picture and music. In Compare, Shift-H also restores the most recent hit alignment at that cut.
- In a short window, click the history icon at the bottom of the Inspector to open **Changes**. Hover for the version and any soundtrack change. The three buttons on the right save a frame, render the shot and export the sequence. When a render finishes, the folder icon reveals its file. The edit status stays visible.
- **V1 Video**, linked **A1 Source** audio, **Camera**, **Speed** and **A2 Music** share one output clock. Use **Curves** to fold both motion lanes. Click a track label to inspect the shot, clip audio, camera or speed, or to toggle music hits. The speed curve shows playback rate with a lower plateau for a freeze. Use the faders beside A1 to [adjust one shot's sound](#adjust-the-sound-of-one-shot). Open the [Mixer](#balance-the-sequence) from the three faders beside Timeline Options to hear how the tracks fit together.
- Hover over a **Camera** or **Speed** diamond to see its key number, time and values. Click it to pause on the key and open its Inspector. Drag across either lane to scrub, including when starting on a diamond. Crowded keys share a marker. Use the arrow buttons beside the track name to step through every distinct key time in the shot without opening the Inspector. **⌥↑** and **⌥↓** follow the most recently selected section. The motion tracks follow the incoming shot from the midpoint of a transition unless you lock a source. V1 keeps the original edit boundary.
- An amber button on **V1** marks a transition. Click it to pause at its midpoint and [edit the transition](#edit-a-transition) in the Inspector. Zoom in to see the exact overlap, name and duration. When several buttons would collide, the current transition takes priority. Every transition stays available in the **Edit Index**.
- Blue bookmarks on **V1** show clip markers. A blue line shows a range. Click to pause on the marker, or Shift-click to also reveal it in the **Edit Index**. A plus means several markers share a button at this zoom. Click repeatedly to cycle through them. On short tracks a transition button can hide the marker beneath it. Use the bookmark beside **Video** to hide or restore markers across sequence tabs. The setting persists with `--resume`.
- The **magnet** beside the Mixer is on by default. Drag the playhead close to a cut, a clip marker, an In or Out point, a visible music hit or a track edge. An amber guide names the target and shows its exact time. The radius is seven pixels, capped at 350 ms. A click keeps the usual ruler or track precision.
- Dragging In or Out can also snap to the playhead. Out remains exclusive and previews the last included picture. V1 and A1 fade handles snap to the playhead. The magnet also controls horizontal moves on A2. Gain and fade curvature keep their own vertical controls.
- Press **Option-N** or click the magnet to change snapping across sequence tabs. The setting persists with `--resume`. Hold **Option** while dragging to move freely for one gesture.
- Drag the timeline zoom slider to change how much time you see. Double-click to fit. On small windows use the magnifying glasses or **+** and **−**. The frame detail icon or **Option-Z** shows one second around the playhead. At high zoom the ruler shows frame numbers. With no snap target, the ruler uses the nearest output frame and the tracks below it retain millisecond precision.
- The slim overview above the tracks shows the full timeline. At full scale it highlights the current shot. Click anywhere to inspect that part of the tape. The first click uses the middle of the zoom slider. Subsequent clicks reuse your last detail scale. Press **⌥Z** to see one second around the playhead. Drag the highlight to pan without moving the playhead. Click the crosshair to center the playhead. It becomes an arrow if the playhead is off screen. The same controls work on Source Tape in Clips and the upper File Tape in Files.
- Press **Y** or click the playhead icon beside the frame rate to keep the red line centered. Scroll to scrub under it, or drag the overview bar to jump across the sequence. Zoom stays centered on the playhead. Press **Y** again to resume free panning or **Shift-Z** to fit the entire tape. The setting follows sequence tabs and persists with `--resume`.
- Press **Shift-Z** or click the fit button to see the entire timeline. The button becomes a magnifier with a return arrow when a previous view is available. Press again to restore that window, including a fixed playhead. If you move the playhead while fitted, the previous scale follows the new position. Each timeline keeps its own zoom during the session.
- Open **Timeline view options** at the left of the timeline toolbar. Use a continuous filmstrip, show the head and tail at each cut, or hide thumbnails for a compact view. The head and tail are sampled on the output frame grid and mapped back to the original media. At a transition, these thumbnails move inward to keep both frames visible. A photo has one thumbnail in either view. If space permits, the time beside it shows the full hold, including any overlap with a dissolve. The source audio lane stays empty under photos. Very narrow video clips show a single thumbnail.
- On V2 and higher, the [filmstrip](docs/scene.md#review-a-frame) shows each input before its placement effects. A checkerboard shows transparency. Click a picture to inspect it or use the split icon beside the input to compare it with Program.
- Drag **Video** or **Audio** to size the tracks. Double-click a slider for automatic sizing. Reset restores both automatic heights and the filmstrip. Escape closes the controls. These settings apply across sequence tabs and leave the cut and mix unchanged.
- **Frame** saves the current view. **Shot** renders the current shot's timeline interval, including overlaps. **Export** renders the full sequence. Both video jobs use Program and the current mix. [Local renders](docs/render-engine.md) have unique filenames. Click the completed filename to reveal it.

Drag the divider beside Media Pool, Inspector or Notes to adjust its width. Double-click to reset that side, or press **Escape** during a drag to cancel. The thumbnail grid adapts to the available width. A preferred column count returns when the panel has room. Narrow windows prioritize the most recently opened side. Notes use the Inspector's space and move below a split viewer when both pictures need the width.

Press **F** for a larger picture. Press it again or Escape to restore the panels. Panel preferences for the sequence and library are independent. See [the local interface](docs/agent.md) to control the same view from code.

## Check the framing

Scroll or pinch over a detail to zoom toward it. Drag with the left or middle mouse button to pan. Use **Escape** during a drag to undo it. A click still plays or pauses. Open the controls with **Shift-G**, the magnifier below a single viewer or the scale in a dual viewer’s title bar. Wide toolbars include **2×**, **4×** and **8×** presets. **Command-0** fits the active picture.

The scale runs from 1× (fit) to 8× the displayed preview. It leaves the camera, timeline zoom, playback position and exported video unchanged. Source and Timeline have independent zoom, pan, guides and marker overlays. Hiding Source with **D** preserves those settings across timeline tabs. A/B versions share one magnification and center for direct comparison. Skims and two-up cut inspection show the full image.

In **Source** or **Program**, open viewer tools to check the rule of thirds, center crosshair, action safe area (5% inset) or title safe area (10% inset). Choose **9:16**, **4:5** or **1:1** to check a centered crop. Click the same ratio to return to the original aspect. **Option-G** hides and restores the selected guides. The first toggle starts with thirds. The guides stay attached to the picture when you pan or zoom. Closing the toolbar leaves them in place.

**Framing** has its own rotating grid. It suspends the fixed guides on that picture. With both viewers open you can keep thirds, safety margins or an aspect guide on the original in Source.

Press **G** or choose **Framing** above the video. The teal rectangle moves with the camera and the darkened area falls outside the shot. Amber marks the approximate subject position when a source guide is available. In the library this shows the clip’s suggestion. In a sequence it shows the actual shot camera. Scrub, play or step through a turn, then switch to **Program** to judge the result. Hold **B** or the eye icon to see the original. From Program the viewer follows the timeline through each transition, switching inputs at the midpoint. Click **A** or **B** in the toolbar to lock one input while inspecting an overlap. Click the same letter again to resume following.

Press **Option-M** or use the bookmark in viewer tools (**Shift-G**) to read a marker on the paused picture. A point appears on its frame and a ranged marker stays visible throughout the retained interval. Clips and Files use the recording's own frames. Files shows the recording marker number. Selecting an overlapping marker shows its own note at that instant. Otherwise the overlay follows the highlighted clip. A sequence uses output timecode and the selected transition input. The overlay shortens in small viewers. Hover over the index row to read the full text. Playback, skimming and comparison hide the overlay. It is off by default and stays out of saved frames and exports.

During a transition, A and B show the original time of each input. The teal line follows the shot being inspected. A filled background marks a locked input. Click the percentage to open **Transition** at the current position. The Edit Index and the Inspector use the first millisecond of the incoming half for the midpoint. A one-millisecond transition opens at its only sample.

An agent can [inspect and apply a camera path](docs/effects.md), [set a speed ramp or transition](docs/timing.md), adjust the [image treatment](docs/compositor.md) and [render frames or video](docs/render-engine.md). These commands operate on the same window and participate in versioning and review.

## Review footage

Hover over a toolbar icon to see its action and keyboard shortcut, when available. A teal background marks an active toggle. Unavailable actions are dimmed.

In a sequence, press **T** or click the bottom-panel icon between the two side-panel controls to give the picture more room. The timeline folds into a bar showing the shot, playhead and full duration. Click or drag on the bar to seek across the entire cut. The Media Pool and Inspector stay available, so you can check a layer with its eye button while watching the larger picture. Press **T** again to restore the tracks at their previous scale. This layout follows the workspace across tabs and relaunches.

Select the text beside a thumbnail in **Media Pool** to open a different clip at its first frame. Filter by usage or image quality and search descriptions, sources, and notes. Click the refresh icon or press Command-R after changing the JSON files. The media pool and inspector can be hidden independently. Narrow windows show one side panel at a time.

Move across a thumbnail to skim a clip. When paused, the viewer temporarily shows the sampled frame, source time, and a nearby marker note or clip description. During playback, only the thumbnail changes. The inspector, timeline, and marks stay on the selected clip. Move away or press Escape to dismiss the preview.

Click the thumbnail to open the clip at the pointer. With **Skim** off, clicking a thumbnail selects a different clip at its start. Skimming is enabled by default.

Switch to **Filmstrip** to compare motion across several clips. Each row shows frames sampled from the full clip. Skim across the whole strip or click at a particular time. Switching layouts keeps the selected clip in view.

The small squares below a filmstrip show marker positions. A line from a square shows the duration of a ranged marker. Hover over either to preview the start and read the note. Click to open it in the viewer and reveal the note in the inspector. Press X to mark the range. Marker clicks work with **Skim** and **Source Tape** off.

The source viewer places the original file timestamp beside the review flags. The sliders icon expands the suggested camera settings and keyframes. The ruler below it measures time from the start of the clip. Drag across the filmstrip to scrub, or click a marker on the ruler or in **Inspector** to pause on that moment. Press Command-C or click the copy icon on the ruler to copy the clip ID, source interval, and selected marker. The folder icon in the inspector reveals the clip file in Finder.

Drag across the green waveform under either filmstrip to locate a sound. The outer shape shows peaks and the brighter center shows root mean square level across all channels of the first enabled audio track. **Silent** means all decoded samples in the clip are zero. **No audio** means there is no enabled audio track.

Press W or use the waveform button beside **Mute** to show or hide waveforms. In the picks preview, the button is beside the tape zoom controls. Shift-click the button or press Shift-W to cycle the green source waveforms through 1×, 2× and 4× height. The purple music waveform keeps its original scale. These controls leave playback volume unchanged.

In Files, the viewer reads the visible part of the recording in sections, starting near the playhead. You can seek or zoom while the rest loads. The percentage indicates how much of the current view has been read. **Silent** applies to the visible interval. In Clips, waveform loading starts with the current clip. A bounded in-memory cache is cleared on refresh or a source folder change. When the tape spans more than 96 visible clips, zoom in to see their waveforms. The lower filmstrip still shows the selected clip.

| Key | Action |
| --- | --- |
| Space or click the viewer | Play, pause, or replay from the in point |
| Option-N | Toggle timeline snapping |
| N / Shift-N | Pause and write a note on the current frame or toggle the Notes panel |
| Enter / Escape | Save a note or cancel writing |
| [ / ] | Jump to the previous or next note |
| T | Show or collapse tracks in a sequence, toggle File Tape in Files or Source Tape in Clips |
| W | Show or hide source and music waveforms |
| Shift-W | Cycle source waveform height |
| M | Choose a music file or toggle the current track |
| Shift-M | Choose a replacement music file |
| H | Show or hide detected music hits and cut timing |
| Shift-H | In Compare, align the nearest hit with the cut or undo that alignment |
| P | Play all picks or return to review |
| Shift-P | Open the selected saved edit or play the active sequence from the beginning |
| Shift-V | Enter or leave A/B at the timeline playhead. In Clips, compare two saved edits |
| D | Show or hide the source viewer. In A/B, switch between side by side and the active picture |
| Shift-D | Match the timeline frame in Source. In A/B, switch between a wipe and side by side |
| Option-D | Locate the paused source frame in the open timeline |
| A / B / Tab | In version comparison, switch to A, switch to B or alternate between versions |
| Shift-A / Shift-B | In version comparison, play A or B from the start |
| Shift-C | Play the cut into the same shot in A and B, or stop both previews |
| S / E | Switch A/B matching mode or continue editing at this frame. Timeline comparisons always return to B |
| Command-S | Save a new version of the preview, including the proposed cut |
| Command-T | Apply the standard dissolve at the nearest edit on V1 |
| Command-C | Copy the source reference or marked range in the library or the active Source viewer, or the proposed cut in Compare |
| Shift-Command-C | Copy the whole preview with source, timeline and music timing |
| C | Play or replay the nearest cut in the picks preview |
| Q | Switch keyboard control between Source and Timeline. With a single viewer, enter or leave cut comparison |
| Shift-Q | Compare the two frames at a cut, including with both viewers open |
| Tab | Switch the active side in Compare |
| Enter | Edit the active viewer time or confirm a jump. In Compare, apply the adjusted cut to the draft without saving a version |
| R | Reset both comparison frames to the cut |
| Shift-Left / Shift-Right | Preview the previous or next cut in the picks preview |
| S | Toggle thumbnail skimming in Files, Clips and sequence Media Pools |
| V | Switch between list and grid in Files, or list and filmstrip in Clips |
| 1 / 2 / 3 | Flag the selected clip as Pick, Maybe, or Reject |
| 0 | Clear the selected clip's flag |
| Shift + 0 / 1 / 2 / 3 | Apply the same action and advance one result |
| Option-Up / Option-Down | In Clips, jump to the previous or next recording. In a sequence, jump to the previous or next key in the selected Inspector section |
| Option-Left / Option-Right | With Timeline active, move the selected shot one place earlier or later |
| Delete / Backspace | With Timeline active, remove the selected shot and close the gap |
| Command-Z / Command-Shift-Z | Undo or redo a picture or music edit in a preview, or a flag in source review |
| Y | Fix or release the playhead in a sequence |
| + / − | Zoom the tape or source recording around the playhead |
| Z / Shift-Z | Frame the current clip or marked range, or switch between the full timeline and the last zoom |
| Option-Z | Show one second around the playhead |
| J / K / L | Play backward, pause, or play forward. Repeat J or L for 2× and 4× |
| Left / Right | Step one frame backward or forward |
| Drag Jog / Esc | Move by frames / restore the starting position during a drag |
| Up / Down | Pause at the previous or next edit on a timeline, or move to the previous or next item in the library |
| Shift-Up / Shift-Down | Jump to the previous or next marker |
| X | Mark the current timeline shot, the full item in Source, the clip under the playhead in Files or the marker range in Clips |
| Shift-X | Set In and Out from a matched shot in Source, or from a matched shot or clip in Files |
| Option-F | Show the same frame and range in the full recording |
| Option-Shift-F | Find the current source in the sequence Media Pool |
| I / O | Mark the start or include the current frame as the last frame |
| Shift-I / Shift-O | Jump to the first or last included frame |
| Option-I / Option-O | Clear In or Out in Timeline or the side-by-side Source viewer |
| / | Play the marked range once. Without marks, play two seconds on either side of the playhead and return. |
| Option-/ | Play around the playhead even with marks. Pause or seek to stay elsewhere. |
| Command-L | Start or stop looping the marked range |
| Option-X | Clear both marks |
| Home | Go to the start of the clip or tape |
| End | Go to the end of the tape |
| Shift-G | Toggle viewer tools |
| Option-G | Show or hide composition guides in Source or Program |
| Command-0 | Fit the picture in the viewer |
| F | Toggle cinema view |
| Shift-F | Match the frame between a project sequence and **Clips**. If multiple shots are possible, choose one in the Inspector. |
| Command-F / Escape | Focus search or return to the viewer |
| Command-R | Reload the clip folder |

Mark a range with the two bracket icons on the filmstrip or press I and O. Press / to audition the selection. Command-C copies the original source timestamps. Manual marks include the entire first and last frames within the clip. A single mark uses the opposite clip boundary. If the marks cross, the newest mark takes precedence. The range is temporary and clears when switching clips or reloading the media.

Markers with an end time have a horizontal line on the ruler. Use the bracketed range icon in the Inspector to use the marker's exact timestamps, even when they fall between frames. Clicking the marker itself only moves the playhead and preserves any existing marks.

Choose **Loop** to repeat the marked action. Space pauses the loop and returns to normal clip playback on the next press. Dragging the playhead, changing the marks, or switching clips also ends the loop.

### Leave frame notes

Press N while reviewing a source, picks or a saved edit. In Compare, Tab selects the outgoing or incoming frame. In A/B, the note belongs to the active version. Enter saves the single line after text composition finishes. Click a gold dot, a timecode or a note to return to its frame. Resolve moves the note to **Done**. Reopen brings it back.

Use the arrows in the Notes header or the bracket keys to move between matching notes. The checkmark resolves a note. In **Done**, the curved arrow reopens it.

Notes follow the original shot and source frame through a reorder. **All versions +N** shows how many more notes can be matched from other versions, picks and source review. The **Off cut** group keeps comments on frames removed from this sequence. Click one of those comments or the history icon on a mapped note to preview its original revision. **Return to r…** brings back the working cut. Imported notes can lack a revision link.

For a [point on a layer](docs/scene.md#point-notes), Option-click the picture in Program and press N. The composer names the input. Use the picker icon next to that name to detach the point and keep a whole-frame note. The ring appears only in the viewer. Click a point note’s track name to inspect its layer at the reviewed frame. The note icon beside the comment returns to the list.

Apply or save an extended cut before annotating a newly included frame. Apply, save or reset a proposed cut before jumping or copying.

**Copy** in Notes shares the open notes in the current filter as JSON. Each entry includes the text, source frame, current placement and original context. Check the text and file names before sharing. Sequence documents store their own note history. Library and legacy notes use individual files under `.clip-review/notes/`. A conflicting edit from another window requires a refresh. Saving a note leaves clip files, review flags and saved versions unchanged.

### Flag a take

Above the source viewer, use the green check for **Pick**, the amber question mark for **Maybe**, or the red cross for **Reject**. Click the active flag again to clear it. Flags record editorial preferences independently of image quality. Rejecting a clip keeps the media and its original JSON intact. Keyboard shortcuts always apply to the selected clip, even while skimming a different thumbnail.

Use the same symbols in the **Flags** row to filter the Media Pool. The counts reflect search, usage and quality across all flag states. Hover to read an exact count above 999. Choose **New** to review unflagged clips. Assigning a flag moves to the next matching result, or the previous one at the end. Choose the green check and press **T** to watch picks in order.

**Any** clears the flag filter. The crossed funnel in the Media Pool header resets the search and all filters. If a flag filter leaves the pool empty, the curved arrow shows clips matching the other filters.

The Media Pool footer shows the number and combined duration of **all picks in the open folder**, even when filters hide them. **Copy** in this footer puts a JSON list on the clipboard in source order. Each entry contains `segment_id`, `source_file`, `start_ms`, and `end_ms` for the full clip. The list also includes `schema_version` and `total_duration_ms`. Use Command-C for a temporary trim. Copying the list is disabled while saving or if a clip or flag could not be read.

Click the play icon beside the picks count or press P to preview all picks in source order from the first frame. This works even when the current search has no results. Space, J/K/L, frame stepping, marker navigation and tape zoom work during the preview. Up and Down change clips at the current play speed. Review flags are read-only during playback in this mode.

To check a transition, use the play icon between the cut arrows or press C. Playback starts up to one second before the nearest join and pauses up to one second after it. The highlighted interval stays within the two adjacent clips. Press C to replay the same cut, even when a short shot ends on the next join. Use the arrows beside **Replay cut** or Shift-Left and Shift-Right to inspect neighboring cuts. Press Space to resume ordinary playback.

In the picks preview, press **Shift-Q** for **Compare**. With a single viewer, **Q** works too. The outgoing pane shows the last displayed frame of the first clip. The incoming pane shows the first frame of the second clip. Each timecode interval is clipped to the playable part of that sample. Click a pane or press Tab to select a side, then use Left and Right to step through the shot. R restores both edge frames. Click the tape to compare its nearest join, or use Shift-Left and Shift-Right to move between cuts. Press **Q** to return to the edit on the incoming frame.

In **Compare**, press C or Space to play the proposed cut. Playback includes the selected outgoing frame through its end and starts the incoming shot at the beginning of its selected frame. Both shots are prepared before playback begins. Each side plays for up to one second, bounded by the clip. The red tick marks the join. Playback returns to the same two frames automatically. Press Space to return early.

Press Enter to keep the adjusted cut in the draft. Compare stays open and both frames become the starting point for further adjustments. You can apply several cuts this way before saving a version. Command-Z undoes the last applied cut in one step. Command-S also accepts a pending adjustment as one undoable change when saving.

The waveforms beneath the two stills meet at the proposed cut. Each pane spans one second. Shorter shots leave space at the outside edges. Shading beside the red line marks the time covered by each still. Click either waveform to select that side. During playback, a white line tracks the playhead across the two source intervals and a red line marks the join.

After moving either frame, press A to play the original cut or B to hear and see the adjusted cut. Press either key during playback to restart with that version. Both versions return to your selected frames. C and Space still play the adjusted cut from **Compare**.

Choose **Copy cut** or press Cmd-C in **Compare** to share the adjusted cut as JSON. The `outgoing` and `incoming` entries include each segment ID, source filename, and the full retained interval in source milliseconds. The start is inclusive and the end is exclusive. The original clips and pick list stay unchanged.

A fresh picks preview returns to review when the final pick finishes playing forward. Named sequences, saved edits and previews with unsaved shot changes stay open at the end. Press Escape or P to leave early. The original clip returns paused with the same marker, In and Out points, filters and tape framing. An unreadable source stops the preview on that clip so you can inspect the error, move to another pick or go back.

Use **Undo** or **Redo** to revisit a decision. The current filters stay in effect. If the affected clip comes back into view, the player returns to it with its previous source time, selected marker, and In and Out points. Editing a flag on the current clip leaves playback alone. Flag history lasts until the clip folder is refreshed, changed, or closed. The flag itself survives a restart.

Each flagged clip has a separate JSON record in `.clip-review/decisions/` under the open clip folder, even without `--resume`. The filename is the SHA-256 digest of the UTF-8 segment ID followed by `.json`. The record includes the ID, source collection, filename, source interval, schema version, and lowercase `decision`. Clearing the flag removes that record. The app checks the clip identity and previous decision before replacing a record. Use **Refresh** to read external changes. An unreadable or mismatched record stays on disk and its clip remains visible under **Any**.

### Reorder or remove shots

In a picks preview or a saved edit, drag the name strip under a shot. The gold line marks the insertion point. Drop on the first half of a shot to insert before it or the second half to insert after it. Hold near either edge to scroll a zoomed tape. Escape or releasing outside the tape cancels the move. Drag the images or waveforms to scrub.

Click a name strip to select a shot, then use Option-Left or Option-Right to move it one place. In **Compare**, Tab selects the side to move. Apply, save or reset any proposed trim first. Moving a shot pauses playback and opens the moved shot in the single viewer. Its trim and source audio travel with it. The music stays at the same timeline offset.

Choose **Remove** or press Delete to take the selected shot out of the sequence. Later shots slide left to close the gap. The highlighted shot becomes the next shot, or the previous one if you removed the last shot. At least one shot must stay on the tape. The original file, clip record and Pick flag stay intact. If the shortened edit no longer overlaps the music, **Outside edit** appears next to the music controls. Reset its start or undo the removal to hear it again.

The timeline toolbar repeats the tab name and keeps the version visible. An amber dot marks unsaved changes. Hover over the title for the sequence ID or the shot name for details that do not fit. Command-Z and Shift-Command-Z undo and redo moves, inserts, removals, trims, effects and soundtrack changes, including across saves and project tab switches. Undo changes the open draft and keeps saved versions intact. Press Command-S to keep the sequence in a new version. If you explicitly exit a preview with unsaved changes, choose **Keep editing**, **Discard & return** or **Save & return**.

### Save and reopen a rough cut

1. Press P to preview your picks. Press Shift-Q to inspect a join and adjust its frames. Choose **Save version** or press Command-S. You can also save from the single viewer.
2. The preview becomes **Edit v1** on the first save. Each save creates another version. The retained intervals, shot order and music travel together. The source clips and pick flags stay unchanged.
3. Apply or save each adjusted join you want to keep before moving to the next. You can shorten a saved shot or extend it back to the original clip boundary. A plays the current cut, B plays the proposed one and R resets the proposal. **Play all** or Shift-P plays from the beginning. A saved edit stays open at the end.
4. Press Escape to return to review. In **Saved edits** at the bottom of the Media Pool, use the arrows to select a version. The open icon or Shift-P opens it paused. Legacy versions can also restore a saved playhead or pair of frames. The latest version is selected on launch. Saving an older version creates a new branch of the edit history.

In a sequence workspace each applied change creates a revision in the sequence document. **Save version** gives the cut a number. The playhead and pending comparison stay local to the window.

Legacy projects and clip folders keep each saved version in its own numbered JSON file under `.clip-review/edits/` in the clip folder. Saving works without `--resume`. Pick changes do not affect an existing edit. If a referenced clip is missing or its source identity or original interval has changed, the viewer reports the problem before loading the sequence. Restore the original clip and refresh to try again.

Legacy version files are local and can include the full path to the music file, its start offset, volume, enabled state and Solo setting. Keep them private. If the file moves, choose a replacement to retain the mix or remove the reference before saving again. Master mute belongs to the viewer. Returning from a reopened version restores the previous review track.

Use **Copy edit** to send a sequence to the editing agent. The clipboard JSON includes the current proposal even before saving. It gives the base version, total duration and ordered shots, each with its segment ID, source filename, source bounds and matching timeline bounds in milliseconds. Ends are exclusive. The music cue includes only the filename, signed start offset, volume percentage, enabled state and Solo setting. Folder paths, notes, flags, ratings and playback position stay in the viewer. Copying leaves every version unchanged.

### Compare the current timeline

Park on a shot and press **Shift-V** or click the split-screen button in the timeline toolbar. **A** on the left is a reference from the same sequence. **B** on the right is the edit at the playhead, including unsaved changes. Both open in Program. Source matching finds the same recording frame even when a trim moved the shot. If it cannot find a unique match, playback starts in Time mode.

With unsaved changes, A defaults to the save you started from. Before the first save it uses the parent revision. On a saved version, A prefers the previous save on the branch.

To check an individual change, click the split-screen button beside a revision in **Inspector → Changes** or the History strip. You can compare two edits even if neither has a version number. For example, preview r12 and click the split-screen button on r11. A shows r11 and B shows r12. Escape takes you back to r12. **Return to head** brings back your working cut.

**Escape** or **Shift-V** brings back your original playhead, marks and monitor view. To move the working playhead to the frame you just found, press **E**. This uses B's time even when A has the sound. Both pictures stay fixed to the edits you opened. If the agent edits your timeline in the background, use Escape to see the updated cut. Opening a comparison creates no save.

### Compare a recut with the original

Open the recut and move to the frame you want to check. In the timeline menu, click the split-screen icon beside the original. A shows that timeline's current revision and B shows the recut. Both start at the same elapsed time, up to the end of the shorter cut. You can drag the wipe divider, switch the active soundtrack or click a layer in the active timeline to jump to its start. The two snapshots stay fixed even when an agent edits a timeline. Escape brings back the working tab.

### Find a change in A/B

When both edits belong to the same sequence, the list icon in the A/B toolbar shows how many shots, layers, transitions and other items changed. Click it to open the full list, even when the Inspector is hidden. A and B timecodes jump to that part of each cut and play the selected side's mix when you resume.

For a shot that appears in only one cut, **By time** shows what plays at that instant in both edits. This switches to elapsed time when the other cut has a frame there. Choose **Source** to resume matching by recording frame.

Use the back arrow in the list to compare frame values. The Inspector names a change at the playhead, including changes to tracks above V1. **Elsewhere** means the affected interval is outside the current pictures. Use the arrows to step through distinct change times. A change to a track can span the playhead even when it is muted, hidden or covered.

### Compare two saved versions

With two or more saved edits, choose the current edit (B) in **Saved edits** and a reference (A) in **Compare with**. Each row identifies its sequence and version. By default, A is the preceding saved version of the same sequence, or the next one for the first version. A dash means there is no other save for this sequence. Use the reference arrows to choose another sequence explicitly. Choose **A/B** or press Shift-V. Both versions and their soundtracks load before the viewer leaves review. Escape cancels loading. The comparison opens paused at the beginning of B.

**Side by side** opens with A on the left and B on the right. Press Space to watch them together. In Program each version uses its own camera moves, grade, transitions and speed curve. The outlined pane supplies the sound. Click the other picture to hear its mix and follow its timeline without exchanging the two pictures. Press D or click the split screen icon to fill the viewer with the active picture. Press it again to see both. Zoom and pan on the active picture to inspect the same region on both sides.

**Image wipe** shows part of each version at full viewer size. To check a change in color or framing, choose **Source** next to **Time**, then press **Shift-D**. Drag the divider across the subject. The two hatched icons choose a vertical or horizontal divider. The arrow button swaps the pictures while keeping the same audio. Click a corner label to follow that version's timeline and mix.

Double-click the divider or click its percentage to return to the center. Escape cancels a drag. **Shift-D** returns to side by side. If there is no matching frame, the viewer shows the two panes with the reason and resumes the wipe at the next match.

The two rows share one time scale. Each shows the playhead position and total duration. Click a shot in either row to pause there. The larger filmstrip, source audio and music waveforms follow the active version. Each version retains its own music offset, level and Solo setting. Master mute applies to both.

- **Time** lines up elapsed time in both edits. Use it to compare pacing across different shots. The shorter edit holds its last frame with an **End** label. Switching to it then pauses at its end.
- **Source** follows the same shot and source time through a reorder, trim or speed change. Use it to compare two treatments of the same image. If the shot is absent, the frame was trimmed out or more than one placement matches, the other pane explains why. Click **Match by time** to see both pictures again. In split view, the two **SRC** clocks show the recording time under each picture's playhead. The two timeline rows still show edit time. When inspecting a dissolve in Source or Framing, lock the incoming or outgoing shot to compare that input against its counterpart. Program keeps each edit's blend.
- Press **S** to switch matching modes. Press **Enter** to type an output time on the active version and **Enter** again to jump. The other picture follows the selected matching mode. A, B and Tab switch versions while paused or playing. Shift-A and Shift-B play a version from the beginning, even when there is no matching frame.
- Choose **Cuts A → B** or press Shift-C to play the nearest cut in A followed by the corresponding cut in B. The incoming shot identifies the pair even if its trim or the preceding shot changed. This works in either matching mode. Each pass uses up to one second on either side with that version's mix. The control is unavailable if the incoming shot is absent or opens the other version. Space or Shift-C stops the sequence. C still plays the active cut alone.
- Open **Inspector → Compare frames** to see the two shot IDs, timecodes, shot lengths, speeds, camera settings and exposure. During a transition the table also shows the effect, duration, curve, elapsed time and video progress for each side. Differences appear in the pane colors. A dash marks a missing frame or an inactive transition.
- Comparison is read-only. Use **Copy edit** to share the active sequence. For a pair opened from Clips, the pencil icon or **E** opens the active version for editing at its current position. Escape returns to Clips.
- With `--resume`, reopening Clip Review brings back the same pair, active side, frame, matching mode, layout and monitor view. The working timelines keep their own positions. If a version is missing or its contents changed, Clip Review stays on the originating page and explains why.

### Review a sequence

Click the filmstrip with a play triangle in the top toolbar or press **T** to play the filtered clips in order as a **Source Tape**. Search, usage, quality, and flag filters determine which clips are included. The upper strip shows their relative lengths, elapsed time, total duration, and time remaining. Green, amber, and red stripes identify picks, maybes, and rejects. Hover to read the flag and source timestamp or drag to another clip. The lower strip still shows the current clip. The source viewer and copied references always use original file times.

While paused, move over the upper filmstrip to skim across recordings. The teal line follows the pointer and the red playhead stays put. The viewer shows the recording name and original source time. The clock beside the skim icon is the position on the tape. The Inspector and lower strip still belong to the selected clip. Move away to return, click to seek or press **S** to turn skimming off. A preview pinned by an agent has controls to go to that frame or dismiss it with **Escape**.

Pinch or hold Option and scroll over the upper strip to zoom around the pointer. Click the zoom value to frame the current clip. **Fit** shows the entire tape. Changing filters also resets the zoom.

With the playhead released, zoom in and scroll the strip or drag the small bar above it to look ahead without moving the playhead. The red tick on the bar tracks playback across the whole tape. If the playhead is offscreen, click the arrow pointing to it to return. Playback follows the playhead again when it enters the visible interval.

A white divider on the upper strip marks a change of recording. The arrows beside the file counter under the viewer jump to the first visible clip of the previous or next recording. **Option-Up** and **Option-Down** do the same in Clips, even with Source Tape off. Click the file counter to frame all consecutive clips from that recording without moving the playhead. The separate clip counter shows the position in the entire filtered list. If newly saved clips put the same recording in two places, each section has its own stop.

On a long tape, the viewer groups thumbnails by recording. The width of each group follows the duration of its saved clips. When there are too many clips for audio waveforms, click a numbered section below the images to frame that recording. The current clip, playhead and marks stay in place. If even the recording boundaries would crowd the strip, the viewer samples frames across the tape at regular intervals. Zoom in to see the clips and their waveforms again.

Wider clips show a sequence of frames even in compact windows. The viewer loads frames across the current clip first, then fills in the tape above it. Panning reuses frames from the overlapping interval. Short clips show a single frame when space allows. Zoom in for detail on dense tapes. The picks preview keeps a single filmstrip with source labels.

Space starts and pauses playback. J and L shuttle across cuts in either direction. Left and Right step across cuts one frame at a time. Playback stops at either end or at an unreadable file. Press Space at the end to replay from the beginning. Marks and range previews stay within a single clip. Switching clips clears the marks.

Use Shift-Up and Shift-Down or the marker buttons to visit clip markers across the filtered tape. These controls skip clips without markers and reveal the selected marker in the inspector. With Source Tape off, marker navigation stays in the current clip.

### Edit a transition

Hover near the bottom of a V1 picture where it meets the next shot. Click the transition icon to inspect the cut, or double-click to add a dissolve. With the timeline focused, **Command-T** applies a one-second dissolve at the nearest edit, shortened to fit the two shots. On a dense or shallow track, open **Transition** in the Inspector and use the arrows beside the shot names to choose the pair.

- Choose a hard cut, cross dissolve, fade through black, whip pan or blur dissolve. Switching between effects keeps the duration and curve. A hard cut removes both.
- To keep a cut on a beat, choose **Start on cut**, **Center on cut** or **End on cut** in the alignment row. The cyan line marks the cut and the amber band shows the blend. Clicking an alignment on a hard cut adds a dissolve.
- Drag an amber handle at the bottom of the band or use the duration slider. The fixed edge stays put. For a centered blend both edges move together. Hold Option for millisecond precision. Click a number to enter frames or milliseconds. Use ↑ and ↓ to step by one, or hold Shift to step by ten. **≈fr** means the frame count is rounded.
- Program previews the midpoint by default. Click **Start** or **End** before resizing to follow that edge in the viewer. **End** shows the first frame after the transition. Click **Middle** to check the blend or the loop icon to play the surrounding cut.
- The Inspector shows the change in sequence length and the new total. Release the handle or press Enter to commit one change. Escape cancels. A duration of zero restores a cut.

Click the **curve icon** to the right of the transition types. Choose **Linear**, **Ease In**, **Ease Out** or **Ease In & Out**. The graph reads left to right in time. The amber dot shows how far the effect has progressed. At the middle of a dissolve, Ease In shows 25% of the incoming shot and Ease Out shows 75%. The audio keeps its original timing.

- Click the graph to compare presets on the same frame. If two different curves coincide there, the viewer moves to the first third of the transition.
- Drag a white handle vertically to change the starting or ending speed. The viewer previews that part of the transition in Program, even when you started in Source or Framing. Release for one undo step or press Escape to cancel.
- Click the curve icon again for the timing controls. A teal dot marks a shaped transition. The amber lines on V1 follow the [video curve](docs/timing.md#shape-the-video-transition).

Fixed cuts use extra media inside the original clips. For **Start** leave room after the first shot's out point. For **End** leave room before the next shot's in point. **Center** needs both. A photo can hold its edge frame. Hover over a button to see how much fits. Switching alignment can shorten the effect to fit. **A tail** and **B head** show the media available at the current edge speeds. An amber dot on an alignment means the editor can make room by trimming. A dimmed alignment cannot fit between the surrounding edits.

Click an alignment marked with an amber dot or click the scissors for **Trim**. The Inspector shows both source edges before and after the proposed change, the new cut time and the total length. The amber band on V1 previews the blend against the original ruler. Click the frame or millisecond value to change it, then use **Start**, **Middle** and **End** to check the pictures. A warning appears if the edit would switch away from a finished mix.

Click the checkmark or press **Enter** to apply the trim and the transition together. The timeline may get shorter. The cut can move off a music hit. Click the cross or press **Esc** to cancel. **Command-Z** restores both source edges, the previous transition and any soundtrack switch in one step. The source clips stay intact. Agents can [preview a trim and inspect its timing](docs/timing.md#make-room-for-a-transition).

The first icon, **Overlap**, keeps the original timing behavior and works with untrimmed clips. It is the default for a new Command-T dissolve. A 12-frame overlap at 30 fps brings the next shot and all later shots forward by 400 ms. Switching it to a fixed cut restores those 400 ms. A2 stays on its own clock. Agents can [inspect all four limits and try an alignment](docs/timing.md#align-a-transition-to-a-fixed-cut).

### Fade a shot or a photo

Hover over a V1 clip. Drag its upper-left square inward to fade up from black, or its upper-right square inward to fade down to black. A blue slope shows each fade. Hold Option to ignore playhead snapping. Release to record one change, press Escape to cancel or double-click a square to clear that fade. For a short shot or a handle hidden by a transition, zoom in or use the Inspector.

Click the diagonal icon beside the waveform in the Inspector header to open **Video**. The graph follows the shot at the playhead. **Opacity** sets the maximum level and **At playhead** shows the level at that moment in the fade. In Program, the paused picture follows a drag or valid typed value. Source and Framing still show the original. Enter accepts a number and Escape cancels it. Use ↑ or ↓ for one step and hold Shift for ten.

The buttons beside **Fade in** and **Fade out** align the inner ends to the playhead. The reset arrows clear one field or all three. The time beside a photo name on a wide V1 clip is its full hold, including any overlap. Two placements of the same photo can have different holds and fades.

Picture fades leave the recorded sound and music unchanged. To cross between two pictures, use a dissolve at the cut. Agents can [edit the same V1 settings](docs/effects.md#fade-a-v1-shot).

### Adjust the sound of one shot

Click **A1 Source** to open the Audio Inspector for the shot at the playhead. The waveform icon in the Inspector heading also opens it when the timeline waveforms are hidden. Click that icon again to return to the overview. In a dissolve, select the outgoing or incoming picture to adjust just that side.

- Drag **Volume** or **Balance**, or click a number to type. Volume runs from −60 to +12 dB and accepts two decimal places. Balance runs from −100 (left) to +100 (right). Center keeps both channels at their original levels. Moving toward one side reduces the opposite channel.
- Set **Fade in** and **Fade out** in milliseconds, or use the arrow beside either value to place that end of the fade at the playhead. A fade cannot cross the opposite fade. Each end is measured from the shot’s actual output boundary, including the part of a dissolve under its neighbor.
- For either active fade, type a percentage in **Midpoint**. The thumbnail follows the new shape. The value is the percentage of unfaded amplitude at half the duration. At 50% the line is straight. A higher value brings the sound in sooner on a fade in or keeps it louder longer on a fade out.
- Use ↑ or ↓ for a step of 0.1 dB, one balance point, one percentage point or one millisecond. Hold Shift for ten steps. Press Enter to apply. Escape or clicking elsewhere cancels a typed change. The timeline level and open Mixer meters follow valid input. Playback and export use committed values.
- The reset arrow on each row clears just that setting. The arrow beside **Clip audio** resets volume, balance and both fades and unmutes the shot.

Hover over an A1 waveform to reveal its upper corner handles. Drag the left one inward to fade in or the right one inward to fade out. The guide shows the duration and timeline position. Hold Option to ignore playhead snapping. Release for one edit, press Escape to cancel or double-click a handle to remove its fade. The waveform and Mixer meters follow the preview. Zoom in or use the Inspector when the clip is too narrow for both handles.

On both A1 and A2, drag the **round point** on a fade up or down to bend the curve without moving the square duration handle. An open circle indicates a linear fade. The point snaps to 50% unless you hold Option. Double-click the circle to straighten that fade. Double-clicking the square removes the fade and its shape. For very short fades zoom in until the round point fits. The A1 Inspector also works when a dissolve covers the midpoint.

Click the faders beside **A1 Source** to expand clip gain. Each shot with audio has a horizontal line. Drag it up or down to change the level. Hold Option to pass through 0 dB without snapping. Double-click the line to return to 0 dB. The waveform and dB reading follow a drag. Playback pauses until you play again. Release to record one edit or press Escape to cancel.

- Click the speaker and dB badge on a shot to mute or unmute it without moving the playhead. Muting keeps its gain setting. Very narrow shots have less room for labels. Zoom in or use the speaker beside A1 at the playhead.
- The reset arrow on the A1 track header restores the current shot to 0 dB and unmutes it while keeping its balance and fades. Command-Z undoes one edit.
- If you use one recording twice, the two placements can have different levels, balances and fades. The original recording and its source waveform stay intact. Press Shift-W to cycle the waveform height.
- Enable waveforms with W if A1 is hidden. If A2 is soloed, turn off its headphones to hear A1. The viewer mute button silences the viewer and leaves export levels unchanged.

Agents can [adjust the same volume, balance and mute settings](docs/effects.md#adjust-a1-clip-gain) and [set fades](docs/effects.md#fade-an-a1-clip) on the active sequence or a background tab.

### Balance the sequence

Click the three faders in the timeline toolbar to show **Mixer**. The meters follow the playhead. Pause to inspect a cut, then drag a fader to see how the levels would change. Release to commit one edit. Escape cancels. Double-click a fader to restore unity.

- **A1 Source** adjusts the entire camera track after individual shot gains, fades and crossfades.
- **A2 Music** adjusts the same 0–100% level as the music toolbar. The headphones solo the song. The strip becomes available when a song is attached.
- **Main** adjusts both tracks together before the limiter. Its speaker button silences the exported soundtrack. Use the speaker under the viewer to mute only your monitor.

The two bars show left and right sample peaks. The colored number below the fader is the setting. The gray number and white marks hold the highest observed peaks. **OVER** on Main means the signal exceeded full scale before limiting. Lower the fader and click the reset arrow in the Mixer header to check again. The [agent interface](docs/effects.md#balance-tracks-and-read-stereo-peaks) exposes the same settings and readings.

### Check cuts against music

Press M or click the note with a plus sign on the tape to load a local audio file. The purple waveform follows the current sequence, starting at zero on the filtered tape or at the first pick in the picks preview. Click the filename to replace the track. The original file, clip metadata and pick list stay unchanged.

* The note beside the filename toggles music. The headphones solo the music and silence source audio. The viewer's mute button silences both tracks. A crossed speaker on A1 or A2 identifies a muted track. The waveform remains visible for editing.
* The music starts at 25% volume. Use minus and plus to change it in steps of five percentage points.
* The playhead and note icon places the retained beginning at the playhead or at the proposed join in **Compare**. The **Start** value shows where this point falls on the timeline. A negative value means playback starts partway into the selection. Click the value to place the selection at zero. Use the arrows to nudge it by 100 ms or Shift-click for 10 ms.
* Press H or click the waveform with two markers to show sudden rises in the music as gold ticks. The app analyzes short windows of decoded audio locally. These estimates can include instrument attacks and miss softer beats. Zoom in when ticks are too crowded to display.
* In an editable sequence, drag the purple name strip to slide the music. Start on a gold triangle, a visible track edge or any other point in the strip. With the magnet on, the guide snaps to a nearby cut, playhead, clip marker, In or Out point or timeline boundary. An aligned transition keeps the V1 cut. A plain overlap uses its midpoint. Hold Option for free movement. Release over the tracks to commit once, or press Escape to cancel.
* Drag the lower grips at the ends of A2 to shorten or extend the music. The beats you keep stay on the same frames. Drag a teal square inward to fade in or out. The guide shows the duration and the time at the end of the drag. Hold Option to bypass snapping. Zoom in if the handles are too close together.
* Double-click a trim grip or square to reset just that edge. The reset arrow beside the hit controls clears all trims and fades while keeping the sync offset. The original file stays intact.
* Drag the round point on an A2 fade to change its shape. The waveform and open Mixer track the preview. If a key overlaps the point, collapse the volume curve to edit the fade or expand it to edit the key. If a song runs past the end of the picture, its fade finishes on the last frame. Playing or exporting just a few seconds uses the same fade as the full cut.
* Click the curve icon to expand **A2**. Option-click its waveform to add a key at the current gain, or use the diamond beside the track at the playhead. Drag a diamond to change its time and gain. Hold Option while dragging to bypass snapping. Double-click a key to remove it. When keys crowd together, a smaller diamond marks the first key in a group. Zoom in to separate them. The arrows beside the dB reading visit each retained key, even when its diamond overlaps another one. The key at the playhead turns teal and takes priority when you click.
* Drag the gold line between two keys to adjust the whole passage. The A2 waveform follows the curve and fades. The source viewer keeps the original waveform for reference. Playback pauses during a drag. Release to commit or press Escape to cancel.
* To make space for dialogue, set **I** and **O** and click the down arrow beside **A2**. The music falls to one quarter of its current amplitude (about −12 dB) with 250 ms ramps. Adjust the keys to taste. Command-Z undoes the whole change.
* Levels are relative to the music fader. At 0 dB the curve leaves the level alone. Moving the music carries the keys with it. The reset arrow beside the diamond clears just the [volume curve](docs/agent-music.md#automate-music-volume).
* The **Changes** panel shows the previous and new A2 positions, source edges, fade lengths and midpoints. It also records volume curve edits. Command-Z undoes the last picture or music edit in order. If trimming switches a finished mix to a separate score, undoing the trim also restores that mix, its level and its offset.
* In **Compare**, the two purple strips meet at the proposed cut. Moving the outgoing frame shifts the join against the music. Moving the incoming frame changes where the second shot begins while the song continues. The filmstrip stays at the original join while the red line on the music track follows the proposed join.
* If a hit falls within 350 ms of the cut, the outgoing pane shows how early or late the picture changes. Press Shift-H or click the sync arrows to move the entire song and put that hit on the cut. Press A and B to listen to the original and adjusted frames against the same music placement. Press Shift-H again or click the curved undo arrow to restore the previous offset at that join. A manual offset change clears the undo.

Music plays at normal forward speed and pauses during scrubbing, seeking and shuttling. The track ends without looping. Use **×** to remove it. Sequence history keeps the music settings. [Music commands](docs/agent-music.md#trim-and-fade-a2) support the same edits, dry runs and gain checks at specific times.

### Playback details

Plain playback uses macOS AVFoundation and AVKit to read the original video. It supports formats macOS can decode and applies the clip's optional rotation and crop during playback.

The effects monitor samples a 30 fps output clock. Its paused, playing and reverse previews use different decode resolutions. A local worker prepares short audio blocks in advance. Shuttle speeds other than 1× are silent. The [rendering guide](docs/render-engine.md) covers source timing, audio and export settings.

Click **30 fps** beside any timeline ruler or the live rate in the viewer to open playback settings. Pick a resolution while playing or paused. **Auto** keeps native playback available and uses 960 × 540 for ordinary forward effects playback. Reverse, A/B, Canvas, Scene and single-shot loops start at 640 × 360 per picture. Changing perspective during playback keeps the current size. The settings bar shows **Live** while playing and **Next** while paused. **Full** uses the 1920 × 1080 timeline picture, **½** uses 960 × 540 and **¼** uses 480 × 270. Try **¼** when an effect or dissolve struggles to play smoothly. The timeline clock, music, source files and export resolution stay the same.

The manual settings use the effects monitor even on a plain timeline. Press Pause to inspect the same frame at 1920 × 1080. The held proxy stays visible until that frame arrives. The settings bar shows the actual still height separately from the last playback pass. The resolution preference applies to all sequences in this window and returns with **--resume**. Files, Clips and the separate source viewer keep their own playback paths.

During normal-speed effects playback, the viewer title bar shows the measured preview rate. Green means the monitor is keeping pace, amber means it fell behind or skipped frames, and red means it is waiting for the next frame. The timeline ruler always shows the output rate. Hover over it after pausing to see the skipped frame count and longest gap in the last pass. The [agent playback statistics](docs/agent.md#check-preview-preloading) report the same measurements.

While paused, look for short marks under the timeline ruler. A red mark means the monitor is preparing a picture at that time. Blue means that one picture is ready. Click **30 fps** and use the frame cache icon to show or hide the marks. Preloading continues either way. The button shows the number of ready pictures and the first frame time when space permits. Hover for the timing in a compact window. The visibility setting returns with **--resume**.

To revisit a hitch, pause and click **Max** in playback settings. The timeline shows the frame immediately before the longest measured gap. The counters stay visible. Press **/** to replay the surrounding edit. A long gap can also come from a busy system during playback.

Thumbnails are generated locally on demand and cached in memory. Single-clip playback stops at the clip boundaries. While you review Files or Clips, the player prepares the first frame of the next visible item, then the previous one. Check the small line under each arrow. Red means preparing and blue means ready. Press **↑** or **↓** at any time. If the item you leave is paused on its first frame, you can switch straight back to that frame. The frame cache setting also controls these lines. During continuous Source Tape playback the player prioritizes the next boundary in the playback direction. The effects monitor prepares the next input before cuts and dissolves. When paused, it prepares nearby shots and V1 edits in both directions. Stepping between clips or edits gives priority to the next step in that direction. Jumping to In or Out primes the opposite end of the range. A jump can take over a matching decode already in progress. If the decoder lacks native support for a shuttle speed, the viewer samples frames at that speed. Frame stepping uses the track's sample timestamps when available and otherwise estimates the interval from the frame rate.

The reviewer makes the editorial choices and sends precise feedback. The editing agent uses those references to assemble or revise the cut.

## Clip files

Save one JSON file per clip in the clip directory. `source_file` is the basename of the original video in the selected source folder. Times are integer milliseconds from the start of that file, with an exclusive `end_ms`. For a ranged time point, add an `end_ms`. `image_quality.score` ranges from 1 through 5. In a standalone folder, **Used** follows the clip’s `used_in` list. In a project, **Used** follows the current cut of each sequence, including background edits. The inspector lists every matching shot in project order. Browsing a past revision leaves the counts unchanged. Restoring it updates the counts. Clip files remain unchanged.

`editorial_note` and `framing` are optional. Use `rotation_degrees` for a clockwise rotation in 90-degree steps. A `landscape_crop` uses pixel coordinates `x`, `y`, `width`, and `height` after rotation.

Video clips require an image quality score from 1 to 5 and a reason. Photo clips keep `image_quality` null until reviewed. A photo's 60-second source range is the maximum hold for a single placement. Each edit stores the duration it uses. The score filter only includes reviewed material.

```json
{
  "schema_version": 1,
  "source_collection": "sample",
  "segment_id": "clip_001",
  "source_file": "source.mp4",
  "start_ms": 12500,
  "end_ms": 18000,
  "description": "The subject steps through the doorway.",
  "time_points": [
    { "time_ms": 14700, "description": "The door opens." }
  ],
  "image_quality": { "score": 4, "reason": "Clear subject with slight camera motion." },
  "used_in": [],
  "editorial_note": "Possible opening shot."
}
```

Keep the local clip library, source media, and exports outside version control. The repository ignores the default local data directories.
