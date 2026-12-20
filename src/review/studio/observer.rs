//! Navigation outside the taking camera. These values belong to the local
//! workspace only. No tape, recipe, undo entry or revision stores them.
mod inset;
mod layers;
mod pointer;
mod surface;
mod tools;
use super::*;
use crate::render::observer::{Drawing, Lens, Perspective};
pub(super) use pointer::Navigation;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum TimelineMode {
  #[default]
  Tracks,
  Shots,
  Shot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Position {
  zoom_milli: u16,
  pan_milli: [i16; 2],
  yaw_tenths: i16,
  pitch_tenths: i16,
}

impl Default for Position {
  fn default() -> Self {
    Self {
      zoom_milli: 1000,
      pan_milli: [0, 0],
      yaw_tenths: 380,
      pitch_tenths: 220,
    }
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::review) struct Settings {
  pub perspective: Perspective,
  pub timeline_mode: TimelineMode,
  canvas: Position,
  scene: Position,
  hide_guides: bool,
  hide_inset: bool,
  inset_milli: Option<[u16; 2]>,
  spread: bool,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct Change {
  zoom: Option<f32>,
  pan: Option<[f32; 2]>,
  yaw_deg: Option<f32>,
  pitch_deg: Option<f32>,
  spread: Option<bool>,
  guides: Option<bool>,
  camera_inset: Option<bool>,
  inset_position: Option<[f32; 2]>,
  #[serde(default)]
  reset: bool,
}

impl Settings {
  fn inset_position(self) -> [f32; 2] {
    self
      .inset_milli
      .unwrap_or([1000; 2])
      .map(|v| v.min(1000) as f32 / 1000.)
  }

  fn lens(self) -> Option<Lens> {
    let pos = match self.perspective {
      Perspective::Camera => return None,
      Perspective::Scene => self.scene,
      Perspective::Canvas => self.canvas,
    };
    Some(Lens {
      perspective: self.perspective,
      zoom: pos.zoom_milli.clamp(150, 10000) as f32 / 1000.,
      pan: pos.pan_milli.map(|p| p.clamp(-4000, 4000) as f32 / 1000.),
      yaw_deg: pos.yaw_tenths.clamp(-1800, 1800) as f32 / 10.,
      pitch_deg: pos.pitch_tenths.clamp(-890, 890) as f32 / 10.,
      spread: self.spread && self.perspective == Perspective::Scene,
    })
  }

  fn adjust(&mut self, change: Change) -> Result<(), String> {
    let scene = self.perspective == Perspective::Scene;
    if self.perspective == Perspective::Camera {
      return Err("Choose Canvas or Scene to move the observer.".into());
    }
    if !scene && (change.spread.is_some() || change.yaw_deg.is_some() || change.pitch_deg.is_some())
    {
      return Err("Orbit and layer separation require Scene.".into());
    }
    let pos = if scene {
      &mut self.scene
    } else {
      &mut self.canvas
    };
    if change.reset {
      *pos = Position::default();
    }
    if let Some(v) = change.zoom {
      if !(0.15..=10.).contains(&v) {
        return Err("Observer zoom must be between 0.15 and 10.".into());
      }
      pos.zoom_milli = (v * 1000.).round() as u16;
    }
    if let Some(v) = change.pan {
      if v.iter().any(|a| !(-4.0..=4.).contains(a)) {
        return Err("Observer pan must be within four frame widths and heights.".into());
      }
      pos.pan_milli = v.map(|a| (a * 1000.).round() as i16);
    }
    if let Some(v) = change.yaw_deg {
      if !v.is_finite() {
        return Err("Invalid orbit angle.".into());
      }
      pos.yaw_tenths = (((v + 180.).rem_euclid(360.) - 180.) * 10.).round() as i16;
    }
    if let Some(v) = change.pitch_deg {
      if !(-89.0..=89.).contains(&v) {
        return Err("Elevation must be between -89 and 89 degrees.".into());
      }
      pos.pitch_tenths = (v * 10.).round() as i16;
    }
    if let Some(v) = change.guides {
      self.hide_guides = !v
    }
    if let Some(v) = change.camera_inset {
      self.hide_inset = !v
    }
    if let Some(p) = change.inset_position {
      if p.iter().any(|n| !(0.0..=1.).contains(n)) {
        return Err("Camera inset position must be between 0 and 1 on each axis.".into());
      }
      let pos = p.map(|v| (v * 1000.).round() as u16);
      self.inset_milli = (pos != [1000; 2]).then_some(pos)
    }
    if let Some(v) = change.spread {
      self.spread = v
    }
    Ok(())
  }
}

impl Review {
  pub(in crate::review) fn review_settings(&self) -> Settings {
    if self.preview.is_none() {
      return Settings::default();
    }
    self
      .studio
      .views
      .get(self.tape.sequence_id.as_deref().unwrap_or_default())
      .copied()
      .unwrap_or_default()
  }

  pub(in crate::review) fn supports_perspectives(&self) -> bool {
    self.preview.is_some()
      && self.mesh.is_none()
      && !self.comparing_versions()
      && !self.comparison.active()
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
  }

  pub(in crate::review) fn external_lens(&self) -> Option<Lens> {
    self.monitor_lens(0.)
  }

  /// A shot can start looping in Camera. Keep its decoder and soundtrack
  /// alive through the first switch to Canvas or Scene as well as later ones.
  pub(super) fn monitor_lens(&self, rate: f32) -> Option<Lens> {
    if self.studio.view != View::Program || !self.supports_perspectives() {
      return None;
    }
    self
      .review_settings()
      .lens()
      .or_else(|| (rate != 0. && self.studio.looped_shot().is_some()).then(Lens::default))
  }

  pub(in crate::review) fn next_review_settings(
    &self,
    perspective: Option<Perspective>,
    change: Option<Change>,
    timeline: Option<TimelineMode>,
  ) -> Result<Option<Settings>, String> {
    if perspective.is_none() && change.is_none() && timeline.is_none() {
      return Ok(None);
    }
    if self.preview.is_none() {
      return Err("Open a sequence to change its perspective or timeline.".into());
    }
    if (perspective.is_some() || change.is_some()) && !self.supports_perspectives() {
      return Err("Leave comparison or animation inspection before changing perspective.".into());
    }
    let mut next = self.review_settings();
    if let Some(p) = perspective {
      next.perspective = p
    }
    if let Some(change) = change {
      next.adjust(change)?
    }
    if let Some(mode) = timeline {
      next.timeline_mode = mode
    }
    Ok(Some(next))
  }

  pub(in crate::review) fn apply_review_settings(
    &mut self,
    next: Settings,
    show: bool,
    cx: &mut Context<Self>,
  ) {
    let old = self.external_lens();
    if next.timeline_mode != self.review_settings().timeline_mode {
      self.clear_shot_navigation();
      if next.timeline_mode != TimelineMode::Tracks {
        self.set_timeline_options(false);
        self.studio.mixer.open = false;
      }
    }
    if next.perspective != self.review_settings().perspective {
      self.studio.navigation = Navigation::default();
    } else if next.hide_inset {
      self.studio.navigation.inset = None;
    }
    let id = self.tape.sequence_id.clone().unwrap_or_default();
    if next == Settings::default() {
      self.studio.views.remove(&id);
    } else {
      self.studio.views.insert(id, next);
    }
    if show && self.studio.view != View::Program {
      self.switch_monitor(View::Program, cx);
      return;
    }
    let lens = self.external_lens();
    if lens != old {
      if self.use_monitor()
        && self
          .studio
          .monitor
          .as_mut()
          .is_some_and(|m| m.change_observer(lens.unwrap_or_default()))
      {
        self.update_monitor_position();
      } else {
        self.switch_monitor(View::Program, cx);
      }
    }
    cx.notify()
  }

  // The retained pair can be from a previous edit at the same time.
  // Only associate current track names and camera data with an input
  // this monitor has actually presented. Orbiting reuses those inputs.
  fn sampled_observer(&self) -> Option<&Drawing> {
    let m = self.studio.monitor.as_ref()?;
    m.first_picture_ms?;
    m.drawing
      .as_deref()
      .filter(|d| m.failed.is_none() && d.at_ms == self.scene_time())
  }

  // Clicks and agent reads additionally need the requested projection.
  fn current_projection(&self) -> Option<&Drawing> {
    let m = self.studio.monitor.as_ref()?;
    self
      .sampled_observer()
      .filter(|d| !m.pending && self.external_lens() == Some(d.lens))
  }

  pub(in crate::review) fn describe_observer(&self, view: &mut serde_json::Value) {
    if self.preview.is_none() {
      return;
    }
    let settings = self.review_settings();
    let lens = self.external_lens();
    view["perspective"] = serde_json::json!(lens.map_or(Perspective::Camera, |l| l.perspective));
    view["timeline_mode"] = serde_json::json!(self.sequence_timeline_mode());
    view["shot"] = self.describe_shot();
    view["observer"] = serde_json::json!(lens.map(|l| {
      let monitor = self.studio.monitor.as_ref();
      let displayed = monitor.and_then(|m| m.drawing.as_deref());
      // A seek can retain the previous picture until its replacement arrives.
      // Never mistake that visible pair for the newly requested sample.
      let frame_matches = self.current_projection().is_some();
      serde_json::json!({
        "zoom":l.zoom,"pan":l.pan,"yaw_deg":l.yaw_deg,"pitch_deg":l.pitch_deg,
        "spread":l.spread,"guides":!settings.hide_guides,"camera_inset":!settings.hide_inset,
        "inset_position":settings.inset_position(),
        "displayed":displayed,"frame_matches":frame_matches,
      })
    }));
  }
}
