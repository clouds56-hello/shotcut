// Run with Bun from the project root. This previews three picks without
// creating a version or changing any flags, notes or source metadata.
type Clip = {
  segment_id: string
  start_ms: number
  end_ms: number
}

type State = {
  revision: number
  rendered_revision: number
  window_visible: boolean
  settled: boolean
  media: string
  edit: { mode: string, error: string | null }
}

type Reply<T> = {
  ok: boolean
  error?: string
  data: T
  state?: State
}

const socket = Bun.argv[2]
if (!socket) throw new Error("Pass the viewer socket as the first argument.")

function request<T = unknown>(command: Record<string, unknown>): Reply<T> {
  const proc = Bun.spawnSync(
    ["./target/debug/clip-review", "agent", "--socket", socket],
    { stdin: Buffer.from(JSON.stringify(command)) },
  )
  if (!proc.stdout.length) throw new Error(proc.stderr.toString())
  return JSON.parse(proc.stdout.toString())
}

function waitForViewer(): State {
  // Only repeat the read. An earlier edit may already have taken effect.
  for (let attempt = 0; attempt < 4; attempt++) {
    const { ok, error, state } = request({ op: "wait" })
    if (!ok && state && (!state.settled || state.rendered_revision !== state.revision)) continue
    if (!ok || !state) throw new Error(error || "Missing viewer state.")
    if (state.edit.error) throw new Error(state.edit.error)
    return state
  }
  throw new Error("Viewer still busy. Check its state before retrying.")
}

if (waitForViewer().edit.mode !== "review") throw new Error("Start in source review.")
const picks = request<{ picks: Clip[] }>({ op: "picks" })
if (!picks.ok) throw new Error(picks.error)
const shots = picks.data.picks.slice(0, 3).map(({ segment_id, start_ms, end_ms }) => ({
  segment_id,
  start_ms,
  end_ms: Math.min(start_ms + 2000, end_ms),
}))
if (shots.length < 3) throw new Error("This example needs three picks.")

const change = request({ op: "sequence", shots })
if (!change.ok) throw new Error(change.error)
const state = waitForViewer()
if (state.revision !== change.state?.revision || state.edit.mode !== "sequence") {
  throw new Error("The active sequence changed during the request.")
}
if (state.media !== "ready") throw new Error("Check the media for the first shot.")
const edit = request({ op: "edit", action: "export" })
if (!edit.ok) throw new Error(edit.error)
console.log(JSON.stringify(edit.data, null, 2))

export {}
