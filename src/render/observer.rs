//! External monitor for a sequence. Keep the render plan immutable and reuse
//! the exact decoded frames, clock and transforms which made the Program frame.
//! There is deliberately no export mode for this observer.
pub(super) mod geometry;
mod guides;
mod orbit;
use super::{stack::survey, *};
use crate::scene::{Camera, Stage};
use geometry::{Space, v1_camera};
pub(crate) use guides::{Drawing, Ink, Line};
use orbit::Orbit;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Perspective {
  #[default]
  Camera,
  Canvas,
  Scene,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct Lens {
  pub perspective: Perspective,
  pub zoom: f32,
  pub pan: [f32; 2],
  pub yaw_deg: f32,
  pub pitch_deg: f32,
  pub spread: bool,
}

impl Default for Lens {
  fn default() -> Self {
    Self {
      perspective: Perspective::Camera,
      zoom: 1.,
      pan: [0., 0.],
      yaw_deg: 38.,
      pitch_deg: 22.,
      spread: false,
    }
  }
}

pub(crate) struct Image {
  pub frame: Frame,
  pub drawing: Drawing,
}

pub(crate) struct Viewer<'a> {
  renderer: Renderer<'a>,
  raster: Option<survey::Raster>,
  // Keep only V1. Every other image stays in the renderer's existing feed.
  base: Option<Frame>,
  shot: Option<ShotSpace>,
}

struct ShotSpace {
  row: usize,
  at: u64,
  flat: bool,
  source_space: bool,
  camera: Camera,
  aspect: f64,
  reveal: bool,
  path: Vec<Camera>,
  screen_slots: Vec<usize>,
  orbit: Orbit,
}

impl ShotSpace {
  // Give a screen track one inspection position for the whole shot. A
  // brief caption appearing on another track must not move its neighbors.
  fn screen_slots(stage: &Stage, span: std::ops::Range<u64>) -> Vec<usize> {
    stage
      .tracks
      .iter()
      .enumerate()
      .filter_map(|(i, track)| {
        (!track.hidden
          && track
            .overlapping(&span)
            .iter()
            .any(|p| !p.surface.hidden && !p.surface.world))
        .then_some(i + 1)
      })
      .collect()
  }

  // Decide the basis once per shot. A camera crossing its neutral pose, or
  // a wall disappearing before the cut, must not recenter the observer.
  fn source_space(stage: &Stage, span: std::ops::Range<u64>) -> bool {
    let primary = &stage.primary;
    if primary.hidden || primary.world || primary.mask.is_some() || span.is_empty() {
      return false;
    }
    let neutral = Camera::default();
    let identity = crate::scene::Pose::default();
    if [span.start, span.end - 1]
      .into_iter()
      .any(|t| stage.camera_at(t) != neutral || primary.pose_at(t) != identity)
    {
      return false;
    }
    let keys = &stage.camera_keys;
    if keys[keys.partition_point(|k| k.time_ms < span.start)..]
      .iter()
      .take_while(|k| k.time_ms < span.end)
      .any(|k| k.camera != neutral)
    {
      return false;
    }
    let keys = &primary.keys;
    if keys[keys.partition_point(|k| k.time_ms < span.start)..]
      .iter()
      .take_while(|k| k.time_ms < span.end)
      .any(|k| k.pose != identity)
    {
      return false;
    }
    !stage.tracks.iter().filter(|t| !t.hidden).any(|t| {
      t.overlapping(&span)
        .iter()
        .any(|p| p.surface.world && !p.surface.hidden)
    })
  }

  fn sample(renderer: &Renderer<'_>, p: &Picture, stage: &Stage, previous: Option<Self>) -> Self {
    let plan = renderer.plan;
    let at = p.time_ms;
    let row = plan.timeline.at(at).map_or(p.first.row, |r| r.0);
    let span = plan.timeline.dominant_range(row);
    let aspect = renderer
      .sources
      .current_primary()
      .map_or(16. / 9., |f| f.width as f64 / f.height as f64);
    let camera = stage.camera_at(at);
    // A scene camera takes precedence. Do not reinterpret screen titles or
    // a dissolve between two recordings as camera motion in world space.
    let source_space = previous.as_ref().filter(|s| s.row == row).map_or_else(
      || Self::source_space(stage, span.clone()),
      |s| s.source_space,
    );
    let flat = source_space && p.second.is_none();
    let crop = p.first.layer.camera.constrained(aspect);
    let taking = if flat {
      v1_camera(crop, aspect)
    } else {
      camera
    };
    // The immutable plan fixes the path for this shot. Reuse it between
    // frames but rebuild when an overlap or spatial layer changes the basis.
    if let Some(prev) =
      previous.filter(|prev| prev.row == row && prev.flat == flat && prev.aspect == aspect)
    {
      return Self {
        at,
        camera: taking,
        reveal: flat && crop != Default::default(),
        ..prev
      };
    }
    let mut path = Vec::new();
    if !span.is_empty() {
      let mut samples = (0..=32)
        .map(|i| span.start + (span.end - span.start - 1) * i / 32)
        .collect::<Vec<_>>();
      if !flat {
        let keys = &stage.camera_keys;
        let first = keys.partition_point(|k| k.time_ms < span.start);
        let end = keys.partition_point(|k| k.time_ms < span.end);
        samples.extend(
          keys[first..end]
            .iter()
            .step_by((end - first).div_ceil(96).max(1))
            .map(|k| k.time_ms),
        );
        samples.sort_unstable();
        samples.dedup();
      }
      for t in samples {
        let camera = if flat {
          let Some(source) = plan.timeline.source_at(row, t as f64) else {
            continue;
          };
          let point = crate::timing::Point {
            row,
            source_ms: source,
            frozen: false,
          };
          let layer = plan
            .recipe
            .program_layer(&plan.shots[row].id, &plan.timeline, point, t);
          v1_camera(layer.camera, aspect)
        } else {
          stage.camera_at(t)
        };
        if path.last() != Some(&camera) {
          path.push(camera)
        }
      }
    }
    Self {
      row,
      at,
      flat,
      source_space,
      aspect,
      camera: taking,
      reveal: flat && crop != Default::default(),
      screen_slots: Self::screen_slots(stage, span.clone()),
      orbit: Orbit::for_shot(stage, span, &path),
      path,
    }
  }
}

impl<'a> Viewer<'a> {
  pub fn new(plan: &'a Plan, width: u32) -> Result<Self, String> {
    let renderer = Renderer::preview(plan, width)?;
    Ok(Self {
      renderer,
      raster: None,
      base: None,
      shot: None,
    })
  }

  pub fn retain_loop_head(&mut self, spare: usize) {
    if let Some(mixer) = &mut self.renderer.stack {
      mixer.retain_loop_head(spare);
    }
  }

  /// On an ordinary Program pass the observer costs no extra Metal mixer,
  /// retained copy of V1 or projection. A later switch reuses this renderer.
  pub fn program(
    &mut self,
    at: u64,
    end: u64,
    stop: &AtomicBool,
    stats: &Arc<Preloads>,
  ) -> Result<Frame, String> {
    self.base = None;
    self.shot = None;
    self
      .renderer
      .playback_frame(at, View::Program, end, stop, stats)
  }

  /// Advance the taking camera once. The returned image is also the inset.
  pub fn sample(
    &mut self,
    at: u64,
    playback: Option<(u64, &Arc<Preloads>)>,
    stop: &AtomicBool,
  ) -> Result<Frame, String> {
    let r = &mut self.renderer;
    let p = r.plan.picture(at, View::Program)?;
    check(stop)?;
    r.prepare_layers(&p, playback)?;
    if !r.skip_primary(&p) {
      if let Some((end, stats)) = playback {
        if let Some(point) = r.plan.next_input(&p, View::Program, end) {
          r.sources.prepare(r.plan, point, stats);
        }
      } else {
        r.sources.prepare_paused(r.plan, &p, stop)?;
      }
    }
    let empty = Stage::default();
    let stage = r.plan.recipe.scene.as_deref();
    let (frame, base) = if let Some(stage) = stage {
      r.compose(&p, stage, stop)?
    } else {
      let frame = r.primary(&p, stop, &p.global)?;
      let base = Frame {
        width: frame.width,
        height: frame.height,
        bgra: frame.bgra.clone(),
      };
      (frame, Some(base))
    };
    self.base = base;
    self.shot = Some(ShotSpace::sample(
      r,
      &p,
      stage.unwrap_or(&empty),
      self.shot.take(),
    ));
    Ok(frame)
  }

  /// A paused orbit only repeats this cheap projection. No source sampling,
  /// scene edits, timeline clock changes or audio work take place here.
  pub fn project(&mut self, lens: Lens) -> Result<Image, String> {
    let shot = self.shot.as_ref().ok_or("No observer frame.")?;
    let space = Space::new(shot.camera, shot.flat, lens, &shot.orbit);
    let r = &self.renderer;
    let empty = Stage::default();
    let stage = r.plan.recipe.scene.as_deref().unwrap_or(&empty);
    let source = if shot.reveal {
      r.sources.current_primary()
    } else {
      None
    };
    let mut drawing = Drawing::new(&space, shot);
    let raster = match self.raster.as_mut() {
      Some(m) => m,
      None => self.raster.insert(survey::Raster::new(r.width, r.height)?),
    };
    let frame = raster.render(
      survey::Sample {
        stage,
        at: shot.at,
        space: &space,
        screen_slots: &shot.screen_slots,
        source,
        base: self.base.as_ref(),
        mixer: r.stack.as_ref(),
      },
      &mut drawing,
    )?;
    Ok(Image { frame, drawing })
  }
}

#[cfg(test)]
mod tests;
