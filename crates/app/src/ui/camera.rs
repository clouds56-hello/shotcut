//! A shot camera can be driven by the trimmed input or by shot time.
//! The core resolves both to local cues. The inspector and sequence use
//! the same times and choose the last playable sample for an end key.
use super::*;
mod focus;
mod values;
use values::{Labels, Marker};

fn diamond(color: u32, clustered: bool) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let center = bounds.center();
      let mut shape = PathBuilder::fill();
      let r = if clustered { 4. } else { 3. };
      let p = |x, y| center + point(px(x), px(y));
      shape.move_to(p(-r, 0.));
      shape.line_to(p(0., -r));
      shape.line_to(p(r, 0.));
      shape.line_to(p(0., r));
      shape.close();
      if let Ok(shape) = shape.build() {
        window.paint_path(shape, rgb(color));
      }
      if clustered {
        window.paint_quad(fill(
          Bounds::new(p(-1., -1.), size(px(2.), px(2.))),
          rgb(PANEL),
        ));
      }
    },
  )
  .size_full()
}

const KEYS: &str = "shot-camera";

pub(super) fn lens_hint(open: bool) -> &'static str {
  if open {
    "Hide focus and aperture curves"
  } else {
    "Show focus and aperture curves on the timeline"
  }
}

pub(super) fn zoom_response(response: review_core::ZoomResponse) -> &'static str {
  match response {
    review_core::ZoomResponse::Smooth => "Smooth",
    review_core::ZoomResponse::Quick => "Quick",
  }
}

pub(super) fn correction_label(mode: review_core::PanoramaCorrection, strength: f64) -> String {
  use review_core::PanoramaCorrection::*;
  match mode {
    Auto if strength == 0. => "Auto · Perspective".into(),
    Auto => format!("Auto · Panini {strength:.2}"),
    Perspective => "Perspective".into(),
    Panini(d) => format!("Panini {d:.2}"),
  }
}

pub(super) fn zoom_label(zoom: f64) -> String {
  if zoom < 0.01 {
    format!("{zoom:.4}×")
  } else {
    format!("{zoom:.2}×")
  }
}

#[derive(Clone, Copy)]
pub(super) struct CameraRow {
  name: &'static str,
  lane: &'static str,
  key: &'static str,
  point: &'static str,
  pub tint: u32,
  inactive: u32,
  label_color: u32,
  base: u32,
  selected: u32,
  pub property: Option<review_core::Property>,
}

pub(super) const ZOOM: CameraRow = CameraRow {
  name: "Camera",
  lane: "timeline-camera",
  key: "timeline-camera-key",
  point: "camera-point",
  tint: MINT,
  inactive: 0x73ada6,
  label_color: 0xabdad4,
  base: 0x1e3133,
  selected: SELECTED,
  property: None,
};
pub(super) const FOCUS: CameraRow = CameraRow {
  name: "Focus distance",
  lane: "timeline-focus",
  key: "timeline-focus-key",
  point: "focus-point",
  tint: 0xd1adff,
  inactive: 0x967eb6,
  label_color: 0xd9c1f5,
  base: 0x2d2838,
  selected: 0x382f48,
  property: Some(review_core::Property::FocusDistance),
};
pub(super) const PUPIL: CameraRow = CameraRow {
  name: "Aperture",
  lane: "timeline-aperture",
  key: "timeline-aperture-key",
  point: "aperture-point",
  tint: 0xf9bb91,
  inactive: 0xba8969,
  label_color: 0xffd0ac,
  base: 0x332927,
  selected: 0x44312c,
  property: Some(review_core::Property::Aperture),
};

impl CameraRow {
  pub fn format(self, value: f64) -> String {
    if self.property.is_none() {
      zoom_label(value)
    } else if value != 0. && value.abs() < 0.1 {
      format!("{value:.4}")
    } else {
      format!("{value:.1}")
    }
  }

  fn track(self, camera: &crate::timeline::CameraTrack) -> Option<&crate::timeline::CurveTrack> {
    match self.property {
      None => Some(&camera.zoom),
      Some(review_core::Property::FocusDistance) => Some(&camera.optics.plots()?.focus),
      Some(review_core::Property::Aperture) => Some(&camera.optics.plots()?.aperture),
      _ => None,
    }
  }
}

impl Review {
  pub(super) fn seek_key(
    &mut self,
    at: Time,
    placement: Option<Id>,
    section: SharedString,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.transport.stop();
    self.apply(Action::seek(at), w, cx);
    if let Some(placement) = placement
      && self.model.timeline_overlap().is_some()
    {
      self.apply(Action::InspectTransition { placement }, w, cx);
    }
    if self.model.reference_only() {
      return;
    }
    let inspector = self.requested_detail_scroll();
    if section.as_ref() == KEYS {
      inspector.camera_details.set(Some(true));
    }
    inspector.reveal_section(section);
  }

  pub(super) fn camera_panel(&self, body: Div) -> Div {
    self.detail_scroll().section(KEYS.into(), body)
  }

  pub(super) fn camera_disclosure(
    &self,
    expanded: bool,
    zoom: f64,
    keyed: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let title = if expanded {
      "Collapse camera settings"
    } else {
      "Show camera settings"
    };
    let value = zoom_label(zoom);
    let title = format!("{title} · Zoom {value}");
    // Keep the multiplier, input clock and both key controls visible
    // together when the inspector is narrow.
    let full = !keyed || self.layout.width >= 1120.;
    let summary = if full {
      format!("Camera · {value}")
    } else {
      value
    };
    let control = clickable("camera-details", title)
      .h(px(27.))
      .rounded(px(4.))
      .gap(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Camera.draw(MINT, 14.))
      .child(strong(summary, MINT, 11.))
      .child(if expanded { Icon::Down } else { Icon::Arrow }.draw(SOFT, 12.))
      .on_click(cx.listener(move |v, _, _, cx| {
        let inspector = v.detail_scroll();
        inspector.camera_details.set(Some(!expanded));
        if !expanded {
          inspector.reveal_section(KEYS.into());
        }
        cx.notify();
      }));
    self.trace_control("camera-details", div().flex_none().child(control))
  }

  pub(super) fn camera_buttons(&self, owner: &Id, local: Time, cx: &mut Context<Self>) -> Div {
    let clock = self.preview.picture_clock(&self.model);
    let Ok(shot) = clock.project.shot(owner) else {
      return div();
    };
    let keys = clock.camera_keys(owner);
    let mut buttons = row().flex_none().gap(px(1.));
    if keys.is_empty() {
      return buttons;
    }
    let span = review_core::Span {
      start: Time::ZERO,
      duration: shot.duration,
    };
    let steps = clock.key_steps(owner, span, local, &keys, |t| *t);
    buttons =
      buttons.child(mono(format!("{}/{}", steps.reached, keys.len()), MINT, 10.5).ml(px(5.)));
    for (target, step, direction, tag) in [
      (
        steps.previous,
        Icon::StepBack,
        "Previous",
        "prev-camera-key",
      ),
      (steps.next, Icon::StepForward, "Next", "next-camera-key"),
    ] {
      let title = match &target {
        Some((at, _)) => format!("{direction} camera key · {}", elapsed(*at)),
        None => format!("{direction} camera key outside this view"),
      };
      let button = icon(tag, step, title, false).size(px(21.));
      let button = if let Some((at, placement)) = target
        && self.preview.held_token().is_none()
      {
        button.on_click(cx.listener(move |v, _, w, c| {
          v.seek_key(at, placement.clone(), KEYS.into(), w, c);
        }))
      } else {
        button.opacity(0.35).cursor_default()
      };
      buttons = buttons.child(self.trace_control(tag, div().flex_none().child(button)));
    }
    buttons
  }

  /// Draw once per visible pixel run. The map belongs to exactly one
  /// clock, so opening a shot must never mark the parked film.
  pub(super) fn guide_marks(&self, track: Div, x: impl Fn(Time) -> f32, width: f32, y: f32) -> Div {
    let Some(report) = self.framing.report(&self.model) else {
      return track;
    };
    if width <= 0. {
      return track;
    }
    let spans = &report.spans;
    let first = spans.partition_point(|&(_, b)| x(b) <= 0.);
    let mut bars = Vec::<(f32, f32)>::new();
    for &(start, end) in &spans[first..] {
      let a = x(start).floor().max(0.);
      if a >= width {
        break;
      }
      let b = x(end).ceil().max(a + 1.).min(width);
      if let Some(last) = bars.last_mut()
        && last.1 >= a
      {
        last.1 = last.1.max(b);
      } else {
        bars.push((a, b));
      }
    }
    if bars.is_empty() {
      return track;
    }
    track.child(
      canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
          for (a, b) in bars {
            window.paint_quad(fill(
              Bounds::new(
                bounds.origin + point(px(a), px(0.)),
                size(px(b - a), px(2.)),
              ),
              rgb(AMBER),
            ));
          }
        },
      )
      .absolute()
      .left_0()
      .top(px(y))
      .w_full()
      .h(px(2.)),
    )
  }

  pub(super) fn camera_lane(
    &self,
    row: CameraRow,
    height: f32,
    current: Option<f64>,
    cx: &mut Context<Self>,
  ) -> Div {
    let layout = self.layout;
    let m = &self.model;
    let total = m.total().as_seconds();
    let cuts = m.picture_cuts();
    let mut lane = div()
      .w_full()
      .relative()
      .overflow_hidden()
      .flex_none()
      .h(px(height))
      .rounded(px(4.))
      .bg(rgb(0x152123));
    if total == 0. {
      return lane;
    }
    let x = |time: Time| layout.x((time.as_seconds() / total) as f32);
    let Some(track) = row.track(&m.camera_track) else {
      let (label, color) = m
        .camera_track
        .optics
        .error()
        .map_or(("Resolving lens…", DIM), |error| (error, AMBER));
      return lane
        .flex()
        .items_center()
        .px_2()
        .child(txt(label.to_owned(), color, 11.));
    };
    let guide = (row.property == FOCUS.property)
      .then(|| self.trails.marked_focus(m, &self.preview))
      .flatten();
    let range = guide.as_ref().map(|g| g.display_range).or(track.range);
    let ordinate = |value| crate::timeline::CurveTrack::y(range, value, height);
    let subject = focus::Overlay::project(guide.as_ref(), x, ordinate);
    let strips = &track.strips;
    let mut curves = Vec::new();
    let mut marks = Vec::new();
    let mut last_marks = Vec::<Marker>::new();
    let mut labels = Vec::new();
    let project = m.sequence_project();
    let selected = m.timeline_cut();
    let start = strips.partition_point(|s| cuts[s.index].span.end().is_ok_and(|t| x(t) < 0.));
    for strip in &strips[start..] {
      let cut = &cuts[strip.index];
      let left = x(cut.span.start);
      if left >= layout.width {
        break;
      }
      let w = layout.scaled() * (cut.span.duration.as_seconds() / total) as f32;
      let origin = left.max(0.);
      let shown = (left + w).min(layout.width) - origin;
      if shown < 1. {
        continue;
      }
      let selected = selected.is_some_and(|c| c.placement == cut.placement);
      let label = project
        .get(&cut.shot)
        .map_or_else(|_| cut.shot.as_str(), |e| e.name.as_str());
      let color = if selected { row.tint } else { row.inactive };
      lane = lane.child(
        div()
          .absolute()
          .top_0()
          .left(px(origin))
          .w(px((shown - 2.).max(1.)))
          .h(px(height))
          .rounded(px(3.))
          .bg(rgb(if selected { row.selected } else { row.base })),
      );
      let place = |at: Time| left + w * (at.as_seconds() / cut.span.duration.as_seconds()) as f32;
      let samples = &strip.curve.points;
      // Keep a neighbor outside each edge to continue the line into view.
      let a = samples
        .partition_point(|p| place(p.at) < 0.)
        .saturating_sub(1);
      let b = (samples.partition_point(|p| place(p.at) <= layout.width) + 1).min(samples.len());
      let points = samples[a..b]
        .iter()
        .map(|p| (place(p.at), ordinate(p.value)))
        .collect::<Vec<_>>();
      let keys = &strip.curve.keys;
      let mut this_marks = Vec::new();
      let pad = (w * 0.5).min(4.);
      for key in layout.key_targets(m, cut, selected, keys, |at| at) {
        let first = key.first;
        let at = key.at;
        let Some(value) = strip.curve.key_value(keys[key.index]) else {
          continue;
        };
        let anchor = strip.curve.key_value(keys[first]).unwrap_or(value);
        let y = ordinate(anchor);
        let mut center = key.x;
        // Only move a colliding hit target horizontally. Both cameras
        // keep the same vertical scale through a dissolve.
        let near = last_marks.partition_point(|p| p.x < center - 7.);
        if let Some(other) = last_marks[near..]
          .iter()
          .take_while(|p| p.x < center + 7.)
          .find(|p| (p.y - y).abs() < 7.)
        {
          center = (other.x + 7.)
            .min(left + w - pad)
            .min(layout.width - 4.)
            .max(4.);
        }
        this_marks.push(Marker {
          x: center,
          y,
          value: (key.count == 1).then_some(value),
        });
        let value = row.format(value);
        let name = row.name;
        let end = if keys[key.index] == cut.span.duration {
          "End key · Last frame "
        } else {
          ""
        };
        let title = if key.count > 1 {
          format!(
            "{} {name} keys · Show {} of {} · {value} · {end}{}",
            key.count,
            key.index - first + 1,
            key.count,
            elapsed(at)
          )
        } else {
          format!(
            "{name} key {} · {} · {value} · {end}{}",
            first + 1,
            label,
            elapsed(at)
          )
        };
        let mark = timeline::key_button(
          format!("{}-{}-{first}", row.lane, cut.placement),
          title,
          &cut.placement,
          at,
          KEYS.into(),
          cx,
        )
        .child(diamond(color, key.count > 1));
        let hit = div()
          .absolute()
          .top(px(y - 4.5))
          .left(px(center - 4.5))
          .size(px(9.))
          .child(mark);
        let test_key = if row.property.is_none() { 1 } else { 0 };
        marks.push(if selected && first == test_key {
          self.trace_control(row.key, hit)
        } else {
          hit
        });
      }
      if selected && layout.view.zoom > 1. && !self.transport.playing() {
        // A label must fit inside this placement's non-overlapping part.
        let start = strip
          .index
          .checked_sub(1)
          .and_then(|i| cuts[i].span.end().ok())
          .map_or(origin, |at| origin.max(x(at)));
        let right = origin + shown;
        let end = cuts
          .get(strip.index + 1)
          .map_or(right, |next| right.min(x(next.span.start)));
        labels = Labels {
          points: &points,
          subject: &subject.points,
          cues: &subject.stops,
          keys: &this_marks,
          visible: start..end,
          height,
          playhead: x(m.at),
        }
        .draw(row);
      }
      curves.push((selected, color, points));
      last_marks = this_marks;
    }
    // Paint all backgrounds first so the incoming shot never hides the
    // outgoing lens. Draw each placement separately, including hard cuts.
    let normal = track
      .range
      .filter(|[lo, hi]| row.property.is_none() && *lo < 1. && *hi > 1.)
      .map(|_| ordinate(1.));
    let stops = guide
      .as_ref()
      .map(|g| self.focus_stops(g, &subject, height, cx))
      .unwrap_or_default();
    let lines = canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        let pos = |x, y| bounds.origin + point(px(x), px(y));
        if let Some(y) = normal {
          window.paint_quad(fill(
            Bounds::new(pos(0., y), size(bounds.size.width, px(1.))),
            rgba(0xffffff30),
          ));
        }
        for active in [false, true] {
          for (selected, color, points) in &curves {
            if *selected != active || points.len() < 2 {
              continue;
            }
            let mut stroke = PathBuilder::stroke(px(if active { 1.8 } else { 1.4 }));
            let (x, y) = points[0];
            stroke.move_to(pos(x, y));
            for &(x, y) in &points[1..] {
              stroke.line_to(pos(x, y));
            }
            if let Ok(path) = stroke.build() {
              window.paint_path(path, rgba((*color << 8) | if active { 0xff } else { 0xc0 }));
            }
          }
        }
        subject.paint(bounds, window);
      },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let point = current.and_then(|value| self.curve_point(ordinate(value), row.tint, row.point));
    let marked = guide
      .as_ref()
      .and_then(|g| g.current)
      .and_then(|sample| self.marked_dot(ordinate(sample.eye_distance)));
    lane = lane
      .child(lines)
      .children(labels)
      .children(point)
      .children(marked)
      .children(stops)
      .children(marks);
    if row.property.is_none() && m.source.is_none() {
      lane = self.guide_marks(lane, x, layout.width, height - 2.);
    }
    self.trace_control(row.lane, lane)
  }
}
