use super::process::{Process, ffmpeg, local};
use super::{Frame, Image, Picture, Plan, Point, check};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{ChildStderr, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const DECODE_ERROR: &str = "Cannot decode a source frame.";

#[derive(Default)]
pub(crate) struct Preloads {
  pub started: AtomicUsize,
  pub hits: AtomicUsize,
  pub late: AtomicUsize,
}

pub(super) struct Sources {
  first: Option<Decoder>,
  second: Option<Decoder>,
  pending: Option<Pending>,
  retire: Option<mpsc::SyncSender<Decoder>>,
  width: u32,
  hardware: bool,
}

impl Sources {
  pub(super) fn new(width: u32, hardware: bool) -> Self {
    Self {
      first: None,
      second: None,
      pending: None,
      retire: None,
      width,
      hardware: hardware && cfg!(target_os = "macos"),
    }
  }

  /// Keep the decoder as well as its first frame. The following frames then
  /// continue on the same PTS stream without another open or keyframe seek.
  pub(super) fn prepare(&mut self, plan: &Plan, point: Point, stats: &Arc<Preloads>) {
    if self.pending.is_some() {
      return;
    }
    let Ok(shot) = plan.shot(point.row) else {
      return;
    };
    let path = shot.path.clone();
    let ms = if shot.still { 0. } else { point.source_ms };
    let (row, width, hardware) = (point.row, self.width, self.hardware);
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let (retire, previous) = mpsc::sync_channel(1);
    let worker = std::thread::Builder::new().spawn(move || {
      if !cancel.load(Ordering::Acquire)
        && let Ok(mut decoder) = Decoder::open(&path, row, ms, width, hardware)
        && decoder.advance(ms, &cancel).is_ok()
        && tx.send(decoder).is_ok()
      {
        // Reap the outgoing FFmpeg process here. Waiting for its exit on
        // the render worker can cost another frame even on a preload hit.
        drop(previous.recv());
      }
    });
    if worker.is_ok() {
      stats.started.fetch_add(1, Ordering::Relaxed);
      self.retire = Some(retire);
      self.pending = Some(Pending {
        row,
        ms,
        hardware,
        stop,
        rx,
        stats: stats.clone(),
      });
    }
  }

  pub(super) fn read(
    &mut self,
    plan: &Plan,
    picture: &Picture,
    cancel: &AtomicBool,
  ) -> Result<(&Frame, Option<&Frame>), String> {
    // Promote the incoming stream at the end of a transition.
    if self
      .second
      .as_ref()
      .is_some_and(|d| d.row == picture.first.row)
    {
      std::mem::swap(&mut self.first, &mut self.second);
    }
    let mut retire = |outgoing: Option<Decoder>| {
      if let Some(decoder) = outgoing
        && let Some(tx) = self.retire.take()
      {
        let _ = tx.try_send(decoder);
      }
    };
    if picture.second.is_none() {
      retire(self.second.take());
    }
    let mut read = |slot: &mut Option<Decoder>, image: &Image| -> Result<(), String> {
      let shot = plan.shot(image.row)?;
      let path = &shot.path;
      // Keep one decoded frame throughout a still. Camera motion, grade
      // and transition progress continue to use the real timeline clock.
      let ms = if shot.still { 0. } else { image.source_ms };
      if self.pending.as_ref().is_some_and(|p| p.row <= image.row)
        && let Some(pending) = self.pending.take()
        && pending.row == image.row
        && pending.ms == ms
        && pending.hardware == self.hardware
        && let Some(decoder) = pending.receive(cancel)?
      {
        retire(slot.replace(decoder));
      }
      let mut attempt = |hardware: bool| {
        if slot
          .as_ref()
          .is_none_or(|d| d.row != image.row || d.needs_seek(ms))
        {
          *slot = Some(Decoder::open(path, image.row, ms, self.width, hardware)?);
        }
        slot.as_mut().unwrap().advance(ms, cancel)
      };
      match attempt(self.hardware) {
        Err(_) if self.hardware => {
          check(cancel)?;
          self.hardware = false;
          *slot = None;
          let mut software = Decoder::open(path, image.row, ms, self.width, false)?;
          software.advance(ms, cancel)?;
          *slot = Some(software);
          Ok(())
        }
        result => result,
      }
    };
    read(&mut self.first, &picture.first)?;
    if let Some(image) = &picture.second {
      read(&mut self.second, image)?;
    }
    Ok((
      &self.first.as_ref().unwrap().frame,
      self.second.as_ref().map(|d| &d.frame),
    ))
  }
}

struct Pending {
  row: usize,
  ms: f64,
  hardware: bool,
  stop: Arc<AtomicBool>,
  rx: mpsc::Receiver<Decoder>,
  stats: Arc<Preloads>,
}

impl Pending {
  // Only the render worker waits, and only once it actually needs this input.
  // A failed speculative read falls through to the usual retry and error path.
  fn receive(&self, cancel: &AtomicBool) -> Result<Option<Decoder>, String> {
    check(cancel)?;
    match self.rx.try_recv() {
      Ok(decoder) => {
        self.stats.hits.fetch_add(1, Ordering::Relaxed);
        return Ok(Some(decoder));
      }
      Err(mpsc::TryRecvError::Disconnected) => return Ok(None),
      Err(mpsc::TryRecvError::Empty) => self.stats.late.fetch_add(1, Ordering::Relaxed),
    };
    loop {
      check(cancel)?;
      match self.rx.recv_timeout(Duration::from_millis(10)) {
        Ok(decoder) => return Ok(Some(decoder)),
        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
        Err(mpsc::RecvTimeoutError::Timeout) => {}
      }
    }
  }
}

impl Drop for Pending {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Release);
  }
}

struct Decoder {
  row: usize,
  process: Process,
  pixels: ChildStdout,
  info: BufReader<ChildStderr>,
  next: Option<Stamp>,
  last_ms: Option<f64>,
  frame: Frame,
}

struct Stamp {
  ms: f64,
  width: u32,
  height: u32,
}

fn stamp(line: &str) -> Option<Stamp> {
  if !line.starts_with("[Parsed_showinfo_") {
    return None;
  }
  let field = |name: &str| line.split_once(name)?.1.split_whitespace().next();
  let ms = field(" pts_time:")?.parse::<f64>().ok()? * 1000.0;
  let (w, h) = field(" s:")?.split_once('x')?;
  Some(Stamp {
    ms,
    width: w.parse().ok()?,
    height: h.parse().ok()?,
  })
}

impl Decoder {
  fn open(path: &Path, row: usize, ms: f64, width: u32, hardware: bool) -> Result<Self, String> {
    let mut command = ffmpeg();
    if hardware {
      command.args(["-hwaccel", "videotoolbox"]);
    }
    // Keep enough headroom for camera moves. At delivery resolutions allow
    // the compositor to sample a full 4K source even for 1080p output.
    let bound = if width <= 960 {
      width * 5 / 4
    } else {
      (width * 2).min(4096)
    };
    let flags = if width <= 960 {
      "fast_bilinear"
    } else {
      "bicubic"
    };
    let filter = format!(
      "scale=w=min(iw\\,{bound}):h=min(ih\\,{bound}):force_original_aspect_ratio=decrease:force_divisible_by=2:flags={flags},format=bgra,showinfo=checksum=0"
    );
    // Preserve presentation timestamps including VFR. Read a short preroll
    // so a seek between two frames selects the one on screen at that instant.
    let seek = ((ms - 100.0).max(0.0) / 1000.0).to_string();
    command
      .args(["-loglevel", "info", "-filter_threads", "1", "-threads", "4"])
      .args([
        "-copyts",
        "-start_at_zero",
        "-ss",
        &seek,
        "-protocol_whitelist",
        "file",
        "-i",
      ])
      .arg(local(path)?)
      .args(["-map", "0:v:0", "-an", "-sn", "-vf", &filter])
      .args([
        "-fps_mode",
        "passthrough",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
      ])
      .args(["-flush_packets", "1", "-f", "rawvideo", "pipe:1"])
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());
    let mut process = Process::start(&mut command)?;
    let pixels = process.0.stdout.take().unwrap();
    let info = BufReader::new(process.0.stderr.take().unwrap());
    Ok(Self {
      row,
      process,
      pixels,
      info,
      next: None,
      last_ms: None,
      frame: Frame {
        width: 0,
        height: 0,
        bgra: Vec::new(),
      },
    })
  }

  fn needs_seek(&self, ms: f64) -> bool {
    self
      .last_ms
      .is_some_and(|last| ms < last || ms - last > 1000.0)
  }

  fn read_stamp(&mut self, cancel: &AtomicBool) -> Result<Option<Stamp>, String> {
    let mut bytes = Vec::new();
    loop {
      check(cancel)?;
      bytes.clear();
      if self
        .info
        .read_until(b'\n', &mut bytes)
        .map_err(|_| DECODE_ERROR)?
        == 0
      {
        self.process.finish(cancel, DECODE_ERROR)?;
        return Ok(None);
      }
      let line = String::from_utf8_lossy(&bytes);
      if line.starts_with("[Parsed_showinfo_") && line.contains(" n:") {
        let header = stamp(&line).ok_or(DECODE_ERROR)?;
        if !(1..=4096).contains(&header.width) || !(1..=4096).contains(&header.height) {
          return Err("Invalid decoded frame dimensions.".into());
        }
        return Ok(Some(header));
      }
    }
  }

  fn advance(&mut self, ms: f64, cancel: &AtomicBool) -> Result<(), String> {
    if self.last_ms.is_none() {
      self.next = self.read_stamp(cancel)?;
    }
    // Timeline timestamps are integer milliseconds. Include a sub-ms PTS
    // remainder (for instance frame 1 at 33.333 ms on the 30 fps grid).
    while self
      .next
      .as_ref()
      .is_some_and(|s| self.last_ms.is_none() || s.ms < ms.floor() + 1.0)
    {
      check(cancel)?;
      let header = self.next.take().unwrap();
      self.frame.width = header.width;
      self.frame.height = header.height;
      self
        .frame
        .bgra
        .resize((header.width * header.height * 4) as usize, 0);
      self
        .pixels
        .read_exact(&mut self.frame.bgra)
        .map_err(|_| DECODE_ERROR)?;
      self.next = self.read_stamp(cancel)?;
      self.last_ms = Some(ms);
    }
    if self.last_ms.is_none() {
      return Err(DECODE_ERROR.into());
    }
    self.last_ms = Some(ms);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn preload_cancellation_never_waits_for_a_worker_or_surfaces_speculative_errors() {
    let (tx, rx) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let pending = Pending {
      row: 1,
      ms: 1_250.,
      hardware: false,
      stop: stop.clone(),
      rx,
      stats: Arc::default(),
    };
    let cancel = AtomicBool::new(true);
    assert!(pending.receive(&cancel).is_err());
    cancel.store(false, Ordering::Release);
    drop(tx);
    assert!(pending.receive(&cancel).unwrap().is_none());
    drop(pending);
    assert!(stop.load(Ordering::Acquire));
  }

  #[test]
  fn reads_presentation_time_and_post_rotation_size() {
    let header = stamp(
      "[Parsed_showinfo_2 @ x] n:   0 pts:  1090 pts_time:0.55 fmt:bgra sar:1/1 s:720x1280 i:P",
    )
    .unwrap();
    assert_eq!((header.ms, header.width, header.height), (550., 720, 1280));
    assert!(stamp("[Parsed_showinfo_2 @ x] config in time_base: 1/60").is_none());
  }
}
