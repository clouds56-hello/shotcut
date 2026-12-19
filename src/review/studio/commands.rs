use super::*;
use crate::{
  effects::{self, Intent, Join, Recipe},
  timing::{Alignment, Speed, TransitionCurve, TransitionKind, TransitionPosition},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
  Camera(Camera),
  Shot(Shot),
  Effects(Effects),
  Speed(Retime),
  Transition(Transition),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Camera {
  Recommend {
    shot_id: Option<String>,
    clip_id: Option<String>,
    intent: Option<Intent>,
  },
  Apply {
    shot_id: String,
    intent: Option<Intent>,
  },
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Shot {
  Patch {
    shot_id: String,
    patch: Value,
  },
  FadeToPlayhead {
    shot_id: String,
    edge: crate::fades::FadeEdge,
    #[serde(default)]
    track: FadeTrack,
  },
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FadeTrack {
  #[default]
  A1,
  V1,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Effects {
  List {},
  Inspect {},
  Keys {
    shot_id: String,
    inspector_section: Section,
  },
  Hold {
    down: bool,
  },
  Sample {
    time_ms: Option<u64>,
  },
  View {
    view: View,
    details: Option<bool>,
  },
  LoopJoin {
    incoming_shot: Option<usize>,
    padding_ms: Option<u64>,
  },
  Patch {
    patch: Value,
  },
  Replace {
    recipe: Recipe,
  },
  Bypass {
    shot_id: Option<String>,
    field: String,
    enabled: bool,
  },
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Retime {
  SetCurve { shot_id: String, speed: Speed },
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Transition {
  Inspect {
    from: Option<String>,
    to: Option<String>,
  },
  Select {
    from: Option<String>,
    to: Option<String>,
    #[serde(default)]
    at: TransitionPosition,
    #[serde(default)]
    show_curve: bool,
  },
  SetCurve {
    from: Option<String>,
    to: Option<String>,
    curve: TransitionCurve,
    at: Option<TransitionPosition>,
    #[serde(default)]
    inspect: bool,
  },
  PreviewTrim {
    from: Option<String>,
    to: Option<String>,
    #[serde(default)]
    at: TransitionPosition,
    alignment: Alignment,
    kind: Option<TransitionKind>,
    duration_ms: Option<u64>,
    duration_frames: Option<u64>,
  },
  CommitTrim {},
  CancelTrim {},
  Align {
    from: Option<String>,
    to: Option<String>,
    at: Option<TransitionPosition>,
    alignment: Alignment,
    #[serde(default)]
    fit: bool,
    #[serde(default)]
    inspect: bool,
  },
  Standard {
    from: Option<String>,
    to: Option<String>,
    at: Option<TransitionPosition>,
    alignment: Option<Alignment>,
    #[serde(default)]
    inspect: bool,
  },
  Set {
    from: String,
    to: String,
    at: Option<TransitionPosition>,
    kind: TransitionKind,
    #[serde(default)]
    trim: bool,
    curve: Option<TransitionCurve>,
    alignment: Option<Alignment>,
    duration_ms: Option<u64>,
    duration_frames: Option<u64>,
    #[serde(default)]
    inspect: bool,
  },
}

fn transition_duration(ms: Option<u64>, frames: Option<u64>) -> Result<Option<u64>, String> {
  match (ms, frames) {
    (Some(_), Some(_)) => Err("Choose duration_ms or duration_frames.".into()),
    (None, Some(n)) => tape::duration_from_frames(n).map(Some),
    (ms, None) => Ok(ms),
  }
}

// Removing an edge also removes its curve. Leave an explicit midpoint
// intact for validation, including in a multi-shot recipe patch.
fn clear_removed_curves(shot: &mut Value) {
  let Some(fields) = shot.get_mut("audio").and_then(Value::as_object_mut) else {
    return;
  };
  for (duration, shape) in [
    ("fade_in_ms", "fade_in_midpoint_pct"),
    ("fade_out_ms", "fade_out_midpoint_pct"),
  ] {
    if fields
      .get(duration)
      .is_some_and(|ms| ms.is_null() || ms.as_u64() == Some(0))
    {
      fields
        .entry(shape)
        .or_insert_with(|| json!(crate::fades::FadeCurve::default()));
    }
  }
}

// Merge objects recursively. Arrays are atomic. A null resets a field to
// its schema default, so deleting one control never resets its siblings.
pub(in crate::review) fn merge(target: &mut Value, patch: Value) -> Result<(), String> {
  let Value::Object(fields) = patch else {
    return Err("Use an object for a patch.".into());
  };
  if !target.is_object() {
    *target = json!({})
  }
  let target = target.as_object_mut().unwrap();
  for (field, v) in fields {
    if v.is_null() {
      if target.remove(&field).is_none() {
        return Err(format!("Cannot reset missing field {field}."));
      }
    } else if v.is_object() {
      merge(target.entry(field).or_insert(Value::Null), v)?;
    } else {
      target.insert(field, v);
    }
  }
  Ok(())
}

fn bypass(
  recipe: &mut Recipe,
  shot_id: Option<String>,
  field: &str,
  enabled: bool,
) -> Result<(), String> {
  if field == "look" && shot_id.is_none() {
    recipe.look.bypass = enabled;
    return Ok(());
  }
  let s = &mut recipe
    .shots
    .entry(shot_id.ok_or("Shot bypass needs a shot_id.")?)
    .or_default()
    .bypass;
  match field {
    "camera" => s.camera = enabled,
    "color" => s.color = enabled,
    "filters" => s.filters = enabled,
    "speed" => s.speed = enabled,
    _ => return Err("Choose camera, color, filters, speed or the global look.".into()),
  }
  Ok(())
}

impl Review {
  fn requested_clip(
    &self,
    parked: Option<&str>,
    shot: Option<&str>,
    clip: Option<&str>,
  ) -> Result<&Clip, String> {
    if shot.is_none()
      && let Some(id) = clip
    {
      return self
        .library
        .clips
        .iter()
        .find(|c| c.segment_id == id)
        .ok_or_else(|| "Unknown clip.".into());
    }
    if shot.is_none() && parked.is_some() {
      return Err("Specify a shot_id or clip_id for a background recommendation.".into());
    }
    if shot.is_none() {
      return self.current().ok_or_else(|| "Select a clip.".into());
    }
    let target = self.edit_view(parked);
    let row = target.locate(clip, shot)?;
    Ok(target.clip_at(target.tape.keys().nth(row).unwrap()))
  }

  pub(in crate::review) fn preload_state(&self) -> Value {
    if let Some(monitor) = &self.studio.monitor {
      return monitor.preload_state();
    }
    json!({
      "kind":"native", "ready":self.tape.neighbor_ready(), "used":self.tape.used_neighbor,
      "previous":self.manual_preload(true), "next":self.manual_preload(false),
    })
  }

  pub(in crate::review) fn effects_state(&self) -> Value {
    let input = self
      .playhead_sample()
      .and_then(|(_, sample)| self.studio.view.side(sample));
    json!({"effects_id":control::fingerprint(&self.tape.recipe),"view":self.studio.view,"holding":self.studio.previous.is_some(),"details":self.studio.details,
      "clip_video":self.clip_video_state(),"video_drag":self.video_drag_state(),
      "transition_drag":self.transition_drag_state(),
      "transition_trim":self.transition_trim_state(),
      "input":input,"clip_audio":self.clip_audio_state(),"gain_drag":self.clip_gain_drag_state(),
      "applied":!self.tape.recipe.is_empty(),"monitor":self.studio.monitor.is_some(),
      "error":self.studio.error,"loop":self.studio.loop_range(),
      "advisory":self.preview.is_none() && self.current().is_some_and(|clip|clip.recommended_camera_path.is_some())})
  }

  fn sample_effects(&self, parked: Option<&str>, t: u64) -> Result<Value, String> {
    let target = self.edit_view(parked);
    if t >= target.tape.duration() {
      return Err("Choose a time inside the timeline.".into());
    }
    let plan = self.render_plan(parked, false)?;
    let s = plan.timeline.sample(t as f64);
    let solo = target.music.monitor_levels(target.tape.enabled, false).0;
    let layer = |p: crate::timing::Point, weight: f64| {
      let id = &plan.shots[p.row].id;
      let local = plan.timeline.shot_ms(p.row, t);
      let mut layer = plan.recipe.program_layer(id, &plan.timeline, p, t);
      let video = plan.recipe.video(id);
      let fades = video.fades(&plan.timeline, p.row);
      let clip = target.clip_at(target.tape.keys().nth(p.row).unwrap());
      let aspect = source_aspect(clip);
      layer.camera = layer.camera.constrained(aspect);
      let audio = clip.image_sha256.is_none().then(|| {
        let a = plan.recipe.audio(id);
        let fades = a.fades(&plan.timeline, p.row);
        let fade_gain = fades.gain(t as f64);
        let factor = if p.frozen || solo {
          0.
        } else {
          weight * fade_gain * plan.recipe.mixer.a1.amplitude() * plan.recipe.mixer.main.amplitude()
        };
        json!({"gain_db":a.gain_db,"muted":a.muted,"balance":a.balance,
          "fade_in_ms":fades.fade_in_ms,"fade_out_ms":fades.fade_out_ms,"fade_gain":fade_gain,
          "fade_in_midpoint_pct":fades.fade_in_midpoint_pct,"fade_out_midpoint_pct":fades.fade_out_midpoint_pct,
          "mix_gain":factor*a.amplitude(),"stereo_mix_gain":a.stereo().map(|g|factor*g)})
      });
      json!({"shot_id":id,"shot_ms":local,"source_ms":p.source_ms,"frozen":p.frozen,
      "video":{"opacity_pct":video.opacity_pct,"opacity":layer.opacity,
        "fade_in_ms":fades.fade_in_ms,"fade_out_ms":fades.fade_out_ms},
      "audio":audio,"layer":layer,"source_aspect":aspect,"guide":plan.shots[p.row].guide(p.source_ms),"corners":layer.camera.corners(aspect)})
    };
    Ok(
      json!({"time_ms":t,"first":layer(s.first,1.-s.progress),"second":s.second.map(|p| layer(p,s.progress)),
      "transition":s.kind,"progress":s.progress,"video_progress":s.video_progress(),"curve":s.curve,"look":plan.recipe.grade(t as f64)}),
    )
  }

  pub(in crate::review) fn agent_effects(
    &mut self,
    parked: Option<&str>,
    mut command: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let target = self.edit_view(parked);
    let fields = command.as_object_mut().ok_or("Expected a command.")?;
    if let Some(expected) = fields.remove("if_effects")
      && expected != control::fingerprint(&target.tape.recipe)
    {
      return Err("Effects have changed. Read the latest recipe first.".into());
    }
    let dry_run = fields
      .remove("dry_run")
      .map(|v| v.as_bool().ok_or("dry_run must be a boolean."))
      .transpose()?
      .unwrap_or(false);
    let request: Command =
      serde_json::from_value(command).map_err(|e| format!("Invalid effects request. {e}"))?;
    // Listing a shot's keys or sampling a frame never needs a private copy
    // of every other shot's camera path and grade.
    let mut recipe = Cow::Borrowed(&target.tape.recipe);
    let mut transition = None;
    let mut trim_plan = None;
    match request {
      Command::Effects(Effects::Keys {
        shot_id,
        inspector_section,
      }) => {
        return self.query_keys(parked, &shot_id, inspector_section);
      }
      Command::Effects(Effects::Inspect {}) => return self.inspect_state(),
      Command::Effects(Effects::Hold { down }) => {
        if dry_run || self.comparison.active() {
          return Err("Use the single viewer to compare the original.".into());
        }
        self.hold_original(down, cx);
        return Ok(self.effects_state());
      }
      Command::Effects(Effects::List {}) => {
        let view = parked.map_or_else(|| self.monitor_view(), |id| self.tabs[id].bookmark.monitor);
        return Ok(
          json!({"recipe":recipe,"view":view,"effects_id":control::fingerprint(recipe.as_ref()),
        "timeline_id":target.timeline_id()}),
        );
      }
      Command::Effects(Effects::Sample { time_ms }) => {
        return self.sample_effects(
          parked,
          time_ms.unwrap_or_else(|| {
            target
              .position
              .min(target.tape.duration().saturating_sub(1))
          }),
        );
      }
      Command::Effects(Effects::View { view, details }) => {
        if dry_run || (parked.is_none() && self.comparison.active()) {
          return Err("Use the single viewer to change framing.".into());
        }
        if let Some(id) = parked {
          if details.is_some() {
            return Err("Change inspector details in the visible viewer.".into());
          }
          let tab = self.tabs.get_mut(id).expect("resolved sequence");
          tab.tape.output_comparison = None;
          tab.tape.layers.filter = Default::default();
          tab.tape.layers.confirm_visibility = false;
          tab.bookmark.monitor = view;
          cx.notify();
          return Ok(json!({"sequence_id":id,"view":view,"background":true}));
        }
        if let Some(v) = details {
          self.studio.details = v;
          if self.preview.is_some() {
            self.inspect_shot_section(
              if v {
                Section::Camera
              } else {
                Section::Overview
              },
              cx,
            );
            if v {
              self.set_panels(None, Some(true));
            }
          }
        }
        self.tape.layers.filter = Default::default();
        self.set_monitor_view(view, cx);
        return Ok(self.effects_state());
      }
      Command::Effects(Effects::LoopJoin {
        incoming_shot,
        padding_ms,
      }) => {
        if dry_run {
          return Err("Loop playback does not accept dry_run.".into());
        }
        self.start_join_loop(incoming_shot, padding_ms.unwrap_or(950), cx)?;
        return Ok(self.effects_state());
      }
      Command::Camera(Camera::Recommend {
        shot_id,
        clip_id,
        intent,
      }) => {
        let c = self.requested_clip(parked, shot_id.as_deref(), clip_id.as_deref())?;
        return Ok(
          json!({"clip_id":c.segment_id,"camera":effects::recommend(c,intent)?,
          "guides":effects::guides(c),"advisory":true}),
        );
      }
      Command::Camera(Camera::Apply { shot_id, intent }) => {
        let c = self.requested_clip(parked, Some(&shot_id), None)?;
        let s = recipe.to_mut().shots.entry(shot_id).or_default();
        s.camera = Some(effects::recommend(c, intent)?);
        s.bypass.camera = false;
      }
      Command::Shot(Shot::FadeToPlayhead {
        shot_id,
        edge,
        track,
      }) => {
        let row = target.locate(None, Some(&shot_id))?;
        let shot = recipe.to_mut().shots.entry(shot_id).or_default();
        let span = match track {
          FadeTrack::V1 => shot.video.fades(target.tape.timing(), row),
          FadeTrack::A1 => {
            if target
              .clip_at(target.tape.shot_key(row))
              .image_sha256
              .is_some()
            {
              return Err("Still images have no A1 clip audio.".into());
            }
            shot.audio.fades(target.tape.timing(), row)
          }
        };
        let ms = span
          .duration_at(edge, target.position)
          .ok_or("Place the playhead inside this shot without crossing the opposite fade.")?;
        match track {
          FadeTrack::V1 => shot.video = shot.video.with_fade(span, edge, ms),
          FadeTrack::A1 => shot.audio = shot.audio.with_fade(span, edge, ms),
        }
      }
      Command::Shot(Shot::Patch { shot_id, mut patch }) => {
        clear_removed_curves(&mut patch);
        let s = recipe.to_mut().shots.entry(shot_id).or_default();
        let mut value = json!(s);
        merge(&mut value, patch)?;
        *s = serde_json::from_value(value).map_err(|e| format!("Invalid shot patch. {e}"))?;
      }
      Command::Effects(Effects::Patch { mut patch }) => {
        if let Some(shots) = patch.get_mut("shots").and_then(Value::as_object_mut) {
          shots.values_mut().for_each(clear_removed_curves);
        }
        let mut value = json!(recipe);
        merge(&mut value, patch)?;
        recipe = Cow::Owned(
          serde_json::from_value(value).map_err(|e| format!("Invalid effects patch. {e}"))?,
        );
      }
      Command::Effects(Effects::Replace { recipe: next }) => recipe = Cow::Owned(next),
      Command::Effects(Effects::Bypass {
        shot_id,
        field,
        enabled,
      }) => bypass(recipe.to_mut(), shot_id, &field, enabled)?,
      Command::Speed(Retime::SetCurve { shot_id, speed }) => {
        recipe.to_mut().shots.entry(shot_id).or_default().speed = speed
      }
      Command::Transition(action) => {
        if parked.is_none() && self.preview.is_none() {
          return Err("Open a sequence before inspecting transitions.".into());
        }
        if matches!(
          action,
          Transition::PreviewTrim { .. } | Transition::CommitTrim {} | Transition::CancelTrim {}
        ) && (parked.is_some() || dry_run)
        {
          return Err("Use the active timeline for a trim preview. Use set with trim and dry_run for a background plan.".into());
        }
        let show_curve = matches!(action, Transition::SetCurve { .. });
        let (point, next, inspect, at) = match action {
          Transition::PreviewTrim {
            from,
            to,
            at,
            alignment,
            kind,
            duration_ms,
            duration_frames,
          } => {
            let point = self.resolve_transition(parked, from.as_deref(), to.as_deref())?;
            let duration = transition_duration(duration_ms, duration_frames)?;
            self.preview_transition_trim(point, alignment, kind, duration, at, cx)?;
            return Ok(self.transition_trim_state());
          }
          Transition::CancelTrim {} => {
            self.cancel_transition_trim(cx)?;
            return Ok(Value::Null);
          }
          Transition::CommitTrim {} => return self.accept_transition_trim(cx),
          Transition::Inspect { ref from, ref to }
          | Transition::Select {
            ref from, ref to, ..
          } => {
            let point = self.resolve_transition(parked, from.as_deref(), to.as_deref())?;
            let mut info = target.transition_info(point);
            info["trim_limits_ms"] = json!(target.tape.timing().trim_limits(point.row));
            if let Transition::Select { at, show_curve, .. } = action {
              if parked.is_some() || dry_run {
                return Err("Select an edit on the active timeline without dry_run.".into());
              }
              if show_curve && point.transition.kind == TransitionKind::Cut {
                return Err("Add a transition before opening its curve.".into());
              }
              self.require_sequence_seek()?;
              self.studio.transition_curve = show_curve;
              self.focus_transition_at(point, at, cx);
            }
            return Ok(info);
          }
          Transition::SetCurve {
            from,
            to,
            curve,
            inspect,
            at,
          } => {
            let point = self.resolve_transition(parked, from.as_deref(), to.as_deref())?;
            if point.transition.kind == TransitionKind::Cut {
              return Err("Add a transition before changing its curve.".into());
            }
            (
              point,
              crate::timing::Transition {
                curve,
                ..point.transition
              },
              inspect,
              at,
            )
          }
          Transition::Align {
            from,
            to,
            at,
            alignment,
            fit,
            inspect,
          } => {
            let point = self.resolve_transition(parked, from.as_deref(), to.as_deref())?;
            (point, point.aligned(alignment, fit)?, inspect, at)
          }
          Transition::Standard {
            from,
            to,
            at,
            alignment,
            inspect,
          } => {
            let point = self.resolve_transition(parked, from.as_deref(), to.as_deref())?;
            let alignment = alignment.unwrap_or(point.transition.alignment);
            if point.limits.get(alignment) == 0 {
              return Err(alignment.requirement().into());
            }
            (point, point.standard_at(alignment), inspect, at)
          }
          Transition::Set {
            from,
            to,
            at,
            kind,
            trim,
            curve,
            alignment,
            duration_ms,
            duration_frames,
            inspect,
          } => {
            let point = self.resolve_transition(parked, Some(&from), Some(&to))?;
            let alignment = alignment.unwrap_or(if kind == TransitionKind::Cut {
              Alignment::Overlap
            } else {
              point.transition.alignment
            });
            let duration_ms =
              transition_duration(duration_ms, duration_frames)?.unwrap_or_default();
            let next = crate::timing::Transition {
              kind,
              duration_ms,
              alignment,
              curve: curve.unwrap_or(if kind == TransitionKind::Cut {
                TransitionCurve::LINEAR
              } else {
                point.transition.curve
              }),
            };
            if trim {
              trim_plan = Some(target.tape.timing().trim_plan(point.row, next)?);
            }
            (point, next, inspect, at)
          }
        };
        if at.is_some() && !inspect {
          return Err("Use at with inspect enabled to reveal the transition.".into());
        }
        if inspect && parked.is_some() {
          return Err("Only the active timeline can reveal an edit.".into());
        }
        if inspect && !dry_run {
          self.require_sequence_seek()?;
        }
        let (proposed, info) = if let Some(plan) = trim_plan {
          (
            plan.edit,
            target.trim_info(plan, self.trim_soundtrack(parked, plan)),
          )
        } else {
          let proposed = point.with(next)?;
          (proposed, target.transition_info(proposed))
        };
        let reveal = inspect.then(|| (at.unwrap_or_default(), show_curve));
        transition = Some((proposed, reveal, info));
        if point.transition != next {
          let from = target.shot_id(target.tape.shot_key(point.row));
          let to = target.shot_id(target.tape.shot_key(point.row + 1));
          let joins = &mut recipe.to_mut().transitions;
          if next.kind == TransitionKind::Cut {
            joins.retain(|j| j.from != from);
          } else if let Some(join) = joins.iter_mut().find(|j| j.from == from) {
            join.kind = next.kind;
            join.curve = next.curve;
            join.alignment = next.alignment;
            join.duration_ms = next.duration_ms;
          } else {
            joins.push(Join {
              from: from.into(),
              to: to.into(),
              kind: next.kind,
              curve: next.curve,
              alignment: next.alignment,
              duration_ms: next.duration_ms,
            });
          }
        }
      }
    }
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence before editing effects.".into());
    }
    let mut recipe = recipe.into_owned();
    let timeline = recipe.timeline_with_media(
      target
        .tape
        .shots_after_trim(trim_plan)
        .map(|(i, r)| (target.shot_id(i), r, target.clip_at(i).into())),
    )?;
    for (row, key) in target.tape.keys().enumerate() {
      let id = target.shot_id(key);
      let a = recipe.audio(id);
      let old_a = target.tape.recipe.audio(id);
      let v = recipe.video(id);
      let old_v = target.tape.recipe.video(id);
      // Existing requests survive shorter trims and retimes. A new pair
      // must fit the resulting shot, including a speed edit in this patch.
      for (track, next, previous) in [
        (
          "V1",
          (v.fade_in_ms, v.fade_out_ms),
          (old_v.fade_in_ms, old_v.fade_out_ms),
        ),
        (
          "A1",
          (a.fade_in_ms, a.fade_out_ms),
          (old_a.fade_in_ms, old_a.fade_out_ms),
        ),
      ] {
        if next != previous && next.0 + next.1 > timeline.end_ms(row) - timeline.start_ms(row) {
          return Err(format!(
            "The {track} fades exceed the output duration of {id}."
          ));
        }
      }
      if target.clip_at(key).image_sha256.is_some() && !a.is_default() {
        return Err("Still images have no A1 clip audio.".into());
      }
    }
    if let Some(scene) = &recipe.scene {
      scene.check_inputs(target.tape.sequence_id.as_deref(), target.clips)?;
      if target.tape.recipe.scene != recipe.scene {
        scene
          .check_assets(&self.clips_dir)
          .map_err(|e| e.to_string())?;
      }
    }
    self.validate_luts(&recipe)?;
    recipe.shots.retain(|_, s| *s != Default::default());
    if let Some(plan) = trim_plan
      && timeline.edit_point(plan.edit.row) != Some(plan.edit)
    {
      return Err("The proposed transition no longer matches the timeline.".into());
    }
    let changed = recipe != target.tape.recipe || trim_plan.is_some_and(|p| p.changes_source());
    let effects_id = control::fingerprint(&recipe);
    let auto_holds = crate::review::scene::planned_holds(
      recipe.scene.as_deref(),
      timeline.duration_ms(),
      target.clips,
    )?;
    let prior_timeline_id = target.timeline_id();
    let timeline_id = target.id_for_recipe(&recipe, trim_plan);
    if !dry_run && changed {
      self.apply_recipe(parked, recipe, trim_plan, cx)?
    }
    let mut result = json!({"applied":!dry_run && changed,"changed":changed,"duration_ms":timeline.duration_ms(),
      "effects_id":effects_id,"timeline_id":timeline_id,"prior_timeline_id":prior_timeline_id,"auto_holds":auto_holds});
    if let Some((point, reveal, info)) = transition {
      result["transition"] = info;
      if let Some((at, show_curve)) = reveal.filter(|_| !dry_run) {
        self.studio.transition_curve = show_curve;
        self.focus_transition_at(point, at, cx);
      }
    }
    Ok(result)
  }

  fn validate_luts(&self, r: &Recipe) -> Result<(), String> {
    let shots = r.shots.values().map(|s| (&s.filters, &s.grade_keys));
    for (base, keys) in shots.chain(std::iter::once((&r.look.filters, &r.look.grade_keys))) {
      for filters in std::iter::once(base).chain(keys.iter().map(|k| &k.grade.filters)) {
        if let Some(name) = &filters.lut {
          let root = self.clips_dir.join(".clip-review");
          if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err("Missing local LUT storage.".into());
          }
          crate::compositor::lut_path(&root.join("luts"), name)?;
        }
      }
    }
    Ok(())
  }

  pub(in crate::review) fn toggle_bypass(&mut self, field: &str, cx: &mut Context<Self>) {
    let Some((_, point)) = self.monitor_point() else {
      return;
    };
    let id = self.shot_id(self.visible[point.row]);
    let b = self
      .tape
      .recipe
      .shots
      .get(id)
      .map(|s| s.bypass)
      .unwrap_or_default();
    let active = match field {
      "camera" => b.camera,
      "filters" => b.filters,
      "speed" => b.speed,
      "color" => b.color,
      _ => self.tape.recipe.look.bypass,
    };
    let args = json!({"op":"effects","action":"bypass","shot_id":(field!="look").then_some(id),"field":field,"enabled":!active});
    if let Err(e) = self.agent_effects(None, args, cx) {
      self.studio.error = Some(e);
      cx.notify()
    }
  }
}
