//! A spatial comment belongs to a texel on a particular input. Keep the
//! Program point too, so the original view can be checked independently.
use super::*;
use layers::rows;
use view::surface_at;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct NotePoint {
  pub placement_id: String,
  pub label: String,
  pub number: usize,
  pub point: [f32; 2],
  pub uv: [f32; 2],
  aspect: f32,
  source_key: String,
  clock: Option<InputClock>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InputClock {
  duration_ms: u64,
  input_us: u64,
}

#[derive(Clone, Copy, Serialize)]
pub(in crate::review) struct ProjectedPoint {
  pub number: usize,
  pub point: [f32; 2],
}

impl ProjectedPoint {
  pub(in crate::review) fn paint(self, picture: Bounds<Pixels>, window: &mut Window) {
    use gpui::{PathBuilder, point};
    let center = picture.origin
      + point(
        picture.size.width * self.point[0],
        picture.size.height * self.point[1],
      );
    for (width, color) in [(4., BASE), (2., 0xffc660)] {
      let mut path = PathBuilder::stroke(px(width));
      for i in 0..32 {
        let rad = std::f32::consts::TAU * i as f32 / 32.;
        let pt = center + point(px(9. * rad.cos()), px(9. * rad.sin()));
        if i == 0 {
          path.move_to(pt)
        } else {
          path.line_to(pt)
        }
      }
      path.close();
      for (x, y) in [(0., 1.), (1., 0.), (-1., 0.), (0., -1.)] {
        path.move_to(center + point(px(9. * x), px(9. * y)));
        path.line_to(center + point(px(14. * x), px(14. * y)));
      }
      if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
      }
    }
  }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum PointLoss {
  LayerRemoved,
  LayerHidden,
  LayerSourceChanged,
  LayerTimeChanged,
  PointClipped,
}

impl PointLoss {
  pub(in crate::review) fn label(self) -> &'static str {
    match self {
      Self::LayerRemoved => "Layer removed",
      Self::LayerHidden => "Layer hidden",
      Self::LayerSourceChanged => "Layer input changed",
      Self::LayerTimeChanged => "Layer time changed",
      Self::PointClipped => "Point out of view",
    }
  }
}

fn normalized(point: [f32; 2]) -> bool {
  point.into_iter().all(|v| (0. ..=1.).contains(&v))
}

fn key(source: Option<&Source>) -> String {
  match source {
    None => "primary".to_string(),
    Some(Source::Sequence { snapshot }) => snapshot.content_id.clone(),
    Some(s) => control::fingerprint(s),
  }
}

fn input_us(p: &Placement, local: u64, duration: u64) -> u64 {
  (p.time.source_ms(local, duration) * 1000.).round() as u64
}

impl NotePoint {
  pub(in crate::review) fn valid(&self) -> bool {
    normalized(self.point)
      && normalized(self.uv)
      && self.aspect.is_finite()
      && self.aspect > 0.
      && !self.placement_id.is_empty()
      && self.number > 0
      && !self.source_key.is_empty()
      && self.clock.as_ref().is_none_or(|c| c.duration_ms > 0)
  }

  pub(in crate::review) fn project(
    &self,
    tape: &tape::SourceTape,
    at: u64,
  ) -> Result<ProjectedPoint, PointLoss> {
    use PointLoss::*;
    let stage = tape.recipe.scene.as_deref().ok_or(LayerRemoved)?;
    let row = rows(stage, at, false)
      .into_iter()
      .find(|r| r.id() == self.placement_id)
      .ok_or_else(|| {
        if stage.entries().any(|p| p.id == self.placement_id) {
          LayerTimeChanged
        } else {
          LayerRemoved
        }
      })?;
    let item = row.layer.map(|(_, p)| p);
    let source = item.map(|p| &p.source);
    if self.source_key != key(source) {
      return Err(LayerSourceChanged);
    }
    let (surface, local) = surface_at(stage, item, at);
    if let (Some(p), Some(c)) = (item, &self.clock)
      && input_us(p, local, c.duration_ms) != c.input_us
    {
      return Err(LayerTimeChanged);
    }
    if row.hidden {
      return Err(LayerHidden);
    }
    let point = surface
      .point_at_uv(
        surface.pose_at(local),
        stage.camera_at(at),
        self.uv,
        source,
        self.aspect,
      )
      .ok_or(PointClipped)?;
    Ok(ProjectedPoint {
      number: row.number,
      point,
    })
  }

  pub(in crate::review) fn identity(&self) -> Value {
    json!({
      "placement_id": self.placement_id, "label": self.label, "number": self.number,
      "point": self.point, "uv": self.uv,
      "input_ms": self.clock.as_ref().map(|c| c.input_us as f64 / 1000.)
    })
  }
}

impl Review {
  pub(in crate::review) fn focus_note_point(&mut self, id: String, cx: &mut Context<Self>) {
    if self.layer_comparison().is_some() {
      self.compare_layer(None, cx);
    }
    self.prepare_monitor_view(crate::render::View::Program);
    self.select_timeline(cx);
    self.tape.layers.focus(id);
    self.tape.layers.note_zoom = Some(self.active_panels().viewer);
  }

  pub(in crate::review) fn capture_point(
    &self,
    point: [f32; 2],
    id: Option<&str>,
  ) -> Result<NotePoint, String> {
    if !normalized(point) {
      return Err("Provide a normalized Program point.".into());
    }
    let at = self.scene_time();
    let coverage = self
      .pick_coverage(at)
      .ok_or("Pause on a layered Program frame and wait for it to load.")?;
    let stage = self.tape.recipe.scene.as_deref().ok_or("No composition.")?;
    let hit = pick::hits(
      stage,
      at,
      point,
      Some(coverage),
      &self.library.clips,
      self.layer_filter(),
    )
    .into_iter()
    .find(|hit| id.is_none_or(|id| id == hit.id))
    .ok_or("No matching layer at this point in Program.")?;
    let row = rows(stage, at, false)
      .into_iter()
      .find(|r| r.id() == hit.id)
      .ok_or("No matching placement.")?;
    let source = row.layer.map(|(_, p)| &p.source);
    let mut clock = None;
    if let Some((_, p)) = row.layer
      && !matches!(
        p.source,
        Source::Solid { .. } | Source::Text { .. } | Source::Light { .. }
      )
    {
      let clips = self
        .library
        .clips
        .iter()
        .map(|c| (c.segment_id.as_str(), c))
        .collect();
      let duration_ms = p.source.duration(&clips)?;
      clock = Some(InputClock {
        duration_ms,
        input_us: input_us(p, at - p.start_ms, duration_ms),
      });
    }
    let target = NotePoint {
      placement_id: hit.id.to_owned(),
      label: row
        .layer
        .map_or("Primary", |(t, p)| layers::name(t, p))
        .chars()
        .take(128)
        .collect(),
      number: hit.number,
      point,
      uv: hit.uv,
      aspect: hit.aspect,
      source_key: key(source),
      clock,
    };
    if !target.valid() || target.project(&self.tape, at).is_err() {
      return Err("This point is outside the layer. Pick inside the picture.".into());
    }
    Ok(target)
  }
}
