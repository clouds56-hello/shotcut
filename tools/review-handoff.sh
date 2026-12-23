#!/bin/bash
# Only reopen a signed installation of the current commit with edits
# in progress. A new build or a handoff still requires a clean checkout.
clean_review_checkout() {
  local edits
  edits=$(git status --porcelain --untracked-files=normal) || return 1
  [ -z "$edits" ]
}

review_target_ready() {
  local selected=$1 prior=$2 head
  head=$(git rev-parse --short=12 HEAD) || return 1
  [ "$selected" = "$head" ] && current_bundle || return 1
  [ -z "$prior" ] || clean_review_checkout
}

# Compare the full reference inside jq. A filename or a private annotation
# must never reach an argument list or the launcher output. The saved
# selection can differ from the poll taken before requesting the handoff.
review_view_status() {
  local receipt=$1 workspace=$2
  local -a saved=(--argjson saved '[]')
  if [ -n "$receipt" ]; then
    [ -f "$workspace" ] && [ ! -L "$workspace" ] || return 1
    saved=(--slurpfile saved "$workspace")
  fi
  jq -ce "${saved[@]}" --argjson receipt "${receipt:-null}" '
    select(.ok == true) | .data | $saved[0].resume as $resume |
    {build,process_id,update_supported,update_instance,offscreen,ready,visible,
      width,height,working_id,project_id,token,at,sequence,source,mode,zoom,timeline_start,
      revision_numbers,dirty,
      plot:(has("mode") and .mode == null and .source != null and .view_modes == []),
      comparison_restored:($receipt != null and ($saved | length) == 1 and
        $resume.handoff == $receipt and $resume.token == .token and
        $resume.sequence_at == .sequence_at and
        ($resume | has("reference")) and has("reference") and
        $resume.reference == .reference and
        (.source != null or .reference == null or $resume.alignment == .alignment))}'
}

verify_review_resume() {
  jq -e --argjson old "$1" '.comparison_restored == true and
    .process_id != $old.process_id and .working_id == $old.working_id and
    .project_id == $old.project_id and .token == $old.token and
    .sequence == $old.sequence and .at == $old.at and .source == $old.source and
    (.mode == $old.mode or (.plot and $old.mode == "camera")) and
    .zoom == $old.zoom and .timeline_start == $old.timeline_start' >/dev/null
}

review_version_summary() {
  jq -r 'select((.revision_numbers.reference | type) == "number" and
    (.revision_numbers.working_base | type) == "number") |
    "Reference revision \(.revision_numbers.reference). Working base \(.revision_numbers.working_base)" +
    (if .dirty then " with edits." else "." end)'
}

# A busy window can miss a read while the private directory remains
# leased. Only repeat a status read. Handoffs have their own receipt.
read_review_view() {
  local attempt view
  for attempt in 1 2 3; do
    if view=$(read_viewer); then
      jq -ce 'select(.offscreen == false and
        (.process_id | type == "number" and floor == . and . > 1) and
        (.build | type == "string" and length > 0))' <<<"$view"
      return $?
    fi
    if [ "$attempt" -lt 3 ]; then
      printf '%s\n' 'Waiting for the running reviewer to answer.' >&2
      sleep 0.5
    fi
  done
  return 1
}

# Empty success means the installer verified the directory is free.
# A failed read of a leased endpoint must never take that path.
read_review_owner() {
  local state
  state=$(review_control_state) || return 1
  case "$state" in
    available) return 0 ;;
    occupied) read_review_view ;;
    *) return 1 ;;
  esac
}

# Re-read after the isolated check. Titles, times and working tokens
# can change during review. The instance that owns the window cannot.
same_review_owner() {
  jq -e --argjson earlier "$1" '.process_id == $earlier.process_id and
    .build == $earlier.build and .update_instance == $earlier.update_instance and
    (.update_instance | type == "string" and length > 0) and
    .offscreen == false and .update_supported == true' <<<"$2" >/dev/null
}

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
