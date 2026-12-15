// Run from the repository root against an open test sequence. This writes
// two edits (append a photo and replace A2), then renders a new MP4.
import { resolve } from "node:path"

type Request = Record<string, unknown>
type Asset = { asset_id: string, kind: "image" | "audio" }
type Pool = {
  ready: boolean
  selected: Asset | null
  error: string | null
  imported_ids: string[]
}
type State = { settled: boolean, assets: Pool, edit: { error: string | null } }
type Timeline = { timeline_id: string, duration_ms: number }
type Job = {
  id: number
  status: string
  output: string
  error: string | null
  is_current: boolean | null
  changed_inputs: ("timeline" | "music")[] | null
}

const [socket, target_sequence, photo, music] = Bun.argv.slice(2)
if (Bun.argv.length !== 6 || !socket || !target_sequence || !photo || !music) {
  throw new Error("Usage: bun examples/add-media.ts SOCKET SEQUENCE PHOTO MUSIC")
}

function request<T>(command: Request) {
  const proc = Bun.spawnSync(
    ["./target/debug/clip-review", "agent", "--socket", socket],
    { stdin: Buffer.from(JSON.stringify(command)) },
  )
  if (!proc.stdout.length) throw new Error(proc.stderr.toString())
  return JSON.parse(proc.stdout.toString()) as {
    ok: boolean, error?: string, data: T, state: State
  }
}

function send<T = unknown>(command: Request): T {
  const reply = request<T>(command)
  if (!reply.ok) throw new Error(reply.error)
  return reply.data
}

function settle(): Pool {
  // Only retry a read. The write may already have been recorded.
  for (let attempt = 0; attempt < 20; attempt++) {
    const { ok, error, state } = request({ op: "wait", rendered: false })
    if (!ok && state?.settled === false) continue
    if (!ok) throw new Error(error)
    if (state.edit.error) throw new Error(state.edit.error)
    if (state.assets.error) throw new Error(state.assets.error)
    return state.assets
  }
  throw new Error("Viewer still busy. Inspect the current state before proceeding.")
}

function prepare(asset_id: string, kind: Asset["kind"]) {
  send({ op: "assets", action: "prepare", asset_id })
  const pool = settle()
  if (!pool.ready || pool.selected?.asset_id !== asset_id || pool.selected.kind !== kind) {
    throw new Error(`Expected a prepared ${kind}. Check the selection and input order.`)
  }
}

const timeline = () => send<Timeline>({ op: "timeline", target_sequence })
const before = timeline()
send({ op: "assets", action: "import", paths: [resolve(photo), resolve(music)] })
const [image_id, audio_id] = settle().imported_ids
if (!image_id || !audio_id) throw new Error("Both inputs must be available.")
prepare(image_id, "image")
send({
  op: "assets", action: "insert_image", asset_id: image_id, duration_ms: 3000,
  target_sequence, if_timeline: before.timeline_id,
})
settle()
const cut = timeline()
if (cut.duration_ms !== before.duration_ms + 3000) throw new Error("Check the new shot duration.")
prepare(audio_id, "audio")
const guard = { target_sequence, if_timeline: cut.timeline_id }
send({ op: "assets", action: "set_music", asset_id: audio_id, level: 25, ...guard })
settle()
const job = send<Job>({ op: "render", action: "export", ...guard })
for (;;) {
  await Bun.sleep(350)
  const result = send<Job>({ op: "render", action: "status", id: job.id })
  if (result.status === "running") continue
  if (result.status !== "completed") throw new Error(result.error || result.status)
  if (result.is_current !== true) {
    const changed = result.changed_inputs?.join(" and ")
    const detail = changed ? `The ${changed} changed.` : "Could not verify the target edit."
    throw new Error(`Export completed. ${detail} Check render status before sharing the file.`)
  }
  console.log(result.output)
  break
}
