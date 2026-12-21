#!/bin/bash
# Only a verified acknowledgement lets the launcher stop asking for a
# handoff. Playback can advance between the view and the acknowledgement.
read_review_handoff() {
  jq -ce --argjson prior "$1" --arg replacement "$2" '
    select(.ok == true) | .data |
    select(.process_id == $prior.process_id and .build == $prior.build and
      .token == $prior.token and .working_id == $prior.working_id and
      .project_id == $prior.project_id and .replacement == $replacement and
      has("sequence") and has("source") and has("mode") and
      (.at.ticks | type == "number" and . >= 0) and
      (.at.scale | type == "number" and . > 0) and
      (.zoom | type == "number") and (.timeline_start | type == "number"))'
}

# Closing a socket can precede the end of a native process by many seconds.
# Keep the update lock and the acknowledged position until it has exited.
wait_for_review_exit() {
  local previous=$1 limit=${2:-90} started=$SECONDS announced=false
  [[ "$previous" =~ ^[1-9][0-9]*$ ]] && [ "$previous" -gt 1 ] || return 1
  while kill -0 "$previous" 2>/dev/null; do
    if (( SECONDS - started >= limit )); then
      return 1
    fi
    if ! "$announced" && (( SECONDS - started >= 12 )); then
      printf '%s\n' 'The previous reviewer is closing. Waiting for a clean exit.' >&2
      announced=true
    fi
    sleep 0.2
  done
  return 0
}
