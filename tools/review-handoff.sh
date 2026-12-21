#!/bin/bash
# Only a verified acknowledgement lets the launcher stop asking for a
# handoff. Playback can advance between the view and the acknowledgement.
read_review_handoff() {
  jq -ce --argjson prior "$1" --arg replacement "$2" '
    select(.ok == true) | .data |
    select(.process_id == $prior.process_id and .build == $prior.build and
      .update_instance == $prior.update_instance and
      .token == $prior.token and .working_id == $prior.working_id and
      .project_id == $prior.project_id and .replacement == $replacement and
      has("sequence") and (.sequence == null or (.sequence | type == "string")) and
      has("source") and (.source == null or (.source | type == "string")) and
      (.mode == "camera" or .mode == "canvas" or .mode == "scene") and
      (.at.ticks | type == "number" and . >= 0 and floor == .) and
      (.at.scale | type == "number" and . > 0 and floor == .) and
      (.zoom | type == "number" and . > 0) and (.timeline_start | type == "number" and . >= 0))'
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

# A timeout or lost connection is ambiguous. Never issue a second
# handoff for that message, or launch while the first process is alive.
# The workspace receipt was committed with the exact saved selection.
recover_review_handoff() {
  local prior=$1 replacement=$2 workspace=$3 reply=$4 limit=${5:-90}
  local previous saved
  if [ -n "$reply" ]; then
    jq -e '.ok == false and (.error.code == "viewer_timeout" or .error.code == "io_error")' \
      <<<"$reply" >/dev/null || return 1
  fi
  previous=$(jq -er 'select(.update_instance | type == "string" and length > 0) | .process_id' \
    <<<"$prior") || return 1
  wait_for_review_exit "$previous" "$limit" || return 1
  [ -f "$workspace" ] && [ ! -L "$workspace" ] || return 1
  saved=$(jq -ces '
    select(length == 1) | .[0] | .resume.handoff as $r |
    select($r != null and .resume.token == $r.token and
      .selection.working_id == $r.working_id and .selection.source_at == $r.at and
      .selection.source == $r.source and .resume.sequence == $r.sequence) |
    {ok:true,data:$r}' "$workspace") || return 1
  read_review_handoff "$prior" "$replacement" <<<"$saved"
}
