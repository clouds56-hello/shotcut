// Run with Bun from the project root. Omit the reply limit to watch until Ctrl-C.
type Cursor = Record<string, string>
type Reply =
  | {
      ok: true
      data: { cursor: Cursor, changed: string[] }
      state: { revision: number, rendered_revision: number }
    }
  | { ok: false, error: string }

const [socket, count] = Bun.argv.slice(2)
if (!socket || Bun.argv.length > 4) {
  throw new Error("Usage: bun examples/watch.ts SOCKET [MAX_REPLIES]")
}
const limit = count === undefined ? Infinity : Number(count)
if (count !== undefined && (!/^\d+$/.test(count) || !Number.isSafeInteger(limit) || limit < 1)) {
  throw new Error("Pass a positive integer for the maximum number of changed replies.")
}

function watch(since?: Cursor) {
  // JSON.stringify omits since on the first request, which returns the baseline.
  const proc = Bun.spawnSync(
    ["./target/debug/clip-review", "agent", "--socket", socket],
    { stdin: Buffer.from(JSON.stringify({ op: "watch", since })) },
  )
  if (!proc.stdout.length) throw new Error(proc.stderr.toString() || "Missing viewer reply.")
  const reply: Reply = JSON.parse(proc.stdout.toString())
  if (!reply.ok) throw new Error(reply.error)
  return reply
}

let cursor: Cursor | undefined
let replies = 0
while (replies < limit) {
  const { data, state } = watch(cursor)
  cursor = data.cursor
  if (!data.changed.length) continue
  const { revision, rendered_revision } = state
  console.log(JSON.stringify({ changed: data.changed, revision, rendered_revision }))
  replies++
}

export {}
