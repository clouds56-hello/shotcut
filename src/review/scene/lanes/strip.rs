//! Horizontal geometry belongs to the output timeline. Sample the isolated
//! input at those output times to honor loops, holds and pinned edits once.
use super::*;
use crate::review::{
  filmstrip::{FrameGrid, Tile},
  viewport::Viewport,
};
use crate::thumbnails::ROW_LIMIT;
use gpui::{ObjectFit, img};

type Requests<'a> = Vec<(crate::thumbnails::LayerBatch, &'a Placement)>;

pub(super) struct Strip {
  view: Viewport,
  mode: TimelineThumbnails,
  grid: FrameGrid,
  width: f32,
  height: f32,
  dense: bool,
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
      dense: count > ROW_LIMIT,
    }
  }

  pub(super) fn include(&self, left: f32, right: f32, focus: bool) -> bool {
    if self.mode == TimelineThumbnails::None || right - left < 3. {
      return false;
    }
    let bucket = |x: f32| (x / self.width * (ROW_LIMIT - 2) as f32 + 0.5).floor();
    !self.dense || focus || bucket(left) != bucket(right)
  }

  fn tiles(&mut self, p: &Placement, span: f32, still: bool) -> Vec<Tile> {
    let range = p.start_ms..p.end_ms.min(self.view.duration());
    let cell = self.height * 16. / 9.;
    if !still && self.mode == TimelineThumbnails::HeadTail {
      return self.grid.head_tail(range, |at| at, span, self.height);
    }
    if !still && let Some(tiles) = self.grid.tiles(range.clone(), |at| at, cell) {
      return tiles;
    }
    let from = range.start.max(self.view.start());
    let to = range.end.min(self.view.end());
    let width = if still { cell.min(span) } else { span };
    vec![Tile {
      source_ms: if still {
        range.start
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
  ) -> Div {
    let still = match &p.source {
      Source::Clip { clip_id } => editor
        .library
        .clips
        .iter()
        .any(|c| c.image_sha256.is_some() && c.segment_id == *clip_id),
      Source::Solid { .. } | Source::Text { .. } | Source::Light { .. } => true,
      Source::Frames { files, .. } => files.len() == 1,
      Source::Sequence { .. } | Source::Animation { .. } => false,
    };
    let tiles = self.tiles(p, span, still);
    let times: Vec<_> = tiles.iter().map(|t| t.source_ms).collect();
    let key = editor.layer_poster_key(p);
    let decode = editor.transport_rate() == 0. && !editor.viewer.dragging();
    let (frames, batch) = editor.thumbnails.layer_strip(&key, &times, decode);
    if let Some(batch) = batch {
      requests.push((batch, p))
    }
    div()
      .absolute()
      .inset_0()
      .overflow_hidden()
      .children(tiles.into_iter().zip(frames).filter_map(|(tile, frame)| {
        let width = (tile.width - 1.).max(1.);
        Some(
          div()
            .absolute()
            .top_0()
            .left(px(tile.left))
            .w(px(width))
            .h(px(self.height))
            .overflow_hidden()
            .child(
              img(frame?)
                .size_full()
                .aspect_ratio(width / self.height)
                .object_fit(ObjectFit::Cover),
            ),
        )
      }))
  }
}
