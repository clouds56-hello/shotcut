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
if [ "$#" -eq 0 ]; then
  changes=$(git status --porcelain --untracked-files=normal)
  if [ -n "$changes" ]; then
    expected="$expected-dirty"
  fi
elif [ "$#" -ne 1 ] || [ "$1" != --committed ]; then
  printf '%s\n' 'Usage: bash tools/check-install.sh [--committed]' >&2
  exit 1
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
cp -pR "$app/Contents/Resources/first-light" "$run/first-light"
jq -n '{working:"first-light/take.changes", project:"first-light/first-light.review",
  media_root:"first-light", initial_at:{ticks:5,scale:1}}' > "$run/check.workspace"
sample="$run/first-light/first-light.review"
assembly=$("$bin/review-agent" --project "$sample" '{"op":"history"}' | jq -er '.data.checkpoints.assembly')
alternative=$("$bin/review-agent" --project "$sample" --working "$run/first-light/alternative.changes" \
  "$(jq -nc --arg revision "$assembly" '{op:"checkout",revision:$revision}')" | jq -er '.data.token')
snapshot_files() {
  shasum -a 256 "$run/check.workspace" "$run/first-light/"*
}
before=$(snapshot_files)
socket="$run/review.sock"
nohup "$bin/clip-review-v2" --workspace "$run/check.workspace" --offscreen --no-activate \
  --agent-socket "$socket" </dev/null >"$run/launch.log" 2>&1 &
pid=$!
request_view() {
  "$bin/review-agent" --socket "$socket" "$1" |
    jq -ce --arg build "$revision" --argjson pid "$pid" '
      select(.ok == true) | .data |
      select(.process_id == $pid and .build == $build and .offscreen == true
        and .active == false and .visible == false and .error == null)'
}
wait_for_view() {
  local view
  for ((attempt=0; attempt<150; attempt++)); do
    view=$(request_view '{"op":"view"}')
    if jq -e "$1" <<<"$view" >/dev/null; then
      printf '%s\n' "$view"
      return
    fi
    sleep 0.04
  done
  printf 'Viewer did not reach %s\n%s\n' "$1" "$view" >&2
  return 1
}
for ((i=0; i<200; i++)); do
  if ! kill -0 "$pid" 2>/dev/null; then
    tail -n 5 "$run/launch.log" >&2
    exit 1
  fi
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
  and .waveform > 0 and .presented > 0 and .dirty == false
  and .delivery_count == 1 and .update_supported == false' <<<"$initial" >/dev/null
# A hidden process must never be usable as an installation handoff.
handoff=$(jq -c '{op:"handoff_update",build,process_id,token,replacement:"fedcba654321"}' <<<"$initial")
if denied=$("$bin/review-agent" --socket "$socket" "$handoff"); then
  printf 'The hidden viewer accepted a live update.\n' >&2
  exit 1
fi
jq -e '.ok == false and .error.code == "viewer_error"' <<<"$denied" >/dev/null
"$bin/review-agent" --project "$sample" --movie "$run/first-light/first-light.mp4" '{"op":"match_movie"}' |
  jq -e --argjson view "$initial" '.data.matches | length == 1 and
    (.[0] | .complete and .match == "full" and .delivery.kind == "revision"
    and .delivery.base == $view.base and .delivery.sequence == $view.sequence
    and .delivery.changed == 0)' >/dev/null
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
request_view '{"op":"history_panel","open":true}' >/dev/null
choices=$(wait_for_view '.alternatives_pending == false and (.alternatives | length) == 1')
jq -e --arg token "$alternative" '.alternatives[0].status.token == $token' <<<"$choices" >/dev/null
request_view "$(jq -nc --arg token "$alternative" '{op:"compare_working",token:$token}')" >/dev/null
pair=$(wait_for_view '.sides == 2 and .ready and .reference.kind == "working"')
jq -e --argjson stopped "$stopped" --arg token "$alternative" '
  .at == $stopped.at and .token == $stopped.token and .reference.status.token == $token
  and .alignment == "placement" and .a_placement == .placement
  and .comparison_error == null' <<<"$pair" >/dev/null
request_view '{"op":"compare_by","mode":"timeline"}' >/dev/null
aligned=$(wait_for_view '.ready and .pending == 0 and .reference_strip > 0 and .reference_waveform > 0
  and .waveform_pending == false and .changes.pending == false')
jq -e --argjson pair "$pair" '.alignment == "timeline" and .a_at == .at and .audition == "b"
  and .at == $pair.at and .token == $pair.token and .a_gap == null and .b_gap == null
  and .changes.count > 0 and .changes.error == null' <<<"$aligned" >/dev/null
request_view '{"op":"audition","side":"a"}' | jq -e '.audition == "a"' >/dev/null
request_view '{"op":"compare","revision":null}' | jq -e '.audition == null and .alignment == null' >/dev/null
request_view '{"op":"media_panel","open":true}' >/dev/null
files=$(wait_for_view '.media_files.checked and .media_files.progress == null and .ready and .sides == 1
  and .playing == false and .file_tiles == 2 and .file_tiles_pending == 0')
jq -e --argjson stopped "$stopped" '.at == $stopped.at and .working_id == $stopped.working_id
  and .token == $stopped.token and .media_files.linked == 8 and .media_files.available == 2
  and .media_files.error == null and .media_files.issues == 0 and .file_tile_errors == 0' <<<"$files" >/dev/null
"$bin/review-agent" --socket "$socket" '{"op":"media_report"}' |
  jq -e --argjson files "$files" '.data.from.token == $files.token
    and (.data.report.sources | length) == $files.media_files.linked
    and (.data.report.available | length) == $files.media_files.available' >/dev/null
[ "$before" = "$(snapshot_files)" ]
jq --argjson pair "$pair" --argjson aligned "$aligned" '{version,build,sequence,placement,tiles,strip,presented,prefetched,
  reference_strip:$aligned.reference_strip,changes:$aligned.changes.count,
  comparison:$pair.reference.kind,sides:$pair.sides,linked:.media_files.linked,
  available:.media_files.available,file_tiles,active,visible,dirty}' <<<"$files"
