# V2 design and reuse

- Follow the agreed [architecture](docs/architecture.md) and [delivery plan](docs/plan.md). Update the design and its acceptance cases together when a product decision changes.
- Design V2 independently. Reuse V1 implementations only when they fit the new architecture without compromising its design. Never introduce compatibility requirements, abstractions, or dependencies solely to accommodate existing code.
- Define the V2 responsibility, interface and failing workflow first. Then inspect the corresponding implementation at the frozen `v1` tag. Extract a self-contained implementation, adapt an algorithm, or write it afresh. Judge the resulting design and behavior. The size of the diff and the percentage reused carry no weight.
- Give each extraction a focused test in V2. Describe what came from V1 and why it fits in the commit or the design notes. Keep old data formats, UI assumptions and historical compatibility branches out of the new core. Keep V1 available through Git.
- All edits must be expressible through the headless editor API. The agent and the native UI share transactions, validation and change notifications. View navigation, preview visibility and the observer camera must leave project history and working copies untouched.
- Keep tracked documentation, code comments and conventional commit messages in English. Use relative paths and generated fixtures. Exclude machine identifiers, personal information, real project data, media, working files, exports and local application bundles.

# Audio privacy

- Keep audio on the local machine by default. This applies to recordings, video soundtracks, music, extracts, mixes and exports. Never use Base64, data URLs, byte dumps or inline audio to pass sound through model context, tool output, logs or chat. Rendering an audio block instead of printing the encoding still transmits the sound.
- An editing, listening or quality check request does not authorize sending audio to a conversational model or a remote service. Get explicit permission for the specific excerpt, destination and purpose before any such transfer. Share local paths for playback in Clip Review.
- Use the local agent's `measure_audio` and local decoders to check levels, peaks, silence, duration and cuts. For speech boundaries, prefer offline voice activity detection or offline transcription with networking disabled. Return only the timestamps, flags and aggregate values needed for the decision. Keep transcripts and sample arrays local. State what remains unverified when measurements cannot settle a listening question.
- Pipe samples directly between local processes. If temporary extracts are necessary, use a private directory and remove only the extracts created for that check. Preserve original files, project assets and exports.

# Goal completion and product quality

- The user owns the closing decision for the ongoing Clip Review polish goal. Keep it active until the user explicitly asks to close it. Continue working between reviews. A progress report, an installation, a review with no new findings or a period without feedback does not authorize closure.
- After each pass, review the editor again as someone encountering an unfamiliar project. Look beyond the last checklist and keep track of remaining friction, why it matters and what to try next. Share progress without waiting for a new prompt.
- Before implementation, write down the user's intended outcome, the workflows that must work end to end and what would count as a failure. Keep these criteria tied to the original request as the work is split into milestones.
- Treat implementation, integration, review and polish as distinct stages. Passing tests, a successful build, a commit or a working demo closes a milestone. Each goal still needs a separate acceptance review.
- Review the integrated result from the user's perspective with representative projects or realistic fixtures. Inspect actual output and interaction, including transitions between states, edge cases and related workflows. Treat a reported example as a starting point and look for the same problem elsewhere.
- Proactively find and fix friction, inconsistent behavior and quality gaps. Repeat the affected workflows after each pass and look for regressions. Continue while another pass can materially improve the requested outcome. Do not wait for the user to identify the next flaw.
- Before marking a goal complete, revisit the original outcome and report what was exercised, what improved and any remaining limitations. Keep the goal open while required work or meaningful verification remains. Surface blockers and scope decisions explicitly. Never silently turn unfinished requirements into follow-up items.

# Native review

- Open a requested project in the working viewer as soon as it loads reliably in isolation. Share what is ready and disclose any approximations. Continue migration, comparison and polish on disposable copies while the user reviews the first usable cut.
- Keep review and explanation inside Clip Review. Needing a separate web page, report or viewer to show how a cut was made reveals a gap in the editor. Improve the existing native workflow and verify it on the working project through an isolated copy.
- Derive shot summaries and source links from the cut being viewed. Let people move from an overview to the relevant picture, layer, source and comparison in the same window. Keep review actions free of edits.
- Only produce a separate presentation when the user explicitly requests one.

# Interface conventions

- Prefer an icon over a text label for familiar actions, especially buttons. Reuse the same icon for the same action across the editor.
- Give each icon button an accessible name and a tooltip with its action and applicable shortcut. Make selected, unavailable and in-progress states clear.
- Keep text where it carries identity, values, or distinctions a symbol alone cannot convey. Examples include sequence names, timecodes and the difference between restoring a revision and previewing it.

# Automated testing

- Use offscreen viewers, private sockets and disposable fixtures or project copies for automated UI checks. Never bring a test window to the foreground or send input to the working editor as part of a test.
- Use the agent API and GPUI scene readback for layout checks. Verify that test windows stay hidden and inactive, including across focus requests. See [the test workflow](docs/agent.md#test-the-native-workflow).

# Local application updates

- Always run the latest verified native Clip Review V2 for the user to review. After validating editor changes, install the new local bundle. Start it even when the previous viewer was closed. If it is already running, update that session without opening a second working viewer. Use `--no-activate` and preserve the project, private agent connection and viewing position. Verify both the installed executable and the running build.
- In a supervised command session, launch with `bash tools/review-macos.sh --wait`. Leave the session attached after startup verification. Confirm the viewer from a second command before continuing.
- An open working copy does not block an update. Leave edits and checkpoints alone. Keep update and restore operations separate from automated testing.
- During V2 development install the V2 app separately. Preserve the frozen V1 installation, its connections and its projects. Apply the update and resume checks above to the matching application generation.
