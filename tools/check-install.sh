#!/bin/bash
# Check the signed production executables on new generated inputs. The
# installed editor's regular socket and workspace are never used in this test.
set -euo pipefail
cd "$(dirname "$0")/.."

app="local/Clip Review V2.app"
bin="$app/Contents/MacOS"
codesign --verify --deep --strict "$app"
revision=$(plutil -extract ClipReviewBuild raw -o - "$app/Contents/Info.plist")
expected=$(git rev-parse --short=12 HEAD)
if [ -n "$(git status --porcelain --untracked-files=normal)" ]; then
  expected="$expected-dirty"
fi
[ "$revision" = "$expected" ] || {
  printf 'Expected a build of the current checkout, found %s.\n' "$revision" >&2
  exit 1
}
umask 077
run=$(mktemp -d "$PWD/local/v2/.check.XXXXXXXX")
pid=
cleanup_fixture() {
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    kill -TERM "$pid"
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf "$run"
}
trap cleanup_fixture EXIT
target/release/review-demo "$run/first-light"
cp local/v2/example.workspace "$run/check.workspace"
# An installed example can have been edited. Never allow a test to follow
# an arbitrary file reference from that installation.
jq -e '.working == "first-light/take.changes" and
  .project == "first-light/first-light.review" and .media_root == "first-light"
  and .initial_at == {"ticks":5,"scale":1} and .selection == null' "$run/check.workspace" >/dev/null
snapshot_files() {
  shasum -a 256 "$run/check.workspace" "$run/first-light/"*
}
before=$(snapshot_files)
socket="$run/review.sock"
"$bin/clip-review-v2" --workspace "$run/check.workspace" --offscreen --no-activate --agent-socket "$socket" &
pid=$!
request_view() {
  "$bin/review-agent" --socket "$socket" "$1" |
    jq -ce --arg build "$revision" --argjson pid "$pid" '
      select(.ok == true) | .data |
      select(.process_id == $pid and .build == $build and .offscreen == true
        and .active == false and .visible == false and .error == null)'
}
for ((i=0; i<200; i++)); do
  kill -0 "$pid"
  if [ -S "$socket" ]; then
    initial=$(request_view '{"op":"view"}')
    if jq -e '.ready and .pending == 0 and (.waveform_pending | not)' <<<"$initial" >/dev/null; then
      break
    fi
  fi
  sleep 0.05
done
jq -e '.ready and .pending == 0 and .sequence == "film" and .placement == "valley"
  and .shown_at == .at and .at.ticks == 5 * .at.scale and .tiles > 6 and .strip > 3
  and .waveform > 0 and .presented > 0 and .dirty == false' <<<"$initial" >/dev/null
request_view '{"op":"focus"}' >/dev/null
request_view '{"op":"play"}' >/dev/null
for ((i=0; i<120; i++)); do
  playing=$(request_view '{"op":"view"}')
  if jq -e '.placement == "passengers" and .ready and .playing' <<<"$playing" >/dev/null; then
    break
  fi
  sleep 0.04
done
stopped=$(request_view '{"op":"pause"}')
jq -e '.placement == "passengers" and .playing == false and .prefetched > 0' <<<"$stopped" >/dev/null
[ "$(jq -r .token <<<"$initial")" = "$(jq -r .token <<<"$stopped")" ]
[ "$before" = "$(snapshot_files)" ]
jq '{version,build,sequence,placement,tiles,strip,presented,prefetched,active,visible,dirty}' <<<"$stopped"
