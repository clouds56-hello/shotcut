//! An optional pair of plots for the taking camera. Evaluating a focus
//! target can require the whole rig. Only the open lane schedules this
//! work, and replacing the sequence drops the old result and its permit.
use super::camera::{CameraCurve, CurvePoint};
use super::*;
use crate::job::Job;
use anyhow::Context;
use review_core::{Cut, Lens, PathRequest, PathScope, Project, Property};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Default)]
pub struct LensReview {
  pub available: bool,
  job: Option<Job<LensPlots>>,
  permit: Option<Arc<()>>,
  result: Option<Result<LensPlots, String>>,
}

#[derive(Default)]
pub struct LensPlots {
  pub focus: CurveTrack,
  pub aperture: CurveTrack,
}

impl LensReview {
  pub fn plots(&self) -> Option<&LensPlots> {
    self.result.as_ref()?.as_ref().ok()
  }

  pub fn error(&self) -> Option<&str> {
    self.result.as_ref()?.as_ref().err().map(String::as_str)
  }
}

impl Model {
  pub fn lens_open(&self) -> bool {
    self.navigation.lens_curves && self.camera_track.optics.available
  }

  pub fn poll_lens_curves(&mut self) -> bool {
    if !self.lens_open() {
      self.camera_track.optics.job = None;
      self.camera_track.optics.permit = None;
      return false;
    }
    if self.camera_track.optics.result.is_some() {
      return false;
    }
    if self.camera_track.optics.job.is_none() {
      let Some(sequence) = self.sequence.clone() else {
        return false;
      };
      let project = self.sequence_project().clone();
      let permit = Arc::new(());
      let alive = Arc::downgrade(&permit);
      let review = &mut self.camera_track.optics;
      review.permit = Some(permit);
      review.job = Some(Job::start(move || {
        LensPlots::build(&project, &sequence, || alive.strong_count() > 0)
      }));
    }
    let review = &mut self.camera_track.optics;
    if let Some(result) = Job::take(&mut review.job) {
      review.permit = None;
      review.result = Some(result.map_err(|e| format!("{e:#}")));
      return true;
    }
    false
  }

  /// Read the actual camera on this placement. The sampled plot only
  /// supplies the path between values, never the playhead or pointer.
  pub fn cut_lens_at(&self, cut: &Cut, at: Time) -> Option<Lens> {
    let project = self.sequence_project();
    let shot = project.shot(&cut.shot).ok()?;
    let local = cut.span.local(at).ok()??;
    project.camera_lens_at(shot, local).ok()?
  }

  pub fn timeline_lens(&self) -> Option<Lens> {
    self.cut_lens_at(self.timeline_cut()?, self.at)
  }

  pub fn lens_status(&self) -> Value {
    let info = &self.camera_track.optics;
    let plots = info.plots();
    let open = self.lens_open();
    json!({
      "available":info.available, "open":open,
      "pending":open && info.result.is_none(),
      "error":info.error(),
      "current":open.then(||self.timeline_lens()).flatten(),
      "focus_keys":plots.map(|p|p.focus.count),
      "aperture_keys":plots.map(|p|p.aperture.count),
      "focus_range":plots.and_then(|p|p.focus.range),
      "aperture_range":plots.and_then(|p|p.aperture.range)
    })
  }
}

impl LensPlots {
  fn build(project: &Project, sequence: &Id, alive: impl Fn() -> bool) -> Result<Self> {
    let mut plots = Self::default();
    for (index, cut) in project.cut_list(sequence)?.iter().enumerate() {
      ensure!(alive(), "Lens review cancelled");
      let id = &cut.shot;
      let shot = project.shot(id)?;
      if shot.camera.lens.is_none() {
        continue;
      }
      let cues = project.camera_keys(id)?;
      let times = |property| {
        cues
          .iter()
          .filter(|cue| cue.properties.contains(&property))
          .map(|c| c.at)
          .collect()
      };
      plots.focus.add(index, id, || {
        if let Some(target) = &shot.focus_target {
          // Bound focus has no authored distance keys. Ask the existing
          // trajectory solver for bounded samples in placement time.
          let request = PathRequest {
            scope: PathScope::Placement {
              sequence: sequence.clone(),
              placement: cut.placement.clone(),
              inside: None,
            },
            target: Some(target.clone()),
            camera_only: false,
            at: None,
            samples: Some(512),
          };
          let path = project
            .motion_path_while(&request, &alive)?
            .context("Lens review cancelled")?;
          let mut points = Vec::with_capacity(path.samples.len() + 1);
          let mut previous: Option<CurvePoint> = None;
          for (sample, link) in path.samples.iter().zip(&path.connect) {
            let at = sample.at.sample_since(cut.span.start)?;
            let value = sample
              .camera
              .and_then(|c| c.lens)
              .context("Missing bound lens")?
              .focus_distance;
            // Visibility is independent of the focus controller. A
            // hidden parent can still move the focal plane in a step.
            if let Some(prev) = previous
              && !link.focus
            {
              points.push(CurvePoint {
                at,
                value: prev.value,
              });
            }
            let point = CurvePoint { at, value };
            points.push(point);
            previous = Some(point);
          }
          if let Some(last) = previous
            && last.at < shot.duration
          {
            points.push(CurvePoint {
              at: shot.duration,
              value: last.value,
            });
          }
          return Ok(CameraCurve {
            keys: Arc::from([]),
            points,
          });
        }
        Ok(CameraCurve::sample(
          shot,
          times(Property::FocusDistance),
          |at| Some(project.camera_lens_at(shot, at).ok()??.focus_distance),
        ))
      })?;
      plots.aperture.add(index, id, || {
        Ok(CameraCurve::sample(shot, times(Property::Aperture), |at| {
          project.camera_aperture_at(shot, at).ok()?
        }))
      })?;
    }
    Ok(plots)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Edit;

  fn sequence() -> Project {
    let t = Time::millis;
    let size = json!({"width":640,"height":360});
    let span = json!({"start":t(0),"duration":t(3000)});
    let camera = json!({"projection":{"kind":"perspective","distance":1000},
      "lens":{"focus_distance":900,"aperture":10}});
    let edits:Vec<Edit> = serde_json::from_value(json!([
      {"op":"create","id":"still","name":"Glass","object":{"kind":"media","path":"glass.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"stage","name":"Set","object":{"kind":"scene_2d","size":size,"duration":t(3000),"layers":[
        {"id":"glass","source":"still","span":span,"transform":{"width":100,"height":100},
          "motion":{"kind":"inline","animation":{"duration":t(3000),"channels":[
            {"property":"z","keys":[{"at":t(0),"value":0},{"at":t(3000),"value":300}]}
          ]}}}
      ]}},
      {"op":"create","id":"bound","name":"Bound","object":{"kind":"shot","size":size,"source":"stage",
        "duration":t(2000),"offset":t(500),"camera":camera,"focus_target":{"layer":"glass"}}},
      {"op":"create","id":"plain","name":"Plain","object":{"kind":"shot","size":size,"source":"stage","duration":t(1000)}},
      {"op":"create","id":"art","name":"Art","object":{"kind":"clip","source":"still","span":span}},
      {"op":"create","id":"rack","name":"Rack","object":{"kind":"shot","size":size,"source":"art","duration":t(2000),
        "offset":t(500),"camera":camera,
        "time_map":[{"at":t(0),"input":t(0)},{"at":t(500),"input":t(1000)},{"at":t(1000),"input":t(1000)},{"at":t(2000),"input":t(2000)}],
        "motion":{"kind":"input","animation":{"duration":t(3000),"channels":[
          {"property":"focus_distance","keys":[{"at":t(500),"value":900},{"at":t(1500),"value":700},{"at":t(2500),"value":1100}]},
          {"property":"aperture","keys":[{"at":t(0),"value":0},{"at":t(3000),"value":6}]}
        ]}}}},
      {"op":"create","id":"film","name":"Sequence","object":{"kind":"sequence","size":size,"frame_duration":t(40),"shots":[
        {"id":"first","shot":"bound"},{"id":"gap","shot":"plain"},{"id":"last","shot":"bound"},
        {"id":"pull","shot":"rack","transition":{"from":"last","duration":t(400)}}
      ]}}
    ])).unwrap();
    Project::default().edit(&edits).unwrap()
  }

  #[test]
  fn a_bound_target_moves_without_camera_keys_and_repeated_uses_share_the_plot() -> Result<()> {
    let p = sequence();
    let seq = "film".parse().unwrap();
    let curves = LensPlots::build(&p, &seq, || true)?;
    let strips = &curves.focus.strips;
    assert_eq!(strips.len(), 3);
    assert_eq!(
      strips.iter().map(|s| s.index).collect::<Vec<_>>(),
      [0, 2, 3]
    );
    assert!(Arc::ptr_eq(&strips[0].curve, &strips[1].curve));
    let bound = &strips[0].curve;
    assert!(bound.keys.is_empty());
    assert_eq!(bound.key_value(Time::ZERO), Some(950.));
    assert_eq!(bound.key_value(Time::seconds(1)), Some(850.));
    assert!(
      bound
        .points
        .windows(2)
        .all(|pair| pair[0].value >= pair[1].value)
    );
    assert_eq!(curves.focus.count, 3);
    assert_eq!(curves.aperture.count, 0);
    assert!(LensPlots::build(&p, &seq, || false).is_err());
    Ok(())
  }

  #[test]
  fn keep_a_hidden_controller_step_vertical() -> Result<()> {
    let t = Time::millis;
    let change: Edit = serde_json::from_value(json!({
      "op":"set_motion","id":"stage","layer":"glass","motion":{"kind":"inline","animation":{
        "duration":t(3000),"channels":[
          {"property":"opacity","keys":[{"at":t(0),"value":0}]},
          {"property":"z","keys":[{"at":t(0),"value":-10,"easing":"hold"},{"at":t(960),"value":60}]}
        ]
      }}
    }))?;
    let p = sequence().edit(&[change])?;
    let curves = LensPlots::build(&p, &"film".parse().unwrap(), || true)?;
    let bound = &curves.focus.strips[0].curve;
    let steps: Vec<_> = bound
      .points
      .windows(2)
      .filter(|w| w[0].at == w[1].at)
      .map(|w| (w[0].at, w[0].value, w[1].value))
      .collect();
    assert_eq!(steps, [(t(480), 1010., 940.)]);
    Ok(())
  }

  #[test]
  fn input_keys_use_the_first_visit_and_include_holds_and_the_out_point() -> Result<()> {
    let p = sequence();
    let t = Time::millis;
    let curves = LensPlots::build(&p, &"film".parse().unwrap(), || true)?;
    let rack = &curves.focus.strips[2].curve;
    assert_eq!(&*rack.keys, &[t(0), t(500), t(2000)]);
    assert_eq!(rack.key_value(t(0)), Some(900.));
    assert_eq!(rack.key_value(t(500)), Some(700.));
    assert_eq!(rack.key_value(t(1000)), Some(700.));
    assert_eq!(rack.key_value(t(2000)), Some(1100.));
    let aperture = &curves.aperture.strips[2].curve;
    assert!(aperture.keys.is_empty());
    assert_eq!(aperture.key_value(t(500)), Some(3.));
    assert_eq!(aperture.key_value(t(1000)), Some(3.));
    assert_eq!(aperture.key_value(t(2000)), Some(5.));
    Ok(())
  }
}
