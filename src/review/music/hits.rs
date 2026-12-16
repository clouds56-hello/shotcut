use super::*;
use gpui::{fill, point};
use std::ops::Range;

fn marker_range(times: &[u64], range: &Range<u64>, width: f32) -> Range<usize> {
  let start = times.partition_point(|&ms| ms < range.start);
  let end = times.partition_point(|&ms| ms < range.end);
  if width < (end - start) as f32 * 6. {
    return 0..0;
  }
  start..end
}

struct Undo {
  join_ms: u64,
  previous_start: i64,
}

pub(super) struct Hits {
  pub(super) times: Arc<[u64]>,
  undo: Option<Undo>,
  pub visible: bool,
}

impl Hits {
  pub fn new(times: impl Into<Arc<[u64]>>) -> Self {
    Self {
      times: times.into(),
      undo: None,
      visible: true,
    }
  }

  pub fn clear_undo(&mut self) {
    self.undo = None;
  }

  // Positive means the picture cuts late, so delay the music to match.
  pub(super) fn offset(&self, placement: Placement, join: u64, duration: u64) -> Option<i64> {
    let source = placement.source_at(join)?;
    let at = self.times.partition_point(|&time| time < source);
    let closest = self.times[at.saturating_sub(1)..(at + 1).min(self.times.len())]
      .iter()
      .copied()
      .filter(|&time| {
        placement.retained().contains(&time)
          && time
            .checked_add_signed(placement.start_ms)
            .is_some_and(|pos| pos < duration)
      })
      .min_by_key(|&time| time.abs_diff(source))?;
    let delta = i128::from(source) - i128::from(closest);
    (closest.abs_diff(source) <= MAX_DISTANCE_MS).then_some(delta as i64)
  }

  pub(super) fn can_restore(&self, join: u64) -> bool {
    self.undo.as_ref().is_some_and(|undo| undo.join_ms == join)
  }

  pub(super) fn align(&mut self, placement: &mut Placement, join: u64, duration: u64) {
    if self.can_restore(join) {
      if let Some(undo) = self.undo.take() {
        placement.move_to(undo.previous_start, duration);
      }
    } else if let Some(delta) = self.offset(*placement, join, duration)
      && delta != 0
    {
      self.undo = Some(Undo {
        join_ms: join,
        previous_start: placement.start_ms,
      });
      placement.move_to(placement.start_ms.saturating_add(delta), duration);
    }
  }

  pub(super) fn visible_hit(
    &self,
    range: &Range<u64>,
    width: f32,
    at: u64,
  ) -> Option<(usize, u64)> {
    if !self.visible {
      return None;
    }
    let visible = marker_range(&self.times, range, width);
    let times = &self.times[visible.clone()];
    let next = times.partition_point(|&ms| ms < at);
    (next.saturating_sub(1)..(next + 1).min(times.len()))
      .map(|i| (visible.start + i + 1, times[i]))
      .min_by_key(|&(_, ms)| ms.abs_diff(at))
  }

  pub fn markers(&self, range: Range<u64>) -> impl IntoElement {
    let times = self.times.clone();
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        let width = f32::from(bounds.size.width);
        let visible = marker_range(&times, &range, width);
        // Hide crowded markers on the overview until the user zooms in.
        if visible.is_empty() {
          return;
        }
        let scale = width / (range.end - range.start) as f32;
        for &time in &times[visible] {
          let x = bounds.left() + px(((time - range.start) as f32 * scale).round());
          for (row, half) in [3., 2., 1., 0.].into_iter().enumerate() {
            let y = bounds.top() + px(row as f32);
            window.paint_quad(fill(
              Bounds::from_corners(point(x - px(half), y), point(x + px(half + 1.), y + px(1.))),
              rgb(GOLD),
            ));
          }
          window.paint_quad(fill(
            Bounds::from_corners(
              point(x, bounds.top() + px(4.)),
              point(x + px(1.), bounds.bottom()),
            ),
            gpui::rgba(0xffcd7888),
          ));
        }
      },
    )
    .absolute()
    .size_full()
  }
}

impl Review {
  pub(in crate::review) fn add_music_snap_points(
    &self,
    grid: &mut tape::snap::Grid,
    view: crate::review::viewport::Viewport,
    width: f32,
  ) {
    use tape::snap::Target;
    let Some(track) = self.music.track.as_ref() else {
      return;
    };
    let placement = track.placement;
    if self.waveforms.hidden {
      return;
    }
    if let Some(region) = placement.region(view.duration()) {
      grid.add(region.tape_in_ms, Target::MusicStart, None);
      grid.add(region.tape_out_ms, Target::MusicEnd, None);
    }
    if !track.hits.visible {
      return;
    }
    let Some(part) = placement.slice(view.start()..view.end()) else {
      return;
    };
    let pixels = width * (part.source.end - part.source.start) as f32 / view.span() as f32;
    for i in marker_range(&track.hits.times, &part.source, pixels) {
      let ms = part.tape.start + (track.hits.times[i] - part.source.start);
      grid.add(ms, Target::Hit, Some(i + 1));
    }
  }

  pub(in crate::review) fn hits_key(
    &mut self,
    align: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let join = self.comparison_join();
    let duration = self.tape_duration();
    let before = self.music.history_settings();
    let Some(track) = &mut self.music.track else {
      return;
    };
    if !align {
      track.hits.visible = !track.hits.visible;
    } else if let Some(join) = join
      && !self.comparison.playing()
      && track.hits.visible
    {
      track.hits.align(&mut track.placement, join, duration);
    } else {
      return;
    }
    if align {
      self.record_music_input(before, cx);
    }
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(in crate::review) fn cut_hit(&self, cx: &Context<Self>) -> Option<Div> {
    let track = self.music.track.as_ref().filter(|t| t.hits.visible)?;
    let join = self.comparison_join()?;
    let delta = track
      .hits
      .offset(track.placement, join, self.tape_duration())?;
    let undo = track.hits.can_restore(join);
    let label = match delta.cmp(&0) {
      std::cmp::Ordering::Equal => "Cut on hit".to_owned(),
      std::cmp::Ordering::Less => format!("Cut {} ms early", delta.unsigned_abs()),
      std::cmp::Ordering::Greater => format!("Cut {delta} ms late"),
    };
    Some(
      div()
        .flex()
        .items_center()
        .gap_2()
        .flex_none()
        .child(div().text_color(rgb(GOLD)).child(label))
        .when(!self.comparison.playing() && (delta != 0 || undo), |row| {
          row.child(
            icon_button(
              "sync-music",
              if undo { Icon::Undo } else { Icon::SyncHit },
              false,
              if undo {
                "Restore the previous music offset    Shift-H"
              } else {
                "Align the nearest music hit with this cut    Shift-H"
              },
            )
            .h(px(22.))
            .on_click(cx.listener(|view, _, window, cx| view.hits_key(true, window, cx))),
          )
        }),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn nearest_hit_respects_both_timeline_edges_and_prefers_the_earlier_tie() {
    let mut song = Placement {
      start_ms: -150,
      duration_ms: 1700,
      clip: Default::default(),
    };
    let hits = Hits::new(vec![100, 300, 500, 700, 860, 1100]);
    let offset = |ms| hits.offset(song, ms, 700);
    assert_eq!(offset(0), Some(-150));
    assert_eq!(offset(250), Some(100));
    assert_eq!(offset(699), Some(149));
    assert_eq!(Hits::new(vec![]).offset(song, 70, 700), None);
    song.start_ms = 250;
    assert_eq!(hits.offset(song, 249, 3000), None);
    assert_eq!(hits.offset(song, 1949, 3000), None);
    assert_eq!(hits.offset(song, 1950, 3000), None);
  }

  #[test]
  fn alignment_is_reversible_and_changes_only_the_music_start() {
    let mut song = Placement {
      start_ms: 100,
      duration_ms: 2000,
      clip: Default::default(),
    };
    let mut hits = Hits::new(vec![550, 1100]);
    hits.align(&mut song, 500, 3000);
    assert_eq!(song.start_ms, -50);
    assert_eq!(hits.offset(song, 500, 3000), Some(0));
    assert!(!hits.can_restore(650));
    hits.align(&mut song, 500, 3000);
    assert_eq!(song.start_ms, 100);
    hits.align(&mut song, 1250, 3000);
    assert_eq!(song.start_ms, 150);
    hits.clear_undo();
    assert!(!hits.can_restore(1250));
  }
}
