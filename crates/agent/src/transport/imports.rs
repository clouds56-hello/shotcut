//! Await an ordinary import through short requests so the receiver is
//! never left guessing whether a 15-second socket timeout wrote an edit.
use super::call;
use crate::{ImportReport, MAX_REQUEST, Request, Response};
use serde_json::{Value, json};
use std::{io, path::Path, thread, time::Duration};
use uuid::Uuid;

fn interrupted(job: Uuid, reason: impl std::fmt::Display) -> Response {
  Response {
    ok: false,
    data: None,
    error: Some(json!({
      "code":"import_status_unknown","job":job,
      "message":format!("Check import_status for {job} before retrying. {reason}")
    })),
  }
}

/// Blocking CLI behavior over a sequence of bounded requests. Keep raw
/// call() available to clients that already manage their own job lifetime.
pub fn run(path: &Path, request: &[u8]) -> io::Result<Response> {
  if request.len() > MAX_REQUEST {
    return call(path, request);
  }
  #[derive(serde::Deserialize)]
  struct Kind {
    op: String,
  }
  if !matches!(serde_json::from_slice::<Kind>(request),Ok(k) if k.op=="import") {
    return call(path, request);
  }
  // Parse the original bytes first. Rewriting via a map would hide duplicate keys.
  let Ok(Request::Import {
    token,
    folder_generation,
    full,
    items,
  }) = serde_json::from_slice(request)
  else {
    return call(path, request);
  };
  let job = Uuid::new_v4();
  let start = serde_json::to_vec(
    &json!({"op":"start_import","job":job,"token":token,"folder_generation":folder_generation,"full":full,"items":items}),
  )?;
  let status = serde_json::to_vec(&json!({"op":"import_status","job":job}))?;
  let mut submitting = true;
  loop {
    let op = if submitting { &start } else { &status };
    let reply = match call(path, op) {
      Err(e) => return Ok(interrupted(job, e)),
      Ok(v) => v,
    };
    if !reply.ok {
      if submitting
        && reply
          .error
          .as_ref()
          .is_some_and(|err| err["code"] != "viewer_timeout")
      {
        return Ok(reply);
      }
      let message = reply
        .error
        .as_ref()
        .and_then(|e| e["message"].as_str())
        .unwrap_or("Viewer unavailable");
      return Ok(interrupted(job, message));
    }
    let report: ImportReport = match serde_json::from_value(reply.data.unwrap_or(Value::Null)) {
      Ok(r) => r,
      Err(e) => return Ok(interrupted(job, e)),
    };
    if report.job != job || report.token != token || report.actor != review_store::Actor::Agent {
      return Ok(interrupted(job, "Unexpected import result"));
    }
    if report.phase.finished() {
      return Ok(report.response());
    }
    thread::sleep(if submitting {
      Duration::from_millis(15)
    } else {
      Duration::from_millis(100)
    });
    submitting = false;
  }
}
