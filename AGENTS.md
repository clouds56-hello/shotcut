# Interface conventions

- Prefer an icon over a text label for familiar actions, especially buttons. Reuse the same icon for the same action across the editor.
- Give each icon button an accessible name and a tooltip with its action and applicable shortcut. Make selected, unavailable and in-progress states clear.
- Keep text where it carries identity, values, or distinctions a symbol alone cannot convey. Examples include sequence names, timecodes and the difference between restoring a revision and previewing it.

# Automated testing

- Use offscreen viewers, private sockets and disposable fixtures or project copies for automated UI checks. Never bring a test window to the foreground or send input to the working editor as part of a test.
- Use the agent API and GPUI scene readback for layout checks. Verify that test windows stay hidden and inactive, including across focus requests. See [the test workflow](docs/agent.md#test-the-native-workflow).
