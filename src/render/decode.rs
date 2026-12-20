use super::process::{Process, ffmpeg, local};
use super::{Frame, Image, Picture, Plan, Point, check};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{ChildStderr, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::time::Duration;

const DECODE_ERROR: &str = "Cannot decode a source frame.";

// All textures use premultiplied BGRA, including decoded videos. Ask
// swscale to honor the input's alpha mode during conversion. Older FFmpeg
// builds emit straight BGRA and lack the format filter's alpha option.
static ALPHA_MODES: LazyLock<bool> = LazyLock::new(|| {
  ffmpeg()
    .args(["-h", "filter=format"])
    .stdout(Stdio::piped())
    .output()
    .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("alpha_modes"))
});

fn premultiply(bytes: &mut [u8]) {
  for pixel in bytes.as_chunks_mut::<4>().0 {
    let alpha = u16::from(pixel[3]);
    if alpha < 255 {
      for c in &mut pixel[..3] {
        *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
      }
    }
  }
}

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
  pub(super) fn current_primary(&self) -> Option<&Frame> {
    self.first.as_ref().map(|decoder| &decoder.frame)
  }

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
    let ms = if shot.still { 0. } else { point.source_ms };
    if let Some((pending, retire)) = Pending::start(
      &shot.path,
      point.row,
      ms,
      self.width,
      self.hardware,
      Some(stats),
    ) {
      self.retire = Some(retire);
      self.pending = Some(pending);
    }
  }

  // Only a consumed, single-picture renderer may prime its slots this
  // way. Keep the normal read path as a fallback for stills, unsupported
  // filters and timestamps beyond the last available picture.
  pub(super) fn prepare_paused(
    &mut self,
    plan: &Plan,
    picture: &Picture,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    check(cancel)?;
    let (width, hardware) = (self.width, self.hardware);
    let decode = |image: &Image| {
      let shot = plan.shot(image.row).ok()?;
      if shot.still {
        return None;
      }
      Decoder::single(
        &shot.path,
        image.row,
        image.source_ms,
        width,
        hardware,
        cancel,
      )
      .ok()
    };
    if let Some(incoming) = &picture.second {
      // Both sides are needed before the viewer can show a dissolve.
      // If a worker cannot start, read() fills the empty slot.
      self.second = None;
      std::thread::scope(|scope| {
        let _ = std::thread::Builder::new().spawn_scoped(scope, || {
          self.second = decode(incoming);
        });
        self.first = decode(&picture.first);
      });
    } else {
      self.first = decode(&picture.first);
    }
    check(cancel)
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

/// Independent clocks for overlapping tracks cannot share the two V1 slots.
pub(super) struct Stream {
  decoder: Option<Decoder>,
  hardware: bool,
}

impl Stream {
  pub fn new(hardware: bool) -> Self {
    Self {
      decoder: None,
      hardware,
    }
  }
  pub fn sample(
    &mut self,
    path: &Path,
    at: f64,
    width: u32,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    check(cancel)?;
    let mut decode = |hw| {
      if self.decoder.as_ref().is_none_or(|d| d.needs_seek(at)) {
        self.decoder = Some(Decoder::open(path, 0, at, width, hw)?);
      }
      self.decoder.as_mut().unwrap().advance(at, cancel)
    };
    match decode(self.hardware) {
      Err(_) if self.hardware => {
        check(cancel)?;
        self.hardware = false;
        self.decoder = None;
        let mut decoder = Decoder::open(path, 0, at, width, false)?;
        decoder.advance(at, cancel)?;
        self.decoder = Some(decoder);
        Ok(())
      }
      r => r,
    }
  }
  pub fn sampled(&self, ms: f64) -> bool {
    self.decoder.as_ref().is_some_and(|d| d.last_ms == Some(ms))
  }
  pub fn frame(&self) -> Option<&Frame> {
    self.decoder.as_ref().map(|d| &d.frame)
  }
}

/// Read just the visible poster when the native player does not have a
/// decoder. Scrolling past an input must not transcode the whole file.
pub(crate) fn poster(path: &Path, at: u64, bound: u32) -> Option<Frame> {
  let width = (bound * 4 / 5).max(32);
  let paused = Decoder::single(path, 0, at as f64, width, false, &AtomicBool::new(false)).ok()?;
  Some(paused.frame)
}

/// Like a V1 preload, a layer hands off the open stream and its first
/// frame together. Only future requests contribute to hit statistics.
pub(super) struct WarmStream {
  pub time: u64,
  pending: Pending,
  retire: mpsc::SyncSender<Decoder>,
}

impl WarmStream {
  pub fn start(
    path: &Path,
    time: u64,
    ms: f64,
    width: u32,
    hardware: bool,
    stats: Option<&Arc<Preloads>>,
  ) -> Option<Self> {
    let (pending, retire) = Pending::start(path, 0, ms, width, hardware, stats)?;
    Some(Self {
      time,
      pending,
      retire,
    })
  }

  pub fn retire(&self, old: Stream) {
    if let Some(decoder) = old.decoder {
      let _ = self.retire.try_send(decoder);
    }
  }

  pub fn receive(self, cancel: &AtomicBool) -> Result<Option<Stream>, String> {
    Ok(self.pending.receive(cancel)?.map(|decoder| Stream {
      decoder: Some(decoder),
      hardware: self.pending.hardware,
    }))
  }
}

struct Pending {
  row: usize,
  ms: f64,
  hardware: bool,
  stop: Arc<AtomicBool>,
  rx: mpsc::Receiver<Decoder>,
  stats: Option<Arc<Preloads>>,
}

impl Pending {
  fn start(
    path: &Path,
    row: usize,
    ms: f64,
    width: u32,
    hardware: bool,
    stats: Option<&Arc<Preloads>>,
  ) -> Option<(Self, mpsc::SyncSender<Decoder>)> {
    let path = path.to_owned();
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let (retire, previous) = mpsc::sync_channel(1);
    std::thread::Builder::new()
      .spawn(move || {
        if !cancel.load(Ordering::Acquire)
          && let Ok(mut decoder) = Decoder::open(&path, row, ms, width, hardware)
          && decoder.advance(ms, &cancel).is_ok()
          && tx.send(decoder).is_ok()
        {
          // Reap the outgoing FFmpeg process away from the render worker.
          drop(previous.recv());
        }
      })
      .ok()?;
    if let Some(stats) = stats {
      stats.started.fetch_add(1, Ordering::Relaxed);
    }
    Some((
      Self {
        row,
        ms,
        hardware,
        stop,
        rx,
        stats: stats.cloned(),
      },
      retire,
    ))
  }

  // Only the render worker waits, and only once it actually needs this input.
  // A failed speculative read falls through to the usual retry and error path.
  fn receive(&self, cancel: &AtomicBool) -> Result<Option<Decoder>, String> {
    check(cancel)?;
    match self.rx.try_recv() {
      Ok(decoder) => {
        if let Some(stats) = &self.stats {
          stats.hits.fetch_add(1, Ordering::Relaxed);
        }
        return Ok(Some(decoder));
      }
      Err(mpsc::TryRecvError::Disconnected) => return Ok(None),
      Err(mpsc::TryRecvError::Empty) => {
        if let Some(stats) = &self.stats {
          stats.late.fetch_add(1, Ordering::Relaxed);
        }
      }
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

#[derive(Clone, Copy, PartialEq)]
enum Mode {
  Stream,
  Single,
}

impl Decoder {
  fn open(path: &Path, row: usize, ms: f64, width: u32, hardware: bool) -> Result<Self, String> {
    Self::start(path, row, ms, width, hardware, Mode::Stream)
  }

  fn single(
    path: &Path,
    row: usize,
    ms: f64,
    width: u32,
    hardware: bool,
    cancel: &AtomicBool,
  ) -> Result<Self, String> {
    check(cancel)?;
    let mut decoder = Self::start(path, row, ms, width, hardware, Mode::Single)?;
    let header = decoder.read_stamp(cancel)?.ok_or(DECODE_ERROR)?;
    decoder.read_pixels(header)?;
    decoder.last_ms = Some(ms);
    Ok(decoder)
  }

  fn start(
    path: &Path,
    row: usize,
    ms: f64,
    width: u32,
    hardware: bool,
    mode: Mode,
  ) -> Result<Self, String> {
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
    // fast_bilinear loses several channel levels on translucent RGB
    // even for a solid swatch. Preserve the matte during preview scaling.
    let flags = if width <= 960 { "bilinear" } else { "bicubic" };
    // Resolve the same millisecond as advance() before scaling. Round
    // each input PTS down onto the millisecond grid, discard the preroll
    // on that grid and transfer only the first remaining picture.
    let select = match mode {
      Mode::Stream => String::new(),
      Mode::Single => format!(
        "fps=1000:round=down:eof_action=pass,trim=start_pts={},",
        ms.floor() as u64
      ),
    };
    let alpha = if *ALPHA_MODES {
      ":alpha_modes=premultiplied"
    } else {
      ""
    };
    let filter = format!(
      "{select}scale=w=min(iw\\,{bound}):h=min(ih\\,{bound}):force_original_aspect_ratio=decrease:force_divisible_by=2:flags={flags},format=bgra{alpha},showinfo=checksum=0"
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
      .arg(local(path)?);
    if mode == Mode::Single {
      command.args(["-frames:v", "1"]);
    }
    command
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

  fn read_pixels(&mut self, header: Stamp) -> Result<(), String> {
    self.frame.width = header.width;
    self.frame.height = header.height;
    self
      .frame
      .bgra
      .resize((header.width * header.height * 4) as usize, 0);
    self
      .pixels
      .read_exact(&mut self.frame.bgra)
      .map_err(|_| DECODE_ERROR.to_owned())?;
    if !*ALPHA_MODES {
      premultiply(&mut self.frame.bgra);
    }
    Ok(())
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
      self.read_pixels(header)?;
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
  fn converts_straight_video_pixels_once_including_hidden_rgb() {
    let mut bgra = [200, 40, 220, 128, 18, 141, 81, 255, 25, 40, 61, 0];
    premultiply(&mut bgra);
    assert_eq!(bgra, [100, 20, 110, 128, 18, 141, 81, 255, 0, 0, 0, 0]);
  }

  #[test]
  #[ignore = "decodes a lossless transparent movie with FFmpeg"]
  fn video_stream_and_paused_frame_match_premultiplied_artwork() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("layer.mov");
    let png = temp.path().join("source.png");
    image::RgbaImage::from_pixel(32, 18, image::Rgba([220, 40, 200, 128]))
      .save(&png)
      .unwrap();
    assert!(
      ffmpeg()
        .arg("-i")
        .arg(png)
        .args(["-c:v", "qtrle", "-pix_fmt", "argb"])
        .arg(&file)
        .status()
        .unwrap()
        .success()
    );
    let cancel = AtomicBool::new(false);
    for width in [16, 128, 1920] {
      let mut video = Stream::new(false);
      video.sample(&file, 0., width, &cancel).unwrap();
      let paused = Decoder::single(&file, 0, 0., width, false, &cancel).unwrap();
      assert_eq!(video.frame().unwrap().bgra, paused.frame.bgra);
      assert!(!paused.frame.bgra.is_empty());
      for pixel in paused.frame.bgra.as_chunks::<4>().0 {
        assert_eq!(pixel[3], 128);
        for (actual, expected) in pixel[..3].iter().zip([100, 20, 110]) {
          assert!(actual.abs_diff(expected) <= 1, "{width}: {pixel:?}");
        }
      }
    }
  }

  #[test]
  #[ignore = "compares one-picture transfers against streaming FFmpeg samples"]
  fn one_picture_preserves_fractional_and_variable_presentation_times() {
    let temp = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    for (index, (rate, filter)) in [
      ("25", "null"),
      ("30000/1001", "null"),
      ("60000/1001", "select='not(eq(mod(n,4),1))'"),
    ]
    .into_iter()
    .enumerate()
    {
      let path = temp.path().join(format!("times-{index}.mp4"));
      let status = ffmpeg()
        .args([
          "-f",
          "lavfi",
          "-i",
          &format!("testsrc2=s=160x90:rate={rate}:duration=2"),
          "-vf",
          filter,
          "-fps_mode",
          "vfr",
          "-c:v",
          "libx264",
          "-g",
          "20",
        ])
        .arg(&path)
        .status()
        .unwrap();
      assert!(status.success());
      for at in [
        0., 15.4, 33., 39., 40., 66.3, 80., 100.8, 333., 334., 499., 500.2, 966., 1001., 1440.,
        1911., 1999.,
      ] {
        let mut expected = Decoder::open(&path, 0, at, 104, false).unwrap();
        expected.advance(at, &cancel).unwrap();
        let actual = Decoder::single(&path, 0, at, 104, false, &cancel).unwrap();
        assert_eq!(
          (actual.frame.width, actual.frame.height),
          (expected.frame.width, expected.frame.height)
        );
        assert!(actual.frame.bgra == expected.frame.bgra, "{rate} {at} ms");
      }
    }
  }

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
      stats: Some(Arc::default()),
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
