//! The hit test and the painted line share one visible interval, including
//! the gain interpolated at each side of a cropped or zoomed waveform.
use super::*;
use crate::review::music::drag;
use gpui::{MouseDownEvent, PathBuilder, Point, point, rgba};
use std::{cell::Cell, rc::Rc};

pub(super) fn height(gain: u16) -> f32 {
  let scale = f32::from(gain) / 100.;
  0.65 * scale.min(1.) + 0.35 * (scale - 1.).max(0.)
}

pub(super) fn percent(height: f32) -> u16 {
  let unit = height.clamp(0., 1.);
  (100. * (unit.min(0.65) / 0.65 + (unit - 0.65).max(0.) / 0.35)).round() as u16
}

#[derive(Clone)]
pub(in crate::review::music) struct Graph {
  pub visible: Range<u64>,
  pub curve: VolumeCurve,
  pub expanded: bool,
}

struct Chart {
  rect: Bounds<Pixels>,
  span: f32,
  bottom: Pixels,
}

impl Chart {
  fn new(rect: Bounds<Pixels>) -> Self {
    let h = f32::from(rect.size.height);
    let bottom = rect.bottom() - px(if h >= 30. { 6. } else { 3. });
    let span = (f32::from(bottom - rect.top()) - if h >= 30. { 13. } else { 4. }).max(1.);
    Self { rect, span, bottom }
  }
  fn y(&self, gain: u16) -> Pixels {
    self.bottom - px(height(gain) * self.span)
  }
}

impl Graph {
  fn at(&self, c: &Chart, time: u64) -> Point<Pixels> {
    let fraction =
      (time - self.visible.start) as f32 / (self.visible.end - self.visible.start) as f32;
    point(
      c.rect.left() + c.rect.size.width * fraction,
      c.y(self.curve.percent(time)),
    )
  }

  fn indices(&self) -> Range<usize> {
    let keys = self.curve.keys();
    keys.partition_point(|k| k.source_ms < self.visible.start)
      ..keys.partition_point(|k| k.source_ms < self.visible.end)
  }

  fn hit(&self, c: &Chart, p: Point<Pixels>) -> Option<usize> {
    self
      .indices()
      .filter_map(|idx| {
        let q = self.at(c, self.curve.keys()[idx].source_ms);
        let d = f32::from((p.x - q.x).abs()).hypot(f32::from((p.y - q.y).abs()));
        (d <= 6.).then_some((idx, d))
      })
      .min_by(|a, b| a.1.total_cmp(&b.1))
      .map(|pair| pair.0)
  }

  fn paint(&self, rect: Bounds<Pixels>, active: &[usize], window: &mut Window) {
    if !self.expanded && self.curve.is_empty() {
      return;
    }
    let c = Chart::new(rect);
    let left = self.at(&c, self.visible.start);
    let right = self.at(&c, self.visible.end);
    let points: Vec<_> = self
      .indices()
      .map(|i| (i, self.at(&c, self.curve.keys()[i].source_ms)))
      .collect();
    if self.expanded && !points.is_empty() {
      let mut unity = PathBuilder::stroke(px(1.));
      unity.move_to(point(rect.left(), c.y(100)));
      unity.line_to(point(rect.right(), c.y(100)));
      if let Ok(path) = unity.build() {
        window.paint_path(path, rgba(0xf4eaff45));
      }
    }
    let line = if self.expanded {
      0xffdfa0ff
    } else {
      0xffdfa0cf
    };
    for (stroke, color) in [(3.5, 0x1b1128e0), (1.5, line)] {
      let mut path = PathBuilder::stroke(px(stroke));
      path.move_to(left);
      let mut last = left;
      let unity = c.y(100);
      for p in points.iter().map(|(_, p)| *p).chain([right]) {
        if p.x <= last.x {
          continue;
        }
        // Leave more vertical space below unity. The screen scale changes
        // at 100%, while the underlying gain still interpolates linearly.
        if (last.y < unity && p.y > unity) || (last.y > unity && p.y < unity) {
          let distance =
            |y: Pixels| f32::from((y - unity).abs()) / if y < unity { 0.35 } else { 0.65 };
          let u = distance(last.y) / (distance(last.y) + distance(p.y));
          path.line_to(point(last.x + (p.x - last.x) * u, unity));
        }
        path.line_to(p);
        last = p;
      }
      if let Ok(path) = path.build() {
        window.paint_path(path, rgba(color));
      }
    }
    let radius = if self.expanded { 4.5 } else { 3.5 };
    for (i, p) in points {
      let label = if active.contains(&i) {
        ACCENT
      } else {
        0xffdfa0
      };
      for (r, color) in [(radius + 1.6, BASE), (radius, label)] {
        let mut key = PathBuilder::fill();
        key.move_to(point(p.x, p.y - px(r)));
        key.line_to(point(p.x + px(r), p.y));
        key.line_to(point(p.x, p.y + px(r)));
        key.line_to(point(p.x - px(r), p.y));
        key.close();
        if let Ok(path) = key.build() {
          window.paint_path(path, rgb(color));
        }
      }
    }
  }

  pub fn draw(&self, top: f32, active: Vec<usize>) -> impl IntoElement + use<> {
    let graph = self.clone();
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| graph.paint(bounds, &active, window),
    )
    .absolute()
    .top(px(top))
    .bottom_0()
    .left_0()
    .w_full()
  }

  pub fn layer(
    self,
    view: &Review,
    top: f32,
    strip: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &Context<Review>,
  ) -> impl IntoElement + use<> {
    let active = match view.tape.music_drag.as_ref().map(|d| &d.kind) {
      Some(drag::Kind::Volume(g)) => self.indices().filter(|&i| g.active(i)).collect(),
      _ => Vec::new(),
    };
    let rect = Rc::new(Cell::new(None));
    let geo = rect.clone();
    #[cfg(feature = "visual-tests")]
    let scene = view.control.volume_chart.clone();
    let interactive = view.can_move_music();
    let hint_text =
      "A2 volume    ⌥-click to add a key · Drag a key or line · Double-click a key to remove";
    div()
      .id("a2-volume-line")
      .absolute()
      .top(px(top))
      .bottom_0()
      .left_0()
      .w_full()
      .child(self.draw(0., active))
      .child(
        canvas(
          move |bounds, _, _| {
            geo.set(Some(bounds));
            #[cfg(feature = "visual-tests")]
            scene.set(Some(bounds));
          },
          |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .when(interactive, |panel| {
        panel
          .when(self.expanded, |p| p.tooltip(hint(hint_text)))
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, e: &MouseDownEvent, w, cx| {
              let (Some(rect), Some(bounds)) = (rect.get(), strip.get()) else {
                return;
              };
              let Some(track) = v.music.track.as_ref() else {
                return;
              };
              let c = Chart::new(rect);
              let hit = self.hit(&c, e.position);
              let fraction =
                f64::from((e.position.x - rect.left()) / rect.size.width.max(px(1.))).clamp(0., 1.);
              let at = self.visible.start
                + (fraction * (self.visible.end - self.visible.start) as f64).round() as u64;
              let source = hit.map_or(at.min(self.visible.end - 1), |i| {
                self.curve.keys()[i].source_ms
              });
              if hit.is_none()
                && !e.modifiers.alt
                && (!self.expanded || (self.at(&c, source).y - e.position.y).abs() > px(4.))
              {
                return;
              }
              cx.stop_propagation();
              if hit.is_some() && e.click_count == 2 {
                v.apply_volume(self.curve.remove(source), w, cx);
                return;
              }
              match Gesture::begin(
                &self.curve,
                source,
                e.modifiers.alt,
                hit,
                e.position.y,
                c.span,
                track.placement.duration_ms,
              ) {
                Ok(gesture) => v.begin_music_drag(drag::Kind::Volume(gesture), bounds, e, w, cx),
                Err(err) => {
                  v.music.error = Some(err);
                  cx.notify();
                }
              }
            }),
          )
      })
  }
}

#[cfg(feature = "visual-tests")]
impl Review {
  pub(in crate::review) fn volume_test_point(&self, at: u64) -> Option<Point<Pixels>> {
    let c = Chart::new(self.control.volume_chart.get()?);
    let track = self.music.track.as_ref()?;
    let view = self.projected_viewport();
    let visible = track.placement.slice(view.start()..view.end())?.source;
    let ms = track.placement.source_at(at)?;
    let graph = Graph {
      visible,
      curve: track.curve.clone(),
      expanded: self.studio.volume_curve,
    };
    graph.visible.contains(&ms).then(|| graph.at(&c, ms))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn graph_handles_hit_the_same_gain_at_all_scales() {
    for gain in 0..=200 {
      assert_eq!(percent(height(gain)), gain);
    }
  }
}
