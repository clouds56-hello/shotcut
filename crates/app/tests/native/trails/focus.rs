use super::*;

fn focus_ready(v: &Value) -> bool {
  v["ready"] == true
    && v["marked_focus"]["current"]["at"] == v["at"]
    && v["shown_at"] == v["at"]
    && v["inspector_rows"]["links"]["marked-focus-point"].is_array()
}

#[test]
fn follow_the_mark_through_a_focus_pull_an_overlap_and_three_views() -> Result<()> {
  let (_tmp, project, app) = fixture("marked-focus", 1400, 820)?;
  let before = app.ready()?;
  let t = review_core::Time::millis;
  // The cloud sheet at Z -180 is 3780 units in front of the taking eye.
  // The second rack happens inside the outgoing half of a dissolve.
  let changed=app.send(json!({"op":"apply","token":before["token"],"edits":[
    {"op":"set_lens","id":"wide","lens":{"focus_distance":3600,"aperture":26}},
    {"op":"set_motion","id":"wide","motion":{"kind":"inline","animation":{
      "duration":t(3500),"channels":[
        {"property":"focus_distance","keys":[
          {"at":t(500),"value":3600},{"at":t(1500),"value":3960},
          {"at":t(3000),"value":3960},{"at":t(3500),"value":3600}]}
      ]}}},
    {"op":"set_audio","id":"film","audio":[{"id":"music","source":"bells","span":{"start":t(0),"duration":t(8500)}}]},
    {"op":"set_transition","id":"film","placement":"passengers","transition":{"from":"valley","duration":t(500)}}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let bytes = documents(&project)?;
  app.send(seek(5, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"fit_shot"}))?;
  app.send(json!({"op":"lens_curves","open":true}))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"clouds"}))?;
  let auto = app.ready()?;
  assert!(auto["marked_focus"].is_null());
  app.send(json!({"op":"motion_point","scene":"crossing","layer":"clouds","uv":[0.41,0.48]}))?;
  let first = app.wait(focus_ready)?;
  let guide = &first["marked_focus"];
  assert_eq!(guide["side"], "b");
  assert_eq!(guide["placement"], "valley");
  assert_eq!(guide["samples"], 84);
  assert_eq!(guide["depth_range"], json!([3780., 3780.]));
  assert_eq!(guide["display_range"], json!([3600., 3960.]));
  assert_eq!(guide["current"]["eye_distance"], 3780.);
  assert_eq!(guide["current"]["focus_offset"], -180.);
  assert_eq!(
    guide["current"]["blur_radius_px"],
    first["motion_trails"]["b"]["point_depth"]["blur_radius_px"]
  );
  assert_eq!(guide["cues"].as_array().unwrap().len(), 2);
  for (cue, time) in guide["cues"]
    .as_array()
    .unwrap()
    .iter()
    .zip([t(3500), t(5750)])
  {
    assert_eq!(cue["kind"], "on_plane");
    assert_eq!(cue["at"], json!(time));
  }
  assert_eq!(first["lens_curves"]["focus_keys"], 4);
  let at_end = app.click_control("focus-cue-1")?;
  assert_eq!(at_end["at"], json!(t(5750)));
  let end = app.wait(focus_ready)?;
  assert_eq!(end["marked_focus"]["placement"], "valley");
  assert_eq!(end["marked_focus"]["current"]["blur_radius_px"], 0.);
  assert_eq!(end["marked_focus"]["cues"], guide["cues"]);
  assert_eq!(
    end["motion_trails"]["point"],
    first["motion_trails"]["point"]
  );
  assert_eq!(end["sides"], 2);
  app.capture("near-end")?;
  app.press_control("previous-focus")?;
  let early = app.wait(focus_ready)?;
  assert_eq!(early["at"], json!(t(3500)));
  app.press_control("next-focus")?;
  assert_eq!(app.wait(focus_ready)?["at"], json!(t(5750)));
  app.press_control("focus-cue-0")?;
  assert_eq!(app.wait(focus_ready)?["at"], early["at"]);
  app.send(json!({"op":"mode","mode":"camera"}))?;
  assert!(app.ready()?["marked_focus"].is_null());
  app.send(json!({"op":"guides","visible":true}))?;
  let camera = app.wait(focus_ready)?;
  assert!(camera["motion_trails"]["b"].is_null());
  assert_eq!(
    camera["marked_focus"]["current"],
    early["marked_focus"]["current"]
  );
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  let canvas = app.wait(focus_ready)?;
  assert_eq!(canvas["marked_focus"], early["marked_focus"]);
  app.send(json!({"op":"delay_video_test","paused":true,"blocked":true}))?;
  app.send(seek(4, 1))?;
  let waiting = app.view()?;
  assert_eq!(waiting["shown_at"], early["at"]);
  assert!(waiting["marked_focus"]["current"].is_null());
  assert_eq!(waiting["marked_focus"]["cues"], guide["cues"]);
  app.send(json!({"op":"delay_video_test","paused":true,"blocked":false}))?;
  app.wait(focus_ready)?;
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"clouds","mode":"hidden"}))?;
  assert!(app.ready()?["marked_focus"].is_null());
  assert!(app.send(json!({"op":"step_focus","forward":true})).is_err());
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"clouds","mode":"shown"}))?;
  app.wait(focus_ready)?;
  app.press_control("lens-curves")?;
  assert!(app.ready()?["marked_focus"].is_null());
  app.press_control("lens-curves")?;
  app.wait(focus_ready)?;
  app.send(json!({"op":"clear_motion_point"}))?;
  assert!(app.ready()?["marked_focus"].is_null());
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}
