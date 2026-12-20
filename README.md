# Clip Review V2

Clip Review is a native editor for collaborative video work. An agent can assemble a cut, revise a shot and export it through code. A person can inspect the same project in GPUI, follow an edit back to a source and compare alternatives without changing the cut.

Start with the [architecture](docs/architecture.md), [delivery plan and acceptance workflows](docs/plan.md) and [agent and testing guide](docs/agent.md). The plan distinguishes intended behavior from verified features.

## Versions

The local Git tag `v1` preserves the last V1 tree. The original branch and installed V1 application remain usable. This branch develops V2 in the same repository. It has its own project format, working files and application bundle. No V1 file migration is required.

Keep all private media, projects, test captures and installations under the ignored `local/` directory. Use synthetic inputs for automated checks.

## Try a cut

On a Mac with Metal, run the following commands from the repository root. Use an unused directory name each time.

```sh
mkdir -p local
cargo run -p review-demo -- local/first-light
cargo run -p review-agent -- --project local/first-light/first-light.review '{"op":"history"}'
cargo run -p review-agent -- --working local/first-light/take.changes '{"op":"cuts","sequence":"film"}'
```

First Light is an original nine-second example. The opening selects a range of a compressed video. Two shots then film the same layered alpine crossing. Both reference a reusable animation and moving clouds. A stereo score runs across both cuts. Compare the `assembly` and `close-up` checkpoints. The example also produces a PNG poster and H.264/AAC movie alongside the editable project and working copy. Only the generator is tracked.
