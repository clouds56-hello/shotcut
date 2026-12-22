//! A shot camera can be driven by the trimmed input or by shot time.
//! The core resolves both to local cues. The inspector and sequence use
//! the same times and choose the last playable sample for an end key.
use super::*;
use crate::timeline::Layout;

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
    self.apply(Action::Seek { at }, w, cx);
    if let Some(placement) = placement
      && self.model.overlap().is_some()
    {
      self.apply(Action::InspectTransition { placement }, w, cx);
    }
    let inspector = self.detail_scroll();
    if section.as_ref() == KEYS {
      inspector.camera_details.set(Some(true));
    }
    inspector.reveal_section(section);
  }

  pub(super) fn camera_panel(&self, body: Div) -> Div {
    self.detail_scroll().section(KEYS.into(), body)
  }

  pub(super) fn camera_disclosure(&self, expanded: bool, cx: &mut Context<Self>) -> Div {
    let title = if expanded {
      "Collapse camera settings"
    } else {
      "Show camera settings"
    };
    let control = clickable("camera-details", title)
      .h(px(27.))
      .rounded(px(4.))
      .gap(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Camera.draw(SOFT, 15.))
      .child(strong("Camera", TEXT, 12.))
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
    let m = &self.model;
    let Ok(shot) = m.project.shot(owner) else {
      return div();
    };
    let keys = m.camera_track.keys(&m.project, owner);
    let mut buttons = row().flex_none().gap(px(1.));
    if keys.is_empty() {
      return buttons;
    }
    let current = keys.partition_point(|t| *t <= local);
    let next = |forward: bool| {
      let i = if forward {
        current
      } else {
        keys.partition_point(|t| *t < local).checked_sub(1)?
      };
      let at = *keys.get(i)?;
      let target = m.key_position(owner, at, at == shot.duration)?;
      ((forward && target.0 > m.current()) || (!forward && target.0 < m.current()))
        .then_some(target)
    };
    let terminal =
      keys.last() == Some(&shot.duration) && next(true).is_none() && current + 1 == keys.len();
    let n = current + usize::from(terminal);
    buttons = buttons.child(mono(format!("{n}/{}", keys.len()), MINT, 10.5).ml(px(5.)));
    for (forward, step, direction, tag) in [
      (false, Icon::StepBack, "Previous", "prev-camera-key"),
      (true, Icon::StepForward, "Next", "next-camera-key"),
    ] {
      let target = next(forward);
      let title = match &target {
        Some((at, _)) => format!("{direction} camera key · {}", elapsed(*at)),
        None => format!("{direction} camera key outside this view"),
      };
      let button = icon(tag, step, title, false).size(px(21.));
      let button = if let Some((at, placement)) = target {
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

  pub(super) fn camera_lane(&self, layout: Layout, height: f32, cx: &mut Context<Self>) -> Div {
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
    let strips = &m.camera_track.strips;
    let project = m.sequence_project();
    let selected = if m.reference_only() {
      m.sequence
        .as_ref()
        .and_then(|id| project.cut_at(id, m.at).ok())
    } else {
      m.inspected_cut()
    };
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
      let y = height * (0.5 + 0.22 * f32::from(strip.shift));
      let color = if selected { MINT } else { 0x73ada6 };
      let h = if strip.shift == 0 {
        height
      } else {
        height * 0.52
      };
      lane = lane.child(
        div()
          .absolute()
          .top(px(y - h * 0.5))
          .left(px(origin))
          .w(px((shown - 2.).max(1.)))
          .h(px(h))
          .rounded(px(3.))
          .bg(rgb(if selected { SELECTED } else { 0x1e3133 })),
      );
      let place = |at: Time| left + w * (at.as_seconds() / cut.span.duration.as_seconds()) as f32;
      let keys = &strip.keys;
      let from = place(keys[0]).max(0.);
      let to = place(keys[keys.len() - 1]).min(layout.width);
      if to > from {
        lane = lane.child(
          div()
            .absolute()
            .top(px(y - 0.5))
            .left(px(from))
            .w(px(to - from))
            .h(px(1.))
            .bg(rgba((color << 8) | 0x88)),
        );
      }
      // Group dense keys at screen resolution. Zoom reveals individual
      // diamonds. Arrow controls still reach every authored time.
      let mut first = keys.partition_point(|&t| place(t) < -0.01);
      let pad = (w * 0.5).min(4.);
      while first < keys.len() {
        let x = place(keys[first]);
        if x > layout.width + 0.01 {
          break;
        }
        let end = first + keys[first..].partition_point(|&t| place(t) < x + 7.);
        let group = &keys[first..end];
        let index = if selected && group.len() > 1 {
          group.partition_point(|&t| m.camera_position(cut, t) <= m.at) % group.len()
        } else {
          0
        };
        let local = group[index];
        let at = m.camera_position(cut, local);
        let center = (left + pad)
          .max(x)
          .min(left + w - pad)
          .clamp(4., (layout.width - 4.).max(4.));
        let title = if group.len() > 1 {
          format!(
            "{} camera keys · Show {} of {} · {}",
            group.len(),
            index + 1,
            group.len(),
            elapsed(at)
          )
        } else {
          format!("Camera key {} · {} · {}", first + 1, label, elapsed(at))
        };
        let placement = cut.placement.clone();
        let mark = clickable(
          SharedString::from(format!("camera-{placement}-{first}")),
          title,
        )
        .size(px(9.))
        .rounded(px(3.))
        .hover(|el| el.bg(rgb(HOVER)))
        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
        .on_click(cx.listener(move |v, _, win, c| {
          if v.model.source.is_some() {
            v.apply(
              Action::SelectSource {
                id: None,
                layer: None,
                at: None,
              },
              win,
              c,
            );
          }
          v.seek_key(at, Some(placement.clone()), KEYS.into(), win, c);
        }))
        .child(diamond(color, group.len() > 1));
        let hit = div()
          .absolute()
          .top(px(y - 4.5))
          .left(px(center - 4.5))
          .size(px(9.))
          .child(mark);
        lane = lane.child(if selected && first == 1 {
          self.trace_control("timeline-camera-key", hit)
        } else {
          hit
        });
        first = end;
      }
    }
    if m.source.is_none() {
      lane = self.guide_marks(lane, x, layout.width, height - 2.);
    }
    self.trace_control("timeline-camera", lane)
  }
}
