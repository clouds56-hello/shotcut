# Goal completion and product quality

- The user owns the closing decision for the ongoing Clip Review polish goal. Keep it active until the user explicitly asks to close it. Continue working between reviews. A progress report, an installation, a review with no new findings or a period without feedback does not authorize closure.
- After each pass, review the editor again as someone encountering an unfamiliar project. Look beyond the last checklist and keep track of remaining friction, why it matters and what to try next. Share progress without waiting for a new prompt.
- Before implementation, write down the user's intended outcome, the workflows that must work end to end and what would count as a failure. Keep these criteria tied to the original request as the work is split into milestones.
- Treat implementation, integration, review and polish as distinct stages. Passing tests, a successful build, a commit or a working demo closes a milestone. Each goal still needs a separate acceptance review.
- Review the integrated result from the user's perspective with representative projects or realistic fixtures. Inspect actual output and interaction, including transitions between states, edge cases and related workflows. Treat a reported example as a starting point and look for the same problem elsewhere.
- Proactively find and fix friction, inconsistent behavior and quality gaps. Repeat the affected workflows after each pass and look for regressions. Continue while another pass can materially improve the requested outcome. Do not wait for the user to identify the next flaw.
- Before marking a goal complete, revisit the original outcome and report what was exercised, what improved and any remaining limitations. Keep the goal open while required work or meaningful verification remains. Surface blockers and scope decisions explicitly. Never silently turn unfinished requirements into follow-up items.

# Native review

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

- After editor changes pass validation, update the local Clip Review app bundle. If the working editor is open, relaunch it on the new build with `--no-activate`. Keep its project, agent connection and viewing position. Verify the running build as well as the installed executable.
- A workspace draft does not block an update. Leave edits and checkpoints alone. Keep update and restore operations separate from automated testing.
