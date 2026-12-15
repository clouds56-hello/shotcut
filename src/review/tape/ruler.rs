//! Major labels and minor ticks are counted in output frames at every scale.
use super::*;
use crate::render::{
  FPS,
  clock::{frame_at, frame_start},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Spacing {
  major: u64,
  minor: u64,
}

impl Spacing {
  fn new(span: u64, width: f32) -> Self {
    let frames_per_pixel = span as f64 * FPS as f64 / (1000. * f64::from(width.max(1.)));
    let minimum = (frames_per_pixel * 76.).ceil() as u64;
    // Subsecond labels divide the output second evenly. Keep every frame
    // visible until the minor ticks would be too close to pick apart.
    if let Some(major) = (1..=FPS).find(|n| *n >= minimum && FPS.is_multiple_of(*n)) {
      let minor = (1..=major)
        .find(|n| major.is_multiple_of(*n) && *n as f64 >= frames_per_pixel * 6.)
        .unwrap_or(major);
      return Self { major, minor };
    }
    let mut unit = FPS;
    loop {
      for multiplier in [2, 5, 10] {
        let major = unit.saturating_mul(multiplier);
        if major >= minimum {
          return Self {
            major,
            minor: major / 5,
          };
        }
      }
      unit = unit.saturating_mul(10);
    }
  }

  fn ticks(self, view: Viewport) -> impl Iterator<Item = (u64, bool)> {
    let first = frame_at(view.start()).div_ceil(self.minor);
    let last = frame_at(view.end()) / self.minor;
    (first..=last).filter_map(move |i| {
      let frame = i * self.minor;
      let t = frame_start(frame);
      view
        .contains(t)
        .then_some((t, frame.is_multiple_of(self.major)))
    })
  }

  fn label(self, t: u64) -> String {
    if self.major < FPS || self.minor == 1 {
      short_clock(t)
    } else {
      format!("{:02}:{:02}", t / 60_000, (t / 1000) % 60)
    }
  }
}

fn short_clock(t: u64) -> String {
  let clock = playhead::format(t);
  clock.strip_prefix("00:").unwrap_or(&clock).to_string()
}

fn label_width(label: &str) -> f32 {
  label.len() as f32 * 6.1
}

fn caption(text: String, left: f32, color: u32) -> Div {
  timecode(text)
    .absolute()
    .left(px(left))
    .bottom(px(3.))
    .text_size(px(10.))
    .text_color(rgb(color))
    .w(px(76.))
}

pub(super) fn ruler(
  view: Viewport,
  width: f32,
  position: u64,
  hover: Option<u64>,
  marks: Option<&selection::RulerMarks>,
) -> Div {
  let spacing = Spacing::new(view.span(), width);
  let pixel = |t| (view.fraction(t) as f32 * width).round();
  let head = view.contains(position).then(|| pixel(position));
  let pointer = hover.map(pixel);
  let clock = short_clock(position);
  let length = label_width(&clock);
  let clear = |left: f32, right: f32| {
    left >= 0.
      && right <= width
      && pointer.is_none_or(|p| p <= left - 2. || p >= right + 2.)
      && marks.is_none_or(|m| m.clear(left, right))
  };
  // Keep the readout on the side with space and reserve the cap's width.
  // Hide colliding labels while retaining the ticks beneath them.
  let readout = head
    .filter(|_| spacing.minor == 1 || view.pinned())
    .and_then(|x| {
      [x + 9., x - length - 9.]
        .into_iter()
        .find(|&start| clear(start, start + length))
    });
  let reserved = head.map(|x| {
    let left = readout.map_or(x - 6., |start| start.min(x - 6.));
    let right = readout.map_or(x + 6., |start| (start + length).max(x + 6.));
    left - 3. ..right + 3.
  });
  div()
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(px(lanes::RULER))
    .bg(rgb(0x16191d))
    .overflow_hidden()
    .children(spacing.ticks(view).map(|(t, big)| {
      let x = pixel(t);
      div()
        .absolute()
        .left(px(x))
        .bottom_0()
        .h(px(if big { 8. } else { 4. }))
        .w(px(1.))
        .bg(rgb(if big { MUTED } else { 0x484f58 }))
        .when(big, |tick| {
          let label = spacing.label(t);
          let left = x + 7.;
          let end = left + label_width(&label);
          let clear = clear(left, end)
            && reserved
              .as_ref()
              .is_none_or(|r| r.end <= left || r.start >= end);
          tick.when(clear, |tick| tick.child(caption(label, 7., MUTED)))
        })
    }))
    .when_some(readout, |row, x| row.child(caption(clock, x, 0xff8c83)))
}

impl Viewport {
  // A click intended for a painted tick can differ by half a pixel.
  // Round to the closest displayed frame, clamping the final exclusive edge.
  pub(super) fn ruler_time(self, ms: u64) -> u64 {
    let frame = frame_at(ms);
    let before = frame_start(frame);
    let after = frame_start(frame + 1);
    let nearest = if ms - before <= after - ms {
      before
    } else {
      after
    };
    nearest.min(frame_start(frame_at(self.duration().saturating_sub(1))))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fine_ruler_labels_and_pointer_positions_share_the_viewer_clock() {
    let mut view = Viewport::fit(60_767);
    view.zoom(100., 0.);
    view.set_pin(Some(16_333));
    let space = Spacing::new(view.span(), 1100.);
    assert_eq!(space, Spacing { major: 3, minor: 1 });
    let ticks = space.ticks(view).collect::<Vec<_>>();
    assert_eq!(ticks.len(), 31);
    assert!(ticks.contains(&(16_333, false)));
    assert!(ticks.contains(&(16_300, true)));
    assert_eq!(space.label(16_300), "00:16:09");
    for (ms, _) in ticks {
      let x = (view.fraction(ms) * 1100.).round();
      assert_eq!(view.ruler_time(view.time(x / 1100.)), ms);
    }
    assert_eq!(view.ruler_time(0), 0);
    assert_eq!(view.ruler_time(60_767), 60_766);
    assert_eq!(Viewport::fit(1000).ruler_time(1000), 966);
  }

  #[test]
  fn coarse_ticks_are_bounded_and_aligned_to_the_sequence() {
    let mut v = Viewport::fit(60_000);
    let spacing = Spacing::new(v.span(), 1100.);
    assert_eq!(
      spacing,
      Spacing {
        major: 150,
        minor: 30
      }
    );
    assert_eq!(spacing.label(5000), "00:05");
    assert!(
      spacing
        .ticks(v)
        .eq((0..=60).map(|s| (s * 1000, s % 5 == 0)))
    );
    v.set_pin(Some(0));
    assert_eq!(spacing.ticks(v).count(), 31);
    for duration in [0, 1, 500, 7_899, 3_600_000, u64::MAX] {
      let v = Viewport::fit(duration);
      for width in [1., 650., 5120.] {
        let ticks = Spacing::new(duration, width).ticks(v).count();
        assert!(ticks <= (width / 6.) as usize + 2);
      }
    }
  }
}
