//! One worker primes approaching cuts during playback or reads the
//! second visible frame during a paired seek. Rolling playback never
//! waits for a speculative cut. Only the render worker adopts readers.
use super::{Mode, Request, Subject, Visibility};
use review_core::{Cut, Id, MediaKind, Object, Project, Time};
use review_media::{MediaRoot, PreparedVideo};
use std::collections::BTreeMap;
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
  mpsc::{self, Receiver, SyncSender},
};

mod comparison;
mod seams;
use seams::Seams;

type Read = Box<dyn FnOnce() + Send>;

const LEAD_MS: u64 = 900;
// Service logins, verification and keyframe seeks can take longer than
// one second. Start one existing plan earlier, with the same byte limit.
const SERVICE_LEAD_MS: u64 = 2800;

struct Plan {
  project: Arc<Project>,
  root: MediaRoot,
  proxies: review_media::ProxyFiles,
  visibility: Visibility,
  mode: Mode,
  shot: Id,
  local: Time,
  previous: Option<(Id, Time)>,
  measure: bool,
  cancelled: Arc<AtomicBool>,
  reply: SyncSender<PreparedVideo>,
}

struct Pending {
  epoch: u64,
  due: Time,
  cancelled: Arc<AtomicBool>,
  ready: Receiver<PreparedVideo>,
}

impl Drop for Pending {
  fn drop(&mut self) {
    self.cancelled.store(true, Ordering::Relaxed);
  }
}

#[derive(Default)]
pub(super) struct Incoming {
  worker: Option<SyncSender<Read>>,
  pending: Option<Pending>,
  seams: Option<Seams>,
  service_cut: Option<(u64, Id, bool)>,
}

// First grid sample of the incoming picture. At an exact dissolve
// boundary only the outgoing shot is visible through the taking camera.
fn first_sample(cut: &Cut, step: Time, mode: Mode) -> Option<Time> {
  let start = cut.span.start;
  let grid = step.times(start.index_of(step).ok()?).ok()?;
  let due = if grid < start || (mode == Mode::Camera && cut.transition.is_some()) {
    grid.plus(step).ok()?
  } else {
    grid
  };
  (due < cut.span.end().ok()?).then_some(due)
}

impl Plan {
  fn prepare(&self) {
    if self.cancelled.load(Ordering::Relaxed) {
      return;
    }
    let Ok(mut picture) = self.project.picture(&self.shot, self.local) else {
      return;
    };
    self
      .visibility
      .picture(&self.project, &mut picture, self.mode);
    // Splitting an advancing recording into shots often needs no seek.
    let mut last = BTreeMap::new();
    if let Some((previous, at)) = &self.previous
      && let Ok(mut before) = self.project.picture(previous, *at)
    {
      self
        .visibility
        .picture(&self.project, &mut before, self.mode);
      for sample in before.sources() {
        last.insert(sample.media.clone(), sample.at);
      }
    }
    let mut remaining = PreparedVideo::SAMPLE_BUDGET;
    let mut attempts = 0;
    for sample in picture.sources() {
      if attempts == PreparedVideo::LIMIT || self.cancelled.load(Ordering::Relaxed) {
        break;
      }
      let Ok(Object::Media(media)) = self.project.get(&sample.media).map(|entry| &entry.object)
      else {
        continue;
      };
      let MediaKind::Video { size, .. } = media.media else {
        continue;
      };
      let proxy = self.proxies.find(&sample.media, media, sample.at);
      let size = proxy.map_or(size, |file| file.index.size);
      if !PreparedVideo::fits(size, remaining) {
        continue;
      }
      if last.get(&sample.media).is_some_and(|at| {
        let from = self.proxies.find(&sample.media, media, *at);
        let continuous = from.map(|f| &f.path) == proxy.map(|f| &f.path);
        continuous
          && sample
            .at
            .sample_since(*at)
            .is_ok_and(|gap| gap <= Time::millis(100))
      }) {
        continue;
      }
      attempts += 1;
      let current = || !self.cancelled.load(Ordering::Relaxed);
      let prepared = match proxy {
        Some(file) => self
          .root
          .prepare_proxy_while(media, file, sample.at, self.measure, current),
        None => self
          .root
          .prepare_video_while(media, sample.at, self.measure, current),
      };
      let Ok(prepared) = prepared else {
        continue;
      };
      let Some(left) = remaining.checked_sub(prepared.retained_bytes()) else {
        break;
      };
      remaining = left;
      // Send each cursor immediately. A slow or unavailable foreground
      // must not hold an already prepared background past the cut.
      if self.reply.try_send(prepared).is_err() {
        break;
      }
      last.insert(sample.media.clone(), sample.at);
    }
  }
}

fn launch() -> Option<SyncSender<Read>> {
  let (tx, rx) = mpsc::sync_channel::<Read>(1);
  std::thread::Builder::new()
    .name("incoming video".into())
    .spawn(move || {
      while let Ok(read) = rx.recv() {
        read();
      }
    })
    .ok()?;
  Some(tx)
}

impl Incoming {
  fn dispatch(&mut self, read: impl FnOnce() + Send + 'static) -> bool {
    if self.worker.is_none() {
      self.worker = launch();
    }
    self
      .worker
      .as_ref()
      .is_some_and(|worker| worker.try_send(Box::new(read)).is_ok())
  }

  pub(super) fn cancel(&mut self) {
    self.seams = None;
    self.service_cut = None;
    self.pending = None;
  }

  pub(super) fn revise(&mut self, epoch: u64, advancing: bool) {
    if !advancing || self.pending.as_ref().is_some_and(|p| p.epoch != epoch) {
      self.cancel();
    }
  }

  pub(super) fn take(&mut self, epoch: u64, at: Time) -> Vec<PreparedVideo> {
    self.revise(epoch, true);
    if self.pending.as_ref().is_none_or(|p| p.due > at) {
      return Vec::new();
    }
    let pending = self.pending.take().expect("pending cut");
    let ready = pending.ready.try_iter();
    if pending.due == at {
      ready.collect()
    } else if at
      .sample_since(pending.due)
      .is_ok_and(|d| d <= Time::millis(200))
    {
      ready.map(PreparedVideo::after_skipped_entry).collect()
    } else {
      Vec::new()
    }
  }

  fn needs_service(
    &mut self,
    epoch: u64,
    project: &Project,
    sequence: &Id,
    cut: &Cut,
    root: &MediaRoot,
  ) -> bool {
    if let Some((pending, placement, service)) = &self.service_cut
      && *pending == epoch
      && placement == &cut.placement
    {
      return *service;
    }
    // Inspect actual recording routes once per placement. An unrelated
    // remote folder or a remote still does not change local playback.
    let service = root.has_services() && project.recording_routes(sequence, cut).is_ok_and(|routes| {
      routes.iter().any(|(id, _)| {
        matches!(project.get(id).map(|e| &e.object), Ok(Object::Media(m)) if root.on_service(m.folder.as_ref()))
      })
    });
    self.service_cut = Some((epoch, cut.placement.clone(), service));
    service
  }

  pub(super) fn schedule(
    &mut self,
    job: &Request,
    root: &MediaRoot,
    proxies: &review_media::ProxyFiles,
  ) {
    let Subject::Sequence(id) = &job.subject else {
      return;
    };
    if !job.advancing || self.pending.is_some() {
      return;
    }
    let project = if job.project.sequence(id).is_ok() {
      &job.project
    } else if let Some(other) = &job.reference {
      other
    } else {
      return;
    };
    let (Ok(cuts), Ok(seq)) = (project.cut_list(id), project.sequence(id)) else {
      return;
    };
    let step = seq.frame_duration;
    let n = cuts.partition_point(|cut| cut.span.start <= job.at);
    let previous = n.checked_sub(1).and_then(|i| cuts.get(i));
    let next = cuts
      .get(n)
      .and_then(|cut| Some((cut, first_sample(cut, step, job.mode)?)));
    let mut change = next;
    if !proxies.is_empty()
      && let Some(cut) = previous
    {
      if !self.seams.as_ref().is_some_and(|s| s.on(job.epoch, cut)) {
        self.seams = Some(Seams::build(job.epoch, project, id, cut, step, proxies));
      }
      if let Some(due) = self.seams.as_ref().and_then(|s| s.next(job.at))
        && next.is_none_or(|(_, cut_due)| due < cut_due)
        && due
          .sample_since(job.at)
          .is_ok_and(|lead| lead >= Time::millis(80))
      {
        change = Some((cut, due));
      }
    }
    let Some((cut, due)) = change else {
      return;
    };
    let Ok(lead) = due.sample_since(job.at) else {
      return;
    };
    if lead < Time::millis(80)
      || lead > Time::millis(SERVICE_LEAD_MS)
      || (lead > Time::millis(LEAD_MS) && !self.needs_service(job.epoch, project, id, cut, root))
    {
      return;
    }
    let Ok(local) = due.sample_since(cut.span.start) else {
      return;
    };
    let previous = due.minus(step).ok().and_then(|t| {
      let c = previous?;
      Some((c.shot.clone(), t.sample_since(c.span.start).ok()?))
    });
    let (reply, ready) = mpsc::sync_channel(PreparedVideo::LIMIT);
    let cancelled = Arc::new(AtomicBool::new(false));
    let plan = Plan {
      project: project.clone(),
      root: root.clone(),
      proxies: proxies.clone(),
      visibility: job.visibility.clone(),
      mode: job.mode,
      shot: cut.shot.clone(),
      local,
      previous,
      measure: job.measurement.is_some(),
      cancelled: cancelled.clone(),
      reply,
    };
    if self.dispatch(move || plan.prepare()) {
      self.pending = Some(Pending {
        due,
        epoch: job.epoch,
        ready,
        cancelled,
      });
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Blend, Easing, Span, Transition};

  #[test]
  fn only_a_placement_that_uses_a_service_video_needs_extra_lead() -> anyhow::Result<()> {
    use review_core::{Edit, Media, Size};
    let dir = tempfile::tempdir()?;
    let camera: Id = "camera".parse().unwrap();
    let sequence: Id = "film".parse().unwrap();
    let local = MediaRoot::new(dir.path())?.with_folders(
      [
        (camera.clone(), dir.path().canonicalize()?),
        ("unused".parse().unwrap(), "s3://sample/tables".into()),
      ]
      .into(),
    );
    let service = local
      .clone()
      .with_folders([(camera.clone(), "s3://sample/video".into())].into());
    let size = Size {
      width: 320,
      height: 180,
    };
    let duration = Time::seconds(4);
    let cut = Cut {
      shot: "take".parse().unwrap(),
      placement: "next".parse().unwrap(),
      span: Span {
        start: duration,
        duration,
      },
      transition: None,
    };
    let project = Project::default().edit(&[
      Edit::Create {
        id: "video".parse().unwrap(),
        name: "Recording".into(),
        object: Object::Media(Media {
          folder: Some(camera),
          path: "camera.mp4".into(),
          media: MediaKind::Video {
            size,
            duration,
            has_audio: false,
          },
          identity: None,
        }),
      },
      Edit::Create {
        id: cut.shot.clone(),
        name: "Next shot".into(),
        object: serde_json::from_value(serde_json::json!({
          "kind":"shot","source":"video","size":size,"duration":duration
        }))?,
      },
    ])?;
    let mut incoming = Incoming::default();
    assert!(!incoming.needs_service(1, &project, &sequence, &cut, &local));
    assert!(incoming.needs_service(2, &project, &sequence, &cut, &service));
    incoming.cancel();
    assert!(!incoming.needs_service(2, &project, &sequence, &cut, &local));
    Ok(())
  }

  #[test]
  fn prepare_the_first_visible_input_on_the_sequence_grid() {
    let step = Time::new(1, 25).unwrap();
    let mut cut = Cut {
      shot: "take".parse().unwrap(),
      placement: "next".parse().unwrap(),
      span: Span {
        start: Time::seconds(1),
        duration: Time::seconds(3),
      },
      transition: None,
    };
    assert_eq!(
      first_sample(&cut, step, Mode::Camera),
      Some(Time::seconds(1))
    );
    cut.transition = Some(Transition {
      from: "opening".parse().unwrap(),
      duration: Time::seconds(1),
      blend: Blend::Dissolve,
      easing: Easing::Smooth,
    });
    assert_eq!(
      first_sample(&cut, step, Mode::Camera),
      Some(Time::millis(1040))
    );
    assert_eq!(
      first_sample(&cut, step, Mode::Canvas),
      Some(Time::seconds(1))
    );
    cut.span.start = Time::millis(1021);
    for mode in [Mode::Camera, Mode::Canvas, Mode::Scene] {
      assert_eq!(first_sample(&cut, step, mode), Some(Time::millis(1040)));
    }
    cut.transition = None;
    cut.span.duration = Time::millis(12);
    assert_eq!(first_sample(&cut, step, Mode::Camera), None);
  }

  #[test]
  fn an_absent_decoder_does_not_reserve_the_next_cut() {
    let (reply, ready) = mpsc::sync_channel(1);
    let due = Time::seconds(1);
    let mut incoming = Incoming {
      pending: Some(Pending {
        epoch: 7,
        due,
        ready,
        cancelled: Arc::new(AtomicBool::new(false)),
      }),
      ..Incoming::default()
    };
    drop(reply);
    assert!(incoming.take(7, due).is_empty());
    assert!(incoming.pending.is_none());
  }

  #[test]
  fn a_late_read_cannot_hold_a_cut_or_survive_a_replacement() {
    for (epoch, advancing) in [(2, true), (1, false), (1, true)] {
      let mut incoming = Incoming::default();
      let (reply, ready) = mpsc::sync_channel(1);
      let cancelled = Arc::new(AtomicBool::new(false));
      incoming.pending = Some(Pending {
        epoch: 1,
        due: Time::seconds(3),
        ready,
        cancelled: cancelled.clone(),
      });
      assert!(incoming.take(1, Time::seconds(2)).is_empty());
      assert!(!cancelled.load(Ordering::Relaxed));
      incoming.revise(epoch, advancing);
      if epoch == 1 && advancing {
        assert!(incoming.pending.is_some());
        // Sender stays open. A blocking receive would wait forever here.
        assert!(incoming.take(epoch, Time::seconds(3)).is_empty());
      }
      assert!(incoming.pending.is_none());
      assert!(cancelled.load(Ordering::Relaxed));
      drop(reply);
    }
  }
}
