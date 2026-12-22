//! Inspect the input rate and exact retiming beats on both sides of a join.
use super::*;

impl Review {
  pub(super) fn speed_tracks(&self, height: f32, rate: Option<f32>, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let duration = m.total().as_seconds();
    let layout = self.layout;
    let left = f64::from(layout.view.start) * duration;
    let mut rows = column().w_full().flex_none().gap(px(2.));
    let cuts = m.picture_cuts();
    let project = m.sequence_project();
    let selected = m.timeline_cut();
    let speed = &m.speed_track;
    for lane in &speed.rows {
      let mut track = div()
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .bg(rgb(0x201e1c))
        .rounded(px(4.))
        .overflow_hidden();
      let first = lane.partition_point(|s| {
        cuts[s.index]
          .span
          .end()
          .is_ok_and(|t| t.as_seconds() <= left)
      });
      let mut targets = Vec::new();
      let mut marker = None;
      for strip in &lane[first..] {
        let cut = &cuts[strip.index];
        let x = layout.x((cut.span.start.as_seconds() / duration) as f32);
        if x >= layout.width {
          break;
        }
        let width = layout.scaled() * (cut.span.duration.as_seconds() / duration) as f32;
        if width < 1. {
          continue;
        }
        let active = selected.is_some_and(|s| s.placement == cut.placement);
        let color = if active { AMBER } else { 0xc79770 };
        if active && let Some(rate) = rate {
          marker = self.curve_point(
            retime::rate_y(rate, speed.peak) * height,
            AMBER,
            "speed-point",
          );
        }
        // Leave a gap in the background at the cut. The curve itself
        // needs its full width to align the speed keys with the ruler.
        let bg = div()
          .absolute()
          .top_0()
          .left_0()
          .w(px((width - 2.).max(1.)))
          .h_full()
          .bg(rgb(if active { 0x503b2c } else { 0x342a25 }));
        track = track.child(
          div()
            .absolute()
            .left(px(x))
            .w(px(width))
            .h_full()
            .overflow_hidden()
            .child(bg)
            .child(retime::graph(strip.curve.clone(), speed.peak, None, color)),
        );
        let Ok(shot) = project.shot(&cut.shot) else {
          continue;
        };
        let keys = &shot.time_map.0;
        let name = project
          .get(&cut.shot)
          .map_or_else(|_| cut.shot.as_str(), |entry| entry.name.as_str());
        for target in layout.key_targets(m, cut, active, keys, |k| k.at) {
          let first = target.first;
          let rate = if let Some(interval) = strip.curve.arcs.get(first) {
            interval[0][1]
          } else if let Some(interval) = strip.curve.arcs.last() {
            interval[2][1]
          } else {
            continue;
          };
          let at = target.at;
          let Ok(clock) = shot.timing(keys[target.index].at) else {
            continue;
          };
          let value = retime::label(clock);
          let detail = if target.count > 1 {
            format!(
              "{} speed keys · Show {} of {}",
              target.count,
              target.index - first + 1,
              target.count
            )
          } else {
            format!("Speed key {} · {name}", first + 1)
          };
          let end = if target.index + 1 == keys.len() {
            "End key · Last frame "
          } else {
            ""
          };
          let title = format!("{detail} · {value} · {end}{}", elapsed(at));
          let shape = if target.count > 1 {
            div()
              .size(px(6.))
              .border_1()
              .border_color(rgb(color))
              .bg(rgb(DARK))
          } else {
            div().size(px(4.)).bg(rgb(color))
          };
          let key = key_button(
            format!("speed-{}-{first}", cut.placement),
            title,
            &cut.placement,
            at,
            retime::section(&cut.shot, None),
            cx,
          )
          .justify_center()
          .child(shape);
          let y = retime::rate_y(rate, speed.peak) * height;
          let hit = div()
            .absolute()
            .top(px(y - 4.5))
            .left(px(target.x - 4.5))
            .size(px(9.))
            .child(key);
          targets.push(if active && first == 0 {
            self.trace_control("timeline-speed-start", hit)
          } else if active && first + target.count == keys.len() {
            self.trace_control("timeline-speed-end", hit)
          } else if active && first == 1 {
            self.trace_control("timeline-speed-key", hit)
          } else {
            hit
          });
        }
      }
      // A hold sits close to the bottom of the row. Keep the ring
      // outside the curve clip while clipping key targets to their row.
      rows = rows.child(
        div()
          .relative()
          .w_full()
          .flex_none()
          .h(px(height))
          .child(track.children(targets))
          .children(marker),
      );
    }
    self.trace_control("timeline-speed", rows)
  }
}
