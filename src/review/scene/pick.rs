//! Inspect the picture the reviewer is actually looking at. Picking is a
//! transient tool, independent of sequence history and panel bookmarks.
use super::{
  layers::{measured, monitored_rows},
  view::{layer_color, surface_at},
  *,
};
use crate::render::{Coverage, View};
use gpui::{PathBuilder, point};
use std::time::Instant;

#[derive(Default)]
pub(in crate::review) struct Picker {
  enabled: bool,
  last: Option<Pick>,
  pending: Option<Request>,
  feedback: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Request {
  generation: u64,
  at: u64,
  point: [f32; 2],
}

pub(super) struct Pick {
  generation: u64,
  at: u64,
  point: [f32; 2],
  index: usize,
  count: usize,
  kind: Option<InputKind>,
}

impl Picker {
  // The same input can be opened beside Program and immediately closed.
  // A seek, another selection or a new edit invalidates the saved point.
  pub(super) fn take_point(&mut self, generation: u64) -> Option<Pick> {
    self.last.take().filter(|hit| hit.generation == generation)
  }

  pub(super) fn return_point(&mut self, point: Option<Pick>, generation: u64) {
    if let Some(mut point) = point {
      point.generation = generation;
      self.last = Some(point);
    }
  }

  pub(super) fn reset_hit(&mut self) {
    self.last = None;
    self.pending = None;
    self.feedback = None;
  }
}

#[derive(Serialize)]
pub(super) struct Hit<'a> {
  pub(super) id: &'a str,
  pub(super) number: usize,
  pub(super) uv: [f32; 2],
  #[serde(skip)]
  pub(super) aspect: f32,
  #[serde(skip)]
  source: Option<&'a Source>,
}

pub(super) fn hits<'a>(
  stage: &'a Stage,
  at: u64,
  point: [f32; 2],
  coverage: Option<&Coverage>,
  clips: &[Clip],
  filter: &LayerFilter,
) -> Vec<Hit<'a>> {
  let camera = stage.camera_at(at);
  monitored_rows(stage, at, false, filter)
    .into_iter()
    .filter_map(|row| {
      if row.hidden || row.behind {
        return None;
      }
      let item = row.layer.map(|(_, p)| p);
      let source = item.map(|p| &p.source);
      let id = item.map_or("primary", |p| p.id.as_str());
      let (surface, local) = surface_at(stage, item, at);
      let aspect = coverage.and_then(|c| c.aspect(id)).unwrap_or_else(|| {
        if let Some(Source::Clip { clip_id }) = source
          && let Some(c) = clips.iter().find(|c| c.segment_id == *clip_id)
        {
          return studio::source_aspect(c) as f32;
        }
        16. / 9.
      });
      let uv = surface.uv_at(surface.pose_at(local), camera, point, source, aspect)?;
      if coverage.is_some_and(|c| !c.covers(id, uv)) {
        return None;
      }
      Some(Hit {
        id,
        number: row.number,
        uv,
        aspect,
        source,
      })
    })
    .collect()
}

pub(in crate::review) struct Outline {
  pub(super) polygon: Vec<[f32; 2]>,
  pub(super) color: u32,
  pub(super) label: Option<String>,
}

impl Outline {
  pub(in crate::review) fn paint(&self, picture: Bounds<Pixels>, w: &mut Window) {
    if self.polygon.len() < 3 {
      return;
    }
    let xy =
      |[x, y]: [f32; 2]| picture.origin + point(picture.size.width * x, picture.size.height * y);
    for (width, color) in [(3.5, BASE), (1.5, self.color)] {
      let mut path = PathBuilder::stroke(px(width));
      path.move_to(xy(self.polygon[0]));
      for &corner in &self.polygon[1..] {
        path.line_to(xy(corner))
      }
      path.close();
      if let Ok(path) = path.build() {
        w.paint_path(path, rgb(color))
      }
    }
  }

  pub(in crate::review) fn badge(&self) -> Option<Div> {
    let label = self.label.clone()?;
    Some(
      div()
        .absolute()
        .top_2()
        .left_2()
        .max_w(relative(0.92))
        .rounded_sm()
        .bg(gpui::rgba(0x111315e6))
        .px_2()
        .py_1()
        .truncate()
        .text_size(px(11.))
        .text_color(rgb(self.color))
        .child(label),
    )
  }
}

impl Review {
  pub(in crate::review) fn can_pick_layer(&self) -> bool {
    self.preview.is_some()
      && self.mesh.is_none()
      && self.tape.recipe.scene.is_some()
      && self.monitor_view() == View::Program
      && self.external_lens().is_none()
      && !self.comparing_versions()
      && !self.comparison.active()
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
      && !self.active_panels().cinema
      && self.viewer_skim().is_none()
  }

  pub(in crate::review) fn picking_layer(&self) -> bool {
    self.tape.layers.picker.enabled
      && self.tape.layers.open
      && self.active_panels().inspector
      && self.can_pick_layer()
  }

  pub(super) fn pick_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    if !self.can_pick_layer() {
      return None;
    }
    let active = self.picking_layer();
    let button = icon_button(
      "scene-pick",
      Icon::PickLayer,
      active,
      if active {
        "Stop picking layers    Esc"
      } else {
        "Pick a layer in Program · Click again for the next layer    ⌥ Click"
      },
    );
    Some(
      measured(self, "scene-pick", button).on_click(cx.listener(move |v, _, w, cx| {
        v.tape.layers.move_id = None;
        v.tape.layers.picker = Picker {
          enabled: !active,
          ..Default::default()
        };
        if !active {
          v.prepare_layer_pick(cx);
        }
        v.focus_player(w, cx);
        cx.notify()
      })),
    )
  }

  pub(in crate::review) fn pick_layer(
    &mut self,
    point: [f32; 2],
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.focus_player(w, cx);
    let at = self.scene_time();
    if self.pick_coverage(at).is_none() {
      // Playback may have a picture but no decoded alpha masks. Pause once
      // and remember the normalized point for this specific still request.
      self.prepare_layer_pick(cx);
    }
    self.tape.layers.picker.pending = Some(Request {
      generation: self.media_generation,
      at,
      point,
    });
    self.resolve_pick(cx);
    cx.notify();
  }

  fn pending_pick(&self) -> Option<Request> {
    let request = self.tape.layers.picker.pending?;
    (request.generation == self.media_generation
      && self.can_pick_layer()
      && request.at == self.scene_time()
      && !self.snapshot.playing
      && (!self.tape.layers.picker.enabled || self.picking_layer()))
    .then_some(request)
  }

  fn current_pick(&self) -> Option<&Pick> {
    self.tape.layers.picker.last.as_ref().filter(|p| {
      p.generation == self.media_generation && self.can_pick_layer() && p.at == self.scene_time()
    })
  }

  // A Program point is on the output canvas. Only the input UV from
  // the current composition accounts for camera, crop, mask and fit.
  pub(in crate::review) fn program_input_uv(
    &self,
    id: &str,
    point: [f32; 2],
  ) -> Result<[f32; 2], String> {
    if !point.iter().all(|v| (0.0..=1.0).contains(v)) {
      return Err("Choose a point inside the Program picture.".into());
    }
    let at = self.scene_time();
    let coverage = self
      .pick_coverage(at)
      .ok_or("Wait for a paused Program frame before picking a part.")?;
    let stage = self
      .tape
      .recipe
      .scene
      .as_deref()
      .ok_or("No composition at this frame.")?;
    hits(
      stage,
      at,
      point,
      Some(coverage),
      &self.library.clips,
      self.layer_filter(),
    )
    .into_iter()
    .find(|h| h.id == id)
    .map(|h| h.uv)
    .ok_or_else(|| "The chosen input does not cover that point in Program.".into())
  }

  // Do not re-project the whole scene for every icon on each repaint.
  // The actual click rechecks coverage and resolves the current input UV.
  pub(in crate::review) fn picked_input_point(&self, id: &str) -> Option<[f32; 2]> {
    let pick = self.current_pick()?;
    (pick.count > 0
      && !self.picking_pending()
      && self.scene_target() == Some(id)
      && self.pick_coverage(pick.at).is_some())
    .then_some(pick.point)
  }

  pub(in crate::review) fn picked_animation(&self) -> Option<&str> {
    let id = self.scene_target()?;
    (self.current_pick()?.kind == Some(InputKind::Animation)
      && self.picked_input_point(id).is_some()
      && !self.assets.open())
    .then_some(id)
  }

  pub(in crate::review) fn note_pick(&self) -> Option<([f32; 2], &str)> {
    let pick = self.current_pick()?;
    if pick.count == 0 || !self.drafts.book.contains(self.tape.sequence_id.as_deref()?) {
      return None;
    }
    Some((pick.point, self.scene_target()?))
  }

  pub(in crate::review) fn picking_pending(&self) -> bool {
    self.pending_pick().is_some()
  }

  pub(in crate::review) fn pick_state(&self) -> Option<Value> {
    if let Some(p) = self.pending_pick() {
      return Some(json!({"time_ms":p.at,"point":p.point,"pending":true}));
    }
    let pick = self.current_pick()?;
    Some(json!({"time_ms":pick.at,"point":pick.point,"pending":false,
      "index":(pick.count>0).then_some(pick.index+1),"count":pick.count,"kind":pick.kind,
      "id":(pick.count>0).then(||self.scene_target()).flatten()}))
  }

  pub(in crate::review) fn resolve_pick(&mut self, cx: &mut Context<Self>) {
    let picker = &mut self.tape.layers.picker;
    if picker
      .feedback
      .take_if(|until| *until <= Instant::now())
      .is_some()
    {
      cx.notify();
    }
    if picker.pending.is_none() {
      return;
    }
    let Some(Request {
      at,
      point,
      generation,
    }) = self.pending_pick()
    else {
      self.tape.layers.picker.pending = None;
      return;
    };
    if self.snapshot.seeking && self.snapshot.error.is_none() {
      return;
    }
    self.tape.layers.picker.pending = None;
    let Some(coverage) = self.pick_coverage(at) else {
      return;
    };
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return;
    };
    let hits = hits(
      stage,
      at,
      point,
      Some(coverage),
      &self.library.clips,
      self.layer_filter(),
    );
    let count = hits.len();
    let index = self
      .current_pick()
      .filter(|p| {
        p.count == count
          && (p.point[0] - point[0]).hypot(p.point[1] - point[1]) < 0.006
          && hits
            .get(p.index)
            .is_some_and(|h| Some(h.id) == self.scene_target())
      })
      .map_or(0, |p| (p.index + 1) % count);
    let kind = hits.get(index).map(|hit| match hit.source {
      Some(source) => InputKind::of(
        source,
        self.layer_clip_row(source).map(|i| &self.library.clips[i]),
      ),
      None => self
        .current()
        .map(InputKind::clip)
        .unwrap_or(InputKind::Missing),
    });
    if let Some(hit) = hits.get(index) {
      self.inspect_layer(hit.id.to_owned(), cx);
    }
    if !self.picking_layer() {
      self.tape.layers.picker.feedback =
        Some(Instant::now() + std::time::Duration::from_millis(1250));
    }
    self.tape.layers.picker.last = Some(Pick {
      generation,
      at,
      point,
      index,
      count,
      kind,
    });
    cx.notify();
  }

  pub(in crate::review) fn pick_outline(&self) -> Option<Outline> {
    if self.moving_layer() {
      return self.move_outline();
    }
    if self.scene_preview_state().is_some() {
      return None;
    }
    let armed = self.picking_layer();
    let pending = self.picking_pending();
    let last = self.current_pick();
    if !armed && !pending && (last.is_none() || self.tape.layers.picker.feedback.is_none()) {
      return None;
    }
    let at = self.scene_time();
    let selected = self.scene_target()?;
    let stage = self.tape.recipe.scene.as_deref()?;
    let mut color = ACCENT;
    let mut polygon = vec![];
    let label = if pending || self.snapshot.seeking {
      "Finding layer…".into()
    } else if self.pick_coverage(at).is_none() {
      if self.snapshot.playing {
        "Click to pause and pick".into()
      } else {
        "Click to pick a layer".into()
      }
    } else if last.is_some_and(|p| p.count == 0) {
      "No layer here".into()
    } else if let Some(row) = monitored_rows(stage, at, false, self.layer_filter())
      .into_iter()
      .find(|r| r.id() == selected && !r.hidden && !r.behind)
    {
      let (surface, local) = surface_at(stage, row.layer.map(|(_, p)| p), at);
      let name = row.layer.map_or("Primary", |(t, p)| {
        color = layer_color(p);
        self.layer_title(t, p)
      });
      polygon = surface
        .pose_at(local)
        .project(stage.camera_at(at), surface.world, 16. / 9.)
        .outline();
      let suffix = last.filter(|p| p.count > 1).map_or_else(
        || {
          if armed {
            "Esc".to_string()
          } else {
            String::new()
          }
        },
        |p| {
          format!(
            "{}/{} · {}Click to cycle",
            p.index + 1,
            p.count,
            if armed { "" } else { "⌥ " }
          )
        },
      );
      let note = if self.note_pick().is_some() {
        "    N · Add point note"
      } else {
        ""
      };
      let kind = last.and_then(|pick| pick.kind).map_or("", InputKind::label);
      let shortcut = match (
        self.picked_animation().is_some(),
        self.picked_motion().is_some(),
      ) {
        (true, true) => " ⌥Y · ⌥C",
        (false, true) => " ⌥C",
        (true, false) => " ⌥Y",
        _ => "",
      };
      format!(
        "V{} · {kind}{shortcut}  {name}    {suffix}{note}",
        row.number
      )
    } else {
      "Pick a layer    Esc".into()
    };
    Some(Outline {
      polygon,
      color,
      label: Some(label),
    })
  }
}
