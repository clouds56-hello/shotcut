# Native review workflow

A person opening a cut for the first time should immediately know which sequence and working state they are viewing, what is on screen, what produced it and where the next cut occurs. An agent editing in the background must never take over navigation.

## Window

- Keep one monitor. A comparison deliberately shows both results side by side. Window navigation is independent of the last agent request.
- Use one browser for assets, clips, scenes and shots. Switch sequences in a separate row of tabs. Inspect individual inputs and follow their use back to a shot. Show source names and previews. A missing source needs an actionable explanation.
- Keep the timeline organized by authored shot placements. Each shot needs an actual thumbnail, a name and readable time information. Selecting it should move the same monitor and inspector. A repeated shot should retain its place.
- Describe the current picture in the inspector. Show the active camera, visible layers and motion. Make it clear which controls affect only observation. Distinguish the taking camera from the observer.
- Use restrained color and readable contrast to separate navigation, selection, playback and working state. Keep persistent text for identity and values. Common actions get accessible icon buttons and tooltips.
- When a new state arrives retain the active shot and local time when possible. A changed source or camera must redraw the current frame. A stale render cannot overwrite a later seek.

## Acceptance checks

On a private socket and a disposable project, capture the actual GPUI scene from the hidden window. Inspect wide and narrow layouts, multiple shot selections, cut boundaries, playback and pause, source navigation, three viewpoints, a comparison and the result of external edits. Check focus and visibility throughout. Verify that read-only actions leave project and working files byte-identical.

Failure includes a second competing preview, an unidentifiable input, empty color blocks in place of available pictures, stale frames, editing on navigation, moving to the agent's page, a lost selection, a working window receiving input, or controls whose outputs can only be verified elsewhere. Test installation and resume separately from these workflows.

## First native build

The native app uses the V1 offscreen lifecycle, private socket boundary and a selection of its inline monochrome icons. All are independent of the document model. The renderer, audio transport, navigation and working-file watcher use V2 services. The window's control queue receives only explicit viewing requests. Editing requests run on the headless service. The working file also remains editable by independent processes.

An active sequence has its own playhead. Inspecting a saved selection, recording, sound, animation or layered scene uses a separate local time. Return to the sequence to resume the original position. History compares a selected revision on the left with the current work on the right. Choose **Shot** to match a placement ID and local time. A can show a different sequence time when a shot moved. A missing placement has a shortcut to compare at the current sequence time. The end of a shorter placement, a missing sequence and a media error have distinct messages.

On play, audio queues while the monitor prepares the current and next pictures. A slow first read shows **Preparing video…**. You can pause or jump to another position immediately. Once playback begins the selected audio clock determines which picture to show.

Choose **Time** to judge the cut and score together. The two filmstrips share a ruler. The time above each image follows the displayed picture. The transport clock follows the displayed slot. The playhead responds to a seek immediately, so it can briefly lead the picture. While playing without a sound clock, a prolonged delay holds the transport and shows a buffering message until the next picture is ready. Blue A and green B show their own pictures, order, joins, shot count and end. The overlays track belongs to the working film. Sound follows the speaker selected above the pictures. Only the selected mix appears below the video tracks. Play through the end of the shorter film. Its monitor should show its duration, its mix should fall silent and the longer film should keep playing. Scrub either row or change the zoom in the remaining section.

Open a change in History. Follow a removed placement on A, including one from a sequence that no longer exists on B. Review switches to Time and plays the reference sound on request. Closing comparison restores the parked working sequence when the earlier sequence has no counterpart. If a collaborator reordered the parked sequence in the meantime, the same placement and local time should return. A shared clock stays at the same sequence time during a live reorder. Shot alignment follows the working placement instead.

## Expand the monitor

Click the four corners next to the speaker or press **Shift-F**. The picture uses the editor window, with both sides still visible in A/B. The transport and the camera zoom beside it follow the picture on screen. In a blend, the outgoing zoom comes first. **Z** changes pixel magnification independently. **F** remains available for framing a selected part in Scene.

Drag the narrow bar above playback to seek across the whole sequence. Shot starts are below the line. In time comparisons A has its own marks above it. When inspecting a source, the bar stays on that source's clock.

Press **Shift-F** or **Escape** to return. The editor keeps the inspector, filters, tab, timeline zoom and shot list. A command to show a panel also brings back the editor. Playback continues when you change the layout.

## Comment on a picture

Press **C** to pause on the working picture submitted to the monitor. This may be earlier than the requested time while waiting on video. Use the comment bubble beside History for the project's open count and discussions. A source opened on its own and a sequence visible only in A have no working shot to pin. Open a working sequence first.

In a transition pick a side in the inspector first. For a scene layer, expand the layer in the inspector and use the layers button in the composer. The default comment covers the whole shot. Check the shot name, time and working snapshot. Select the time to revisit the corresponding picture without replacing the subject. The pin explicitly replaces the subject with the current working picture.

- Enter starts a line. Escape and Tab leave the field without sending. Use the send button or **⌘Enter** to post. The trash button asks before discarding text.
- Posting a first comment saves that cut in the shared project, including every unpublished edit in the snapshot. It does not publish a revision. The camera result excludes local visibility switches, the viewing angle and monitor zoom. Original media stays external.
- If the working cut changes while you type, choose whether to post on the saved picture or move the pin. A new reply from someone else keeps your text and asks you to review their message before posting.
- Open a marker to read a discussion at the corresponding shot. Repeated clicks cycle through nearby markers. The marker follows its placement after a reorder. Replies, resolution and reopening are explicit writes to the discussion. They leave the working edit, undo stack and branch heads alone.
- The shot button jumps to the live placement. Compare opens the saved cut in A and the working cut in B, aligned by shot when possible. A reads originals. If the shot is unavailable, the saved cut opens at its original sequence time and the panel explains what was removed. Leaving a comparison with a deleted sequence returns to the previous working sequence. The History panel links back to the discussion.

Switching panels or working files keeps unsent words separate. The installed viewer passes them through the private workspace during an update. That file does not store the edit graph. A changed input may require a new pin after reopening. An ordinary quit clears the temporary handoff. The agent can read posted [project discussions](agent.md#discuss-a-specific-shot) without redirecting the window.

## Compare unpublished alternatives

Two people can try different cuts of the same project before either publishes. Place the working files together and use the same media root. In History, select a neighboring working file to take a read-only snapshot for A. Keep the current working file live on B. Identify both files and distinguish the snapshot from a published revision. Keep the active time, layer visibility, sound selection rules and agent connection when entering or leaving comparison. Refresh the list to see newer edits and explicitly select a new snapshot.

Start two edits from the same checkpoint. Compare the results, change both files independently and check the displayed images. Switch to a saved revision, publish one edit and recover the other on its own branch. A moved or obsolete selection must leave the existing picture intact. Loading an unrelated project, replacing A in the middle of a comparison, redirecting an edit to A or writing either document through navigation fails this check.

The player uses a 48 kHz audio clock for audible cuts. A muted or silent cut uses monotonic time. The hidden test process uses an in-memory audio engine. The renderer coalesces work while playing and rejects frames from an older seek or view. GPUI receives a retained Core Video surface. Hidden tests additionally read back the window scene.

Select a file, scene or motion to follow its use back to a shot. Use the layer eye and solo icons for temporary inspection. Use the agent's editing operations to author a change.

## Navigate the project

The top row has a tab for each working sequence. The active tab has an underline. Switch with a click, Control-Tab or Control-Shift-Tab. Scroll along a crowded row or use the down arrow to list all sequences. Duplicate names show the ID on the second line. A deleted sequence inspected from history is marked **Only in A**.

A tab remembers the inspected placement and time within it, including the selected side of a transition. It also keeps the view, observer angle, layer selection, pinned scene lanes and timeline scale. On return, the reviewer locates the placement in the latest cut. If the placement disappeared, it tries the saved sequence time. Switching tabs leaves the working file, history and playback controls alone.

Choose a collection under **Library**. The counts reflect the current search and each collection’s own filters.

| Collection | What you can inspect |
| --- | --- |
| Assets | Original recordings, sound, stills, titles, color tables, motion and geometry |
| Clips | Selections with their own in and out points, including filmed selections |
| Scenes | Layered 2D and 3D spaces on their own clocks |
| Shots | Each filmed result once, including unused shots and shots placed many times |

In First Light, choose **Scenes → Alpine crossing**. The camera button beside the scene name in the inspector filters **Shots** to the two views of the crossing. Open **On the lift** and select the use count to find its place in the edit. If the same shot appears twice, each placement has a separate link. From a placement, click its shot name in the inspector to open the shot at the corresponding local time.

Follow a link to an input, then use Escape to go back a level or click the active sequence tab to go back to the cut. Returning restores the original collection and row. If you change tabs in the library or scroll through other matches yourself, the reviewer honors that choice.

### Read this cut in order

Click **Shots** at the left of the timeline to see one card per placement in the active sequence. The **Shots** tab in the library still lists each shot object once. A repeated shot has a separate number and start time for every use in the cut.

Click a card's picture to inspect that frame. The time beside the thumbnail and its zoom and speed all describe that picture. The Camera and Speed lines follow the playhead. Click the start time below the picture to jump to the exact cut, including the first instant of a dissolve. The blend icon marks an incoming transition.

The list follows the playhead until you scroll. With follow on, the selected card stays visible when you unfold camera curves or add a second filmstrip. Use the target button to center the current placement and resume following. The frame inputs button temporarily shows the sources in the displayed picture. Click it again to resume the list. The back arrow or Escape returns to your previous collection, filters and scroll position. These controls leave the edit alone.

When comparing by time, use **A · Shots** or **B · Shots** to open that film's order. If a sequence was removed from the working edit, its list is available on A.

### Find a shot by its inputs, scene or camera

Open **Shots** in the library. The tab counts every shot definition, including cameras used inside other scenes. **Shot order** just below the tabs counts placements in the current sequence. Open it to follow the cut. A reused shot appears at every placement.

The icons on the pictures distinguish recorded video and image sequences. Both can appear on one shot. A green picture, cube or title icon means the shot uses artwork alone. It can still have animation. Hover for counts across the shot, including effects and material textures. Use the frame inputs icon for what contributes at the current time.

Click the funnel above **Shot order** to filter by **Video inputs**, **Image sequences**, **Artwork only**, **3D scenes**, **Multiple Z levels**, **Perspective** or **Lens settings**. Counts refer to placements in this sequence. The film keeps playing in its original order. A card keeps its original shot number. Click the thumbnail to visit its example frame or the time below to see the cut.

Hover over the picture for its projection and scene details. Two layers at the same Z count as one level. The list includes hidden layers and layers that appear for only part of the shot. A 2D scene can have several Z levels. Lens settings can include a closed aperture. Select a layer in Scene to check its actual depth and blur in motion.

Escape closes the choices. The cross beside the selected condition restores the full list and its previous reading position. If the playhead is outside the results, use the target button to show the current shot and follow it again. In a time comparison, switch from **B · Shots** to **A · Shots** to check the same condition in the reference.

## Navigation and source inspection

Use space to play or pause, left and right to step, and 1, 2 and 3 for the camera, canvas and observer. Drag in the observer to orbit and scroll to zoom. Once a drag starts in the preview, you can keep dragging over a side panel. The image, angle, camera guides and motion path update together while the mouse is down. If a frame takes longer, the previous view stays visible. Both sides of a comparison turn together. B toggles comparison. L loops and M mutes. The eye and solo controls change the review overlay. When following links, Escape goes up one input at a time. The back button over the timeline goes straight to the parked sequence. Outside an input, Escape can end comparison and reset preview controls.

Press **Shift-L** or the repeat icon with a **1** to loop the shot under the playhead. The mint line on the ruler marks its boundaries. Press Space to play from the current picture. Both monitors follow the sequence clock, including the selected mix. At a dissolve, select the side to inspect first. Camera shows the blend. Canvas and Scene follow the selected shot through its edge.

**Shift-L** again releases the shot. Stepping or seeking outside it, choosing the other side of a join or resetting the preview also releases it. **L** selects whole-sequence or source repeat. A shot temporarily overrides whole-sequence repeat. Opening an input or switching tabs parks the shot loop with that sequence. A normal close clears shot loops.

Previous cut and Next shot follow the sequence in the timeline. When you open a sequence that exists only in history, both controls follow its cuts. Closing the comparison returns you to the working sequence where you left it.

Each shot's filmstrip samples different points of its own time range. At high magnification the ruler shows frame numbers and the pictures align with the output grid. When comparing different frame rates, each strip uses its own grid and the ruler follows the working sequence.

When there's room beside an individual picture, the camera icon shows that frame's zoom. **In** gives the shot's direct input time, including the shot offset and any change of speed. A pause icon marks a hold. A bare still has no input clock. At a transition the outgoing picture is above the incoming one, each with its own values. These readings belong to the picture beside them. The values at the left of Camera and Speed follow the playhead even between output frames.

Press **+** or **−** to zoom around the playhead. Pinch over a shot or hold **Option** while scrolling to zoom around the pointer. Press **Shift-0** to fit the current shot. The ruler leaves room for the adjacent cuts where possible. **0** fits the sequence again. Fitting the ruler keeps the playhead and the monitor in place.

Scroll sideways or use the wheel to follow the Camera line while the picture stays paused. The target beside the timeline scale turns amber when the playhead leaves the visible range. Click the scale or target to center the playhead and keep the same zoom. A vertical scroll over a long list of layers still browses its rows.

Select a library source for its own scrubber. Clip notes mark the local time. Select an occurrence in the inspector to return to that placement. An alpha grid under a transparent asset is for inspection only. The program and movie use an opaque black backing.

### Find the shot that uses this frame

While you inspect a source, look above the Shots track. The back arrow returns to the parked sequence time. The button with a shot number takes the frame you are looking at to its place in the cut. The displayed timecode uses the sequence frame rate. Inside a freeze it keeps your parked time if the same frame is already there. **Middle** means a still with no clock of its own. In an overlap the button selects the shot that uses the input.

A source can appear twice, even as two layers in one shot. Click the match count to open **Used in project** at the first match. Every shot placement shows its number. Mint marks a match in this sequence. Read the named parts from the outer layer to the input. In a narrow inspector, hover over the link to see the entire path. Other sequences, disabled layers and time ranges outside the selected frame remain available in the inspector. Only matching uses in the current sequence get a shortcut.

For an alternate drawing such as a closed eye, **α>0** takes you to a sequence frame where its layers have positive opacity. **Here** keeps the parked time if that frame already qualifies. **α=0** keeps a reference in the list even when the drawing stays transparent. **α?** means the search was inconclusive, and **Off** follows a saved visibility switch. Hover over the row for the full reading. The monitor's eye icons leave all these readings alone. Use the picture to check cropping and objects in front.

In a narrow A/B view, **v7** means revision 7. Hover the letter or the name for the full identity. A filmed selection shows the shot time above the image. Its own clock stays below. When space is tight, hover the time to check camera zoom.

In A/B, **Source · Frame size** means the open item has a different canvas. **Input · Frame size** means an input to it has a different canvas. Click the history icon beside the field to see the two settings without moving either clock. A number after the field counts other differences on that object. **Source unchanged** covers the item and its saved inputs. The camera above it can still move or refocus. **Shot changed** covers picture changes anywhere in that placement. The two indicators describe saved settings. Preview switches, occlusion and the pixels at one instant can tell a different story.

### Return from a rebuilt scene

A shot can move to a new scene between revisions. Open the scene in B and you may see **Scene changed · 2D → 3D** or the earlier scene name in A. If both names match, the two IDs identify the change. Hover over that row for the input on each side. The earlier revision has no copy of the new scene. Use **Compare shot** to return to the parked placement, **Back to shot** for an open shot, or **Back to clip** for a filmed selection. The earlier scene appears through its own camera alongside the current one. Hover over the link for the return time.

Playing or seeking inside the scene leaves the parent clock parked. Returning restores the parent's view and selected point. The link appears only if both sides have the same shot there. A new clip or shot with a direct input available on both sides offers **Compare input** first.

### Open a shot from inside a selection

In [Four views](../README.md#inspect-a-layered-cut), open **Clips** and choose **Close to the car**. Scrub the selection to 0.5 seconds. **Camera** (1) shows the finished shot. **Canvas** (2) shows the wider picture and its gate before shot finishing. **Scene** (3) puts you outside the lens. Expand the gondola in Layers and use F to follow it or P to see its route and the camera path. All three views play on the selection's clock.

Choose the blue shot time by the playback controls to open **On the lift** at 0.75 seconds. Follow **Alpine crossing** and the room is at 4.25 seconds. It has a canvas and a movable observer. There is no shot lens in this asset. Press Escape to return to each previous time, angle, selection and guide setting. Reopening the local workspace preserves separate viewpoints.

While comparing two cuts of a filmed clip, the scrubber shows time inside the selection. The **Shot** times above the pictures include each version's own in point. If one version uses a recording directly, its full frame remains beside the other camera's setup. A selection may also carry a suggested crop over the shot output. Use the controls under **Suggested camera** in the inspector to try it. The highlighted Gate or Framed control over the monitor restores the full frame. The three number keys continue to inspect the underlying shot. Normal clips of recordings use the framing keys below.

## Turn inside an OSV recording

Open a spherical source, a trim and its shot in Camera view. Check that the same gesture can turn a paused or playing view. A temporary look follows just one placement. Check another use of the shot, return to the authored direction and compare with the original. The displayed picture should remain visible during a turn.

Scroll from a close view to a wide angle. With Auto, the Free look strip changes from Linear to Panini as the effective horizontal field passes 80°. Hover over FOV for the actual horizontal and vertical coverage and the displayed correction. The Shot inspector shows the saved correction, including the strength at the playhead. Drag a person to the center, follow them, then compare with the saved lens. Double-click to reset the inspection. See [projection choices](panorama.md#resolve-a-lens-without-a-viewer).

Check the two sides with **Seam** and switch **Water** at a fixed angle. Inspect black regions, surface direction and the sensor corners. The inspector describes the saved calibration. The monitor reports its temporary lens and orientation. Changes to these controls must leave the working token and history untouched. See the [panorama walkthrough](panorama.md) for camera modes, editing and export.

## Compare a proposed composition

In a new First Light project open Clips and select Dawn over the ridge. A camera glyph marks a selection with a suggestion. The clip opens on Full frame. Press 2 for Gate, 3 for Framed or 1 for Full frame. The framing selection and the choice of original or proxy video are independent. The green gate indicates the region that will fill the proposed output. Amber marks a subject measurement. Measurements may disappear during a gap. The gate turns red where framing reveals transparent pixels outside the original. The inspector reports the center, zoom, roll and subject position relative to the gate. Blue marks above the scrubber are camera keys. Amber marks are timed notes. Select a key or note to jump. An End key takes you to the last playable frame.

Press B from Gate or Framed for a synchronized pair. The left side shows the full frame with guides and the right side shows the framed picture. Use 2 in a pair to put the full frame beside the gate. Press B again to return to a single monitor. The ordinary version comparison remains available through History. Following the source link ends the framing comparison and preserves your place. Escape returns to the clip and its selected view. These controls are for review. Only a [camera edit](agent.md#try-a-suggested-camera-on-a-clip) changes a shot. An adopted path shows Clip time in the shot inspector.

### Compare a shot with the original recording

In Camera view choose **Original** beside **Suggestion** in the inspector. When a shot has no proposed framing, the button reads **Compare original**. You can also choose the split view button in **This frame**. The left pane shows the whole recording at the instant used by the edit. Its clock includes the clip trim and speed changes. The right pane keeps the finished picture and the edit's sound. A pause in the source clock while the edit keeps playing can be an intentional hold.

Press **G** to see the shot boundary on the original. Mint shows a frame inside the source and coral shows a frame extending beyond it. The outline follows the actual lens before overlays and color adjustments. A lens looking across the horizon may have no finite outline. In a dissolve, select either visible shot in the inspector. Only the left pane switches. For a composite with no single recording, choose **View inputs** or read the sources already shown in **This frame**. Press **B** to close the comparison.

### Read zoom on the Camera line

During A/B review, check the camera symbol beside each timecode. The number belongs to the picture on that side. Two values show the outgoing and incoming cameras in order during a visible overlap. In a narrow window, hover the timecode or the title to read them. In Scene they sit below each picture so the path can appear or disappear without shifting either side. A raw recording has no shot zoom. Canvas and Scene use the taking camera's factor even when you pull back to inspect the surroundings. While a seek is pending the numbers stay with the displayed pictures, and the Camera line moves with the playhead. The transition percentage shows <1% or >99% near the edges while both shots contribute.

The transition percentage above a picture stays with the frame you can see. When the two versions differ, look for **A** and **B** next to the transition symbol. The title and camera value for each picture also have details on hover. Canvas and Scene name the side being inspected. A recording on its own has no transition.

The number under **Camera** shows the zoom at the sequence playhead. The Camera header in the inspector shows the zoom of the shot you are looking at, even when its settings are collapsed. When you open a shot from the library the inspector follows that shot and the timeline keeps its place.

A rising line means the shot zooms in. A flat line can still contain a pan or a roll. Hover a diamond to read the zoom at a key. Click to visit it. A hollow diamond represents several nearby keys. Keep clicking it to step through them. Pause and zoom into the timeline to read values next to individual diamonds where space allows. An end key takes you to the last playable frame, so its target may differ slightly from the current value.

A ring marks the value on the current curve. Move across **Camera** or **Speed** between keys to read a different instant on the ruler while keeping your picture in place. The time is elapsed sequence time. The shot number precedes its zoom and speed. At a dissolve the outgoing shot comes first. The numbers at the left edge stay with the playhead. Move onto a key for its own target.

All shots in a sequence share one scale. At a dissolve select **Outgoing** or **Incoming** in the inspector to highlight that camera and read its value. Zooming the timeline or magnifying the monitor leaves the shot zoom unchanged.

### Follow the focus through a shot

The **Camera** line can stay at 1.00× while the sharp plane travels between layers. If the sequence has a lens, click the chevron beside **Camera** to unfold **Focus** and **Aperture**. You can also use the curve button beside **Focus distance** in the inspector. Click again to fold both lines. Use **Shift-0** for more space on the ruler.

To see when a detail comes into focus, **Option-click** it in Scene and open **Focus**. The violet line follows the camera's focus distance. The dashed cyan line follows the marked point's distance along the camera axis, in the same scene units. In a comparison the timeline reads the working shot (B). Hover the values for the offset and the blur radius at shot resolution.

Click a cyan triangle to jump to a sampled frame. The arrows by the two distances cycle through the same choices, even when the flags are crowded. A narrow window shows the forward arrow, which wraps. A crossing between samples uses the nearer sample. When the point never reaches focus, the nearest sampled position is labeled separately. A closed aperture gives no blur and no jump target. Purple diamonds still go to the original camera keys. Use **G** to hide the guide. Camera has its own guide setting. All of this stays in the viewer.

- The violet curve shows the distance along the camera axis to the plane in focus. Larger values place the plane farther from the eye.
- The amber curve shows the pupil diameter in scene units. A larger opening softens objects away from the focus plane more strongly. Zero keeps the whole image sharp.

The multiplier remains on the Camera line. Repeated labels are omitted when a value stays constant. With a short window, the filmstrip and gaps shrink and the layer list shows fewer rows. Scroll that list to inspect the other layers.

Each line has its own scale across the sequence. A gap means the shot has no lens. A diamond is an authored key you can visit. A focus target can move the plane without any distance keys. Hover to read a frame without moving the playhead. In a transition the readout includes both shots and the labels follow the inspected side.

### Check a shot against the proposed lens

In Camera, choose **Suggestion** or **Compare suggestion** in the inspector. Both sides show the same edit. The left uses the proposed lens where available and the right keeps the shot camera. Press **G** to show the recorded subject mark in both pictures. A mint mark fits inside the frame. Amber means some of the mark extends beyond an edge. For a narrow measurement the dashes indicate its span and short caps mark its visible ends. No line appears in a gap between measurements.

With **Suggestion** open, click **Shots** to see which shots have recorded guides outside the frame. An amber frame icon jumps to the largest excursion within that use of the shot and pauses playback. Wider cards include the distance in output pixels. Hover for the edge, time and number of intervals. A missing mark can also mean there is no guide for that shot. The thumbnail and the start time keep their own destinations.

The arrows beside **Guide outside** visit the largest overrun in each marked interval. During a dissolve choose a shot in the inspector to see its own mark. The measurement comes from the clip and can be approximate. Judge the composition by the pictures. Press **B** to return. Nothing here changes the edit or appears in an export.

## Inspect a speed change

In [the timed example](../README.md#hold-one-window-while-the-others-play), pause at three seconds. The orange lane shows the filmed shots' input speed on a common scale. When two retimed shots overlap, both curves are visible. The horizontal rule marks normal speed. A flat bottom interval holds a frame. The vertical red line is the current output time.

Read the orange **Speed** value alongside the mint **Camera** value. In this example the shot runs at **0.80×**. A hold shows **Hold** while camera animation on the output clock can carry on. In a transition the brighter curve and the readouts follow the side selected in the inspector. Scrolling or zooming the timeline keeps the scale of the whole sequence. Opening a source keeps both values at the parked sequence time.

Hover a square on the speed curve to read the rate at that key. Click the square to pause at its exact time. A hollow square groups nearby keys. Click it again to advance through them, or zoom in to separate them. At the end of a shot you land on its last playable frame. The two rows of a dissolve have independent keys. Clicking a key while a source is open returns to the sequence. These actions leave the edit unchanged.

In a transition, click either numbered shot above the ruler to choose which one supplies the camera and speed values. The highlighted number is the inspected shot. The controls show both zoom factors when space allows. Hover to check the shot name and zoom. The picture in Camera stays blended, and the playhead stays in place.

Open the top right layer in the Four views scene. Its own graph and arrows follow its local time. Under the curve the left clock is local time and the right clock is its input, including the trim. The hold length here is measured on the layer clock. Its length on the sequence can differ when the enclosing shot changes speed too. The arrows pause on the previous or next authored beat, following the parent clock back to the current view. A final, exclusive beat goes to the last playable frame. Dimmed arrows indicate no reachable beat in that direction.

Open the thumbnail to inspect that input at the sampled time. The first matching use of a held frame leads to its beginning. If the sequence playhead was already parked on this same frame, **Here** keeps its position inside the hold. Going back with Escape also retains the parked view. Each placement remembers its inspector scroll position separately. Navigation leaves the working file untouched.

## Inspect a transition

A join occupies its own interval in the shot strip. The top row follows the outgoing shot, the bottom follows the incoming one. Each neighboring block shows its own time on the timeline. The inspector shows a selected shot's full duration including its overlaps.

Pause inside the join. The inspector shows two frame samples at their separate shot times. Choose either row to follow its source, layers and camera. Camera shows the delivered blend. Canvas and Scene show the selected side, including during playback. Comparison in those two views uses the same placement and local time on A. In Camera, A samples its own edit at the corresponding incoming placement and local time, even if its join differs.

During playback the small rows reuse nearby timeline samples. Pausing requests both exact times. As a join changes, the viewer follows the inspected frame if the placement survives. Reopening a saved workspace follows the same rule. Inspecting either side only affects the local view.

## Follow text and screen overlays

In [Four views](../README.md#inspect-a-layered-cut), pause during the opening. Shot output shows the order of the blur, exposure and two text layers. Hide just the main title with its eye control, then show it again. Solo on a screen overlay hides the other overlays in that stack and leaves the underlying picture intact. Moving to the Canvas or Scene view shows how the picture was filmed before the outer processing. The sign in the lower right pane has already passed through its own shot camera and remains visible.

The timeline adds an Overlays row only for cuts that use screen layers. Green spans belong to shots. Purple spans belong to the sequence. Both have their own time ranges. A title or a still has one thumbnail. Moving inputs use their own filmstrips, including the clip trim, speed changes and held frames. Each picture shows the input before placement or effects. Read the input time and speed under the active name when space permits. Hover a span for the owner, layer ID and interval. Overlapping titles occupy separate rows. The count under Overlays shows the visible range. Scroll within the group to see the remaining rows. The inspector lists effects and layers that apply at the current time. Screen layers in a nested filmed clip can be inspected by following the clip to its shot.

Open the title from its row or search the library for the actual wording. The inspector lists its typography, canvas, color and uses. A still title keeps the parked playhead when it belongs to a use, otherwise the link previews the middle of that interval to avoid a transparent fade boundary. The thumbnail shows that instant of the assembled sequence. The same source can occur as scene geometry in one shot, an overlay in another and a caption on the final sequence.

## Follow a scene across several shots

While looking at a shot filmed from a scene, click the layers icon in the sequence header or beside **Layers** in the inspector. The scene's name appears in the header. Its input rows occupy the space normally used for overlays. The shots above and sound below keep their positions in time.

- Scroll vertically over the layer names or images to see the rest. Two rows with the same name show simultaneous uses of that layer, for example the outgoing and incoming cameras in a dissolve.
- Click a name to inspect the layer. During a dissolve you can inspect the same instant from either side. When parked away from the scene, click a layer to visit an occurrence. Click or drag the pictures to scrub the sequence.
- Use the eye for temporary visibility. An authored hidden layer keeps its muted row and cannot be enabled by a preview control. The input thumbnail identifies the artwork before scene placement.
- Mint marks show local motion, violet marks show animation roles and amber ticks show speed changes. Violet lines indicate the time a binding is active. At high magnification a movie shows the individual output samples, including repeated pictures on a hold.

To follow one subject, select a part. In the inspector, click the filter beside the blue root name. The timeline now shows that group across every shot. A part with its own children also offers a filter beside **This group**. At six seconds in the two-skier example, try the glove. Its smaller group includes the pole. Each appears on separate **Shot 02** and **Shot 03** rows. Click either row name to change the inspected camera at the same instant.

The header shows the pinned group in mint. An amber label means the selected part belongs outside the filter. Click the active filter in the header to see all layers. During an edit, a selected row in view follows its new position. If you scrolled away, you can keep reading where you were. Removing the group's last attachment brings back the whole scene. Beside a scene's uses, the layers icon opens all tracks and the filter opens the named root group.

The scene remains pinned when playback crosses into an unrelated shot. Opening a source or the mixer hides the rows temporarily. Click the close icon beside the scene name to return to the overlay rows. These actions do not change the working file.

Expand a layer that places a scene with shared motion controls. **Default** follows the definition at the current scene time. **Here** shows the value used by this layer. A pin marks a constant override and a curve marks keys. Hover over a value to see its limits, source and effective weight. Open the blue scene name to see the default performance at the matching time. Back restores the placement. This inspection leaves both performances unchanged. If the enclosing composition itself appears in several shots, all of those shots see the same layer values.

From the library, open a scene and click the use count to reach **Used in project**. The arrow opens the assembled shot. The layers icon next to that arrow opens the same point with the scene's inputs pinned. This also works when a shot was saved as a clip and placed inside another scene. Click an inner layer name to inspect the scene at its own time. Use Back to return to the assembled picture. When a saved clip holds a frame, the link keeps the parked position inside the hold.

In a transition, the shot numbers beside repeated names distinguish the two cameras. Click the layer on the other side to inspect its current values without moving the playhead. The eye applies to every preview of that layer.

## Find an input

Use the magnifying glass or Command-F. The four library collections share the search words and keep independent results. With a search or filter active, each tab shows matches over the total. For example, `0/205` means none of the 205 clips matched. An empty collection shows `0`. Hover for exact numbers on large collections. Search for a shot by name, input, projection or tracked layer. Combine a folder name and part of a file name to distinguish recordings. Search also covers descriptions and timed notes. Select a matching note result to land on its exact clip time. The sequence keeps its own position. Return keeps the words and releases the keyboard. Escape in the field clears the words.

Use the funnel beside search to narrow the current collection. On Clips, try **Image quality → 80+**, **Usage → Unused** and **Sort by → Quality**. The plus and minus buttons adjust a minimum one point at a time. `Q0` is a recorded score. A missing Q is unrated. The camera icon marks a suggestion you can preview before applying it.

Count uses across **Project** or only the current **Sequence**. A sound, a hidden layer or a selection inside a nested shot can still be in the edit. A recording can have several uses while one particular clip of it is unused. Choose **Most uses** for placement counts on thumbnails. Changing sequence updates the results. Changing filters leaves the monitor and playback alone.

Close the funnel to make room for pictures. Click the summary to adjust choices or the reset arrow to clear the tab's filters and sorting. The original scroll position returns when both the text and tab filters are clear. From an input in the inspector, use its funnel to restrict Clips to the same source. Existing search words still apply. **Source time** sorts the selections by their in-points in each original. An explicit source filter starts near the current clip or recording time. Removing that filter restores the previous ordering unless you changed it.

The media browser has an independent filter for Issues, New and Linked. Here `0/9` under Linked means nine sources are linked and none match the search. The selection button toggles all matching new files. Selecting files on another card preserves the earlier choices. The footer reports how many chosen files are outside the current filter. Clear all selections with the adjacent cross. Import applies to the entire selection.

## Inspector thumbnails

A visible layer or shot reference must retain its own picture when the library closes, changes scope or scrolls away. Check a scene with several transparent images and a clip used by another sequence. Hide the library, switch to history, return and scroll the inspector. A generic icon in place of a visible picture, a stale picture after editing or decoding every usage in the project fails this check. A shared picture should be requested once.

## Playback and recovery checks

Use the monitor icon above the picture to choose a preview resolution. The number beside each option limits the longest edge in each pane. The current pixel dimensions appear in the menu and, where space permits, in the toolbar. Camera and Canvas respect smaller frame sizes. Scene uses its own observation frame. For different A and B sizes the menu shows each separately. Use Compact when a difficult scene falls behind or raise the limit to check fine detail and the scopes. The workspace remembers the choice. Export dimensions, the camera and the edit stay unchanged.

In Camera, Canvas and picture inputs, double-click a detail to inspect the preview at one display pixel per rendered pixel. Press Z to switch between that scale and the complete image. Choose **2×** or **4×** in the monitor menu for closer inspection. Drag the image in either pane to pan both around the same point. At an edge either pane can stop first. Esc returns to Fit before leaving A/B. New inputs and new views start at Fit. In Scene, the mouse continues to control the observer. Scopes measure the entire preview.

The viewer prepares about 400 ms of pictures across a cut, subject to the [shared memory and slot limits](architecture.md#keep-the-player-clock-independent-of-decoding). At a typical 1280 × 720 preview this allows 12 future frames at 29.97 fps or 24 at 60 fps. The audio clock decides which picture to present. Changes to the viewpoint or document retire the previous generation. A skipped display tick can retire obsolete work. The viewer reports its requested time, shown time, number of queued pictures and count of prefetched pictures used. Use the [monitor trace](agent.md#measure-native-playback) to distinguish a prepared picture from an image submitted to the window. Neither measures physical display scanout.

Before a cut the player can also read the first samples of up to two incoming videos on a separate thread. A jump or change of working file discards the prediction. A late sample follows the ordinary playback path.

The sound device sets the playback clock. When the next position update is late, Review can follow up to 100 ms of audio already queued for playback after confirming that the device position is advancing. It cannot run past the scheduled samples or declare the end from that estimate. A seek or pause discards the estimate. If a slow read drains the queue, **Buffering audio…** appears and both panes wait at the next unheard sample. A connected mixer can keep waiting beyond the device timeout. Playback resumes from that sample when sound is ready. You can pause or seek while waiting. Actual decoder failures and a stopped or unresponsive device still produce a warning.

Test input dispatch uses the hidden GPUI window directly. Input simulation and scene capture require both the visual test feature and an inactive, invisible test window. No operating system input is synthesized.

When opening a different working file, update the browser, inspector, timeline, media root and the agent's active session together. A failed open must retain the previous session. Keep local window preferences in a separate workspace file. On relaunch, use the saved sequence, placement, local time and observer where available. Never infer an edit, new working copy or release from opening a window. A disconnected history must not invalidate the working file.

Use the folder button or Command-O to open another working file. The picker attaches a sibling history only if a single project matches both project ID and base revision. An explicit `--project` selects a history when more than one is available. Saving local navigation requires a separate `.workspace` file. A minimal example follows.

```json
{
  "working": "take.changes",
  "project": "first-light.review",
  "media_root": ".",
  "initial_at": {"ticks": 5, "scale": 1}
}
```

Relative paths start at the workspace directory. On normal close, the selected placement and local time replace the initial position. A missing placement falls back to the saved time on the sequence. The offscreen process never saves a workspace.

During an application update, the new window opens paused at the current inspection. It also remembers which version is on the left, timeline or shot alignment, the listening side, solo and visibility choices, monitor zoom, scopes and whether to use local previews. Merge choices reopen as a preview. Updating never applies those choices. These extra settings last through the handoff and are cleared on normal close. If a comparison file has changed, its new contents cannot silently replace the version on the left.

## Prepare a local preview of a slow clip or shot

1. Select a clip or a shot and open the stacked video icon beside monitor resolution. The menu keeps the named selection if playback crosses a cut.
2. Use the prepare icon on the selection. Close the menu to keep working while the job runs. Reopen it to check progress or cancel. A second client can prepare several selections together.
3. Look for **Proxy** on an image using local video, **Mixed** when a composition includes recordings and proxies, and **Fallback** when a local movie is unavailable. In A/B each picture has its own source label. The resolution setting still controls the monitor surface.
4. Choose **Originals only** before judging fine texture or color. Check the identical instant with **Use proxies**. Opening a recording directly and checking a candidate link both use the source file. Picture scopes follow the monitor. Audio and exports use originals.
5. Refresh an edited selection to fill missing ranges. Clear it using its trash icon. A movie used by another selection stays on disk. The footer reports the total for this project. Confirm there to clear all local previews for the project, including selections outside the current edit.

Preparing is optional. Nothing is generated by playback, import or opening a document. The local movie uses the current recording at its original sample times, with a long edge up to 960 px. Framing, motion and grades remain live. The original must still be connected. Unsupported formats stay on the original. These controls do not modify any working file.

Choose the selection count at the foot of the proxy menu to see everything stored for this project. Scroll to any clip or shot, including a selection missing from the current edit. Each row shows how much disk space it alone can release and how much it shares. Its trash button removes only this selection’s claim. A shared picture remains until the last selection releases it. The project total counts each file once. The back arrow returns to preview controls. None of these actions moves the playhead.

If a process stopped while preparing a preview, open the menu again. The overview includes indexed movies and reclaimable files from interrupted jobs. A separate row counts these jobs and shows the space they occupy. The stored selection list only counts prepared video. Its trash button removes the listed unfinished files. A job that another editor still owns stays out of this list. You can use this cleanup when a camera card is offline.

## Large libraries

Reviewers must be able to scroll through hundreds of saved clips, see real pictures at either end, open one and switch back to assets without losing their place. Scope counts and selection follow edits while browsing remains independent of editing. A fixed prefix of rendered previews, unbounded growth of resident thumbnails, reordering the list on every frame or a jump back to the start during playback would fail this workflow. Exercise a real scroll and a click beyond the first 200 entries in the hidden window.

## Bring in files and recover missing originals

Select the folder with a plus sign at the top of Library. In **Media files**, the current folder appears under the heading. Click the heading to switch folders. On Windows, use the folder or file button to choose a directory or individual recordings in one directory. Select [Network folder…](windows.md#connect-a-network-folder) to enter an SMB, WebDAV, S3 or SFTP address. On macOS, use the plus button for files or folders. When choosing individual files, Review proposes their parent folder and preselects the files. Check the proposed directory and choose **Connect and review**. Only this computer remembers its location. Files stay in place. Importing is a separate action.

A connected network row shows the service and the number of files linked
to the working project. A new folder can show zero linked files and still
contain media to import. If two folders share a name, search by the short
parent path shown in the list, for example `Left Camera/DCIM/001`.
Searching keeps the current picture on screen. Select the result in
the library or **Linked** to inspect that card's original. The inspector
shows its folder above the relative file name.

New files and candidates come from the selected folder. Issues and Linked cover the entire project. A search can include the folder's local display name or its portable ID. If the drive is missing the existing file status remains visible.

- **Issues** lists missing, changed or unreadable originals. Choose a row to inspect its saved path, digest, affected shots and project uses. Select a sample match in the inspector. A shows the proposed location. B keeps the current path. Follow a placement to check the shot in context, or audition the proposed audio with the speaker on A. Return to the original to relink. The check is repeated before writing and the result is one undoable human edit.
- **New** lists files outside the current selection of project sources and suggested matches. Tick the files to add and select Import. A full SHA-256 is optional at import. The initial picture samples the middle of a video. The small audio graph covers at most the first second. Full playback and source inspection are available after import.
- **Linked** lists existing files and indicates which passed the sample check. An unverified item has no saved digest. Use the agent's `verify_media` with `full: true` if a full digest is available and an exact check is required.

To reconnect a drive, click the link beside the folder or use **Reconnect folder** on an offline original. Choose the directory with the same relative layout. Compare **Current** and **Proposed**, then check the number of matching originals. If several cards have the same name, their local labels include a distinguishing parent when possible. Search using that name and a relative path such as `Left/DCIM/001`. Review lists mismatches before changing anything. A missing subset can stay offline if at least one original matches and you choose **Connect matching files**. Unreadable, unverified or different files block the change. Disconnecting only forgets that local mapping. Every working file and saved revision of the project uses the new mapping, including a version currently visible in A.

**Show source folder** on an offline picture or audio waveform brings the affected directory to the top. If A still uses files removed from B, **Only in A** shows how many extra originals the check covers. The matching files shared by both sides count once. Review checks both versions and flags a directory already in use by another card. Changing the comparison cancels an unconfirmed replacement. Reconnecting a card needed only by A leaves the file browser where it was. Choose **Retry originals** if the drive has returned to the same location.

When recordings move between services, select the network icon on the
existing folder row in Windows. Enter the new address at the level where
the saved relative paths begin. For example, if a clip was stored as
`DCIM/001.mp4`, select the directory containing `DCIM`. Review reads the
new originals for verification. A prepared preview can survive a matching
move, but cannot verify the move or replace a missing original in an export.

Refresh to retry a restored file without rewriting its locator. Close a candidate comparison with B or Escape. A comparison ends if its source changes. Edits elsewhere keep it in place and apply to both pictures. A relink updates the working file only. Previous revisions keep their own paths and require the matching media to remain available there.

### Add a render from Blender

Render an animation as a numbered series of individual PNGs, including transparency if needed. In **Media files** open **New** and clear the search. The first file of a contiguous group shows the count and a stack of pictures. Click that stack to select one moving asset. Clicking the filename selects one still. To choose a smaller group, tick consecutive files and enable **One render**.

Check the first and last numbers, duration and frame rate. The initial rate follows the selected sequence, or 24 fps if there is no sequence. Use minus and plus to change the input rate or click the rate to return to the sequence setting. Trimming from either end retains the rate. Turn off **One render** to select nonconsecutive stills. If the files change during a refresh, confirm the new selection before importing.

Choose **Import**. Review checks every PNG. Progress counts individual files, even when they form a single asset. An import can continue while you play the cut or open another working file. Return to the original file to see the result. If the working file or the selected folder mapping changed during the check, review the selection again before retrying. You can stop the check until the write begins. Once added, find the asset by name, by a frame such as `#1013` or by its filename. Open the match and step in either direction. The inspector follows the displayed file, even inside a clip starting between two frames. A missing frame appears under **Issues**. A matching first image alone cannot establish a recovery candidate.

### Acceptance checks

Use one entry in the library for images, video and sound. Scan the active media root on request, show files available for import and distinguish missing or changed sources from matches. Let the reviewer select several new files for a single explicit edit. Checking the folder, selecting rows and inspecting matches must be read-only. Keep file access and verification off the window thread.

Before importing, recognize unlabelled camera files by their pictures and recordings by duration. Flag an unreadable item next to its name. Visit the end of a large directory and return to the library. Unseen files should require no decoding, the monitor should keep its selection and a new scan must discard old pictures at reused paths.

The signed app must populate visible rows in an inactive, paused offscreen window without a screenshot, synthetic gesture or playback request. Ask for the media panel, wait for a completed scan and loaded samples, then compare the counts against the headless report. A capture that triggers layout can disguise a missing update.

Move an image shared by two shots, disconnect the music and replace a video with a different recording under the same name. Inspect saved paths, identities, candidate locations and affected shots before relinking. Never assume that the first candidate is correct. Check the chosen file again at commit time. A sample can miss changes. If a full digest was saved, require a full match for a native relink. A missing identity cannot establish a match.

Check failure on a changed candidate, a competing edit and a mixed import containing an invalid file. Verify undo, redo and reopening. The earlier revision must retain its own locator. Putting the file back and refreshing must recover its thumbnails, playback and waveform without editing. Changes made in the native library must use the same transactions as the agent, with the human recorded as the author.

## Editing while somebody watches

A rename, an unrelated import or an independent history update must leave playback and buffered pictures alone. New camera settings must replace affected pictures without restarting unchanged music. When the time mapping or sound changes, rebuild just the required clocks and waveforms. A lost history connection must leave the working document editable and show its detached state. Verify that new checkpoint names and branch heads appear on a parked window, that another project's history cannot be compared, and that the original history reconnects without a new edit.

If another editor changes the lens or moves a layer in the shot you are watching, the last complete picture stays visible until the update arrives. Look for the amber refresh icon above the picture. In a comparison, B shows **Updating…** while you are still looking at the previous pair. Its mark and lens readings stay with it. Wait for the new picture before picking another point. Switching inputs or replacing the underlying recording clears the old picture.

An edit in another shot can replace the upcoming frames without disturbing the one on screen. During a transition, either shot can change the picture even if the other side is selected in the inspector.

### Find the shots that changed

Open **History** and choose the revision to compare. The viewer stays at the frame you are watching. The amber count shows shots with picture edits in the current sequence. The counts beside the sequence name and **All** refer to individual changes. Several changed objects, camera controls and layers can belong to a single shot.

Click the shot number beside the amber count to visit an affected picture. With several shots, use the arrows on either side. A visit keeps your current frame if it is in range. Otherwise it chooses a frame in the longest affected interval. A changed dissolve opens inside the join and its hard-cut counterpart starts at the cut. A placement that was removed from B is still reachable on A by time.

The same shots have an amber edge on their filmstrip and a comparison button in **Shot order**. Each placement of a reused shot has its own link. Clicking the picture and the start time on the card keeps their usual destinations. You can follow these links with both revisions visible, use **Shift-0** to fit the shot and **Shift-L** to repeat it.

Click the filter beside **A/B changes** to read just the picture edits in the indicated shot. The shot's own camera and lens come first. The filter shows the matching count. Step through the details or play another part of the film without losing that list. The arrows beside the affected shot take the filter with you. Click the filter again to return to your previous list, or choose the sequence or **All**.

The count follows each shot and its inputs, including hidden layers. It describes the edit graph. An input may be invisible behind another layer or used only for part of the shot. Renaming a shot or layer keeps its entry in the component list without marking its frames. The same applies to notes, quality scores, proposed cameras, sound, sequence-wide finishes and unused assets. Changing a title's visible text marks its frames. Open any component to inspect its exact values and locations.

### Update a working file from History

Open History with the right panel visible. The working file and its base appear first. In version comparisons, **A** is the reference and **B** is the current picture. A short window keeps the letters beside the version names. Hover either letter to read its full role. The top bar shows whether the current version has unpublished changes.

Compare the base, a revision or a second working file. Open a named change to compare values, including layers inside shared scenes. The selected change stays open as you play. The playhead summary shows which shots you are watching and which side is in the affected range. Choose a placement to go there. Links to a placement removed from B open its time on A. Where the two ranges differ, the clock marked **A** compares by time at the earlier version's placement. The main link goes to B. A cut opens at the incoming boundary and a dissolve opens inside the overlap. A reorder highlights the placements involved in the change. The playhead stays at the same local time if it is already inside the affected range. Other links open at the middle of the occupied range. The inspector can follow a direct layer into its source.

If a branch advanced from the current base, use **Review update**. The monitor holds the working snapshot on B and shows the published head on A while a decision remains. A conflict offers the published and working values. Choosing a value changes the proposal only. Once it is valid, alternate between **Published** and **Combined** on A. Reordering the film keeps comparisons aligned by placement ID and local time. A missing placement has no counterpart on that side.

Use **Update working file** from Combined to apply one undoable step. The branch stays at the published head. The undo and redo controls act on the current working file when its controls are visible in History. Their shortcuts are Cmd-Z and Shift-Cmd-Z. Typing in search uses the text field's own editing behavior.

If a writer changes either input, the two pictures remain fixed and the update cannot be applied. **Review latest** loads the current pair and clears earlier choices. Escape leaves the update without writing and reconnects the live side. A normal A/B comparison keeps its reference fixed while B continues to follow edits.

## Find a movie in History

Open **History → Exports**. A freshly generated sample already has its final `first-light.mp4` recorded. Try changing a shot and selecting that row. The list shows the time of each export in your local time zone, a short ID, the sequence name, dimensions, duration, frame rate and the source of the edit. The change count refers to objects differing from its base. An export arriving from another process updates this list without moving the playhead or switching panels.

- Choose the magnifier to identify a local movie, even after a rename or move. This reads the selected file without importing it. **Full match** compares the complete digest. **Sample only** compares the size and selected bytes. Changes elsewhere can be missed. Playable matches appear before pending records. In each group the strongest checks appear first, then the newest entries with that strength. When several entries match, check the time and origin. The filtered list also follows exports completed by another writer. It reuses the bytes checked when you selected the movie. Use Refresh next to the name if the file changed or a new full record needs a digest the original lookup did not collect. The selected path stays in the current search in memory. Clear it with the cross beside the file name.
- Choose a completed row to open A/B. **A** renders the saved edit through the original media and the local folder mappings. It does not decode the compressed MP4. **B** follows the working file. Review starts in Camera at the shared time when possible. Temporary layer, grade and lighting overrides remain on B. Selecting a sound in the mixer later lets you listen to that placement alone.
- A saved film can play even after its working sequence was removed. The empty B strip indicates the gap. The speed and overlay lanes follow the available edit, with a side label. Exit comparison to return to the parked live sequence. If an original is offline, reconnect its directory and replay the same edit.
- A **Pending** match comes from an interrupted export. Select it to review the verification level. Only **Recover record** writes the pending entry to history after checking the movie again. Cancel to leave the project unchanged. Recovery keeps the working file, branch and movie intact.

Use [the agent](agent.md#find-the-edit-behind-a-movie) to make another working file from an export, measure the original mix or render a new version.

## Trace the current picture

A reviewer checking a cut in a long recording should reach the corresponding original frame, inspect its neighboring pictures and return to the cut. Inspector links preserve local time through shot offsets, clip in points and layer timing. Opening an independent item from the browser starts at its beginning.

Show each use in the project with its sequence, placement and time. Repeated uses of a source and audio placements need independent links. Jump to the corresponding instant when the inspected frame belongs to the occurrence. Otherwise show the occurrence start explicitly. Keep the parked sequence time unchanged until the reviewer chooses a destination. Test clipped layers, repeated placements, virtual shot clips, sound and separate sequences. Starting the original at zero, reporting an unused region as visible, or changing the working token would fail the workflow.

For a timed source, display elapsed time in milliseconds. Left and right should step to the preceding or following presentation sample when a recording has a usable timestamp index. In a saved selection, use the same clock translated by the in point and keep the out point exclusive. For a scene, animation, unindexed source or compound track, use the viewer's playback grid. The sequence always steps on its own authored frame grid.

### Find the recording in front of you

Choose the frame icon in **Library** to see **This frame**. Read down from the shot, through its clip or scene, to the original. During a dissolve each shot keeps its own set of inputs. In a comparison this list follows the working picture on B. In Canvas and Scene it follows the inspected shot. An amber clock means a later request is still waiting for the picture.

When you jump to another shot, the playhead moves first. The layer values in **Inspector**, the crosshair and the path stay with the picture you can see. If you were inspecting the outgoing side of a dissolve, that choice stays with the picture too. Click the selected layer's input to pause at the visible sample and open its source. Back takes you to that side of the dissolve. When another editor changes the shot, wait for the new picture before following a link.

A chevron beside a layer or overlay opens its nested inputs. The number below each chevron counts the rows inside. Use the double chevron above the list to expand or collapse them together. The selected layer appears in mint. The target button brings it back into view after you scroll. You can browse other rows while the picture advances. If a layer above your place disappears while you inspect another input, Back keeps the same row in view when it still contributes.

Click the layers icon beside a name to pause and reveal that layer in **Inspector**. The main composition stays in view for a direct layer. A deeper layer opens its own shot or scene at the sampled time. Use the back arrow to recover your outer selection, motion point and scroll position. If a shot appears twice in a dissolve, each icon follows its own use.

When comparing revisions, look under each name for a change. **Layer** refers to this use of the input. **Source** refers to the object itself. A blue chain or **Input** link leads to a change deeper inside. **Only B** marks a new source. A wide list can show the actual field, such as **Frame size**. Hover to read the values, or click the change to open its field in **History**. The picture and the selected layer stay in place. To open the source instead, click its thumbnail or name.

Click a name or thumbnail to pause and inspect that input at its own time. Use the back arrow to return to the picture you followed. For example, in the First Light sequence at 0.750 seconds the original opens at 1.000 seconds. Click the frame icon again to resume browsing. Existing filters and the search query stay in place in the full library.

If you leave **Original**, **Suggestion** or a clip framing comparison to inspect an input, the input may only have one view. Go back to recover the pair at the previous time. Each step remembers its own comparison. A lens change made while you were away appears when you return. If a linked shot keeps both panes open and you close them with **B**, they stay closed on return.

A magnifier marks a small drawing enlarged in the list. Pause and hover over its thumbnail to see the whole input. The mint box shows which part of its canvas is in the thumbnail. The main picture and timeline keep the original framing.

Moving thumbnails can reuse nearby pictures. Pause to request the exact sample. The list follows enabled inputs, including animated controllers and active sound placements. A thumbnail describes its own input before other layers cover it. An active sound can be silent.

## Distinguish the input from its placements

A still image has dimensions and project uses. A clip of that same image has an authored interval and can play. Show the appropriate controls for each. Space and frame keys on a still or empty monitor must not start a clock or produce an error. Every project use should identify the destination sequence, shot and time even after the section header scrolls away. Opening another input should reveal its own details. Try the last of sixty shots in a second sequence with the library closed.

## Inspect a moving subject

Open the [two-skier project](../README.md#follow-an-articulated-subject). At seven seconds, inspect the tracking target and the actual screen coordinate in Camera. Choose Canvas to see an amber diamond at the sampled point inside the expanded framing view. Choose Scene to see the taking camera, its frame, the connection to the target and the articulated parts.

Click the artwork in **Scene** to open its layer in the inspector. The pointer goes through holes and faint glows. For a filmed clip or a nested group, the outer layer is selected first. Open its input to inspect the parts. Clicking a matching layer in A reveals the corresponding layer in B. An empty area or an unmatched reference leaves the selection alone.

Drag to orbit and scroll to zoom. Press **X** to separate the layers of a flat scene for inspection. Scroll over the layer spacing control to adjust the gap. Press **X** again to close it. A spatial scene always shows its authored depth. You can select parts with the guides hidden.

In a sequence, when the shot and its scene share a name, click the name to inspect the shot or the icon next to it to open the scene at the corresponding frame.

In the camera view, **Layers** puts the current cast first. Among inputs in their time range, scenes with public or locally driven controls appear first, followed by other scenes and then individual drawings. This also works when different placements of one scene take turns. Disabled and out-of-range inputs stay available below the current ones. Each group follows stack order. Fades, changes in depth and preview visibility leave the rows in place.

Keep the pointer over the inspector, open a layer's details or scroll down to hold the order while the picture changes. Move the pointer away with the details closed and the list at the top to follow the picture again. For a nested scene, **From** and **To** show the boundaries on the parent clock. Before entry its thumbnail and controls show the entrance pose. After exit they show the last sample inside the span at the review frame rate. **At entry** and **At exit** mark held control readings. Open the thumbnail to inspect that pose, then go Back to the original playhead.

A nested scene stays above output effects even when it is the only layer. On shots with these inputs and camera motion, the compact camera header keeps zoom and key navigation above the groups. Expand it for full settings. A character can have one row for the whole performance. The thumbnail shows the current pose. The count includes layers directly inside that scene. During a fade the row shows the placement's opacity and the thumbnail keeps the whole figure visible, even at 0%. Parts hidden inside the scene stay hidden. A closed eye icon only mutes the preview. Click the thumbnail to open the full scene, or use the eye or solo button on its row to preview the entire group. Use the hierarchy button to return to stack order. Changing this order affects the list alone.

When the layer drives a shared scene, its thumbnail opens the input with that layer's motion. The chain icon beside the source name switches between this performance and the shared motion. The picture, part previews and morph readings follow the switch. Following a filmed clip through its shot name to the scene preserves this choice. A camera tracking a part follows the same pose. Scrub on the source clock. Outside the portion used by this layer, the source shows its shared motion. Opening a held frame preserves the instant you picked, even if another instant uses the same drawing. Use Back to return to the containing shot or play through the entire hold. Opening the scene directly from the library always starts with its shared motion.

For an articulated scene, **Layers** starts with the roots of the attachments. Use the arrow beside a group to show or fold its children. Its thumbnail shows the connected artwork. The hierarchy button beside the heading switches to the full layer stack and back. Choose a name to inspect its pose. Choose the thumbnail to open that part's input, including the original drawing at the root of a folded group. The blue hierarchy link in a part's details opens its root. Folding a branch during follow keeps the same framing. Use the **Selected** link on the folded branch to reveal the tracked part again.

Under **Motion**, expand **lead-turns** and choose **grip**. Review reveals the glove on the leading skier. Follow its parent back to the skis. Open **echo-turns** and choose **grip** again. The second skier's glove uses the same curves with a different offset. A layer under an IK shoulder can reach for a goal in a different branch. Follow the links under its pose to check both ends of the constraint.

Expand a layer in **Inspector**. Read across a coordinate to see how the drawing got there. **Base** is the value saved on the layer. **Motion** includes its animation and bindings. **Scene** includes the movement of its parent and the effect of constraints. A highlighted value differs from the one to its left at the displayed precision. Hover over the row for more digits. Select a parent, aim target, IK segment or goal to reveal the related row.

**Z** gives the layer center before temporary spacing. **Z scale** multiplies depth on a solid or in a nested scene. With a lens active, compare the blur radius at **Center** with the radius at the marked **Point**. The two can differ on a tilted or deformed surface. The point reading follows its visible guide. Switch views with the selected layer in sight to keep its controls visible. Scroll away to read a different section without returning to that layer at each view change.

A white outline marks the selected part in Scene. Green segments indicate bones. Blue indicates aim. Red marks an unreachable goal. Press F to follow the selected artwork through playback. For a filmed scene, the white selection outline and the observer use the parts inside its camera frame and any finishing overlays to skip empty margins. A single image or video still uses its full rectangle, including transparent pixels. In A/B, both views follow the selected part when the same shot moves to another scene and retains the layer ID and its input. A second F restores the full scene view with its previous orbit and zoom. Press G in Scene or Canvas to hide or show guides. These controls leave the edit and taking camera alone.

The eye and **S** on a group affect all the attached artwork. **This layer only** has separate switches for the drawing at its root. In stack order each row controls one layer. Hiding a controller leaves the animation it drives intact. Solo temporarily lifts hidden groups around the target. Eyes inside it keep their settings. Use the **×** beside **S** above the picture to end just that solo, even with the inspector closed.

Solo a layer or group in a scene to see it through the shot camera. Titles, unrelated scenery and other pictures in a transition disappear. The subject keeps its own effects, the camera processing and its share of the transition. A repeated subject stays visible in every active placement. Solo on an output overlay still shows the picture underneath it.

The checkerboard makes transparent areas clear. On a comparison, **Group absent** means the other version has no matching group. You still see the other version in context. **No active parts** means the group is present with no active drawing. A different shot or source can play while the solo waits for its next appearance. Monitor controls and [timeline filters](#follow-a-scene-across-several-shots) work independently.

Use the diamond beside a motion cue to open its curves at the binding's local time. Compare the two checkpoints. Named channels align by role and property on both sides even after reordering. Choose a use of the animation to go to its corresponding moment in that shot. Return with Escape to leave the sequence playhead parked. The rig continues to solve with every controller while you inspect a single part.

The native socket accepts `{"op":"layer_details","scene":"downhill","layer":"lead-arm"}` when inspecting that scene, `{"op":"frame_layer","enabled":true}` in Scene and `{"op":"guides","visible":false}`. Pass a null layer to collapse details. The viewer keeps guide visibility in its local workspace. Motion edits and historical queries use the [headless interface](agent.md#animate-a-subject-and-track-a-point).

A camera or rig can point to **Rigid UV** or **Surface UV**. Both start from a normalized point on a layer, measured from the upper left. A rigid point follows the whole rectangle. A surface point moves with the deformed artwork. Select the named target to inspect its own layer. In **Scene**, expanding a layer shows its grid dimensions and current deformation amount. The light outline follows the displaced outer edge. Blue lines follow interior rows and columns. Very dense grids show a subset of the lines. Press G to toggle guides and F to frame the selected layer. The amber diamond marks a tracked point. Compare the attachment position with the artwork during playback. An eye switch hides its artwork for review but keeps the target available to the rig.

Press **P** in Scene to trace the current shot. The amber path follows the taking camera. The cyan path follows the selected layer or the camera's target. Expand a different layer to compare its motion with the camera. A tracked layer uses the tracked point. Other layers use their center, following the posed surface when the layer has a mesh. A camera-free 2D or 3D scene shows the selected part alone.

**Option-click** a visible detail in Scene to measure a specific point. Try a window on the gondola in First Light. The cyan crosshair follows that spot on the layer while the shot plays. The numbers beside the pictures show its position in the taking frame, world Z and, where available, optical blur. The violet value marked **Point** can differ from the **Center** reading in the inspector. On a wide display the UV percentages give the location on the layer from its upper left.

The mark follows the surface through mesh deformations. On moving footage, it stays at the same image coordinates even if an object in the video moves away. For a nested group, open its scene first. The outer image of a filmed clip is available as one surface. A solid or a folded region with multiple possible locations cannot give a unique point.

Press **1** for Camera after marking a detail. The finished picture starts clean. Press **G** to show the same cyan crosshair through each taking camera. Zoom in to compare the same detail at a larger scale. Press G again to hide it. A filmed clip uses the selected shot's own time. In a dissolve the mark follows the side selected in the inspector. In a wipe, look for it only where that side contributes. Selecting a point on a layer does not test for another layer in front of it on subsequent frames.

Press **2** for Canvas. The mark follows the drawing even beyond the green shot frame, while the amber diamond stays on the camera's tracking point. Canvas and Scene share their guide setting. Camera remembers its own setting for this mark. Original, suggested framing and grade comparisons keep their own guides.

For a close look at the gondola window, press **F** in Camera or Canvas, or click the focus corners beside the guide button. **Following** keeps the marked spot centered in each version as you play. Toggle the crosshair with **G** to see the detail underneath. The display starts at 2× if fitted. Use the monitor menu to change the scale.

Open the monitor menu to compare **Marked point** readings. **Render scale** shows the fraction of shot resolution delivered in the preview. The **Shot** and **Preview** columns give the estimated optical blur radius in pixels at each size. A dash means the mark or optical reading is unavailable. To examine a small radius, increase **Preview resolution** first. Display zoom only enlarges the pixels already rendered.

Each side moves independently, so use this view for sharpness. Near an edge you may see space around the picture. **A only**, **B only** or **No point** means a side without a projected point shows the full picture. Press **F** again to restore the previous framing and compare the actual displacement. Dragging a magnified picture takes over as a manual pan.

Press **3** to return to Scene. P hides the paths temporarily. Press **Shift-P** in any of these views or click the crosshair in the path legend to clear the mark and restore automatic tracking or the layer center. Selecting a different layer clears the mark. Returning from an input restores the parent's point. This is local review state. The camera, its tracking target and the export stay unchanged.

When a shot has been rebuilt on a different stage, select the part on either picture. Review matches a retained layer by its ID and input. Each side uses its own pose and tracking anchor until you mark a point. A marked point uses the same layer coordinates on both sides. **B−A** shows the displacement of that point in the taking frame. Positive X is right and positive Y is down. Equal shot sizes use shot pixels. Different sizes use percentages of frame width and height. The reading includes changes of composition, timing and camera. It disappears when the point is unavailable on either picture. **No match** means there is no corresponding part on that side. The camera can still move and track its own subject. **Inactive** marks a layer outside its visible interval. Hiding a layer for review only affects the scene whose visibility you changed.

Read the solid line as the past and the dashed line as the way ahead. Arrows indicate direction. At 100% the observer fits the sampled camera and subject path. The set stays still while the camera moves. Rotate to inspect the same path from a different direction. Zoom to crop in, or press F to follow the part. A second F returns to the overview. G hides the marks without changing the framing. The X and Y values measure the current point inside the taking frame, from the upper left. Look for an inactive part, an input hold or a point outside the frame when the picture seems to stop following a movement. A long or complex shot shows a sampled path. The current reading comes from the displayed picture even between marks.

During a dissolve, select the other placement to see its path. In a version comparison each side follows its own placement and camera. Hiding the artwork removes its cyan trail while keeping its influence on the camera. G hides the guides together. Press P to bring back the paths, or use Reset Preview to clear them. The [motion query](agent.md#inspect-a-camera-and-a-moving-part) returns the underlying positions without changing the viewer.

## Review a focus pull

Open the [layered cut](../README.md#inspect-a-layered-cut). Compare the `four-views` checkpoint with the published `focus` version. At three seconds the two cameras also appear in opposite corners. At seven seconds the dissolve has finished. Advance through the following second to see the mountain soften while the passengers come into focus. The screen caption stays sharp.

In Camera, read the current aperture and focus distance in the inspector. For each active layer the next row gives the Z coordinate and the blur radius in shot pixels. Small radii stay numeric. The layer center and a mark near its edge can have different values. The values describe the taking camera even when the monitor shows another view. In Canvas inspect the extended view with the same focus. In Scene, look along the beam from the camera. The dashed purple rectangle cuts it at the focus plane. It can coincide with the green frame. Press G to remove or restore guides.

In Scene, select a layer and compare its center below each picture. With a [marked point](#inspect-a-moving-subject) visible, the cyan Z value and optical reading follow that point. **2D** or **3D** identifies the scene when there is room. **Z** follows the posed layer in world space. Separating the layers with X and orbiting the observer leave the reading unchanged. Hover to see the distance along the taking camera's axis and where the center lies relative to its focus plane. The purple radius describes that one point in shot pixels. A tilted surface can be sharp at its center and soft at the edges. **Not shown** means the other picture has no visible match.

In History, inspect a Camera or Lens difference. Each **Setting** comes from that version of the shot. The **Frame** row follows the corresponding displayed picture through focus pulls, motion and playback. Hover for shot time and units. Two samples of the same shot can appear in outgoing and incoming order at a dissolve. Pin a placement to isolate its contribution. **Outside shot** means the inspected shot or pinned placement is absent from that picture. Use the crosshair beside the previous and next change controls to return to the pinned shot without closing the detail. The crosshair turns amber when the shot is away.

At five seconds, select **Focus target** to reveal the tracked layer and its solved transform. Select **Following** on a tracked shot to see what controls framing. Either jump preserves the shot and clock. At seven seconds open **Ridge to gondola** in the camera section to inspect the distance and aperture curves alongside the pan. Escape returns to the same picture. These actions leave the edit untouched.

## Inspect a lit set

Open the scene to see the model layers above the lamp list. The motion and light icons in the **Layers** header scroll directly to those sections when available. Use the layers icon in either section to return. These buttons keep the current part expanded, the observer in place and the playhead at the same time.

Under **Lighting**, each lamp shows its current intensity and, for animated lamps, the number of keys. A **Diffuse** lamp lights the surface color. A **Specular** lamp adds only a reflection on glossy materials. A lamp without either restriction does both. The eye switch affects only your preview.

Select a model layer with a shape control. Its inspector gives the vertex count and the signed weight at the current frame. Step across a bend and inspect the outline and moving light in Scene. Opening the raw geometry shows the original shape. Use the layer portrait to see the shape in that placement.

Expand a model layer to see its material. **Glossy** lists the highlight color and exponent. A larger exponent concentrates the highlight into a smaller spot. Turn the scene with the observer to see the reflection move while the taking camera stays fixed. A diffuse surface has no highlight. Unlit materials bypass both forms of lighting.

In [Blue hour](../README.md#inspect-a-miniature-from-three-cameras), Camera shows the shot as it will appear in the export. Canvas widens the framing around the same gate. Scene shows the set, the taking camera and its beam. The dashed violet outline marks the focal plane. The target diamond follows a specific point. A small sun marks a point light. An arrow shows the direction of incoming light. G hides the guides. The eye beside a lamp temporarily disables that light. A light from an outer scene illuminates instances that inherit their environment.

Expand `lift` in Layers. The selected subject gets a box drawn around its posed geometry. F follows that box through playback. The inspector shows a nested stage's frame size and Z multiplier, a model's scale or a card's dimensions. An image, title or selection can provide a model's texture. Follow the linked shape to see the mesh alone in a neutral studio, or open the texture to inspect the artwork. Previewing an asset never adds a camera to it.

Inside a scene, a placed model has a preview of its own. Two layers made from the same panel can have different colors, grids, poses and movie textures. Pin the scene to see the painted models separately along the timeline. A static layer needs only one picture. A changing layer has timed samples, including through a held frame. Pause to see the current sample beside the layer name. For a material that inherits lights from a parent, this isolated view uses the model's own scene lights.

Expand the layer to see its opacity and the grid amount above its transform values. An arrow between percentages shows the change from the authored opacity to the value at this instant. The eye only controls preview visibility. Crossing translucent layers can change order across the frame, so compare both sides of the intersection in Camera, then orbit the same layers in Scene.

A single expression can fade one drawing out as another fades in. Check its reading on the layer that places the scene and open the scene to see the shared values. For a cutout, inspect the film that contains the **Erase** layer. An opaque area of that mask makes a hole in the film. Return to the placement to see the background through it.

Open the station at four seconds, drag around to the rear, then open the trail sign and expand `ink`. Follow the lettering and return. Each input has a separate view. The sign keeps its own orientation and selection, and the station keeps the rear view. A direct library selection starts a fresh path. The local workspace keeps these views through a restart. When a collaborator removes the current input, the closest surviving parent takes its place.

The uses of an input show the sequence, shot, layer path and destination time. A still keeps the parked time inside that use or lands at its midpoint elsewhere. Following a scene use opens the corresponding outer layer. The current camera mode stays selected. A collaborator can continue editing another shot without moving this view.

## Inspect color on a moving picture

Open the [Sunrise example](../README.md#match-the-color-across-a-cut) and choose the three-sector Color icon beside the mixer. The inspector follows the picture on the working side. Expand a grade to see its settings and table. The usual shot inspector shows the same grade in order relative to blur, captions and other effects.

1. Park at three seconds. **cabin** belongs to the close-up and **valley-air** belongs to the wide shot in the lower left. Start a comparison on **valley-air**. A skips this pass. B includes it. Both views follow further edits to the shot and sequence. Each monitor keeps the other effects, the same time and the same sound.
2. Play across four seconds. The wide shot appears twice during the wipe. Inspect its two layer paths and local times. A single switch controls both uses. A comparison can stay open outside the selected shot. The label indicates when that pass drops out of the picture.
3. Use **B** to end the pair. At five seconds expand **print** and follow **Sunrise**. The left half shows reference patches and the right half shows the table at full strength. Inspect the neutral ramp, shadow and highlight steps, skin tones and saturated colors. A link from a grade opens in its input space. Switch between **sRGB** and **Linear** to test the interpretation. Choose **Back** for the prior view, or choose a listed use to reach the grade in that shot.
4. Compare **print**. Turn on the histogram and the striped warning icon. Red, green, blue and white lines show the display channels and luma on a shared log scale. The percentages count pixels with at least one channel below zero or above one before display clipping. Blue and gold stripes locate those regions on the picture. Inspect a pinned frame at full size for a [delivery reading](agent.md#grade-a-shot-and-measure-the-output). Preview resolution, especially in A/B, can change the counts.

The percentage beside a grade is its strength at the displayed instant. A curve icon marks an animated mix. The percentage beside a table controls only that table inside the grade.

The eye bypasses a grade temporarily. **Esc** clears preview overrides. Changing views, choosing a space for the chart, enabling warnings and comparing a grade leave the working file alone. The active Color panel uses Camera. Opening an input, switching to Canvas or Scene or closing Color suspends the scope work. Starting a revision comparison uses the separate history controls.

## Edit color and filters

Pause on the frame you want to change and open the three-sector **Color** button.
Choose **+ Shot** for the inspected shot, including every use of a shared shot.
Choose **+ Sequence** to affect the complete composite. The palette shows the target
name and warns when other uses will change. Opening the palette leaves history alone.
Choosing a look adds an editable pass at the end of that owner's stack.

* **Correction** starts neutral. Warm, Cool, Mono, Matte and Punch start with
  editable tone settings. **Mix** controls the whole pass. Drag a rail to preview
  the result in the monitor, including in A/B. Release to record one edit or press
  **Esc** to cancel. Use the minus and plus buttons for increments or select the
  number to reset it.
* **Filters** combines sharpen, glow, vignette and grain. Each starts at zero in
  a neutral pass. Choose one from the palette to add it as a separate pass.
* **LUT** lists imported `.cube` assets. Pick a table, set its strength and choose
  the space it expects. The table link above the controls opens the inspection
  chart. Switching chart space there changes the chart alone.
* Expand a named pass and choose **Tone · Filters · LUT** to jump to its controls.
  The header keeps the pass name and shared use count visible as you scroll.
  Click it to return to that pass. Move it earlier or later using the arrows
  beside its position. The tooltip identifies the neighboring pass or overlay.
  Place a look before a title to keep that title's original colors.
* Click the diamond for a value to add a key at the current local time. A filled
  control marks a key here. Move to another frame and adjust to create the next
  key. Click an existing key to remove it. Removing the final key holds its value.

The eye and A/B buttons let you inspect the result without writing an edit. End
the comparison before using Undo or Redo. On Windows use **Ctrl+Z** and **Ctrl+Y**
or **Ctrl+Shift+Z** in Color or History. On macOS use **Command-Z** and
**Shift-Command-Z**. Publishing remains a separate action in History.

## Listen to one placement

Choose the sliders next to **Audio** or in the inspector header. The shot strip and ruler stay visible. The space below them shows the audio placements for the side you hear. Time zoom and scrubbing work across every row. Non-overlapping cues share a row. With many simultaneous sounds, choosing a placement in the scrolling list reveals its row.

In the [cable car example](../README.md#hear-the-lift-pass-overhead), pause at 3 seconds and select **tower**. The original wheel pass has reached 1.5 seconds. Choose the arrow to open the trimmed clip at 1.25 seconds or select the recording row to go straight to the original. Go back to return to **tower** at the same picture. The second pass, **return**, uses a quieter trim of the same wheels. The working side offers these links. The reference side identifies its own recording without redirecting to a possibly different working asset.

- The **S** button lets you hear one placement alone. Other sounds dim. The bottom waveform follows the audible mix. Press it again or use the reset arrow for the whole mix. Opening a source, closing the mixer, switching sequences or changing comparison sides clears solo. These choices leave both project files and the exported soundtrack alone.
- At rest the two bars show the highest sample in each channel over the entire mix or soloed placement. In playback they follow the preceding 80 ms of audible time. The figures are in dBFS before clipping. Red indicates an overload. Row peaks are measured after each placement's gain and balance. An individual high peak can cancel against another sound. Check the combined bars too.
- The gold line is the volume multiplier. The waveform already includes it. The curve scale includes unity and expands for boosts. **Placement** times run from the start of that cue. **Recording** times follow the original through trims. The arrows visit keys inside the trim and pause. A final key at the exclusive end cues the last playable sample. **Now** combines the curve and gain before stereo balance.
- Compare `tempo` and `mix` in **Time** mode. Switch the speaker on A or B to change both the sound and the placement list. The two versions have the same picture timing. Only `mix` contains wind and wheel passes.

## Comparing sound and motion

Select an audio source or an animation, then choose a revision from History or press B. Both panes should refer to the same object and local time. Align the time axes and the ranges of matching motion properties. Preserve channel colors across reordered keys or properties. A deleted or incompatible earlier asset must be identified on side A. Check the two plots and the position marker, including different durations and values.

When both sources are audio, audition either side on its own at the working playhead. Keep the current source duration as the playback range. A shorter reference falls silent past its end. Closing comparison or changing subjects restores the working sound. Never mix the two versions together, write an edit or change system volume. Video sound still plays on demand. Opening a long recording to inspect one frame should never trigger full-length waveform analysis for a hidden graph.

## Delayed playback and competing readers

Exercise a clock that jumps beyond the last prefetched frame. While waiting for a new picture, present the newest available pair at or before the clock. Never show a future frame, replace a newer one with an older result or accept a frame from a previous generation. An explicit seek, a step or a paused frame must still match exactly.

Compare two trims of the same long recording several seconds apart while the library and filmstrip request samples. Repeated seeks between distant frames on every tick would defeat preloading. Keep decoder reuse bounded and measure both the timing and the actual images on each side. Report lag measurements separately from physical display drops.


For a photographed scene, the thumbnail shows the stage before camera framing and effects. Click it to inspect that stage. The camera button on the same row opens the framed input at its clip time. Both follow this use of the scene, including local controls. Composed scenes show Layers first so a long list of morphs does not hide the other characters.
