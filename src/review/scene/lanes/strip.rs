//! Horizontal geometry belongs to the output timeline. Sample the isolated
//! input at those output times to honor loops, holds and pinned edits once.
use super::*;
use crate::review::{
  filmstrip::{FrameGrid, Tile},
  viewport::Viewport,
};
use crate::thumbnails::{LayerSample, ROW_LIMIT};
use gpui::{ObjectFit, img};

type Requests<'a> = Vec<(crate::thumbnails::LayerBatch, &'a Placement)>;

pub(super) struct Strip {
  view: Viewport,
  mode: TimelineThumbnails,
  grid: FrameGrid,
  width: f32,
  height: f32,
  visible: std::ops::Range<usize>,
}

impl Strip {
  pub(super) fn new(
    track: &Track,
    view: Viewport,
    mode: TimelineThumbnails,
    width: f32,
    height: f32,
  ) -> Self {
    let entries = &track.placements;
    let start = entries.partition_point(|p| p.end_ms <= view.start());
    let end = entries.partition_point(|p| p.start_ms < view.end());
    let count = end.saturating_sub(start);
    let mut grid = FrameGrid::new(view, width, ROW_LIMIT.saturating_sub(count));
    grid.fill_shots(height);
    Self {
      view,
      mode,
      grid,
      width,
      height,
      visible: start..end,
    }
  }

  pub(super) fn visible(&self) -> std::ops::Range<usize> {
    self.visible.clone()
  }

  pub(super) fn include(&self, left: f32, right: f32, focus: bool) -> bool {
    if self.mode == TimelineThumbnails::None || right - left < 3. {
      return false;
    }
    let bucket = |x: f32| (x / self.width * (ROW_LIMIT - 2) as f32 + 0.5).floor();
    self.visible.len() <= ROW_LIMIT || focus || bucket(left) != bucket(right)
  }

  fn tiles(
    &mut self,
    p: &Placement,
    span: f32,
    still: bool,
    wide: Option<f32>,
    poster: Option<u64>,
  ) -> Vec<Tile> {
    let range = p.start_ms..p.end_ms.min(self.view.duration());
    let cell = self.height * wide.unwrap_or(16. / 9.).min(10.);
    if still
      && self.mode == TimelineThumbnails::Filmstrip
      && let Some(tiles) = self.grid.still_tiles(range.clone(), cell)
    {
      return tiles;
    }
    if !still && self.mode == TimelineThumbnails::HeadTail {
      return self.grid.head_tail(range, |at| at, span, cell);
    }
    // A short, wide input reads better as a single complete picture.
    // Decide on the full placement width to avoid changing the samples
    // when the viewport clips one end during a pan.
    let full_width =
      (range.end - range.start) as f64 * f64::from(self.width) / self.view.span() as f64;
    let single = wide.is_some() && full_width < 1.5 * f64::from(cell);
    if !still
      && !single
      && let Some(tiles) = self.grid.layer_tiles(range.clone(), cell, poster)
    {
      return tiles;
    }
    let from = range.start.max(self.view.start());
    let to = range.end.min(self.view.end());
    let width = if still || single {
      cell.min(span)
    } else {
      span
    };
    vec![Tile {
      source_ms: if still {
        range.start
      } else if single {
        range.start + (range.end - range.start) / 2
      } else {
        from + (to - from) / 2
      },
      left: (span - width) / 2.,
      width,
    }]
  }

  pub(super) fn pictures<'a>(
    &mut self,
    editor: &Review,
    p: &'a Placement,
    span: f32,
    requests: &mut Requests<'a>,
  ) -> (Div, bool) {
    let still = match &p.source {
      Source::Clip { .. } => editor
        .layer_clip_row(&p.source)
        .is_some_and(|i| editor.library.clips[i].image_sha256.is_some()),
      Source::Solid { .. } | Source::Text { .. } | Source::Light { .. } => true,
      Source::Frames { files, .. } => files.len() == 1,
      Source::Sequence { .. } | Source::Animation { .. } => false,
    };
    let key = editor.layer_poster_key(p);
    let wide = editor.thumbnails.wide_input(&key);
    let end = p.end_ms.min(self.view.duration());
    let midpoint = p.start_ms + (end - p.start_ms) / 2;
    let poster = editor
      .thumbnails
      .layer_poster_time(&key)
      .filter(|&at| at != midpoint);
    let tiles = self.tiles(p, span, still, wide, poster);
    let times: Vec<_> = tiles.iter().map(|t| t.source_ms).collect();
    let decode = editor.transport_rate() == 0. && !editor.viewer.dragging();
    let widest = tiles.iter().map(|t| t.width).fold(0., f32::max);
    let kind = if self.mode == TimelineThumbnails::Filmstrip
      && times.as_slice() == [midpoint]
      && p.start_ms >= self.view.start()
      && end <= self.view.end()
    {
      LayerSample::Poster
    } else {
      LayerSample::Exact
    };
    let (frames, batch) = editor
      .thumbnails
      .layer_strip(&key, &times, kind, widest, decode);
    if let Some(batch) = batch {
      requests.push((batch, p))
    }
    let pictures = div().absolute().inset_0().overflow_hidden().children(
      Tile::display(tiles, frames, None).map(|(tile, frame)| {
        let width = (tile.width - 1.).max(1.);
        let body = match frame {
          Ok(picture) => div()
            .w(px(width))
            .h(px(self.height))
            .overflow_hidden()
            .child(
              img(picture)
                .size_full()
                .aspect_ratio(width / self.height)
                .object_fit(if wide.is_some() {
                  ObjectFit::Contain
                } else {
                  ObjectFit::Cover
                }),
            ),
          Err(reason) => crate::review::filmstrip::placeholder(reason, width, self.height),
        };
        body.absolute().top_0().left(px(tile.left))
      }),
    );
    (pictures, wide.is_some())
  }
}
