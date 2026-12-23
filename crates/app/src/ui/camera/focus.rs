//! The working subject and its focal plane share a ruler. Measured
//! intervals never add keys or take over a key's hit target.
use super::*;
use crate::preview::{FocusKind, MarkedFocus};

const MARK: u32 = 0x75e4ff;

#[derive(Default)]
pub(super) struct Overlay {
  pub points: Vec<(f32, f32)>,
  joins: Vec<bool>,
  pub stops: Vec<(f32, f32)>,
}

impl Overlay {
  pub fn project(
    guide: Option<&MarkedFocus<'_>>,
    x: impl Fn(Time) -> f32,
    y: impl Fn(f64) -> f32,
  ) -> Self {
    let Some(g) = guide else {
      return Self::default();
    };
    let mut out = Self::default();
    let mut cues = g.cues.iter().peekable();
    for sample in g.points {
      let r = sample.reading;
      let point = (x(r.at), y(r.eye_distance));
      out.points.push(point);
      out.joins.push(sample.join);
      if cues.next_if(|cue| cue.at == r.at).is_some() {
        out.stops.push(point);
      }
    }
    out
  }

  /// Use a broken stroke to distinguish a measurement from a camera
  /// curve even when they overlap. Clip before expanding the pattern.
  pub fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
    if self.points.is_empty() {
      return;
    }
    let width = f32::from(bounds.size.width);
    let at = |x, y| bounds.origin + point(px(x), px(y));
    let dot = |(x, y), window: &mut Window| {
      if !(0. ..=width).contains(&x) {
        return;
      }
      let center = at(x, y);
      for (r, color) in [(3.2, DARK), (2.1, MARK)] {
        let area = Bounds::new(center - point(px(r), px(r)), size(px(r * 2.), px(r * 2.)));
        window.paint_quad(fill(area, rgb(color)).corner_radii(px(r)));
      }
    };
    let mut stroke = PathBuilder::stroke(px(1.45));
    let mut drew = false;
    let mut phase = 0.;
    for (i, &(x, y)) in self.points.iter().enumerate() {
      if !self.joins[i] {
        phase = 0.;
        if !self.joins.get(i + 1).copied().unwrap_or(false) {
          dot((x, y), window);
        }
        continue;
      }
      let (ax, ay) = self.points[i - 1];
      let length = (x - ax).hypot(y - ay);
      let before = phase;
      phase = (phase + length) % 8.;
      if x < 0. || ax > width || length < 0.01 {
        continue;
      }
      let along = |t: f32| at(ax + (x - ax) * t, ay + (y - ay) * t);
      let start = if ax < 0. { -ax / (x - ax) } else { 0. };
      let end = if x > width {
        (width - ax) / (x - ax)
      } else {
        1.
      };
      // Carry phase across samples even when their spacing is below
      // one dash. Start at the first pattern period in the viewport.
      let mut dash = ((start * length + before) / 8.).floor() * 8. - before;
      while dash < end * length {
        let a = (dash / length).max(start);
        let b = ((dash + 5.) / length).min(end);
        if b > a {
          stroke.move_to(along(a));
          stroke.line_to(along(b));
          drew = true;
        }
        dash += 8.;
      }
    }
    if drew && let Ok(line) = stroke.build() {
      window.paint_path(line, rgb(MARK));
    }
    for &p in &self.stops {
      dot(p, window);
    }
  }
}

fn cue_name(kind: FocusKind) -> &'static str {
  match kind {
    FocusKind::OnPlane => "sample on the focal plane",
    FocusKind::Bracket => "sample near a focus crossing",
    FocusKind::Nearest => "closest sample to focus",
  }
}

fn flag(bottom: bool) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let center = bounds.center();
      let direction = if bottom { 1. } else { -1. };
      let p = |x: f32, y: f32| center + point(px(x), px(y * direction));
      let mut triangle = PathBuilder::fill();
      triangle.move_to(p(-5., 3.));
      triangle.line_to(p(0., -3.));
      triangle.line_to(p(5., 3.));
      triangle.close();
      if let Ok(path) = triangle.build() {
        window.paint_path(path, rgb(MARK));
      }
    },
  )
  .size_full()
}

fn short(value: &str) -> String {
  if value.len() <= 7 {
    return value.to_owned();
  }
  value
    .parse::<f64>()
    .map_or_else(|_| value.to_owned(), |n| format!("{n:.1e}"))
}

impl Review {
  /// A cyan flag sits on the edge opposite the cue. Keep enough room
  /// to click it. The title controls still reach every crowded cue.
  pub(super) fn focus_stops(
    &self,
    guide: &MarkedFocus<'_>,
    overlay: &Overlay,
    height: f32,
    cx: &mut Context<Self>,
  ) -> Vec<Div> {
    let mut end = f32::NEG_INFINITY;
    let mut buttons = Vec::new();
    for (i, (cue, &(x, y))) in guide.cues.iter().zip(&overlay.stops).enumerate() {
      if !(0. ..=self.layout.width).contains(&x) || x < end {
        continue;
      }
      end = x + 13.;
      let bottom = y <= height * 0.5;
      let at = cue.at;
      let stamp = timecode(at, self.model.step());
      let name = cue_name(cue.kind);
      let sampled = if guide.sparse { " · Sparse path" } else { "" };
      let title = format!(
        "Show {name} · {stamp}\n{} – {} · Offset {:+.2}{sampled}",
        elapsed(cue.start),
        elapsed(cue.end),
        cue.focus_offset
      );
      let id = format!("focus-cue-{i}");
      let key = clickable(SharedString::from(id.clone()), title)
        .size_full()
        .rounded(px(3.))
        .hover(|b| b.bg(rgb(HOVER)))
        .on_mouse_move(cx.listener(Review::over_key))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::VisitFocus { at }, w, c)))
        .child(flag(bottom));
      let button = div()
        .absolute()
        .top(px(if bottom { height - 9. } else { 0. }))
        .left(px(x - 6.))
        .w(px(12.))
        .h(px(9.))
        .child(key);
      buttons.push(self.trace_control(id, button));
    }
    buttons
  }
  pub(super) fn marked_dot(&self, y: f32) -> Option<Div> {
    let x = self.layout.x(crate::timeline::fraction(&self.model));
    if !(0. ..=self.layout.width).contains(&x) {
      return None;
    }
    let dot = div()
      .absolute()
      .left(px(x - 2.75))
      .top(px(y - 3.5))
      .size(px(7.))
      .child(
        div()
          .size_full()
          .rounded_full()
          .border_1()
          .border_color(rgb(DARK))
          .bg(rgb(MARK)),
      );
    Some(self.trace_control("marked-focus-point", dot))
  }

  pub(in crate::ui) fn marked_title(
    &self,
    height: f32,
    focus: Option<&str>,
    title: &str,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let m = &self.model;
    let guide = self.trails.marked_focus(m, &self.preview)?;
    let value = guide.current.map(|r| FOCUS.format(r.eye_distance));
    let scope = if m.reference.is_some() { "B · " } else { "" };
    let detail = match guide.current {
      Some(r) => {
        let position = if r.focus_offset.abs() < 1e-9 {
          "On the focal plane".to_string()
        } else if r.focus_offset < 0. {
          format!("{:.2} in front of focus", -r.focus_offset)
        } else {
          format!("{:.2} behind focus", r.focus_offset)
        };
        let blur = if r.aperture == 0. {
          "Aperture closed".to_string()
        } else {
          format!("{:.3} px blur radius", r.blur_radius_px)
        };
        format!("Marked point {:.2} · {position} · {blur}", r.eye_distance)
      }
      None => "No visible point on this frame".to_owned(),
    };
    let hint = format!("{scope}{title} · {}\n{detail}", focus.unwrap_or("—"));
    let line = (height * 0.5).min(14.);
    let number = |icon: Icon, text: Option<&str>, color| {
      row()
        .gap(px(3.))
        .h(px(line))
        .child(icon.draw(color, line.min(12.)))
        .child(mono(short(text.unwrap_or("—")), color, 10.5).line_height(px(line)))
    };
    let values = column()
      .child(number(Icon::Focus, focus, FOCUS.tint))
      .child(number(Icon::Locate, value.as_deref(), MARK));
    let mut label = row()
      .h(px(height))
      .flex_none()
      .w(px(self.layout.label - 3.))
      .child(icons::hinted(values, "timeline-focus-title", hint.clone()).aria_label(hint))
      .child(space());
    for forward in [false, true] {
      if !forward && (self.layout.label < 90. || guide.cues.len() < 2) {
        continue;
      }
      let Some(cue) = guide.cue(m.at, forward) else {
        continue;
      };
      let (id, icon, action) = if forward {
        ("next-focus", Icon::Next, "Next")
      } else {
        ("previous-focus", Icon::Prev, "Previous")
      };
      let kind = cue_name(cue.kind);
      let sampled = if guide.sparse { " · Sparse path" } else { "" };
      let help = if guide.cues.len() == 1 {
        format!("Show {kind}")
      } else {
        format!("{action} {kind}")
      };
      let title = format!(
        "{help} · {} · Offset {:+.2}{sampled}",
        timecode(cue.at, m.step()),
        cue.focus_offset
      );
      let control = clickable(id, title)
        .justify_center()
        .flex_none()
        .w(px(18.))
        .h(px(height.min(26.)))
        .rounded(px(4.))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(icon.draw(MARK, 13.))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::StepFocus { forward }, w, c)));
      label = label.child(self.trace_control(id, div().flex_none().child(control)));
    }
    Some(label)
  }
}
