#!/bin/bash
# Activate a validated local build without taking focus. The hidden
# installation check never addresses the user's document or socket.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
source tools/review-handoff.sh

fail_review() {
  printf '%s\n' "$*" >&2
  exit 1
}
wait_for_viewer=false
if [ "$#" -eq 1 ] && [ "$1" = --wait ]; then
  wait_for_viewer=true
elif [ "$#" -ne 0 ]; then
  fail_review "Usage: bash tools/review-macos.sh [--wait]"
fi
[ "$(uname -s)" = Darwin ] || fail_review "The local reviewer requires macOS."
for tool in jq plutil codesign nohup; do
  command -v "$tool" >/dev/null || fail_review "Missing $tool."
done

app="local/Clip Review V2.app"
bin="$app/Contents/MacOS"
control=local/v2/control
socket="$control/review.sock"
revision=$(git rev-parse --short=12 HEAD)
for path in local local/v2 "$control" "$socket" "$app"; do
  [ ! -L "$path" ] || fail_review "Unexpected symbolic link at $path."
done
mkdir -p "$control"
[ "$(stat -f '%u:%OLp' "$control")" = "$(id -u):700" ] ||
  fail_review "Expected a private control folder."
mkdir "$control/updating" || fail_review "Another update may still be running."
trap 'rmdir "$control/updating"' EXIT

current_bundle() {
  [ -d "$app" ] &&
    [ "$(plutil -extract ClipReviewBuild raw -o - "$app/Contents/Info.plist")" = "$revision" ] &&
    [ "$(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist")" = dev.clipreview.editor.v2 ] &&
    codesign --verify --deep --strict "$app" &&
    [[ $("$bin/clip-review-v2" --version) == "clip-review-v2 "*" ($revision)" ]]
}
if ! current_bundle; then
  clean_review_checkout ||
    fail_review "Commit and validate the current changes before installing a new viewer."
  bash tools/install-macos.sh
  clean_review_checkout || fail_review "The checkout changed during installation."
fi
current_bundle || fail_review "The installed app is not the selected build."

read_viewer() {
  "$bin/review-agent" --socket "$socket" '{"op":"view"}' |
    jq -ce 'select(.ok) | .data | {build,process_id,update_supported,update_instance,offscreen,ready,visible,
      width,height,working_id,project_id,token,at,sequence,source,mode,zoom,timeline_start}'
}

# A stale socket is reclaimed only by the installed endpoint's owner.
# Check the lease independently of the window's ability to respond.
review_control_state() {
  "$bin/review-agent" --check-control "$control" | jq -er '
    select(.ok == true) | .data.available |
    if . == true then "available" elif . == false then "occupied" else empty end'
}
prior=$(read_review_owner) ||
  fail_review "Cannot confirm the installed viewer's state. Left the current window alone."
if [ -n "$prior" ]; then
  if jq -e --arg build "$revision" '.build == $build' <<<"$prior" >/dev/null; then
    printf 'Already running Clip Review V2 (%s). Kept the same process.\n' "$revision"
    exit 0
  fi
fi

# Resuming an installed build must not require changing files under review.
# Updating a running process still requires a clean, verified checkout.
review_target_ready "$revision" "$prior" ||
  fail_review "Cannot replace the running viewer with unverified work."
bash tools/check-install.sh --committed
review_target_ready "$revision" "$prior" ||
  fail_review "The selected build changed during verification."

handoff=
resume_args=(--no-activate)
if [ -n "$prior" ]; then
  previous=$(jq -r .process_id <<<"$prior")
  previous_view=$prior
  for ((attempt=0; attempt<180; attempt++)); do
    if ! latest=$(read_review_view); then
      if ! kill -0 "$previous" 2>/dev/null; then break; fi
      fail_review "Lost contact with the running viewer."
    fi
    previous_view=$latest
    same_review_owner "$prior" "$previous_view" ||
      fail_review "The process changed or does not support a local update."
    request=$(jq -c --arg replacement "$revision" \
      '{op:"handoff_update",process_id,build,token,replacement:$replacement}' <<<"$previous_view")
    if reply=$("$bin/review-agent" --socket "$socket" "$request"); then
      handoff=$(read_review_handoff "$previous_view" "$revision" <<<"$reply") ||
        fail_review "The working viewer did not acknowledge this build and working copy."
      break
    fi
    if handoff=$(recover_review_handoff "$previous_view" "$revision" local/v2/current.workspace "$reply"); then
      printf '%s\n' 'Recovered the update acknowledgement from the saved workspace.'
      break
    fi
    message=$(jq -r '.error.message // "No matching update acknowledgement"' <<<"$reply")
    case "$message" in
      "A viewer operation is in progress"|"An agent operation is in progress"|"The working file changed"|"The running session changed"|"request expired")
        sleep 0.5 ;;
      *) fail_review "The current window did not hand off. $message" ;;
    esac
  done
  if [ -z "$handoff" ] && kill -0 "$previous" 2>/dev/null; then
    fail_review "The working process is still busy. No forced quit was requested."
  fi
  wait_for_review_exit "$previous" ||
    fail_review "The previous viewer has not exited. The saved workspace remains available. Retry after exit."
  resume_args+=(--width "$(jq -r '[860,([4096,(.width | round)]|min)]|max' <<<"$previous_view")"
    --height "$(jq -r '[560,([2400,(.height | round)]|min)]|max' <<<"$previous_view")")
fi

# Start the signed executable directly from this development command.
# Launch Services treats every new ad hoc signature as a different
# request for the Documents folder. Keep the system permissions intact.
state=$(review_control_state) && [ "$state" = available ] ||
  fail_review "The control directory is busy or unavailable. Left the current window alone."
log=$(mktemp "$control/startup.XXXXXXXX")
nohup "$bin/clip-review-v2" "${resume_args[@]}" </dev/null >"$log" 2>&1 &
launched=$!
if ! "$wait_for_viewer"; then
  disown "$launched" 2>/dev/null || true
fi
for ((attempt=0; attempt<300; attempt++)); do
  if ! kill -0 "$launched" 2>/dev/null; then
    tail -n 5 "$log" >&2
    fail_review "The reviewer exited during startup. Check $log."
  fi
  if [ -S "$socket" ] && view=$(read_viewer) &&
    jq -e --arg build "$revision" --argjson pid "$launched" '.build == $build and .process_id == $pid and .offscreen == false and .ready == true' \
      <<<"$view" >/dev/null; then
    if [ -n "$handoff" ]; then
      jq -e --argjson old "$handoff" '.process_id != $old.process_id and
        .working_id == $old.working_id and .project_id == $old.project_id and
        .token == $old.token and .sequence == $old.sequence and .at == $old.at and
        .source == $old.source and .mode == $old.mode and .zoom == $old.zoom and
        .timeline_start == $old.timeline_start' <<<"$view" >/dev/null ||
        fail_review "The new build is running but the session changed. Inspect the viewer."
    fi
    unlink "$log"
    # A supervisor may reap all descendants as soon as this command
    # exits. Drop the installation lock before keeping the session open.
    trap - EXIT
    rmdir "$control/updating"
    printf 'Running Clip Review V2 (%s). Verified the private connection.\n' "$revision"
    if "$wait_for_viewer"; then
      wait "$launched"
    fi
    exit 0
  fi
  sleep 0.1
done
fail_review "The application did not report a ready view. Check $log before retrying."
