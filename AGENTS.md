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
