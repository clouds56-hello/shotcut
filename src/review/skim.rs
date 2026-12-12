use super::*;
use gpui::{ObjectFit, RenderImage};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
  index: usize,
  source_ms: u64,
  point: Option<usize>,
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
  pub(super) index: usize,
  pub(super) source_ms: u64,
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
}

// The right edge is still inside this clip, even if the next clip starts there.
fn source_time(start: u64, end: u64, fraction: f32) -> u64 {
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
    self.generation == request.generation && self.hovering(request.target.index)
  }

  pub(super) fn hovering(&self, index: usize) -> bool {
    self.target.is_some_and(|target| target.index == index)
  }

  pub(super) fn marker(&self, index: usize) -> Option<usize> {
    self.target.filter(|target| target.index == index)?.point
  }

  pub(super) fn preview(&self, index: usize) -> Option<&Preview> {
    self.preview.as_ref().filter(|frame| frame.index == index)
  }

  pub(super) fn label(&self, index: usize) -> Option<String> {
    let target = self.target.filter(|target| target.index == index)?;
    Some(if self.failed || (!self.busy && self.preview.is_none()) {
      "Unavailable".into()
    } else {
      format_time(target.source_ms)
    })
  }

  pub(super) fn fraction(&self, index: usize, clip: &Clip) -> Option<f32> {
    let target = self.target.filter(|target| target.index == index)?;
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
    self.replace(None, cx);
    self.asset = None;
    self.failed = false;
    true
  }
}

impl Preview {
  pub(super) fn caption(&self, clip: &Clip, visible: &[usize]) -> Div {
    let row = visible.binary_search(&self.index).unwrap_or_default() + 1;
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
    let image = self.image.clone();
    div()
      .absolute()
      .inset_0()
      .bg(rgb(0x050607))
      .overflow_hidden()
      .child(
        canvas(
          |_, _, _| {},
          move |bounds, (), window, _| {
            let fit = ObjectFit::Contain.get_bounds(bounds, image.size(0));
            let _ = window.paint_image(bounds, fit, Default::default(), image, 0, false);
          },
        )
        .size_full(),
      )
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

  pub(super) fn check_skim(&mut self, pool_visible: bool, window: &Window, cx: &mut App) {
    if self.skim.target.is_some()
      && (!pool_visible
        || !window.is_window_hovered()
        || self.skim.pool_offset != self.scroll.0.borrow().base_handle.offset().y)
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

  pub(super) fn viewer_skim(&self) -> Option<&Preview> {
    self
      .skim
      .preview
      .as_ref()
      .filter(|_| self.skim.large && self.can_show_skim())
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
    let target = Target {
      index,
      source_ms,
      point,
    };
    if self.skim.target == Some(target) {
      return;
    }
    if !self.skim.hovering(index) {
      self.skim.clear(cx);
      self.skim.large = self.can_show_skim();
    }
    self.skim.pool_offset = self.scroll.0.borrow().base_handle.offset().y;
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
      if cold {
        cx.background_executor()
          .timer(Duration::from_millis(75))
          .await;
      }
      loop {
        let Ok(Some((request, work))) = view.update(cx, |view, cx| {
          let (Some(request), Some(directory)) = (view.skim.request(), view.source_dir.as_ref())
          else {
            view.skim.busy = false;
            return None;
          };
          let prepared = view.skim.asset.take();
          let target = request.target;
          let source = prepared
            .is_none()
            .then(|| (directory.clone(), view.library.clips[target.index].clone()));
          let large = view.skim.large;
          let work = cx.background_spawn(async move {
            let media = prepared.or_else(|| {
              let (directory, clip) = source?;
              media::prepare_media(&directory, &clip).ok()
            })?;
            let frame = if large {
              media.skim_frame(target.source_ms)
            } else {
              media.thumbnail(target.source_ms)
            };
            Some((
              media,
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
            let frame = result.and_then(|(asset, frame)| {
              skim.asset = Some(asset);
              frame
            });
            skim.failed = skim.asset.is_none();
            skim.replace(
              frame.map(|image| Preview {
                index: request.target.index,
                source_ms: request.target.source_ms,
                point: request.target.point,
                image,
              }),
              cx,
            );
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
        index: 2,
        source_ms: 4100,
        point: None,
      }),
      ..Default::default()
    };
    let first = skim.request().unwrap();
    skim.target = Some(Target {
      index: 2,
      source_ms: 4600,
      point: None,
    });
    assert!(skim.accepts(first));
    assert_ne!(skim.request(), Some(first));
    skim.target = None;
    assert!(!skim.accepts(first));
    skim.target = Some(Target {
      index: 5,
      source_ms: 4600,
      point: None,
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
