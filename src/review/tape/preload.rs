//! Manual navigation always lands at the first frame, even when stepping
//! backward. Reverse Source Tape playback needs the last frame instead.
//! Keep those requests distinct so a manual jump never resumes playback.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum PreloadStatus {
  Preparing,
  Ready,
  Failed,
}

#[derive(Default)]
pub(super) struct Neighbors {
  primary: Option<Neighbor>,
  previous: Option<Neighbor>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
  Next,
  Previous,
  Reverse,
}

impl Neighbors {
  fn slot(&mut self, target: Target) -> &mut Option<Neighbor> {
    match target {
      Target::Next | Target::Reverse => &mut self.primary,
      Target::Previous => &mut self.previous,
    }
  }

  fn statuses(&self) -> [Option<PreloadStatus>; 2] {
    [&self.primary, &self.previous].map(|slot| slot.as_ref().map(|n| n.state.status()))
  }
}

struct Neighbor {
  request: std::rc::Rc<()>,
  path: PathBuf,
  range: Option<std::ops::Range<u64>>,
  index: usize,
  reverse: bool,
  state: Preparation,
}

pub(super) enum Preparation {
  Opening,
  Loaded(WarmClip, f32),
  Failed(String),
}

impl Preparation {
  fn status(&self) -> PreloadStatus {
    match self {
      Self::Failed(_) => PreloadStatus::Failed,
      Self::Loaded(warm, _) if warm.ready() => PreloadStatus::Ready,
      _ => PreloadStatus::Preparing,
    }
  }

  // A failed open must also resolve a pending automatic handoff.
  fn settled(&mut self) -> bool {
    match self {
      Self::Opening => false,
      Self::Failed(_) => true,
      Self::Loaded(warm, _) => match warm.prepare() {
        Ok(ready) => ready,
        Err(error) => {
          *self = Self::Failed(error);
          true
        }
      },
    }
  }
}

impl SourceTape {
  pub(in crate::review) fn neighbor_ready(&self) -> bool {
    self
      .neighbors
      .statuses()
      .contains(&Some(PreloadStatus::Ready))
  }

  // Directory changes can reuse a list index. Validate the file and trim
  // again at selection time, without waiting for a speculative seek.
  pub(in crate::review) fn take_prepared(
    &mut self,
    index: usize,
    path: &std::path::Path,
    range: Option<std::ops::Range<u64>>,
  ) -> Option<WarmClip> {
    if self.landing.is_some() {
      return None;
    }
    let neighbors = &mut self.neighbors;
    let slot = [&mut neighbors.primary, &mut neighbors.previous]
      .into_iter()
      .find(|slot| {
        slot
          .as_ref()
          .is_some_and(|n| !n.reverse && n.index == index && n.path == path && n.range == range)
      })?;
    if !slot.as_mut()?.state.settled() {
      return None;
    }
    match slot.take()?.state {
      Preparation::Loaded(warm, _) => Some(warm),
      _ => None,
    }
  }
}

impl Review {
  pub(super) fn tape_neighbor(&self, reverse: bool) -> Option<usize> {
    if self.files.active() {
      return if self.files.file_tape_enabled() {
        self.files.adjacent_file(reverse, false)
      } else {
        self.files.adjacent_visible_file(reverse)
      };
    }
    let row = self
      .current_row()?
      .checked_add_signed(if reverse { -1 } else { 1 })?;
    self.tape.map.entry(row).map(|item| item.index)
  }

  pub(in crate::review) fn manual_preload(&self, previous: bool) -> Option<PreloadStatus> {
    if self.preview.is_some() || self.comparison.active() {
      return None;
    }
    let slots = &self.tape.neighbors;
    let slot = if previous {
      &slots.previous
    } else {
      &slots.primary
    };
    let n = slot.as_ref()?;
    (!n.reverse && self.tape_neighbor(previous) == Some(n.index)).then(|| n.state.status())
  }

  // A manual swap leaves the outgoing player detached. Put it straight in
  // the matching slot when possible, keeping the same two-player limit.
  pub(in crate::review) fn keep_return_player(&mut self, origin: Option<usize>, warm: WarmClip) {
    let Some(index) = origin else { return };
    if self.preview.is_some() || !warm.parked_at_start() {
      return;
    }
    let target = if self.tape_neighbor(true) == Some(index) {
      Target::Previous
    } else if self.tape_neighbor(false) == Some(index) {
      Target::Next
    } else {
      return;
    };
    let asset = warm.asset();
    let (path, range) = if self.files.active() {
      let Some(path) = self.files.path(index) else {
        return;
      };
      (path.to_owned(), None)
    } else {
      let clip = self.playback_clip(index);
      if asset.start_ms != clip.start_ms || asset.end_ms != clip.end_ms {
        return;
      }
      let Some(root) = &self.source_dir else { return };
      let Ok(path) = clip.media_path(root) else {
        return;
      };
      (path, Some(clip.start_ms..clip.end_ms))
    };
    let aspect_ratio = asset.aspect_ratio;
    *self.tape.neighbors.slot(target) = Some(Neighbor {
      request: std::rc::Rc::new(()),
      index,
      path,
      range,
      reverse: false,
      state: Preparation::Loaded(warm, aspect_ratio),
    });
  }

  // Prepare the automatic handoff first. Start a second player only when
  // the first has settled and a manual jump can use it.
  pub(super) fn poll_neighbors(
    &mut self,
    continuous: bool,
    cx: &mut Context<Self>,
  ) -> Option<(usize, Preparation, f32)> {
    let rate = self.transport_rate();
    let reverse = continuous
      && (rate < 0.
        || (rate == 0.
          && self.preview.is_some()
          && self
            .tape
            .neighbors
            .primary
            .as_ref()
            .is_some_and(|n| n.reverse)));
    let primary = if reverse {
      Target::Reverse
    } else {
      Target::Next
    };
    let before = self.tape.neighbors.statuses();
    let index = self.tape_neighbor(reverse);
    self.prepare_neighbor(primary, index, cx);
    let settled = self
      .tape
      .neighbors
      .primary
      .as_mut()
      .is_none_or(|n| n.state.settled());
    let previous = (self.preview.is_none()
      && (!continuous || rate == 0.)
      && (settled || self.tape.neighbors.previous.is_some()))
    .then(|| self.tape_neighbor(true))
    .flatten();
    self.prepare_neighbor(Target::Previous, previous, cx);
    if let Some(n) = &mut self.tape.neighbors.previous {
      n.state.settled();
    }
    if self.preview.is_none() && before != self.tape.neighbors.statuses() {
      cx.notify();
    }
    if index.is_none() {
      self.tape.waiting_rate = None;
      return None;
    }
    if !settled {
      return None;
    }
    let rate = self.tape.waiting_rate.take()?;
    let next = self.tape.neighbors.primary.take()?;
    Some((next.index, next.state, rate))
  }

  fn prepare_neighbor(&mut self, target: Target, index: Option<usize>, cx: &mut Context<Self>) {
    let slot = self.tape.neighbors.slot(target);
    let reverse = target == Target::Reverse;
    if slot
      .as_ref()
      .is_some_and(|n| Some(n.index) == index && n.reverse == reverse)
    {
      return;
    }
    *slot = None;
    let Some(index) = index else { return };
    let (path, clip) = if self.files.active() {
      let Some(path) = self.files.path(index) else {
        return;
      };
      (path.to_owned(), None)
    } else {
      let Some(path) = self.source_dir.clone() else {
        return;
      };
      (path, Some(self.playback_clip(index)))
    };
    // A rescan can reuse the same row for another recording while the
    // original asset is still opening on the background executor.
    let request = std::rc::Rc::new(());
    let generation = self.media_generation;
    let (media_path, range) = if let Some(clip) = &clip {
      let Ok(media_path) = clip.media_path(&path) else {
        return;
      };
      (media_path, Some(clip.start_ms..clip.end_ms))
    } else {
      (path.clone(), None)
    };
    *self.tape.neighbors.slot(target) = Some(Neighbor {
      request: request.clone(),
      path: media_path,
      range,
      index,
      reverse,
      state: Preparation::Opening,
    });
    let work = cx.background_spawn(async move {
      match clip {
        Some(clip) => media::prepare_media(&path, &clip),
        None => media::prepare_file(&path),
      }
    });
    cx.spawn(async move |view, cx| {
      let result = work.await;
      let _ = view.update(cx, |view, cx| {
        let Some(next) = view.tape.neighbors.slot(target) else {
          return;
        };
        if view.media_generation != generation
          || !std::rc::Rc::ptr_eq(&next.request, &request)
          || !matches!(next.state, Preparation::Opening)
        {
          return;
        }
        let Ok(player) = &view.player else { return };
        next.state = result
          .and_then(|asset| {
            let aspect_ratio = asset.aspect_ratio;
            player
              .warm(asset, reverse)
              .map(|warm| Preparation::Loaded(warm, aspect_ratio))
          })
          .unwrap_or_else(Preparation::Failed);
        view.refresh_player(cx);
        cx.notify();
      });
    })
    .detach();
  }
}
