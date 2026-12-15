use super::*;
use gpui::RenderImage;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
  Clip(usize),
  Tape(usize),
  File(usize),
  FileTape(usize),
  Pool(studio::PoolItem),
}

impl Item {
  fn source(self, view: &Review) -> Option<(std::path::PathBuf, Option<Clip>)> {
    match self {
      Self::Clip(i)
      | Self::Tape(i)
      | Self::Pool(studio::PoolItem::Clip(i) | studio::PoolItem::Shot { index: i, .. }) => Some((
        view.source_dir.clone()?,
        Some(view.library.clips.get(i)?.clone()),
      )),
      Self::File(i) | Self::FileTape(i) | Self::Pool(studio::PoolItem::File(i)) => {
        Some((view.files.path(i)?.to_owned(), None))
      }
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
  item: Item,
  source_ms: u64,
  point: Option<usize>,
  // Different instants in a freeze can share the same source sample.
  tape_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
  target: Target,
  generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PoolPosition {
  Time(f32),
  Marker(usize),
}

impl PoolPosition {
  fn source_ms(self, clip: &Clip) -> Option<u64> {
    match self {
      Self::Time(fraction) => Some(source_time(clip.start_ms, clip.end_ms, fraction)),
      Self::Marker(point) => Some(clip.time_points.get(point)?.time_ms),
    }
  }
}

pub(super) struct Preview {
  pub(super) item: Item,
  pub(super) source_ms: u64,
  pub(super) tape_ms: Option<u64>,
  pub(super) image: Arc<RenderImage>,
  point: Option<usize>,
}

#[derive(Default)]
pub(super) struct Skimmer {
  pub(super) disabled: bool,
  target: Option<Target>,
  preview: Option<Preview>,
  asset: Option<media::PreparedMedia>,
  generation: u64,
  busy: bool,
  failed: bool,
  pool_offset: Pixels,
  large: bool,
  agent: bool,
}

// The right edge is still inside this clip, even if the next clip starts there.
pub(super) fn source_time(start: u64, end: u64, fraction: f32) -> u64 {
  let duration = end - start;
  let offset = (duration as f64 * f64::from(fraction.clamp(0., 1.))).round() as u64;
  start + offset.min(duration - 1)
}

// Point notes stay visible briefly as the cursor passes them. Ranged notes
// retain their own end time. The metadata need not be sorted.
fn active_note(points: &[TimePoint], source_ms: u64) -> Option<&TimePoint> {
  points
    .iter()
    .filter(|point| {
      point.time_ms <= source_ms
        && source_ms
          < point
            .end_ms
            .unwrap_or_else(|| point.time_ms.saturating_add(1000))
    })
    .max_by_key(|point| point.time_ms)
}

impl Skimmer {
  fn request(&self) -> Option<Request> {
    Some(Request {
      target: self.target?,
      generation: self.generation,
    })
  }

  fn accepts(&self, request: Request) -> bool {
    self.generation == request.generation
      && self
        .target
        .is_some_and(|target| target.item == request.target.item)
  }

  pub(super) fn hovering(&self, index: usize) -> bool {
    self
      .target
      .is_some_and(|target| target.item == Item::Clip(index))
  }

  pub(super) fn tape_target(&self) -> Option<(usize, u64)> {
    let target = self.target?;
    match target.item {
      Item::Tape(index) => Some((index, target.source_ms)),
      _ => None,
    }
  }

  pub(super) fn pool_target(&self) -> Option<(studio::PoolItem, u64, Option<u64>)> {
    let target = self.target?;
    let Item::Pool(item) = target.item else {
      return None;
    };
    Some((item, target.source_ms, target.tape_ms))
  }

  pub(super) fn pool_preview(&self, item: studio::PoolItem) -> Option<&Preview> {
    self.preview.as_ref().filter(|f| f.item == Item::Pool(item))
  }

  pub(super) fn active(&self) -> bool {
    self.target.is_some()
  }

  pub(super) fn on_file_tape(&self) -> bool {
    self
      .target
      .is_some_and(|t| matches!(t.item, Item::FileTape(_)))
  }

  pub(super) fn file_target(&self) -> Option<(usize, u64)> {
    let target = self.target?;
    match target.item {
      Item::File(index) | Item::FileTape(index) => Some((index, target.source_ms)),
      _ => None,
    }
  }

  pub(super) fn file_preview(&self, index: usize) -> Option<&Preview> {
    self
      .preview
      .as_ref()
      .filter(|frame| matches!(frame.item, Item::File(i) | Item::FileTape(i) if i == index))
  }

  pub(super) fn busy(&self) -> bool {
    self.busy
  }
  pub(super) fn pinned(&self) -> bool {
    self.agent
  }
  pub(super) fn pending(&self) -> bool {
    self.agent && self.busy
  }
  pub(super) fn failed(&self) -> bool {
    self.failed || (!self.busy && self.preview.is_none())
  }

  pub(super) fn marker(&self, index: usize) -> Option<usize> {
    self
      .target
      .filter(|target| target.item == Item::Clip(index))?
      .point
  }

  pub(super) fn preview(&self, index: usize) -> Option<&Preview> {
    self
      .preview
      .as_ref()
      .filter(|frame| frame.item == Item::Clip(index))
  }

  pub(super) fn label(&self, index: usize) -> Option<String> {
    let target = self
      .target
      .filter(|target| target.item == Item::Clip(index))?;
    Some(if self.failed() {
      "Unavailable".into()
    } else {
      format_time(target.source_ms)
    })
  }

  pub(super) fn fraction(&self, index: usize, clip: &Clip) -> Option<f32> {
    let target = self
      .target
      .filter(|target| target.item == Item::Clip(index))?;
    Some((target.source_ms - clip.start_ms) as f32 / (clip.end_ms - clip.start_ms) as f32)
  }

  fn replace(&mut self, frame: Option<Preview>, cx: &mut App) {
    if let Some(previous) = std::mem::replace(&mut self.preview, frame) {
      cx.drop_image(previous.image, None);
    }
  }

  fn clear(&mut self, cx: &mut App) -> bool {
    if self.target.take().is_none() {
      return false;
    }
    self.generation += 1;
    self.agent = false;
    self.replace(None, cx);
    self.asset = None;
    self.failed = false;
    true
  }
}

impl Preview {
  pub(super) fn caption(&self, review: &Review, cx: &Context<Review>) -> Div {
    let index = match self.item {
      Item::Pool(item) => return review.pool_skim_caption(item, self, cx),
      Item::File(i) | Item::FileTape(i) => return review.file_skim_caption(i, self.source_ms, cx),
      Item::Tape(i) => return review.tape_skim_caption(i, self.source_ms, cx),
      Item::Clip(i) => i,
    };
    let clip = review.clip_at(index);
    let visible = &review.visible;
    let row = visible.binary_search(&index).unwrap_or_default() + 1;
    let note = self
      .point
      .and_then(|point| clip.time_points.get(point))
      .or_else(|| active_note(&clip.time_points, self.source_ms));
    div()
      .flex_none()
      .h(px(46.))
      .flex()
      .items_center()
      .gap_3()
      .px_3()
      .bg(rgb(SELECTED))
      .child(
        div()
          .flex_none()
          .text_color(rgb(ACCENT))
          .child(format!("{row} / {}", visible.len())),
      )
      .when_some(note, |bar, point| {
        bar.child(timecode(format_time(point.time_ms)).text_color(rgb(ACCENT)))
      })
      .child(
        div().flex_1().min_w(px(0.)).truncate().child(
          note
            .map_or(&clip.description, |point| &point.description)
            .clone(),
        ),
      )
  }

  pub(super) fn overlay(&self) -> Div {
    still_image(self.image.clone())
  }
}

impl Review {
  pub(super) fn clear_skim(&mut self, cx: &mut Context<Self>) {
    if self.skim.clear(cx) {
      cx.notify();
    }
  }

  pub(super) fn toggle_skim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.skim.disabled = !self.skim.disabled;
    self.focus_player(window, cx);
    cx.notify();
  }

  fn skim_offset(&self) -> Pixels {
    if self.files.active() {
      self.files.scroll_offset()
    } else if self.preview.is_some() {
      self.studio.pool_offset()
    } else {
      self.scroll.0.borrow().base_handle.offset().y
    }
  }
  pub(super) fn check_skim(&mut self, pool_visible: bool, window: &Window, cx: &mut App) {
    if self.clock.editing(window) {
      self.skim.clear(cx);
      return;
    }
    if let Some((item, _, _)) = self.skim.pool_target() {
      if self.preview.is_none()
        || self.comparison.active()
        || !self.skim.pinned()
          && (!pool_visible
            || self.studio.pool_mode == studio::PoolMode::Index
            || self.studio.scope != item.scope()
            || (!self.offscreen && !window.is_window_hovered())
            || self.skim.pool_offset != self.skim_offset())
        || self.skim.pinned() && !self.can_show_skim()
      {
        self.skim.clear(cx);
      }
      return;
    }
    if self.skim.tape_target().is_some() || self.skim.on_file_tape() {
      let file_tape = self.skim.on_file_tape();
      let valid = if file_tape {
        self.files.file_tape_enabled()
      } else {
        self.tape.enabled && self.preview.is_none() && !self.files.active()
      };
      if !valid
        || !self.can_show_skim()
        || !self.skim.pinned()
          && ((!self.offscreen && !window.is_window_hovered())
            || self.active_panels().cinema
            || !file_tape && !self.tape_skim_at_pointer())
      {
        self.skim.clear(cx);
      }
      return;
    }
    if self.skim.target.is_some()
      && !self.skim.pinned()
      && (self.preview.is_some()
        || !pool_visible
        || !window.is_window_hovered()
        || self.skim.pool_offset != self.skim_offset())
    {
      self.skim.clear(cx);
    }
  }

  fn can_show_skim(&self) -> bool {
    self.transport_rate() == 0.
      && !self.snapshot.seeking
      && self.snapshot.audition.is_none()
      && self.scrub.is_none()
      && !self.tape.dragging()
  }

  pub(super) fn large_skim(&self) -> Option<&Preview> {
    self
      .skim
      .preview
      .as_ref()
      .filter(|_| self.skim.large && self.can_show_skim() && !self.paired_versions())
  }

  pub(super) fn viewer_skim(&self) -> Option<&Preview> {
    self.large_skim().filter(|_| !self.source_viewer_visible())
  }

  pub(super) fn open_thumbnail(
    &mut self,
    index: usize,
    position: PoolPosition,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Ok(row) = self.visible.binary_search(&index) else {
      return;
    };
    self.clear_skim(cx);
    self.focus_player(window, cx);
    match position {
      PoolPosition::Marker(point) => self.open_marker(row, point, window, cx),
      PoolPosition::Time(_) => {
        if let Some(source_ms) = position.source_ms(&self.library.clips[index]) {
          self.seek_row(row, source_ms, 0., cx);
        }
      }
    }
  }

  pub(super) fn skim_at(&mut self, index: usize, position: PoolPosition, cx: &mut Context<Self>) {
    if self.skim.disabled
      || self.skim.pinned()
      || self.files.active()
      || self.loading
      || self.source_dir.is_none()
      || self.scrub.is_some()
      || self.tape.dragging()
      || self.visible.binary_search(&index).is_err()
    {
      return;
    }
    let Some(source_ms) = position.source_ms(&self.library.clips[index]) else {
      return;
    };
    let point = match position {
      PoolPosition::Marker(point) => Some(point),
      PoolPosition::Time(_) => None,
    };
    self.start_skim(
      Target {
        item: Item::Clip(index),
        source_ms,
        point,
        tape_ms: None,
      },
      false,
      cx,
    );
  }

  pub(super) fn start_tape_skim(
    &mut self,
    item: Item,
    source_ms: u64,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.skim.disabled || self.loading || self.source_dir.is_none() {
      return Err("Load media and enable skimming first.".into());
    }
    if !self.can_show_skim() {
      return Err("Pause playback before skimming the tape.".into());
    }
    self.start_skim(
      Target {
        item,
        source_ms,
        point: None,
        tape_ms: None,
      },
      agent,
      cx,
    );
    Ok(())
  }

  pub(super) fn skim_file(
    &mut self,
    index: usize,
    source_ms: u64,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !agent && self.skim.pinned() {
      return Ok(());
    }
    if self.skim.disabled || self.loading || !self.files.active() || self.scrub.is_some() {
      return Err("Open Files and enable skimming first.".into());
    }
    if agent && !self.can_show_skim() {
      return Err("Pause playback before previewing another source.".into());
    }
    self.files.path(index).ok_or("File unavailable.")?;
    self.start_skim(
      Target {
        item: Item::File(index),
        source_ms,
        point: None,
        tape_ms: None,
      },
      agent,
      cx,
    );
    Ok(())
  }

  pub(super) fn start_pool_skim(
    &mut self,
    item: studio::PoolItem,
    source_ms: u64,
    tape_ms: Option<u64>,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if self.skim.disabled || self.loading || self.source_dir.is_none() {
      return Err("Load media and enable skimming first.".into());
    }
    if agent && !self.can_show_skim() {
      return Err("Pause playback before previewing another source.".into());
    }
    if agent || !self.skim.pinned() {
      self.start_skim(
        Target {
          item: Item::Pool(item),
          source_ms,
          tape_ms,
          point: None,
        },
        agent,
        cx,
      );
    }
    Ok(())
  }

  fn start_skim(&mut self, target: Target, agent: bool, cx: &mut Context<Self>) {
    if self.skim.target == Some(target) && self.skim.agent == agent {
      return;
    }
    if self.skim.agent != agent || self.skim.target.is_none_or(|t| t.item != target.item) {
      self.skim.clear(cx);
      self.skim.large = self.can_show_skim();
    }
    self.skim.agent = agent;
    self.skim.pool_offset = self.skim_offset();
    self.skim.target = Some(target);
    cx.notify();
    if self.skim.busy || self.skim.failed {
      return;
    }
    self.skim.busy = true;
    let cold = self.skim.asset.is_none();

    // A single worker samples the latest pointer position after each decode.
    // A new row or a dismissed preview invalidates the entire in-flight result.
    cx.spawn(async move |view, cx| {
      if cold && !agent {
        cx.background_executor()
          .timer(Duration::from_millis(75))
          .await;
      }
      loop {
        let Ok(Some((request, work))) = view.update(cx, |view, cx| {
          let Some(request) = view.skim.request() else {
            view.skim.busy = false;
            return None;
          };
          let prepared = view.skim.asset.take();
          let target = request.target;
          let source = if prepared.is_some() {
            None
          } else {
            target.item.source(view)
          };
          let large = view.skim.large;
          let work = cx.background_spawn(async move {
            let media = prepared.or_else(|| {
              let (path, clip) = source?;
              match clip {
                Some(clip) => media::prepare_media(&path, &clip).ok(),
                None => media::prepare_file(&path).ok(),
              }
            })?;
            let actual = target.source_ms.clamp(media.start_ms, media.end_ms - 1);
            let frame = if large {
              media.skim_frame(actual)
            } else {
              media.thumbnail(actual)
            };
            Some((
              media,
              actual,
              frame.map(|frame| Arc::new(RenderImage::new([frame]))),
            ))
          });
          Some((request, work))
        }) else {
          break;
        };
        let result = work.await;
        let Ok(true) = view.update(cx, |view, cx| {
          let skim = &mut view.skim;
          if skim.accepts(request) {
            let frame = result.and_then(|(asset, actual, frame)| {
              if let Item::File(index)
              | Item::FileTape(index)
              | Item::Pool(studio::PoolItem::File(index)) = request.target.item
                && let Some(path) = view.files.path(index)
              {
                view.thumbnails.remember_file(path, &asset);
              }
              skim.asset = Some(asset);
              frame.map(|image| Preview {
                item: request.target.item,
                source_ms: actual,
                tape_ms: request.target.tape_ms,
                point: request.target.point,
                image,
              })
            });
            skim.failed = skim.asset.is_none();
            skim.replace(frame, cx);
            cx.notify();
          }
          skim.busy = !skim.failed && skim.request().is_some_and(|next| next != request);
          skim.busy
        }) else {
          break;
        };
      }
    })
    .detach();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn skimming_maps_the_whole_thumbnail_to_playable_source_times() {
    assert_eq!(source_time(8100, 8600, -0.2), 8100);
    assert_eq!(source_time(8100, 8600, 0.25), 8225);
    assert_eq!(source_time(8100, 8600, 0.5), 8350);
    assert_eq!(source_time(8100, 8600, 1.), 8599);
    assert_eq!(source_time(8100, 8101, 1.2), 8100);
    assert_eq!(source_time(u64::MAX - 100, u64::MAX, 1.), u64::MAX - 1);
  }

  #[test]
  fn moving_within_a_row_can_show_intermediate_frames_but_leaving_discards_them() {
    let mut skim = Skimmer {
      target: Some(Target {
        item: Item::Clip(2),
        source_ms: 4100,
        point: None,
        tape_ms: None,
      }),
      ..Default::default()
    };
    let first = skim.request().unwrap();
    skim.target = Some(Target {
      item: Item::Clip(2),
      source_ms: 4600,
      point: None,
      tape_ms: None,
    });
    assert!(skim.accepts(first));
    assert_ne!(skim.request(), Some(first));
    skim.target = Some(Target {
      item: Item::File(2),
      ..first.target
    });
    assert!(!skim.accepts(first));
    skim.target = None;
    assert!(!skim.accepts(first));
    skim.target = Some(Target {
      item: Item::Clip(5),
      source_ms: 4600,
      point: None,
      tape_ms: None,
    });
    assert!(!skim.accepts(first));
    skim.generation += 1;
    skim.target = Some(first.target);
    assert!(!skim.accepts(first));
  }

  #[test]
  fn skim_notes_use_source_time_and_expire_at_their_exclusive_end() {
    let note = |time_ms, end_ms| TimePoint {
      time_ms,
      end_ms,
      description: String::new(),
    };
    let points = [note(4700, None), note(4000, Some(6200))];
    assert!(active_note(&points, 3999).is_none());
    assert_eq!(active_note(&points, 4000).unwrap().time_ms, 4000);
    assert_eq!(active_note(&points, 4900).unwrap().time_ms, 4700);
    assert_eq!(active_note(&points, 5700).unwrap().time_ms, 4000);
    assert!(active_note(&points, 6200).is_none());
  }
}
