//! Seek, snap and hover on the shared shot ruler. Keep drag bounds
//! fixed until release even when a seek changes the displayed shot.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, rgba};
use std::{cell::Cell, rc::Rc};

pub(super) struct Scrub {
  span: Range<u64>,
  keys: Vec<u64>,
  rect: Bounds<Pixels>,
  resume: f32,
  last: u64,
}

fn timestamp(span: &Range<u64>, x: Pixels, r: Bounds<Pixels>) -> u64 {
  let f = ((x - r.left()) / r.size.width.max(px(1.))).clamp(0., 1.);
  (span.start + ((span.end - span.start) as f64 * f64::from(f)).round() as u64).min(span.end - 1)
}

pub(super) struct KeyBand {
  top: f32,
  bottom: f32,
  keys: Vec<u64>,
}

impl KeyBand {
  pub(super) fn new(top: f32, height: f32, times: &[(u64, bool)], span: &Range<u64>) -> Self {
    let mut keys: Vec<_> = times
      .iter()
      .map(|&(ms, _)| ms)
      .filter(|ms| span.contains(ms))
      .collect();
    keys.sort_unstable();
    keys.dedup();
    Self {
      top,
      bottom: top + height,
      keys,
    }
  }
}

// Only the diamonds attract the pointer. The ruler, thumbnails and audio
// remain continuous, even immediately above or below a key.
fn keyed_timestamp(d: &Scrub, x: Pixels) -> u64 {
  snap(&d.span, d.rect, &d.keys, x)
}

fn snap(span: &Range<u64>, rect: Bounds<Pixels>, keys: &[u64], x: Pixels) -> u64 {
  let raw = timestamp(span, x, rect);
  let i = keys.partition_point(|&t| t < raw);
  let distance = |t: &u64| {
    let f = (t - span.start) as f32 / (span.end - span.start) as f32;
    f32::from(rect.left() + rect.size.width * f - x).abs()
  };
  keys[i.saturating_sub(1)..(i + 1).min(keys.len())]
    .iter()
    .copied()
    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    .filter(|t| distance(t) <= 6.)
    .unwrap_or(raw)
}

impl Review {
  fn shot_seek(&mut self, x: Pixels, release: bool, cx: &mut Context<Self>) {
    let Some(mut d) = self.tape.shot_navigation.scrub.take() else {
      return;
    };
    let at = keyed_timestamp(&d, x);
    let resume = if release { d.resume } else { 0. };
    let changed = at != d.last || resume != 0.;
    d.last = at;
    if changed {
      self.seek_tape(at, resume, cx);
    }
    // A seek resets the native clip, including abandoned gestures. Keep
    // this drag anchored to its original interval until the pointer is up.
    if !release {
      self.tape.shot_navigation.scrub = Some(d);
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub(super) fn seek_surface(
    &self,
    span: Range<u64>,
    bands: Vec<KeyBand>,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let rect = Rc::new(Cell::new(None));
    let measured = rect.clone();
    let hover_bounds = rect.clone();
    let hover_span = span.clone();
    let bands = Rc::new(bands);
    let hover_bands = bands.clone();
    let up = |v: &mut Self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
      v.shot_seek(e.position.x, true, cx)
    };
    let strip = div()
      .id("shot-scrub")
      .absolute()
      .inset_0()
      .cursor_pointer()
      .occlude()
      .aria_label("Seek on the shot timeline")
      .child(
        canvas(
          move |bounds, _, _| measured.set(Some(bounds)),
          |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full(),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          if let Some(rect) = rect.get()
            && v.require_sequence_seek().is_ok()
          {
            v.focus_player(w, cx);
            v.clear_skim(cx);
            v.tape.hover = None;
            v.tape.shot_navigation.browse = None;
            let y = f32::from(e.position.y - rect.top());
            let keys = bands
              .iter()
              .find(|b| (b.top..b.bottom).contains(&y))
              .map(|b| b.keys.clone())
              .unwrap_or_default();
            v.tape.shot_navigation.scrub = Some(Scrub {
              span: span.clone(),
              keys,
              rect,
              resume: v.transport_rate(),
              last: u64::MAX,
            });
            v.shot_seek(e.position.x, false, cx);
          }
        }),
      )
      .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          v.shot_seek(e.position.x, false, cx);
        } else if e.pressed_button.is_none()
          && let Some(rect) = hover_bounds.get()
        {
          let y = f32::from(e.position.y - rect.top());
          let keys = hover_bands
            .iter()
            .find(|b| (b.top..b.bottom).contains(&y))
            .map_or(&[][..], |b| b.keys.as_slice());
          let at = snap(&hover_span, rect, keys, e.position.x);
          let next = Some(Hover::Time(at));
          if v.tape.hover != next {
            v.tape.hover = next;
            cx.notify();
          }
        }
      }))
      .on_hover(cx.listener(|v, inside: &bool, _, cx| {
        if !inside && v.tape.hover.take().is_some() {
          cx.notify();
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(up))
      .on_mouse_up_out(MouseButton::Left, cx.listener(up));
    #[cfg(feature = "visual-tests")]
    let strip = strip.child(self.measure_monitor("shot-scrub"));
    strip
  }

  pub(super) fn shot_hover(&self, span: &Range<u64>, width: f32, local: bool) -> Option<Div> {
    let Hover::Time(at) = self.tape.hover? else {
      return None;
    };
    if !span.contains(&at) || self.tape.scrubbing_shot() || self.transport_rate() != 0. {
      return None;
    }
    let (row, _) = self.tape.timing().at(at)?;
    let outline = self.program_outline();
    let shot = outline.shots.get(row)?;
    let x = width * (at - span.start) as f32 / (span.end - span.start) as f32;
    let w = width.min(if local { 306. } else { 275. });
    let left = if x + 7. + w <= width {
      x + 7.
    } else {
      (x - w - 7.).max(0.)
    };
    let text = if local {
      format!(
        "Shot {}   ·   Sequence {}",
        playhead::format(at - span.start),
        playhead::format(at)
      )
    } else {
      format!(
        "{:02}    {}    {}",
        shot.number,
        playhead::format(at),
        shot.title
      )
    };
    Some(
      div()
        .absolute()
        .inset_0()
        .child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(x))
            .w(px(1.))
            .bg(rgba(0xb9f3f4dd)),
        )
        .child(
          div()
            .absolute()
            .left(px(left))
            .top(px(1.))
            .h(px(lanes::RULER - 2.))
            .max_w(px(w))
            .flex()
            .items_center()
            .px(px(6.))
            .rounded(px(3.))
            .bg(rgb(0x12383b))
            .child(
              div()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(0xc8f8f9))
                .text_size(px(11.))
                .child(text),
            ),
        ),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::point;

  #[test]
  fn clicks_near_a_key_take_the_exact_sample_inside_the_current_shot() {
    let span = 320..920;
    let band = KeyBand::new(
      70.,
      19.,
      &[
        (610, true),
        (919, true),
        (610, false),
        (920, true),
        (319, true),
        (333, false),
      ],
      &span,
    );
    assert_eq!(band.keys, [333, 610, 919]);
    let mut scrub = Scrub {
      span,
      keys: band.keys,
      rect: Bounds {
        origin: point(px(60.), px(0.)),
        size: gpui::size(px(600.), px(40.)),
      },
      resume: 0.,
      last: u64::MAX,
    };
    assert_eq!(keyed_timestamp(&scrub, px(354.)), 610);
    assert_eq!(keyed_timestamp(&scrub, px(360.)), 620);
    assert_eq!(keyed_timestamp(&scrub, px(670.)), 919);
    scrub.keys.clear();
    assert_eq!(keyed_timestamp(&scrub, px(354.)), 614);
  }

  #[test]
  fn seek_on_a_short_shot_never_falls_onto_its_neighbor() {
    let r = Bounds {
      origin: point(px(60.), px(0.)),
      size: gpui::size(px(600.), px(40.)),
    };
    assert_eq!(timestamp(&(978..1012), px(-10.), r), 978);
    assert_eq!(timestamp(&(978..1012), px(360.), r), 995);
    assert_eq!(timestamp(&(978..1012), px(660.), r), 1011);
    assert_eq!(timestamp(&(978..1012), px(830.), r), 1011);
    assert_eq!(timestamp(&(88..89), px(148.), r), 88);
  }
}
