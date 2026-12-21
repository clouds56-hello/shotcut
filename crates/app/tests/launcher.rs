//! Exercise the shipping shell functions with a disposable process. No
//! application, project or installed socket participates in these checks.
#![cfg(target_os = "macos")]
use std::process::Command;

fn run(script: &str) -> String {
  let result = Command::new("/bin/bash")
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
