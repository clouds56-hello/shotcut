//! A small bounded queue separates decoding from presentation. Dropping a
//! monitor interrupts its decoders, including a producer waiting for the UI.
use super::*;
use crate::media::MusicPlayer;
use std::{
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
  },
  time::Instant,
};

enum Event {
  Audio(PathBuf, u64),
  Picture(u64, render::Frame),
  Complete,
  Failed(String),
}

pub(super) struct Monitor {
  pub time: u64,
  pub rate: f32,
  pub image: Option<Arc<gpui::RenderImage>>,
  pub pending: bool,
  pub end: bool,
  drained: bool,
  pub failed: Option<String>,
  pub settings: Option<music::MusicSettings>,
  bounds: Range<u64>,
  rx: Receiver<Event>,
  next: Option<(u64, render::Frame)>,
  stop: Arc<AtomicBool>,
  clock: Option<(Instant, u64)>,
  audio: Option<(MusicPlayer, u64)>,
  queued_audio: Option<(MusicPlayer, u64)>,
}

impl Drop for Monitor {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Release)
  }
}

impl Monitor {
  pub fn start(
    plan: render::Plan,
    view: View,
    time: u64,
    rate: f32,
    bounds: Range<u64>,
    cache: PathBuf,
    settings: Option<music::MusicSettings>,
  ) -> Self {
    let (tx, rx) = mpsc::sync_channel(6);
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let reverse = rate < 0.;
    let span = bounds.clone();
    let t = time.clamp(span.start, span.end - 1);
    std::thread::spawn(move || {
      let send = |event| tx.send(event).map_err(|_| "Viewer closed.".to_owned());
      let run = || -> Result<(), String> {
        if rate == 0. {
          // Coalesce fine scrubs before allocating a decoder and a Metal context.
          std::thread::sleep(Duration::from_millis(24));
          if cancel.load(Ordering::Acquire) {
            return Ok(());
          }
          return render::stream(&plan, t..t + 1, 1280, view, &cancel, |at, f| {
            send(Event::Picture(at, f))
          });
        }
        if rate == 1. {
          // Preparing a long source tape in full can delay the first picture
          // by minutes. Stay one audio block ahead of the bounded video queue.
          const BLOCK: u64 = 8_000;
          return std::thread::scope(|scope| {
            let (writer, reader) = mpsc::sync_channel(1);
            let plan = &plan;
            let cancel = &cancel;
            let cache = &cache;
            let span = &span;
            scope.spawn(move || {
              let mut start = span.start + (t - span.start) / BLOCK * BLOCK;
              while start < span.end && !cancel.load(Ordering::Acquire) {
                let end = start.saturating_add(BLOCK).min(span.end);
                let result = render::cached_audio(plan, start..end, cache, cancel);
                let failed = result.is_err();
                if writer.send(result.map(|path| (path, start, end))).is_err() || failed {
                  break;
                }
                start = end;
              }
            });
            let mut until = 0;
            render::stream(plan, t..span.end, 960, view, cancel, |at, f| {
              if at >= until {
                let (path, start, end) = reader.recv().map_err(|_| "Audio worker stopped.")??;
                send(Event::Audio(path, start))?;
                until = end;
              }
              send(Event::Picture(at, f))
            })
          });
        }
        if reverse {
          let mut end = t + 1;
          while end > span.start && !cancel.load(Ordering::Acquire) {
            let start = render::clock::reverse_block_start(span.start, end);
            let mut block = Vec::new();
            render::stream(&plan, start..end, 640, view, &cancel, |at, f| {
              block.push((at, f));
              Ok(())
            })?;
            for (at, f) in block.into_iter().rev() {
              send(Event::Picture(at, f))?
            }
            end = start;
          }
          Ok(())
        } else {
          render::stream(&plan, t..span.end, 960, view, &cancel, |at, f| {
            send(Event::Picture(at, f))
          })
        }
      };
      let result = run();
      let _ = send(match result {
        Ok(()) => Event::Complete,
        Err(e) => Event::Failed(e),
      });
    });
    Self {
      time,
      rate,
      image: None,
      pending: true,
      end: false,
      drained: false,
      failed: None,
      settings,
      bounds,
      rx,
      next: None,
      stop,
      clock: None,
      audio: None,
      queued_audio: None,
    }
  }
  pub fn mute(&self, muted: bool) {
    if let Some((a, _)) = &self.audio {
      a.set_volume(if muted { 0. } else { 1. })
    }
  }
  pub fn pause(&mut self) {
    self.rate = 0.;
    self.audio = None;
    self.queued_audio = None;
    if !self.pending {
      self.stop.store(true, Ordering::Release);
      self.next = None;
      // Release a sender blocked on a full channel without discarding the image.
      self.rx = mpsc::channel().1;
      self.end = true;
    }
  }

  pub fn poll(&mut self, muted: bool, cx: &mut App) -> Result<bool, String> {
    if self.end {
      return Ok(false);
    }
    let now = Instant::now();
    let target = self.clock.map_or(self.time, |(start, t)| {
      let dt = now.duration_since(start).as_secs_f64() * 1000. * self.rate as f64;
      (t as f64 + dt).max(0.) as u64
    });
    if self.drained {
      if (self.rate > 0. && target >= self.bounds.end)
        || (self.rate < 0. && target <= self.bounds.start)
      {
        self.end = true;
        self.audio = None;
        return Ok(true);
      }
      return Ok(false);
    }
    let mut latest = None;
    loop {
      if let Some((at, _)) = &self.next {
        if self.clock.is_some()
          && (if self.rate < 0. {
            *at < target
          } else {
            *at > target
          })
        {
          break;
        }
        latest = self.next.take();
        if self.clock.is_none() {
          break;
        }
      }
      match self.rx.try_recv() {
        Err(TryRecvError::Empty) => break,
        Err(TryRecvError::Disconnected) => return Err("The preview worker stopped.".into()),
        Ok(Event::Failed(e)) => return Err(e),
        Ok(Event::Complete) => {
          self.drained = true;
          break;
        }
        Ok(Event::Audio(path, offset)) => {
          let audio = MusicPlayer::open(&path)?;
          self.queued_audio = Some((audio, offset));
        }
        Ok(Event::Picture(at, f)) => self.next = Some((at, f)),
      }
    }
    if let Some((at, f)) = latest {
      let pixels =
        image::RgbaImage::from_raw(f.width, f.height, f.bgra).ok_or("Invalid preview pixels.")?;
      let next = Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]));
      if let Some(previous) = self.image.replace(next) {
        cx.drop_image(previous, None);
      }
      if self.rate != 0. {
        self.time = at;
        // A slow decoder must not let the soundtrack run away from the image.
        let changed = self
          .queued_audio
          .as_ref()
          .is_some_and(|(_, offset)| at >= *offset);
        if changed {
          self.audio = self.queued_audio.take();
          self.mute(muted);
        }
        if changed || self.clock.is_none() || target.abs_diff(at) > 140 {
          self.clock = Some((now, at));
          if let Some((a, offset)) = &self.audio {
            a.seek(at.saturating_sub(*offset));
            if !a.play() {
              return Err("Cannot play the rendered soundtrack.".into());
            }
          }
        }
      }
      self.pending = false;
      if self.rate == 0. {
        self.pause()
      }
      return Ok(true);
    }
    Ok(false)
  }
  pub fn boundary(&self) -> u64 {
    if self.rate < 0. {
      self.bounds.start
    } else {
      self.bounds.end
    }
  }
}
