//! One long poll at a time. Keep room for an import and interactive edits.
use super::*;
use crate::agent::Request;
use std::{collections::BTreeMap, path::Path};

pub(super) const TOPICS: &[&str] = &[
  "timeline",
  "effects",
  "render",
  "notes",
  "decisions",
  "edit",
  "cut",
  "music",
  "view",
  "playback",
];
pub(super) const MAX_WAIT_MS: u64 = 2500;
const SAMPLE: Duration = Duration::from_millis(120);

type Cursor = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
  Watch {
    since: Option<Cursor>,
    timeout_ms: Option<u64>,
  },
}

struct Watch {
  since: Option<Cursor>,
  deadline: Instant,
}

impl Watch {
  fn parse(command: Value) -> Result<Self, &'static str> {
    let Query::Watch { since, timeout_ms } = serde_json::from_value(command)
      .map_err(|_| "Invalid watch request. Pass the full cursor from an earlier watch.")?;
    if let Some(cursor) = &since
      && (cursor.len() != TOPICS.len()
        || TOPICS.iter().any(|&topic| {
          !cursor
            .get(topic)
            .is_some_and(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
        }))
    {
      return Err("Pass the full cursor from an earlier watch.");
    }
    let timeout = timeout_ms.unwrap_or(1500);
    if timeout > MAX_WAIT_MS {
      return Err("Use a watch timeout of 0 to 2500 ms.");
    }
    Ok(Self {
      since,
      deadline: Instant::now() + Duration::from_millis(timeout),
    })
  }

  fn reply(&self, cursor: Cursor, state: Value) -> Option<Value> {
    let changed: Vec<_> = TOPICS
      .iter()
      .copied()
      .filter(|&topic| self.since.as_ref().and_then(|old| old.get(topic)) != cursor.get(topic))
      .collect();
    if changed.is_empty() && Instant::now() < self.deadline {
      return None;
    }
    Some(json!({"ok":true, "data":{"cursor":cursor, "changed":changed}, "state":state}))
  }
}

impl Review {
  fn watch_cursor(&self, state: &Value) -> Cursor {
    let flags: Vec<_> = self
      .library
      .clips
      .iter()
      .enumerate()
      .map(|(i, clip)| (&clip.segment_id, self.flags.get(i), self.flags.blocked(i)))
      .collect();
    let mut cursor = Cursor::new();
    cursor.insert("timeline".into(), self.current_timeline_id());
    cursor.insert("notes".into(), self.notes_fingerprint(&state["notes"]));
    cursor.insert(
      "decisions".into(),
      fingerprint(&(flags, &state["flags_pending"], &state["flag_error"])),
    );
    // Subsequent edits to an already dirty background tab leave the visible
    // timeline and draft markers untouched. Wake project observers anyway.
    cursor.insert(
      "edit".into(),
      fingerprint(&(
        &state["edit"],
        self.project_summary(),
        self.control.background_revision,
      )),
    );
    cursor.insert("view".into(), view_token(state));
    cursor.insert(
      "render".into(),
      fingerprint(&(&state["render"], &state["frame_import"])),
    );
    for key in ["cut", "music"] {
      cursor.insert(key.into(), fingerprint(&state[key]));
    }
    let monitors: BTreeMap<_, _> = self
      .parked_heads()
      .map(|(id, tab)| (id, tab.bookmark.monitor))
      .collect();
    cursor.insert(
      "effects".into(),
      fingerprint(&(
        &state["effects"],
        monitors,
        &state["mixer"]["a1"],
        &state["mixer"]["main"],
        &state["mixer"]["drag"],
      )),
    );
    let parked: BTreeMap<_, _> = self
      .parked_heads()
      .filter_map(|(id, tab)| tab.tape.marked_range().map(|_| (id, tab.tape.mark_edges())))
      .collect();
    cursor.insert(
      "playback".into(),
      fingerprint(&(
        playback_token(state),
        parked,
        &state["mixer"]["held_dbfs"]["over"],
      )),
    );
    cursor
  }

  pub(super) fn start_watch(
    &mut self,
    folder: &Path,
    mut request: Request,
    window: &Window,
    cx: &mut Context<Self>,
  ) {
    if self.clips_dir != folder {
      request.respond(folder_changed());
      return;
    }
    let state = self.agent_state(window, cx);
    let watch = match Watch::parse(request.command.take()) {
      Ok(watch) => watch,
      Err(message) => {
        request.respond(json!({"ok":false, "error":message, "state":state}));
        return;
      }
    };
    if let Some(reply) = watch.reply(self.watch_cursor(&state), state) {
      request.respond(reply);
      return;
    }
    if self.control.watching {
      request.respond(
        json!({"ok":false, "error":"Another watch is already waiting.",
        "state":self.agent_state(window, cx)}),
      );
      return;
    }
    self.control.watching = true;
    let folder = folder.to_owned();
    cx.spawn_in(window, async move |view, cx| {
      loop {
        let delay = SAMPLE.min(watch.deadline.saturating_duration_since(Instant::now()));
        cx.background_executor().timer(delay).await;
        let result = cx.update(|window, cx| {
          view.update(cx, |view, cx| {
            let response = if view.clips_dir == folder {
              let state = view.agent_state(window, cx);
              watch.reply(view.watch_cursor(&state), state)
            } else {
              Some(folder_changed())
            };
            if response.is_some() {
              view.control.watching = false;
            }
            response
          })
        });
        match result {
          Ok(Ok(None)) => continue,
          Ok(Ok(Some(reply))) => request.respond(reply),
          _ => {}
        }
        break;
      }
    })
    .detach();
  }
}

fn folder_changed() -> Value {
  json!({"ok":false, "error":"The window switched clip folders."})
}

// During fixed playback the moving edges are derived from the transport.
// Keep zoom, layout and paused positions observable without waking on each frame.
fn view_token(state: &Value) -> String {
  let view = &state["view"];
  let mut motion = state["mesh"].clone();
  if motion["playing"] == true
    && let Some(motion) = motion.as_object_mut()
  {
    if motion.get("following_part") == Some(&Value::Bool(true)) {
      motion.retain(|key, _| !matches!(key.as_str(), "center" | "zoom" | "follow_visible"));
    }
    motion.retain(|key, _| {
      !matches!(
        key.as_str(),
        "frame" | "source_frame" | "pending" | "focus_sigma"
      )
    });
    // Keep selection and bindings observable while the keyed values move.
    if let Some(part) = motion
      .get_mut("selected_part")
      .and_then(Value::as_object_mut)
    {
      part.retain(|key, _| !matches!(key.as_str(), "pose" | "rgb_gain" | "bounds"));
    }
    if let Some(placement) = motion.get_mut("placement").and_then(Value::as_object_mut) {
      placement.remove("frame_ms");
    }
  }
  let mut media = state["assets"].clone();
  if media["playing"] == true {
    media["position_ms"] = Value::Null;
  }
  let token = |v: &Value| {
    fingerprint(&(
      v,
      &media,
      &motion,
      &state["files"]["creation"],
      &state["files"]["clip_form"],
      &state["files"]["pool_usage_id"],
      &state["files"]["use_kind"],
      &state["files"]["visible_clip_count"],
      &state["files"]["marker_count"],
      &state["files"]["waveform"]["status"],
      &state["files"]["tape"]["zoom_return"],
      state["files"]["tape"]["viewport"]
        .as_object()
        .filter(|_| state["playing"] != true),
    ))
  };
  let fixed = view["fixed_playhead"] == true;
  let playing = state["playing"] == true;
  let sample = view["shot"].is_object() || view["observer"].is_object();
  if sample
    || (playing
      && (fixed || view["layer_alpha"].is_object() || view["layer_continuity"].is_object()))
  {
    let mut stable = view.clone();
    // An observer gesture or shot boundary is a view change. Intermediate
    // frame projections and clock ticks belong to the transport.
    if let Some(shot) = stable.get_mut("shot").and_then(Value::as_object_mut) {
      shot.remove("local_ms");
    }
    if let Some(observer) = stable.get_mut("observer").and_then(Value::as_object_mut) {
      observer.remove("displayed");
      observer.remove("frame_matches");
    }
    if !playing {
      return token(&stable);
    }
    if fixed {
      stable["viewport"] = Value::Null;
    }
    // Advancing the red cursor does not change the reviewed interval.
    // Keep status, placement and gap changes observable during playback.
    for (key, value) in [("layer_alpha", "coverage"), ("layer_continuity", "delta")] {
      if let Some(scan) = stable.get_mut(key).and_then(Value::as_object_mut) {
        scan.remove("sample_ms");
        scan.remove(value);
      }
    }
    token(&stable)
  } else {
    token(view)
  }
}

// Moving within a playing shot should not generate a reply per frame.
// A paused seek or a handoff to a different shot is meaningful to a reviewer.
fn playback_token(state: &Value) -> String {
  let mut source = state["source_viewer"].clone();
  if source["playing"] == true {
    source["source_ms"] = Value::Null;
    source["source_time"] = Value::Null;
  }
  let position = (state["playing"] != true).then_some((
    &state["mixer"],
    &state["source_ms"],
    &state["tape_ms"],
    &state["source_matches"],
    &state["files"]["marker"],
  ));
  fingerprint(&(
    &state["files"]["active"],
    (
      &state["files"]["source_file"],
      &state["files"]["skim"],
      &state["files"]["active_clip_id"],
      &state["files"]["matches"],
      &state["files"]["origin"],
      &state["files"]["usage_id"],
    ),
    (
      &state["segment_id"],
      &state["recording"],
      &state["tape_skim"],
      &state["pool_skim"],
      source,
    ),
    &state["shot"],
    position,
    &state["playing"],
    (
      &state["rate"],
      &state["edit_points"],
      &state["jog"],
      &state["play_around"],
      &state["playback_preview"],
    ),
    &state["muted"],
    &state["media"],
    &state["seeking"],
    &state["handoff_pending"],
    (
      &state["range"],
      &state["mark_drag"],
      &state["timeline_marks"],
      &state["preview_marks"],
      &state["viewer_durations"],
    ),
    &state["marker"],
    &state["loading"],
    &state["load_failed"],
    &state["window_visible"],
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn observer_watch_ignores_clock_ticks_but_follows_viewpoint_and_shot_changes() {
    let mut state = json!({"playing":true,"view":{
      "perspective":"scene","timeline_mode":"shot",
      "shot":{"shot_id":"first","local_ms":20},
      "observer":{"yaw_deg":12,"displayed":{"at_ms":20,"layers":[]}}
    }});
    let start = view_token(&state);
    state["view"]["shot"]["local_ms"] = json!(53);
    state["view"]["observer"]["displayed"] = json!({"at_ms":53,"layers":[{"track":2}]});
    assert_eq!(view_token(&state), start);
    state["view"]["observer"]["yaw_deg"] = json!(31);
    let moved = view_token(&state);
    assert_ne!(moved, start);
    state["view"]["shot"]["shot_id"] = json!("second");
    assert_ne!(view_token(&state), moved);
  }

  #[test]
  fn playing_motion_skips_frame_locations_but_reports_changes_and_pauses() {
    let mut state =
      json!({"mesh":{"playing":true,"frame":1,"placement":{"frame_ms":133,"changed":false}}});
    state["mesh"]["selected_part"] = json!({"id":"page","pose":{"x":10}});
    let playing = view_token(&state);
    state["mesh"]["frame"] = json!(2);
    state["mesh"]["focus_sigma"] = json!(2.5);
    state["mesh"]["selected_part"]["pose"]["x"] = json!(90);
    state["mesh"]["selected_part"]["rgb_gain"] = json!([1.2, 1., 0.95]);
    assert_eq!(view_token(&state), playing);
    state["mesh"]["following_part"] = json!(true);
    let following = view_token(&state);
    assert_ne!(following, playing);
    state["mesh"]["center"] = json!([0.2, 0.8]);
    state["mesh"]["zoom"] = json!(2.6);
    state["mesh"]["follow_visible"] = json!(false);
    assert_eq!(view_token(&state), following);
    state["mesh"].as_object_mut().unwrap().retain(|key, _| {
      !matches!(
        key.as_str(),
        "center" | "zoom" | "follow_visible" | "following_part"
      )
    });
    state["mesh"]["selected_part"]["id"] = json!("ink");
    assert_ne!(view_token(&state), playing);
    state["mesh"]["selected_part"]["id"] = json!("page");
    state["mesh"]["placement"]["frame_ms"] = Value::Null;
    assert_eq!(view_token(&state), playing);
    state["mesh"]["placement"]["changed"] = json!(true);
    assert_ne!(view_token(&state), playing);
    state["mesh"]["playing"] = json!(false);
    let paused = view_token(&state);
    state["mesh"]["placement"]["frame_ms"] = json!(166);
    assert_ne!(view_token(&state), paused);
  }

  #[test]
  fn playing_changes_only_wake_for_new_results_or_a_different_input() {
    let mut state = json!({"playing":true,"view":{"layer_continuity":{
      "shot_id":"one","sample_ms":200,"delta":1.2,"changes":[]
    }}});
    let first = view_token(&state);
    state["view"]["layer_continuity"]["sample_ms"] = json!(233);
    state["view"]["layer_continuity"]["delta"] = json!(3.2);
    assert_eq!(first, view_token(&state));
    state["view"]["layer_continuity"]["changes"] = json!([{"start_ms":66}]);
    assert_ne!(first, view_token(&state));
    let first = view_token(&state);
    state["view"]["layer_continuity"]["shot_id"] = json!("two");
    assert_ne!(first, view_token(&state));
  }

  #[test]
  fn playing_alpha_reports_the_scan_without_waking_for_each_frame() {
    let mut state = json!({"playing":true,"view":{"layer_alpha":{
      "status":"ready","sample_ms":200,"coverage":0.3,"placement_id":"sky"
    }}});
    let initial = view_token(&state);
    state["view"]["layer_alpha"]["sample_ms"] = json!(233);
    state["view"]["layer_alpha"]["coverage"] = json!(0.6);
    assert_eq!(view_token(&state), initial);
    state["view"]["layer_alpha"]["placement_id"] = json!("water");
    assert_ne!(view_token(&state), initial);
    state["playing"] = json!(false);
    let paused = view_token(&state);
    state["view"]["layer_alpha"]["sample_ms"] = json!(266);
    assert_ne!(view_token(&state), paused);
  }

  #[test]
  fn fixed_playhead_reports_zoom_and_paused_seeks_but_skips_playback_ticks() {
    let mut state = json!({"playing":true, "view":{
      "fixed_playhead":true,"viewport":{"start":0,"end":500},"viewport_span_ms":1000
    }});
    let playing = view_token(&state);
    state["view"]["viewport"]["end"] = json!(800);
    assert_eq!(view_token(&state), playing);
    state["view"]["viewport_span_ms"] = json!(2000);
    assert_ne!(view_token(&state), playing);
    state["playing"] = json!(false);
    let paused = view_token(&state);
    state["view"]["viewport"]["end"] = json!(900);
    assert_ne!(view_token(&state), paused);
  }

  #[test]
  fn active_playback_tracks_shot_changes_and_paused_seeks() {
    let mut state = json!({"playing":true, "shot":1, "source_ms":100});
    let playing = playback_token(&state);
    state["source_ms"] = json!(200);
    assert_eq!(playback_token(&state), playing);
    state["shot"] = json!(2);
    assert_ne!(playback_token(&state), playing);
    state["playing"] = json!(false);
    let paused = playback_token(&state);
    state["source_ms"] = json!(150);
    assert_ne!(playback_token(&state), paused);
  }

  #[test]
  fn both_source_time_formats_stay_quiet_during_playback() {
    let mut state = json!({"source_viewer":{
      "playing":true, "source_ms":100, "source_time":"00:00.100"
    }});
    let playing = playback_token(&state);
    state["source_viewer"]["source_ms"] = json!(200);
    state["source_viewer"]["source_time"] = json!("00:00.200");
    assert_eq!(playback_token(&state), playing);
    state["source_viewer"]["playing"] = json!(false);
    let paused = playback_token(&state);
    assert_ne!(paused, playing);
    state["source_viewer"]["source_ms"] = json!(420);
    state["source_viewer"]["source_time"] = json!("00:00.420");
    assert_ne!(playback_token(&state), paused);
  }

  #[test]
  fn quiet_poll_waits_until_deadline_and_reports_only_changed_topics() {
    let mut cursor: Cursor = TOPICS
      .iter()
      .map(|key| (key.to_string(), "0".repeat(64)))
      .collect();
    let mut watch = Watch::parse(json!({"op":"watch","since":cursor})).unwrap();
    assert!(watch.reply(cursor.clone(), Value::Null).is_none());
    watch.deadline = Instant::now();
    let quiet = watch.reply(cursor.clone(), Value::Null).unwrap();
    assert_eq!(quiet["data"]["changed"], json!([]));
    cursor.insert("notes".into(), "a".repeat(64));
    let response = watch.reply(cursor, Value::Null).unwrap();
    assert_eq!(response["data"]["changed"], json!(["notes"]));
  }
}
