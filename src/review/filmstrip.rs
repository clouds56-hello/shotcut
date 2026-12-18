use super::viewport::Viewport;
use crate::review::timeline::Span;
use crate::thumbnails::{Missing, TileImage};
use std::ops::Range;
use std::sync::Arc;

// No spinner. Samples can wait for a pause, or for a free decoder.
// A small static cue keeps real gaps visually distinct from blank tiles.
pub(super) fn placeholder(why: Missing, width: f32, height: f32) -> gpui::Div {
  use super::{GOLD, Icon, MUTED};
  use gpui::{div, prelude::*, px};
  let (icon, color) = match why {
    Missing::Waiting => (Icon::Pending, MUTED),
    Missing::Unavailable => (Icon::ImageOff, GOLD),
  };
  div()
    .w(px(width))
    .h(px(height))
    .flex()
    .items_center()
    .justify_center()
    .when(width >= 18. && height >= 15., |d| {
      d.child(icon.glyph(color).size(px(13.)))
    })
}

pub(super) const MIN_PAIR_WIDTH: f32 = 38.;

// Reserve one representative image per visible clip first. Additional samples
// share the remaining slots across the whole strip, including partial clips.
pub(super) struct FrameGrid {
  viewport: Viewport,
  track_width: f32,
  remaining: usize,
  min_width: f64,
}

pub(super) struct Tile {
  pub(super) source_ms: u64,
  pub(super) left: f32,
  pub(super) width: f32,
}

impl Tile {
  // One indicator per continuous blank span. Do not bridge the open
  // space between two edge samples or combine individual poster copies.
  pub(super) fn display(
    tiles: Vec<Self>,
    samples: Vec<TileImage>,
    poster: Option<&Arc<gpui::RenderImage>>,
  ) -> impl Iterator<Item = (Self, TileImage)> {
    let mut pairs = tiles.into_iter().zip(samples).peekable();
    std::iter::from_fn(move || {
      let (mut tile, sample) = pairs.next()?;
      if let Err(reason) = &sample {
        if *reason == Missing::Waiting
          && let Some(poster) = poster
        {
          return Some((tile, Ok(poster.clone())));
        }
        while let Some((next, Err(why))) = pairs.peek() {
          if why != reason || (tile.left + tile.width - next.left).abs() > 0.01 {
            break;
          }
          tile.width = next.left + next.width - tile.left;
          pairs.next();
        }
      }
      Some((tile, sample))
    })
  }

  // These tiles have absolute positions. Request distant frames first so
  // the whole recording becomes recognizable while the gaps fill in.
  pub(super) fn progressive(tiles: &[Self]) -> impl Iterator<Item = &Self> {
    crate::thumbnails::decode_order(tiles.len())
      .into_iter()
      .map(|index| &tiles[index])
  }
}

impl FrameGrid {
  pub(super) fn new(viewport: Viewport, track_width: f32, remaining: usize) -> Self {
    Self {
      viewport,
      track_width,
      remaining,
      min_width: 150.,
    }
  }

  // Use the same track-relative grid as a zoomed shot. Partial cells at
  // either end slide behind the mask and keep their original thumbnails.
  pub(super) fn recording(
    viewport: Viewport,
    origin: u64,
    track_width: f32,
    frame_width: f32,
  ) -> Vec<Tile> {
    use crate::thumbnails::CLIP_THUMBNAILS;
    if viewport.span() == 0 || track_width <= 0. {
      return Vec::new();
    }
    let mut grid = Self::new(viewport, track_width, CLIP_THUMBNAILS);
    grid.min_width = 0.;
    // Quarter-octave rounding can shrink the step by 9%. Allow two
    // partial edge cells and stay within the decoder's working set.
    let limit = if viewport.zoomed() {
      (CLIP_THUMBNAILS - 2) * 9 / 10
    } else {
      CLIP_THUMBNAILS
    };
    let cell = frame_width.clamp(track_width / limit as f32, track_width / 3.);
    grid
      .tiles(0..viewport.duration(), |t| origin + t, cell)
      .unwrap_or_default()
  }

  pub(super) fn fill_shots(&mut self, film_height: f32) {
    self.min_width = f64::from(film_height * 2.25);
  }

  // The caller reserves one fallback poster per recording before handing
  // out the remaining slots to wider bands. All sample times use the same
  // clock as the viewport, even if a band contains disjoint source clips.
  pub(super) fn band(&mut self, range: Range<u64>, width: f32, cell: f32) -> Vec<Tile> {
    if width < 6. {
      return vec![];
    }
    self
      .tiles(range.clone(), |time| time, cell)
      .unwrap_or_else(|| {
        let start = range.start.max(self.viewport.start());
        let end = range.end.min(self.viewport.end());
        vec![Tile {
          source_ms: start + (end - start) / 2,
          left: 0.,
          width,
        }]
      })
  }

  // Keep both edit edges in view while panning a long shot. Use the first
  // and last output frame belonging to this cell, then map to source time.
  pub(super) fn head_tail(
    &mut self,
    span: Range<u64>,
    source_at: impl Fn(u64) -> u64,
    cell: f32,
    frame_width: f32,
  ) -> Vec<Tile> {
    use crate::review::playhead::frame_edge;
    let first = if span.start == 0 {
      0
    } else {
      frame_edge(span.start - 1, false)
    };
    let head = source_at(if first < span.end { first } else { span.start });
    let tail = source_at(frame_edge(span.end, true).max(span.start));
    let pair = self.remaining > 0 && cell >= MIN_PAIR_WIDTH && head != tail;
    let width = (cell / if pair { 2. } else { 1. }).min(frame_width);
    let mut tiles = vec![Tile {
      source_ms: head,
      left: 0.,
      width,
    }];
    if pair {
      tiles.push(Tile {
        source_ms: tail,
        left: cell - width,
        width,
      });
      self.remaining -= 1;
    }
    tiles
  }

  pub(super) fn tiles(
    &mut self,
    clip: Range<u64>,
    source_at: impl Fn(u64) -> u64,
    width: f32,
  ) -> Option<Vec<Tile>> {
    self.sample_tiles(clip, source_at, width, None)
  }

  // A held image needs only one cached texture. Use the same anchored grid
  // as moving footage without consuming the row's remaining decode slots.
  pub(super) fn still_tiles(&self, clip: Range<u64>, width: f32) -> Option<Vec<Tile>> {
    let at = clip.start;
    let mut grid = Self::new(
      self.viewport,
      self.track_width,
      crate::thumbnails::TAPE_THUMBNAILS,
    );
    grid.min_width = f64::from(width * 1.5);
    grid.tiles(clip, |_| at, width)
  }

  // The representative input may be a single flash. Only the cell
  // containing that instant can use it, and only while it is in view.
  pub(super) fn layer_tiles(
    &mut self,
    clip: Range<u64>,
    width: f32,
    poster: Option<u64>,
  ) -> Option<Vec<Tile>> {
    self.sample_tiles(clip, |at| at, width, poster)
  }

  fn sample_tiles(
    &mut self,
    clip: Range<u64>,
    source_at: impl Fn(u64) -> u64,
    width: f32,
    poster: Option<u64>,
  ) -> Option<Vec<Tile>> {
    let view = self.viewport;
    let start = clip.start.max(view.start());
    let end = clip.end.min(view.end());
    if self.remaining < 2 || start >= end {
      return None;
    }
    let poster = poster.filter(|&at| (start..end).contains(&at));
    let span = view.span();
    let pixels_per_ms = f64::from(self.track_width) / span as f64;
    let visible_width = (end - start) as f64 * pixels_per_ms;
    if (clip.end - clip.start) as f64 * pixels_per_ms < self.min_width {
      return None;
    }
    let frame_width = f64::from(width.max(self.track_width / 44.));
    if !view.zoomed() && !view.pinned() {
      // Entire clips have no partial edge tiles. Keep the normal midpoint
      // rule in every cell except the one containing the poster.
      let count = ((visible_width / frame_width).round() as usize).clamp(2, self.remaining);
      self.remaining -= count;
      let tape = Span { start, end };
      let chosen = poster.map(|at| {
        let index = u128::from(at - start) * count as u128 / u128::from(end - start);
        (index as usize, at)
      });
      let pixel = |index: usize| (visible_width * index as f64 / count as f64).round() as f32;
      return Some(
        (0..count)
          .map(|i| Tile {
            source_ms: source_at(match chosen {
              Some((index, at)) if index == i => at,
              _ => tape.sample(i, count),
            }),
            left: pixel(i),
            width: pixel(i + 1) - pixel(i),
          })
          .collect(),
      );
    }

    // Keep samples fixed relative to the clip while panning. Quarter octaves
    // also let a continuous pinch reuse images between changes of scale.
    let target = frame_width / pixels_per_ms;
    let step = ((target.log2() * 4.).round() / 4.).exp2().round().max(1.) as u64;
    let first = (start - clip.start) / step;
    let past = (end - clip.start).div_ceil(step);
    let count = usize::try_from(past - first).ok()?;
    if count > self.remaining || (count == 1 && start == clip.start && end == clip.end) {
      return None;
    }
    self.remaining -= count;
    // Keep the full tile behind the cell's clip mask. Reframing a partial
    // image every tick makes the first and last thumbnails slide in place.
    let pixel =
      |time: u64| ((i128::from(time) - i128::from(start)) as f64 * pixels_per_ms).round() as f32;
    Some(
      (first..past)
        .map(|index| {
          let from = clip.start + index * step;
          let to = from.saturating_add(step).min(clip.end);
          let left = pixel(from);
          let right = pixel(to);
          Tile {
            source_ms: source_at(
              poster
                .filter(|&at| (from..to).contains(&at))
                .unwrap_or(from + (to - from) / 2),
            ),
            left,
            width: right - left,
          }
        })
        .filter(|tile| tile.width >= 1.)
        .collect(),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn placeholders_preserve_independent_failures_and_space_between_samples() {
    let tiles = [0., 24., 48., 72., 140.].map(|left| Tile {
      source_ms: 0,
      left,
      width: 24.,
    });
    let mut samples = vec![Err(Missing::Waiting); 5];
    samples[2] = Err(Missing::Unavailable);
    let geometry: Vec<_> = Tile::display(tiles.into(), samples, None)
      .map(|(t, frame)| (t.left, t.width, frame.unwrap_err()))
      .collect();
    assert_eq!(
      geometry,
      [
        (0., 48., Missing::Waiting),
        (48., 24., Missing::Unavailable),
        (72., 24., Missing::Waiting),
        (140., 24., Missing::Waiting)
      ]
    );
  }

  #[test]
  fn early_frames_cover_each_quarter_without_changing_tile_positions() {
    let tiles = FrameGrid::recording(Viewport::fit(32_000), 0, 800., 50.);
    let mut order: Vec<_> = Tile::progressive(&tiles).collect();
    assert_eq!(order.len(), 16);
    assert_eq!(
      order
        .iter()
        .take(4)
        .map(|tile| tile.left)
        .collect::<Vec<_>>(),
      [0., 400., 200., 600.]
    );
    order.sort_by_key(|tile| tile.source_ms);
    assert!(
      order
        .into_iter()
        .zip(&tiles)
        .all(|(a, b)| std::ptr::eq(a, b))
    );
  }

  #[test]
  fn held_images_tile_once_decoded_and_keep_their_position_during_a_pan() {
    let mut view = Viewport::fit(60_000);
    let grid = FrameGrid::new(view, 900., 0);
    assert!(grid.still_tiles(0..3_000, 100.).is_none());
    let held = grid.still_tiles(0..60_000, 100.).unwrap();
    assert_eq!(held.len(), 9);
    assert_eq!(held.last().unwrap().left, 800.);
    view.window_from(15_000, 10_000);
    let tiles = |v| {
      FrameGrid::new(v, 900., 0)
        .still_tiles(5_000..50_000, 100.)
        .unwrap()
    };
    let before = tiles(view);
    view.pan(0.05);
    let after = tiles(view);
    for strip in [&before, &after] {
      assert!(strip.iter().all(|tile| tile.source_ms == 5_000));
      assert!(strip.first().unwrap().left <= 0.);
      assert!(strip.last().is_some_and(|t| t.left + t.width >= 900.));
    }
    for tile in before.iter().filter(|t| t.left > 45.) {
      assert!(
        after
          .iter()
          .any(|n| n.left == tile.left - 45. && n.width == tile.width)
      );
    }
  }

  #[test]
  fn recording_keeps_samples_stationary_in_source_time_while_panning() {
    let mut view = Viewport::fit(705_004);
    let tiles = |v| FrameGrid::recording(v, 321, 900., 106.);
    view.window_from(156_000, 11_000);
    let before = tiles(view);
    view.pan(0.05);
    let after = tiles(view);
    let mut shared = 0;
    for tile in &before {
      if let Some(next) = after.iter().find(|p| p.source_ms == tile.source_ms) {
        assert_eq!(tile.left - next.left, 45.);
        assert_eq!(tile.width, next.width);
        shared += 1;
      }
    }
    assert!(shared >= before.len() - 1);
  }

  #[test]
  fn recording_strip_covers_the_visible_interval_with_bounded_sampling() {
    let origin = 40_001;
    for duration in [361, 1000, 1001, 5451, 705_004, 14_400_000] {
      for width in [427., 948., 1300., 3320., 5712.] {
        for span in [1000, 2035, 8500, 70_000, duration] {
          let mut view = Viewport::fit(duration);
          for start in [0, 188, duration / 2, duration - 1] {
            view.window_from(start, span);
            let frames = FrameGrid::recording(view, origin, width, 64.);
            assert!(!frames.is_empty() && frames.len() <= crate::thumbnails::CLIP_THUMBNAILS);
            assert!(frames[0].left <= 0.);
            assert!(
              frames
                .iter()
                .all(|f| (origin..origin + duration).contains(&f.source_ms))
            );
            assert!(
              frames
                .windows(2)
                .all(|w| w[0].left + w[0].width == w[1].left)
            );
            let last = frames.last().unwrap();
            assert!(last.left + last.width >= width);
          }
        }
      }
    }
  }

  #[test]
  fn head_and_tail_sample_output_frames_before_source_mapping() {
    let mut grid = FrameGrid::new(Viewport::fit(3000), 900., 1);
    let tiles = grid.head_tail(113..200, |t| 500 + t * 2, 300., 45.);
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles[0].source_ms, 500 + 133 * 2);
    assert_eq!(tiles[1].source_ms, 500 + 166 * 2);
    assert_eq!(tiles[1].left + tiles[1].width, 300.);
    assert_eq!(grid.head_tail(0..1000, |t| t, 250., 40.).len(), 1);
    let mut grid = FrameGrid::new(Viewport::fit(3000), 900., 1);
    assert_eq!(grid.head_tail(0..1000, |_| 120, 300., 45.).len(), 1);
    assert_eq!(grid.head_tail(201..202, |t| t, 150., 45.)[0].source_ms, 201);
    assert_eq!(grid.head_tail(0..1000, |t| t, 35., 40.).len(), 1);
    let frames = grid.head_tail(0..1000, |t| t, 100., 40.);
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].source_ms, 0);
    assert_eq!(frames[1].source_ms, 966);
  }

  #[test]
  fn a_brief_layer_poster_belongs_to_just_its_own_interval() {
    let samples = |view, at| {
      let mut grid = FrameGrid::new(view, 1000., 32);
      grid
        .layer_tiles(100..1100, 100., at)
        .unwrap()
        .into_iter()
        .map(|tile| tile.source_ms)
        .collect::<Vec<_>>()
    };
    let fit = Viewport::fit(2000);
    let middle = samples(fit, None);
    assert_eq!(middle, [200, 400, 600, 800, 1000]);
    assert_eq!(samples(fit, Some(299)), [299, 400, 600, 800, 1000]);
    assert_eq!(samples(fit, Some(300)), [200, 300, 600, 800, 1000]);
    assert_eq!(samples(fit, Some(1099)), [200, 400, 600, 800, 1099]);
    assert_eq!(samples(fit, Some(1100)), middle);
    assert_eq!(samples(fit, Some(99)), middle);
  }

  #[test]
  fn zoomed_layer_tiles_never_borrow_an_offscreen_flash() {
    let mut view = Viewport::fit(16_000);
    view.zoom(4., 0.);
    let samples = |view, poster| {
      FrameGrid::new(view, 1000., 48)
        .layer_tiles(0..15_900, 64., poster)
        .unwrap()
        .into_iter()
        .map(|tile| tile.source_ms)
        .collect::<Vec<_>>()
    };
    // 256 ms per cell, anchored to the start of the clip.
    let normal = samples(view, None);
    let mut visible = normal.clone();
    visible[3] = 999;
    assert_eq!(samples(view, Some(999)), visible);
    assert_eq!(samples(view, Some(4000)), normal);
    view.pan(0.25);
    let normal = samples(view, None);
    assert_eq!(samples(view, Some(999)), normal);
    let mut first = normal;
    first[0] = 1000;
    assert_eq!(samples(view, Some(1000)), first);
  }

  #[test]
  fn panning_reuses_clip_samples_and_preserves_partial_tiles() {
    let mut view = Viewport::fit(16_000);
    view.zoom(4., 0.);
    let samples = |view| {
      let mut grid = FrameGrid::new(view, 1000., 48);
      grid.tiles(0..15_900, |t| 8000 + t, 64.).unwrap()
    };
    let first = samples(view);
    view.pan(0.25);
    let next = samples(view);
    assert!(next[0].left < 0.);
    assert!(next.last().unwrap().left + next.last().unwrap().width >= 1000.);
    assert_eq!(next[0].width, first[3].width);
    assert_eq!(next[0].left, first[3].left - 250.);
    assert_eq!(next[0].source_ms, first[3].source_ms);
    assert_eq!(next[1].source_ms, first[4].source_ms);
    view.pan(10.);
    let tail = samples(view);
    assert!(
      tail
        .iter()
        .all(|tile| (8000..23_900).contains(&tile.source_ms))
    );
    assert_eq!(tail.last().unwrap().left + tail.last().unwrap().width, 975.);
  }

  #[test]
  fn fitted_clips_fill_their_width_and_reuse_the_middle_poster() {
    let mut grid = FrameGrid::new(Viewport::fit(10_000), 1000., 7);
    let tiles = grid.tiles(0..5000, |t| 1250 + t, 96.).unwrap();
    assert_eq!(tiles.len(), 5);
    for (i, tile) in tiles.iter().enumerate() {
      assert_eq!(tile.source_ms, 1750 + 1000 * i as u64);
      assert_eq!(tile.left, i as f32 * 100.);
      assert_eq!(tile.width, 100.);
    }
    assert!(grid.tiles(5000..6000, |t| t, 40.).is_none());
    assert_eq!(grid.tiles(6000..8000, |t| t, 20.).unwrap().len(), 2);
    assert!(grid.tiles(8000..10_000, |t| t, 80.).is_none());
  }

  #[test]
  fn fitted_strip_samples_each_tile_on_the_output_clock_before_mapping_to_source() {
    let mut grid = FrameGrid::new(Viewport::fit(10_000), 1000., 5);
    let tiles = grid
      .tiles(3000..8000, |ms| 700 + 2 * (ms - 3000), 100.)
      .unwrap();
    assert_eq!(
      tiles.iter().map(|tile| tile.source_ms).collect::<Vec<_>>(),
      [1700, 3700, 5700, 7700, 9700]
    );
  }

  #[test]
  fn mixed_lengths_share_one_budget_even_on_wide_displays() {
    let mut view = Viewport::fit(24_000);
    let mut fit = FrameGrid::new(view, 3840., 56);
    assert_eq!(fit.tiles(0..12_000, |t| 300 + t, 48.).unwrap().len(), 22);
    view.zoom(2., 0.);
    let mut grid = FrameGrid::new(view, 3840., 20);
    let mut samples = 0;
    for range in [0..3000, 3000..3010, 3010..7000, 7000..12_000] {
      let duration = range.end - range.start;
      let start = range.start;
      if let Some(tiles) = grid.tiles(range, |t| 300 + (t - start), 62.) {
        assert!(
          tiles
            .iter()
            .all(|tile| (300..300 + duration).contains(&tile.source_ms))
        );
        samples += tiles.len();
      }
    }
    assert!((2..=20).contains(&samples));
    assert_eq!(grid.remaining + samples, 20);
  }
}
