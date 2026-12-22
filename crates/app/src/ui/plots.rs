//! Compare timed sources using a shared local clock and property ranges.
use super::monitor::{Rect, path, pos};
use super::*;
use review_core::{Animation, Channel, Easing, KeyCurve};
use review_render::Point;

// Use the longer take as the common horizontal axis. The scrubber still
// controls working time, so a short reference ends before the right edge.
#[derive(Clone, Copy)]
struct PlotTime {
  extent: f32,
  marker: f32,
}

impl PlotTime {
  fn new(duration: Time, other: Time, at: Time) -> Self {
    let end = duration.max(other).as_seconds();
    Self {
      extent: (duration.as_seconds() / end) as f32,
      marker: (at.as_seconds() / end) as f32,
    }
  }
  fn paint(self, w: &mut Window, bounds: Rect) {
    if self.extent < 1. {
      let start = pos(bounds, [self.extent, 0.]);
      w.paint_quad(fill(
        Bounds::new(
          start,
          size(bounds.size.width * (1. - self.extent), bounds.size.height),
        ),
        rgba(0x33363e65),
      ));
    }
    path(
      w,
      bounds,
      [([self.marker, 0.], [self.marker, 1.])],
      0xffffffdf,
      1.25,
    );
  }
}

pub(super) fn waveform(data: Vec<f32>, color: u32) -> impl IntoElement {
  audio_plot(data, color, None)
}

fn audio_plot(data: Vec<f32>, color: u32, timeline: Option<PlotTime>) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, w, _| {
      if data.is_empty() {
        return;
      }
      let width = f32::from(bounds.size.width) * timeline.map_or(1., |t| t.extent);
      let bars = ((width / 2.6) as usize).clamp(1, data.len());
      let step = width / bars as f32;
      for i in 0..bars {
        let peak = data[i * data.len() / bars..(i + 1) * data.len() / bars]
          .iter()
          .copied()
          .fold(0., f32::max);
        let h = (bounds.size.height * peak.min(1.)).max(px(1.));
        let origin = bounds.origin + point(px(i as f32 * step), (bounds.size.height - h) * 0.5);
        w.paint_quad(fill(
          Bounds::new(origin, size(px((step - 1.).max(1.)), h)),
          rgb(color),
        ));
      }
      if let Some(t) = timeline {
        t.paint(w, bounds);
      }
    },
  )
  .size_full()
}

pub(super) fn channel_color(index: usize) -> u32 {
  const PALETTE: [u32; 10] = [
    MINT, BLUE, AMBER, RED, 0xd4acff, 0xee9faf, 0xc0dd87, 0x60ccff, 0xe7d997, 0xc0c2dc,
  ];
  PALETTE[index % PALETTE.len()]
}

pub(super) fn channel_name(c: &Channel) -> String {
  if let Some(role) = &c.target {
    format!("{role}  ·  {:?}", c.property)
  } else {
    format!("{:?}", c.property)
  }
}

fn same(a: &Channel, b: &Channel) -> bool {
  a.property == b.property && a.target == b.target
}

struct Curve {
  index: usize,
  color: u32,
  points: Vec<Point>,
  keys: Vec<Point>,
}

// Compute ranges per property across both revisions. The working order
// also determines colors for a reference with reordered channels.
fn curves(
  animation: &Animation,
  working: &Animation,
  other: Option<&Animation>,
  extent: f32,
) -> Vec<Curve> {
  let mut extra = working.channels.len();
  animation
    .channels
    .iter()
    .map(|channel| {
      let index = working
        .channels
        .iter()
        .position(|c| same(c, channel))
        .unwrap_or_else(|| {
          extra += 1;
          extra - 1
        });
      let paired = other.and_then(|a| a.channels.iter().find(|c| same(c, channel)));
      let (low, high) = channel
        .keys
        .iter()
        .chain(paired.into_iter().flat_map(|c| &c.keys))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), k| {
          (lo.min(k.value), hi.max(k.value))
        });
      let keys: Vec<Point> = channel
        .keys
        .iter()
        .map(|k| {
          let x = (k.at.as_seconds() / animation.duration.as_seconds()) as f32 * extent;
          let y = if high == low {
            0.5
          } else {
            0.95 - 0.9 * ((k.value - low) / (high - low)) as f32
          };
          [x, y]
        })
        .collect();
      let mut points = Vec::new();
      if let Some(first) = keys.first() {
        points.extend([[0., first[1]], *first]);
      }
      for (index, (pair, key)) in keys.windows(2).zip(&channel.keys).enumerate() {
        let [x, y] = pair[0];
        let [end_x, end_y] = pair[1];
        match key.easing {
          Easing::Linear => (),
          Easing::Hold => points.push([end_x, y]),
          Easing::Smooth | Easing::Monotone => {
            let curve = KeyCurve::at(&channel.keys, index).expect("current channel key");
            for n in 1..24 {
              let u = n as f32 / 24.;
              let v = curve.progress(f64::from(u)) as f32;
              points.push([x + (end_x - x) * u, y + (end_y - y) * v]);
            }
          }
        }
        points.push(pair[1]);
      }
      if let Some(last) = keys.last() {
        points.push([extent, last[1]]);
      }
      Curve {
        index,
        color: channel_color(index),
        points,
        keys,
      }
    })
    .collect()
}

pub(super) fn motion_thumbnail(animation: &Animation) -> impl IntoElement + use<> {
  lines(curves(animation, animation, None, 1.), None)
}

fn motion_tracks(
  working: &Animation,
  earlier: Option<&Animation>,
  reference: bool,
  at: Time,
  scroll: &gpui::ScrollHandle,
) -> Stateful<Div> {
  let (animation, other) = match (earlier, reference) {
    (Some(a), true) => (a, Some(working)),
    _ => (working, earlier),
  };
  let time = PlotTime::new(
    animation.duration,
    other.map_or(Time::ZERO, |a| a.duration),
    at,
  );
  let mut channels = curves(animation, working, other, time.extent);
  let mut tracks = column()
    .size_full()
    .id(if reference { "motion-a" } else { "motion-b" })
    .overflow_y_scroll()
    .track_scroll(scroll);
  // Keep rows aligned even when a property is new, removed or reordered.
  let added = earlier
    .into_iter()
    .flat_map(|a| &a.channels)
    .filter(|c| !working.channels.iter().any(|b| same(b, c)));
  for (index, definition) in working.channels.iter().chain(added).enumerate() {
    let mut lane = column().flex_1().min_h(px(64.)).gap_1().py_1();
    let title = row()
      .flex_none()
      .h(px(16.))
      .gap_2()
      .child(strong(channel_name(definition), channel_color(index), 11.))
      .child(space());
    if let Some(position) = channels.iter().position(|c| c.index == index) {
      let curve = channels.swap_remove(position);
      let value = animation
        .channels
        .iter()
        .find(|c| same(c, definition))
        .filter(|_| at <= animation.duration)
        .and_then(|c| c.sample(at))
        .map_or_else(|| "—".to_string(), |value| format!("{value:.2}"));
      lane = lane.child(title.child(mono(value, TEXT, 11.))).child(
        div()
          .flex_1()
          .min_h_0()
          .child(lines(vec![curve], Some(time))),
      );
    } else {
      lane = lane.child(title.child(txt("No channel", DIM, 11.)));
    }
    tracks = tracks.child(lane);
  }
  tracks
}

fn lines(channels: Vec<Curve>, time: Option<PlotTime>) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |rect, _, w, _| {
      let lines = (1..10).map(|i| {
        let u = i as f32 / 10.;
        ([u, 0.], [u, 1.])
      });
      path(w, rect, lines, 0xb0cef91c, 1.);
      for curve in &channels {
        path(
          w,
          rect,
          curve.points.windows(2).map(|p| (p[0], p[1])),
          (curve.color << 8) | 0xff,
          1.9,
        );
        for key in &curve.keys {
          let center = pos(rect, *key);
          w.paint_quad(fill(
            Bounds::new(center - point(px(2.), px(2.)), size(px(4.), px(4.))),
            rgb(curve.color),
          ));
        }
      }
      if let Some(t) = time {
        t.paint(w, rect);
      }
    },
  )
  .size_full()
}

impl Review {
  pub(super) fn plot(&self, id: &Id, reference: bool) -> Div {
    let m = &self.model;
    let earlier = m.reference.as_ref().map(|r| &r.project);
    if reference && let Some(message) = m.plot_error() {
      return div().px_3().child(txt(message, AMBER, 12.));
    }
    let input = if reference {
      earlier.unwrap_or(&m.project)
    } else {
      &m.project
    };
    let prior_end = earlier
      .and_then(|p| p.duration(id).ok().flatten())
      .unwrap_or_default();
    let duration = if reference { prior_end } else { m.duration() };
    let area = div().flex_1().min_h_0().w_full().p_5();
    let chart = if let Ok(Object::Animation(b)) = m.project.get(id).map(|e| &e.object) {
      let a = earlier.and_then(|project| match &project.get(id).ok()?.object {
        Object::Animation(a) => Some(a),
        _ => None,
      });
      area.px_3().py_1().child(motion_tracks(
        b,
        a,
        reference,
        m.current(),
        &self.graph_scroll,
      ))
    } else {
      let wave = if reference {
        &self.reference_wave
      } else {
        &self.source_wave
      };
      if let Some(error) = &wave.error {
        return div().px_3().child(txt(error.clone(), AMBER, 12.));
      }
      if wave.pending() {
        return div().child(txt("Reading audio…", SOFT, 13.));
      }
      let axis = PlotTime::new(duration, prior_end.max(m.duration()), m.current());
      area.child(audio_plot(wave.data.clone(), BLUE, Some(axis)))
    };
    let name = input
      .get(id)
      .map(|e| e.name.clone())
      .unwrap_or_else(|_| id.to_string());
    column().size_full().items_center().child(chart).child(
      row()
        .flex_none()
        .gap_2()
        .px_2()
        .child(txt(name, SOFT, 12.))
        .when(m.gap(reference) == Some(crate::model::Gap::End), |row| {
          row.child(txt("Ended", SOFT, 11.).flex_none())
        })
        .child(mono(elapsed(duration), DIM, 11.).flex_none()),
    )
  }
}
