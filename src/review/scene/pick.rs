//! Inspect the picture the reviewer is actually looking at. Picking is a
//! transient tool, independent of sequence history and panel bookmarks.
use super::{
  layers::{measured, rows},
  view::{layer_color, surface_at},
  *,
};
use crate::render::{Coverage, View};
use gpui::{PathBuilder, point};

#[derive(Default)]
pub(in crate::review) struct Picker {
  enabled: bool,
  last: Option<Pick>,
}

struct Pick {
  at: u64,
  point: [f32; 2],
  index: usize,
  count: usize,
}

impl Picker {
  pub(super) fn reset_hit(&mut self) {
    self.last = None
  }
}

#[derive(Serialize)]
pub(super) struct Hit<'a> {
  id: &'a str,
  number: usize,
  uv: [f32; 2],
}

pub(super) fn hits<'a>(
  stage: &'a Stage,
  at: u64,
  point: [f32; 2],
  coverage: Option<&Coverage>,
  clips: &[Clip],
) -> Vec<Hit<'a>> {
  let camera = stage.camera_at(at);
  rows(stage, at, false)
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
      })
    })
    .collect()
}

pub(in crate::review) struct Outline {
  polygon: Vec<[f32; 2]>,
  color: u32,
  label: String,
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

  pub(in crate::review) fn badge(&self) -> Div {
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
      .child(self.label.clone())
  }
}

impl Review {
  pub(in crate::review) fn can_pick_layer(&self) -> bool {
    self.preview.is_some()
      && self.mesh.is_none()
      && self.tape.recipe.scene.is_some()
      && self.monitor_view() == View::Program
      && !self.comparing_versions()
      && !self.comparison.active()
      && self.layer_comparison().is_none()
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
        v.tape.layers.picker = Picker {
          enabled: !active,
          last: None,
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
    let at = self.scene_time();
    let Some(coverage) = self.pick_coverage(at) else {
      self.prepare_layer_pick(cx);
      return;
    };
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return;
    };
    let hits = hits(stage, at, point, Some(coverage), &self.library.clips);
    let count = hits.len();
    let last = &self.tape.layers.picker.last;
    let index = last
      .as_ref()
      .filter(|p| {
        p.at == at
          && p.count == count
          && (p.point[0] - point[0]).hypot(p.point[1] - point[1]) < 0.006
          && hits
            .get(p.index)
            .is_some_and(|h| Some(h.id) == self.scene_target())
      })
      .map_or(0, |p| (p.index + 1) % count);
    if let Some(hit) = hits.get(index) {
      self.select_layer(hit.id.to_owned(), w, cx);
    }
    self.tape.layers.picker.last = Some(Pick {
      at,
      point,
      index,
      count,
    });
    cx.notify();
  }

  pub(in crate::review) fn pick_outline(&self) -> Option<Outline> {
    if !self.picking_layer() {
      return None;
    }
    let at = self.scene_time();
    let selected = self.scene_target()?;
    let stage = self.tape.recipe.scene.as_deref()?;
    let last = self.tape.layers.picker.last.as_ref().filter(|p| p.at == at);
    let mut color = ACCENT;
    let mut polygon = vec![];
    let label = if self.pick_coverage(at).is_none() {
      "Pause to pick a layer".into()
    } else if last.is_some_and(|p| p.count == 0) {
      "No layer here".into()
    } else if let Some(row) = rows(stage, at, false)
      .into_iter()
      .find(|r| r.id() == selected && !r.hidden && !r.behind)
    {
      let (surface, local) = surface_at(stage, row.layer.map(|(_, p)| p), at);
      let name = row.layer.map_or("Primary", |(t, p)| {
        color = layer_color(p);
        layers::name(t, p)
      });
      polygon = surface
        .pose_at(local)
        .project(stage.camera_at(at), surface.world, 16. / 9.)
        .outline();
      let suffix = last.filter(|p| p.count > 1).map_or_else(
        || "Esc".to_string(),
        |p| format!("{}/{} · Click to cycle", p.index + 1, p.count),
      );
      format!("V{} · {name}    {suffix}", row.number)
    } else {
      "Pick a layer    Esc".into()
    };
    Some(Outline {
      polygon,
      color,
      label,
    })
  }
}
