//! Capture visible time targets once on mouse-down. The clock may move
//! under a fixed playhead and A2 may move away from its original samples.
use super::*;
use serde::Serialize;
use std::ops::RangeInclusive;

const RADIUS: f64 = 7.;
const MAX_MS: u64 = 350;

// Declaration order breaks equal-time ties. The playhead wins when an
// edit is deliberately lined up with a parked frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Target {
  Playhead,
  Cut,
  Marker,
  MarkerEnd,
  In,
  Out,
  Hit,
  MusicStart,
  MusicEnd,
  Start,
  End,
  Position,
}

impl Target {
  pub(in crate::review) fn label(self) -> &'static str {
    match self {
      Self::Playhead => "Playhead",
      Self::Cut => "Cut",
      Self::Marker => "Marker",
      Self::MarkerEnd => "Marker end",
      Self::In => "In",
      Self::Out => "Out",
      Self::Hit => "Hit",
      Self::MusicStart => "A2 in",
      Self::MusicEnd => "A2 out",
      Self::Start => "Start",
      Self::End => "End",
      Self::Position => "",
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(in crate::review) struct Point {
  pub tape_ms: u64,
  pub target: Target,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub number: Option<usize>,
}

#[derive(Default)]
pub(in crate::review) struct Grid {
  points: Vec<Point>,
  pub radius_ms: u64,
}

impl Grid {
  pub(in crate::review) fn new(view: Viewport, width: f32) -> Self {
    let radius = RADIUS * view.span() as f64 / f64::from(width.max(1.));
    Self {
      points: Vec::new(),
      radius_ms: (radius.round() as u64).min(MAX_MS),
    }
  }

  pub(in crate::review) fn add(&mut self, tape_ms: u64, target: Target, number: Option<usize>) {
    self.points.push(Point {
      tape_ms,
      target,
      number,
    });
  }

  fn finish(&mut self, view: Viewport) {
    self.points.retain(|p| view.contains(p.tape_ms));
    self.points.sort_unstable();
    self.points.dedup_by_key(|p| p.tape_ms);
  }

  pub(in crate::review) fn nearest(&self, at: u64, limits: RangeInclusive<u64>) -> Option<Point> {
    let right = self.points.partition_point(|point| point.tape_ms < at);
    self.points[right.saturating_sub(1)..(right + 1).min(self.points.len())]
      .iter()
      .copied()
      .filter(|p| limits.contains(&p.tape_ms) && p.tape_ms.abs_diff(at) <= self.radius_ms)
      .min_by_key(|p| (p.tape_ms.abs_diff(at), p.target, p.tape_ms))
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::review) enum Operation {
  Scrub,
  Mark,
  Music,
}

impl Review {
  pub(in crate::review) fn snapping(&self) -> bool {
    self.preview.is_some() && !self.studio.disable_snapping
  }

  pub(in crate::review) fn snap_grid(&self, view: Viewport, width: f32, op: Operation) -> Grid {
    if !self.snapping() {
      return Grid::default();
    }
    let mut grid = Grid::new(view, width);
    if op != Operation::Scrub {
      grid.add(self.tape_position(), Target::Playhead, None);
    }
    let map = &self.tape.map;
    // Include a shot ending exactly on the left boundary. Its final
    // marker can still end on a visible millisecond.
    let rows = map.visible_entries(view.start().saturating_sub(1), view.end().saturating_add(1));
    for row in rows.clone().filter(|&row| row > 0) {
      grid.add(map.timing().cut_ms(row), Target::Cut, Some(row + 1));
    }
    if !self.studio.tracks.hide_clip_markers && !rows.is_empty() {
      let markers = self.tape.clip_markers();
      // A range may start off screen. Search back to the first visible
      // shot and keep the original Edit Index numbers.
      let start = map.timing().start_ms(rows.start);
      let first = markers.partition_point(|m| m.tape_ms < start);
      for (i, m) in markers
        .iter()
        .enumerate()
        .skip(first)
        .take_while(|(_, m)| m.tape_ms <= view.end())
      {
        if m.tape_ms >= view.start() {
          grid.add(m.tape_ms, Target::Marker, Some(i + 1));
        }
        if let Some(end) = m.tape_end_ms.filter(|&end| view.contains(end)) {
          grid.add(end, Target::MarkerEnd, Some(i + 1));
        }
      }
    }
    if op != Operation::Mark {
      if let Some(mark) = self.visible_mark(source_viewer::Pane::Timeline) {
        let target = match mark.edge {
          marks::Mark::In => Target::In,
          marks::Mark::Out => Target::Out,
        };
        grid.add(mark.at(), target, None);
      }
      if let Some(at) = self.tape.timeline_marks.start {
        grid.add(at, Target::In, None);
      }
      if let Some(at) = self.tape.timeline_marks.end {
        grid.add(at, Target::Out, None);
      }
    }
    if op != Operation::Music {
      self.add_music_snap_points(&mut grid, view, width);
    }
    grid.add(0, Target::Start, None);
    grid.add(view.duration(), Target::End, None);
    grid.finish(view);
    grid
  }

  pub(super) fn snap_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let enabled = self.snapping();
    let action = if enabled { "Disable" } else { "Enable" };
    let tip = format!("{action} timeline snapping    ⌥N\nHold ⌥ while dragging to move freely");
    let button = icon_button("timeline-snapping", Icon::Magnet, enabled, tip).on_click(
      cx.listener(move |v, _, w, cx| {
        v.studio.disable_snapping = enabled;
        v.focus_player(w, cx);
        cx.notify();
      }),
    );
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("timeline-snapping"));
    button
  }

  pub(in crate::review) fn snap_target(&self) -> Option<Point> {
    self
      .preview_drag
      .as_ref()
      .and_then(|d| d.snapped)
      .or_else(|| self.tape.drag.as_ref()?.snapped)
  }

  pub(super) fn snap_guide(&self, width: f32, height: f32) -> Option<Div> {
    let p = self.snap_target()?;
    let view = self.tape.viewport;
    if !view.contains(p.tape_ms) {
      return None;
    }
    let x = view.fraction(p.tape_ms) as f32 * width;
    let number = match (p.target, p.number) {
      (Target::Cut, Some(n)) => format!(" {:02} → {n:02}", n - 1),
      (_, Some(n)) => format!(" {n}"),
      _ => String::new(),
    };
    let text = format!(
      "{}{}   {}",
      p.target.label(),
      number,
      format_time(p.tape_ms)
    );
    Some(waveforms::drag_guide(text, x, width, height, 0xffcd78))
  }

  pub(in crate::review) fn agent_timeline_snap(
    &mut self,
    tape_ms: u64,
    tolerance_ms: Option<u64>,
    seek: bool,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Result<serde_json::Value, String> {
    self.require_sequence_seek()?;
    let viewport = self.projected_viewport();
    if !viewport.contains(tape_ms) {
      return Err("Choose a time within the visible timeline.".into());
    }
    let width = self.timeline_track_width(window.viewport_size().width);
    let mut grid = self.snap_grid(viewport, width, Operation::Scrub);
    if let Some(ms) = tolerance_ms {
      if ms > MAX_MS {
        return Err(format!("Use a tolerance of 0 to {MAX_MS} ms."));
      }
      grid.radius_ms = ms;
    }
    let hit = grid.nearest(tape_ms, 0..=viewport.duration());
    let at = hit.map_or(tape_ms, |p| p.tape_ms);
    if seek {
      self.clear_skim(cx);
      self.seek_tape(at, 0., cx);
    }
    Ok(serde_json::json!({
      "timeline_id":self.current_timeline_id(), "requested_ms":tape_ms,
      "tape_ms":at, "snapping":self.snapping(), "tolerance_ms":grid.radius_ms,
      "snap_target":hit,
    }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn equal_distances_use_edit_priority_then_the_earlier_time() {
    let view = Viewport::fit(10_000);
    let mut g = Grid::new(view, 1000.);
    g.add(950, Target::Hit, Some(1));
    g.add(950, Target::Cut, Some(2));
    g.add(1050, Target::Cut, Some(3));
    g.add(1150, Target::Playhead, None);
    g.finish(view);
    assert_eq!(g.points.len(), 3);
    let closest = |at, limits| g.nearest(at, limits).map(|p| (p.target, p.tape_ms));
    assert_eq!(closest(1000, 0..=2000), Some((Target::Cut, 950)));
    assert_eq!(closest(1100, 0..=2000), Some((Target::Playhead, 1150)));
    assert_eq!(closest(1100, 0..=1149), Some((Target::Cut, 1050)));
    assert_eq!(closest(1100, 1051..=1149), None);
    assert_eq!(closest(880, 0..=2000), Some((Target::Cut, 950)));
    assert_eq!(closest(879, 0..=2000), None);
  }

  #[test]
  fn radius_tracks_view_scale_and_never_reaches_beyond_a_pinned_edge() {
    let mut view = Viewport::fit(600_000);
    assert_eq!(Grid::new(view, 1000.).radius_ms, 350);
    view.window_from(0, 2000);
    view.set_pin(Some(0));
    let mut g = Grid::new(view, 1000.);
    assert_eq!(g.radius_ms, 14);
    assert_eq!(view.end(), 1000);
    g.add(1001, Target::Cut, Some(2));
    g.finish(view);
    assert!(g.nearest(999, 0..=view.duration()).is_none());
    g.add(1000, Target::MarkerEnd, Some(1));
    g.finish(view);
    assert_eq!(g.nearest(999, 0..=view.duration()).unwrap().tape_ms, 1000);
  }
}
