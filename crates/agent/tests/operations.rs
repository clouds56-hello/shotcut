use review_agent::{Error, MAX_REQUEST, Request, Session, operations::Command};
use review_core::Edit;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use strum::VariantNames;
use uuid::Uuid;

fn rejection(raw: &[u8]) -> String {
  let response = Session::default().respond(raw);
  assert!(!response.ok && response.data.is_none());
  let error = response.error.unwrap();
  assert_eq!(error["code"], "invalid_request");
  let message = error["message"].as_str().unwrap();
  assert!(message.chars().count() < 320, "{message}");
  message.to_owned()
}

#[test]
fn operation_names_match_the_strict_wire_types() {
  fn check<T: VariantNames + DeserializeOwned>(names: &Value) {
    let expected = T::VARIANTS;
    let discovered = names.as_array().unwrap();
    assert_eq!(expected.len(), discovered.len());
    assert!(
      discovered
        .windows(2)
        .all(|pair| pair[0].as_str() < pair[1].as_str())
    );
    for &name in expected {
      assert!(discovered.contains(&json!(name)));
      // Required arguments may be missing. The tag itself must be recognized.
      if let Err(e) = serde_json::from_value::<T>(json!({"op":name})) {
        assert!(!e.to_string().contains("unknown variant"), "{name}: {e}");
      }
    }
  }
  let session = Session::default();
  let names = session.respond(br#"{"op":"operations"}"#).data.unwrap();
  assert_eq!(names["viewer"], json!([]));
  check::<Request>(&names["agent"]);
  check::<Edit>(&names["edits"]);
  assert!(
    names["agent"]
      .as_array()
      .unwrap()
      .contains(&json!("prepare_proxies"))
  );
  let live = review_agent::operations::list("", Some(&[]));
  for name in ["analyze_panorama", "reconnect_panorama"] {
    let analysis = json!(name);
    assert!(names["agent"].as_array().unwrap().contains(&analysis));
    assert!(!live["agent"].as_array().unwrap().contains(&analysis));
  }
  assert!(
    live["edits"]
      .as_array()
      .unwrap()
      .contains(&json!("set_panorama_tracking"))
  );
  let sets = session
    .respond(br#"{"prefix":"set_","op":"oper\u0061tions"}"#)
    .data
    .unwrap();
  assert!(
    sets["edits"]
      .as_array()
      .unwrap()
      .contains(&json!("set_camera"))
  );
  for group in ["viewer", "agent", "edits"] {
    let filtered = names[group]
      .as_array()
      .unwrap()
      .iter()
      .filter(|v| v.as_str().unwrap().starts_with("set_"))
      .collect::<Vec<_>>();
    assert_eq!(sets[group], json!(filtered));
  }
  assert_eq!(
    session
      .respond(br#"{"op":"operations","prefix":"Op"}"#)
      .data
      .unwrap(),
    json!({"agent":[],"viewer":[],"edits":[]})
  );
}

#[test]
fn malformed_commands_are_bounded_and_never_become_partial_matches() {
  for (raw, expected) in [
    (r#"{"op":"oper"}"#, "operations"),
    (r#"{"op":"view"}"#, "view"),
    (r#"{"op":"apply","token":42,"edits":[]}"#, "apply"),
    (r#"{"op":"operations","id":"a"}"#, "id"),
    (r#"{"op":"operations","op":"history"}"#, "op"),
    (r#"{"op":"history","prefix":""}"#, "prefix"),
    (r#"{"op":"operations","prefix":"x","prefix":"y"}"#, "prefix"),
    (r#"{"op":"init","x":true}"#, "x"),
    (r#"{"op":"\u00e9"}"#, "é"),
    (r#"{"op":"operations"}{}"#, "trailing"),
    (r#"{"op":1}"#, "string"),
    (r#"{"prefix":"set_"}"#, "op"),
  ] {
    let message = rejection(raw.as_bytes());
    assert!(message.contains(expected), "{message}");
  }
  let name = "é\n".repeat(5000);
  let message = rejection(&serde_json::to_vec(&json!({"op":name})).unwrap());
  assert!(message.contains('…') && !message.contains('\n'));
  let bytes = vec![b' '; MAX_REQUEST + 1];
  assert!(matches!(
    Session::default().parse(&bytes),
    Err(Error::TooLarge)
  ));
  assert!(matches!(Command::read(&bytes), Err(Error::TooLarge)));
}

#[test]
fn failed_batches_identify_the_inner_command_without_running_it() {
  for (edit, expected) in [
    (r#"{"op":"set_lens","id":"shot","extra":false}"#, "set_lens"),
    (
      r#"{"op":"rename","id":"a","name":"x","name":"y"}"#,
      "duplicate field",
    ),
    (
      r#"{"op":"remove","id":"a","op":"rename"}"#,
      "duplicate field",
    ),
    (r#"{"op":"unknown_edit","id":"a"}"#, "unknown_edit"),
    (r#"{"id":"a"}"#, "op"),
    (r#"false"#, "bool"),
  ] {
    let input = format!(
      r#"{{"op":"apply","token":"{}","edits":[{{"op":"remove","id":"a"}},{edit}]}}"#,
      Uuid::nil()
    );
    let message = rejection(input.as_bytes());
    assert!(
      message.contains("apply.edits[1]") && message.contains(expected),
      "{message}"
    );
  }
  // Once the request is well-formed the normal session validator owns it.
  let valid = json!({"op":"apply","token":Uuid::nil(),"edits":[{"op":"remove","id":"a"}]});
  assert!(rejection(&serde_json::to_vec(&valid).unwrap()).contains("--working"));
}

#[test]
fn time_errors_describe_the_wire_value() {
  let message = rejection(br#"{"op":"frame","sequence":"sequence","at":1.25}"#);
  for word in ["frame", "time", "ticks", "scale"] {
    assert!(message.contains(word), "{message}");
  }
  let message = rejection(br#"{"op":"frame","sequence":"sequence","at":{"ticks":1,"scale":0}}"#);
  assert!(message.contains("scale must be positive"));
}

#[test]
fn repeat_direction_analysis_without_changing_local_person_numbers() {
  for reuse in [None, Some(false), Some(true)] {
    let mut r = json!({"op":"analyze_panorama","id":"sphere"});
    if let Some(v) = reuse {
      r["reuse_people"] = v.into();
    }
    let Request::AnalyzePanorama { reuse_people, .. } = serde_json::from_value(r).unwrap() else {
      panic!()
    };
    assert_eq!(reuse_people, reuse.unwrap_or(false));
  }
  assert!(
    serde_json::from_value::<Request>(
      json!({"op":"analyze_panorama","id":"sphere","reuse_people":"yes"})
    )
    .is_err()
  );
}

#[test]
fn an_explicit_connection_defaults_to_no_pixel_recovery() {
  let request = json!({"op":"reconnect_panorama","id":"sphere","people":[9,2,41]});
  let Request::ReconnectPanorama {
    people, recover, ..
  } = serde_json::from_value(request.clone()).unwrap()
  else {
    panic!()
  };
  assert_eq!(people, [9, 2, 41]);
  assert!(!recover);
  for bad in [json!(123), json!("true"), json!({"at":1})] {
    let mut probe = request.clone();
    probe["recover"] = bad;
    assert!(serde_json::from_value::<Request>(probe).is_err());
  }
}
