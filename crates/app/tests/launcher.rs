//! Exercise the shipping shell functions with a disposable process. No
//! application, project or installed socket participates in these checks.
#![cfg(target_os = "macos")]
use std::process::Command;

fn run(script: &str) -> String {
  let folder = tempfile::tempdir().unwrap();
  let result = Command::new("/bin/bash")
    .current_dir(folder.path())
    .args([
      "-euc",
      &format!(
        "{}\n{script}",
        include_str!("../../../tools/review-handoff.sh")
      ),
    ])
    .output()
    .unwrap();
  let message = String::from_utf8_lossy(&result.stderr);
  assert!(result.status.success(), "{}: {message}", result.status);
  message.into_owned()
}

#[test]
fn a_slow_status_read_never_authorizes_a_duplicate_launch() {
  run(
    r#"
    review_control_state() { printf '%s\n' "$lease"; }
    read_viewer() {
      echo read >>log
      if [ "$(wc -l <log)" -le "$miss" ]; then return 1; fi
      printf '%s\n' "$reply"
    }
    lease=occupied
    miss=2
    reply='{"process_id":3,"offscreen":false,"build":"one"}'
    [ "$(read_review_owner | jq -r .build)" = one ]
    [ "$(wc -l <log)" -eq 3 ]
    miss=4
    [ "$(read_review_view | jq -r .process_id)" = 3 ]
    [ "$(wc -l <log)" -eq 5 ]
    first=$(jq -c '.+{update_instance:"before",update_supported:true}' <<<"$reply")
    next=$(jq -c '.at={ticks:1,scale:1}|.token="new"' <<<"$first")
    same_review_owner "$first" "$next"
    for change in '.update_instance="after"' '.update_instance=null' '.process_id=4' \
      '.build="two"' '.update_supported=false' '.offscreen=true'; do
      if same_review_owner "$first" "$(jq -c "$change" <<<"$next")"; then exit 1; fi
    done
    miss=100
    if read_review_owner; then exit 1; fi
    [ "$(wc -l <log)" -eq 8 ]
    lease=available
    owner=$(read_review_owner)
    [ -z "$owner" ]
    [ "$(wc -l <log)" -eq 8 ]
    lease=unknown
    if read_review_owner; then exit 1; fi
    lease=occupied
    miss=0
    for reply in '{}' '{"offscreen":true,"process_id":3,"build":"one"}' \
      '{"offscreen":false,"process_id":1,"build":"one"}'; do
      if read_review_owner; then exit 1; fi
    done
  "#,
  );
}

#[test]
fn reject_incomplete_or_unrelated_acknowledgements() {
  run(
    r#"
    original='{"process_id":42,"build":"first","project_id":"fixture","working_id":"working","token":"one","at":{"ticks":3,"scale":2}}'
    response=$(jq -c '{ok:true,data:(.+{replacement:"second",sequence:"cut",source:null,at:{ticks:2,scale:1},mode:"camera",zoom:1,timeline_start:0})}' <<<"$original")
    read_review_handoff "$original" second <<<"$response" | jq -e '.at.ticks == 2'
    for field in working_id project_id token process_id build replacement at mode source zoom timeline_start; do
      broken=$(jq -c --arg field "$field" 'del(.data[$field])' <<<"$response")
      if read_review_handoff "$original" second <<<"$broken"; then exit 1; fi
    done
    if read_review_handoff "$original" third <<<"$response"; then exit 1; fi
    active=$(jq -c '.update_instance="first-run"' <<<"$original")
    if read_review_handoff "$active" second <<<"$response"; then exit 1; fi
    current=$(jq -c '.data.update_instance="first-run"' <<<"$response")
    read_review_handoff "$active" second <<<"$current" | jq -e '.at.ticks == 2'
  "#,
  );
}

#[test]
fn a_slow_exit_keeps_the_handoff_alive_after_twelve_seconds() {
  let messages = run(
    r#"
    /bin/sleep 14 &
    previous=$!
    if wait_for_review_exit "$previous" 1; then exit 1; fi
    kill -0 "$previous"
    wait_for_review_exit "$previous"
    wait "$previous"
    wait_for_review_exit "$previous"
  "#,
  );
  assert!(messages.contains("Waiting for a clean exit"));
}

#[test]
fn a_lost_response_requires_both_a_clean_exit_and_the_saved_session() {
  run(
    r#"
    work=./current.workspace
    /bin/sleep 0.1 &
    previous=$!
    wait "$previous"
    before=$(jq -cn --argjson pid "$previous" '{process_id:$pid,build:"one",working_id:"w",project_id:"p",token:"t",update_instance:"active"}')
    timeout='{"ok":false,"error":{"code":"viewer_timeout"}}'
    disconnected='{"ok":false,"error":{"code":"io_error"}}'
    reply=$(jq -c '. + {replacement:"two",sequence:"film",source:"take",at:{ticks:7,scale:2},mode:"scene",zoom:4,timeline_start:0.25}' <<<"$before")
    jq -cn --argjson data "$reply" '{
      selection:{working_id:"w",source:$data.source,source_at:$data.at},
      resume:{token:"t",sequence:"film",handoff:$data}
    }' >"$work"
    # Use this long-lived shell for the negative test, even on a busy host.
    active=$(jq -c --argjson pid "$$" '.process_id=$pid' <<<"$before")
    jq -c --argjson pid "$$" '.resume.handoff.process_id=$pid' "$work" >active.workspace
    if recover_review_handoff "$active" two active.workspace "$timeout" 0; then exit 1; fi
    kill -0 "$$"
    for error in "$timeout" "$disconnected" ""; do
      recovered=$(recover_review_handoff "$before" two "$work" "$error")
      jq -e --argjson expected "$reply" '. == $expected' <<<"$recovered" >/dev/null
    done
    rejected='{"ok":false,"error":{"code":"viewer_error"}}'
    if recover_review_handoff "$before" two "$work" "$rejected"; then exit 1; fi
    if recover_review_handoff "$before" two "$work" '{"ok":true}'; then exit 1; fi
    if recover_review_handoff "$before" third "$work" "$timeout"; then exit 1; fi
    for field in update_instance build token working_id project_id; do
      other=$(jq -c --arg key "$field" '.[$key]="stale"' <<<"$before")
      if recover_review_handoff "$other" two "$work" "$timeout"; then exit 1; fi
    done
    for changed in '.resume.token="other"' '.selection.working_id="other"' \
      '.selection.source_at.ticks=8' '.selection.source=null' '.resume.sequence="other"' \
      'del(.resume.handoff)' 'del(.resume.handoff.update_instance)' 'del(.resume.handoff.mode)'; do
      jq -c "$changed" "$work" >broken.workspace
      if recover_review_handoff "$before" two broken.workspace "$timeout"; then exit 1; fi
    done
    ln -s current.workspace link.workspace
    if recover_review_handoff "$before" two link.workspace "$timeout"; then exit 1; fi
    if recover_review_handoff "$before" two missing.workspace "$timeout"; then exit 1; fi
  "#,
  );
}

#[test]
fn reopening_a_verified_commit_leaves_edits_alone_and_never_transfers_an_unverified_build() {
  run(
    r#"
    # The helper must not consult the developer checkout.
    cat >git <<'END'
#!/bin/bash
case "$1" in
  rev-parse) printf '%s\n' "$view_head" ;;
  status) printf '%s' "$view_edits"; exit "$status_code" ;;
  *) exit 1 ;;
esac
END
    chmod 700 git
    export PATH="$PWD:$PATH"
    export view_head=one view_edits=' M pending.rs' status_code=0
    current_bundle() { [ "$verified" = yes ]; }
    verified=yes
    owner='{"process_id":7}'
    review_target_ready one ""
    if clean_review_checkout; then exit 1; fi
    if review_target_ready one "$owner"; then exit 1; fi
    if review_target_ready two ""; then exit 1; fi
    verified=no
    if review_target_ready one ""; then exit 1; fi
    view_edits=
    if review_target_ready one "$owner"; then exit 1; fi
    verified=yes
    review_target_ready one "$owner"
    status_code=1
    if clean_review_checkout; then exit 1; fi
    if review_target_ready one "$owner"; then exit 1; fi
    "#,
  );
}
