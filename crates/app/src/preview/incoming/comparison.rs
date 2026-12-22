//! Resolve and mask both frames before asking for an independent seek.
//! The render worker still owns the GPU, draws both sides and publishes
//! one coherent pair. No video or result can cross request boundaries.
use super::super::{Pane, Request, ViewSample, Wake};
use super::Incoming;
use review_core::{Media, MediaKind, Object, Time};
use review_media::{Engine, MediaRoot, PreparedVideo, ProxyFiles};
use std::{
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError},
  },
  time::Duration,
};

pub(in crate::preview) struct ComparisonRead {
  claimed: Arc<AtomicBool>,
  ready: Receiver<PreparedVideo>,
}

impl ComparisonRead {
  fn start(
    incoming: &mut Incoming,
    read: impl FnOnce() -> Option<PreparedVideo> + Send + 'static,
  ) -> Option<Self> {
    let (reply, ready) = mpsc::sync_channel(1);
    let claimed = Arc::new(AtomicBool::new(false));
    let worker = claimed.clone();
    incoming
      .dispatch(move || {
        if !worker.swap(true, Ordering::Relaxed)
          && let Some(video) = read()
        {
          let _ = reply.try_send(video);
        }
      })
      .then_some(Self { claimed, ready })
  }

  pub(in crate::preview) fn finish(self, current: &dyn Fn() -> bool) -> Option<PreparedVideo> {
    // If the worker is still on an earlier cut, claim this seek locally.
    // It must never sit behind unrelated work or be decoded twice.
    if !self.claimed.swap(true, Ordering::Relaxed) {
      return None;
    }
    // This is the actual visible sample. Wait only on the render thread
    // and let a release, new project or playback cancel this request.
    while current() {
      match self.ready.recv_timeout(Duration::from_millis(2)) {
        Ok(video) => return Some(video),
        Err(RecvTimeoutError::Timeout) => continue,
        Err(RecvTimeoutError::Disconnected) => break,
      }
    }
    None
  }
}

fn cold_inputs<'a>(
  engine: &Engine,
  pane: &Pane<'a>,
  proxies: &ProxyFiles,
) -> Vec<(&'a Media, Time)> {
  let Ok(ViewSample::Sequence(frame, _)) = &pane.sample else {
    return Vec::new();
  };
  frame
    .sources()
    .into_iter()
    .filter_map(|s| {
      let Object::Media(media) = &pane.project.get(&s.media).ok()?.object else {
        return None;
      };
      let MediaKind::Video { size, .. } = media.media else {
        return None;
      };
      (PreparedVideo::fits(size, PreparedVideo::SAMPLE_BUDGET)
        && proxies.find(&s.media, media, s.at).is_none()
        && !engine.can_continue_video(media, s.at))
      .then_some((media, s.at))
    })
    .collect()
}

impl Incoming {
  pub(in crate::preview) fn comparison(
    &mut self,
    engine: &Engine,
    job: &Request,
    live: Option<&Pane<'_>>,
    other: Option<&Pane<'_>>,
    root: &MediaRoot,
    proxies: &ProxyFiles,
  ) -> Option<ComparisonRead> {
    if job.advancing
      || !matches!(job.wake, Some((_, Wake::Scrub | Wake::Seek)))
      || job.mode != super::Mode::Camera
    {
      return None;
    }
    let (live, other) = (live?, other?);
    let primary = cold_inputs(engine, live, proxies);
    if primary.is_empty() {
      return None;
    }
    // Equal media at one instant can share the first pane's held frame,
    // even if their labels, shots, crops or grades differ.
    let (media, at) = cold_inputs(engine, other, proxies)
      .into_iter()
      .find(|sample| !primary.contains(sample))?;
    let media = media.clone();
    let root = root.clone();
    let measure = job.measurement.is_some();
    ComparisonRead::start(self, move || root.prepare_video(&media, at, measure).ok())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn do_not_queue_a_visible_seek_behind_an_earlier_read() {
    let (worker, queued) = mpsc::sync_channel(1);
    let mut incoming = Incoming {
      worker: Some(worker),
      ..Incoming::default()
    };
    let late = ComparisonRead::start(&mut incoming, || panic!("seek already completed locally"))
      .expect("queue one read");
    assert!(ComparisonRead::start(&mut incoming, || None).is_none());
    assert!(late.finish(&|| true).is_none());
    queued.recv().unwrap()();
  }

  #[test]
  fn a_release_cancels_the_wait_for_an_old_reference() {
    let mut incoming = Incoming::default();
    let (started, pending) = mpsc::sync_channel(1);
    let (unblock, hold) = mpsc::sync_channel(1);
    let active = ComparisonRead::start(&mut incoming, move || {
      started.send(()).unwrap();
      let _ = hold.recv_timeout(Duration::from_secs(3));
      None
    })
    .unwrap();
    pending.recv_timeout(Duration::from_secs(3)).unwrap();
    let count = std::cell::Cell::new(0);
    assert!(
      active
        .finish(&|| {
          count.set(count.get() + 1);
          count.get() == 1
        })
        .is_none()
    );
    assert_eq!(count.get(), 2);
    unblock.send(()).unwrap();
  }

  #[test]
  fn a_missing_video_falls_back_to_the_normal_draw() {
    let mut incoming = Incoming::default();
    let (started, pending) = mpsc::sync_channel(1);
    let read = ComparisonRead::start(&mut incoming, move || {
      started.send(()).unwrap();
      None
    })
    .unwrap();
    pending.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(read.finish(&|| true).is_none());
  }
}
