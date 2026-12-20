# Clip Review V2

Clip Review is a native editor for collaborative video work. An agent can assemble a cut, revise a shot and export it through code. A person can inspect the same project in GPUI, follow an edit back to a source and compare alternatives without changing the cut.

Start with the [architecture](docs/architecture.md), [delivery plan and acceptance workflows](docs/plan.md) and [agent and testing guide](docs/agent.md). The plan distinguishes intended behavior from verified features.

## Versions

The local Git tag `v1` preserves the last V1 tree. The original branch and installed V1 application remain usable. This branch develops V2 in the same repository. It has its own project format, working files and application bundle. No V1 file migration is required.

Keep all private media, projects, test captures and installations under the ignored `local/` directory. Use synthetic inputs for automated checks.
